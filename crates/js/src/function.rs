//! Funciones: las escritas en JavaScript y las escritas en Rust.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use crate::code::Template;
use crate::env::Env;
use crate::memory::List;
use crate::object::{Flags, Kind, NewObject, Object, Property, Slot};
use crate::realm::{FunctionShape, Realm};
use crate::shape::Attrs;
use crate::vm;
use crate::{Context, JsResult, JsString, Trace, Tracer, Value};

/// Función de Rust que se puede llamar desde JavaScript. Recibe el contexto, `this` y los argumentos.
///
/// Los argumentos se leen mejor con [`Args::arg`], que da `undefined` para los que faltan. Si la función también sirve
/// como constructor, [`Context::new_target`] dice si se ha usado `new`.
pub type NativeFn = fn(&mut Context, &Value, &[Value]) -> JsResult;

/// Acceso cómodo a los argumentos de una llamada.
///
/// ```
/// use faro_js::{Args, Value};
///
/// let args = [Value::from(1)];
/// assert!(args.arg(0).as_number() == Some(1.0) && args.arg(5).is_undefined());
/// ```
pub trait Args {
    /// El argumento que ocupa ese puesto, o `undefined` si no hay tantos.
    fn arg(&self, index: usize) -> &Value;
}

impl Args for [Value] {
    #[inline]
    fn arg(&self, index: usize) -> &Value {
        self.get(index).unwrap_or(&Value::Undefined)
    }
}

/// Función escrita en JavaScript, con las variables que captura.
pub(crate) struct Closure {
    pub(crate) template: Rc<Template>,
    pub(crate) env: Option<Env>,
    pub(crate) realm: Realm,
    pub(crate) extra: RefCell<ClosureExtra>,
}

/// Lo que solo tienen los métodos y las clases.
#[derive(Default)]
pub(crate) struct ClosureExtra {
    /// Objeto en el que está definido el método, para `super`.
    pub(crate) home: Option<Object>,
    /// En una clase, la función que crea los campos de cada instancia.
    pub(crate) fields: Option<Object>,
}

impl Closure {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(env) = &self.env {
            tracer.env(env);
        }
        tracer.realm(&self.realm);
        if let Ok(extra) = self.extra.try_borrow() {
            extra.home.trace(tracer);
            extra.fields.trace(tracer);
        }
    }
}

/// Función escrita en Rust.
pub(crate) struct NativeFunction {
    pub(crate) code: NativeCode,
    pub(crate) name: JsString,
    pub(crate) length: u32,
    pub(crate) realm: Realm,
}

/// Lo que ejecuta una función de Rust.
#[derive(Clone)]
pub(crate) enum NativeCode {
    Plain(NativeFn),
    /// Constructor de una clase del anfitrión: solo se puede usar con `new`.
    Class(NativeFn),
    /// Constructor de una clase que JavaScript no puede crear.
    Abstract,
    /// Con datos propios.
    Stateful(Rc<dyn Callback>),
    /// La que crea `bind`.
    Bound(Rc<Bound>),
}

/// Función con datos: un cierre de Rust, o una función y unos valores que el recolector tiene que conocer.
pub(crate) trait Callback {
    fn call(&self, ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult;
    fn trace(&self, tracer: &mut Tracer<'_>);
    /// Los datos, si no son lo que ha capturado un cierre.
    fn data(&self) -> Option<&dyn Any>;
}

struct WithData<T> {
    data: T,
    call: fn(&mut Context, &T, &Value, &[Value]) -> JsResult,
}

impl<T: Trace + 'static> Callback for WithData<T> {
    fn call(&self, ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
        (self.call)(ctx, &self.data, this, args)
    }

    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.data.trace(tracer);
    }

    fn data(&self) -> Option<&dyn Any> {
        Some(&self.data)
    }
}

struct Untraced<F>(F);

impl<F: Fn(&mut Context, &Value, &[Value]) -> JsResult> Callback for Untraced<F> {
    fn call(&self, ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
        (self.0)(ctx, this, args)
    }

    fn trace(&self, _: &mut Tracer<'_>) {}

    fn data(&self) -> Option<&dyn Any> {
        None
    }
}

/// Función creada por `bind`.
pub(crate) struct Bound {
    pub(crate) target: Object,
    pub(crate) this: Value,
    pub(crate) args: List<Value>,
}

impl NativeFunction {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.realm(&self.realm);
        match &self.code {
            NativeCode::Plain(_) | NativeCode::Class(_) | NativeCode::Abstract => {}
            NativeCode::Stateful(callback) => callback.trace(tracer),
            NativeCode::Bound(bound) => {
                bound.target.trace(tracer);
                bound.this.trace(tracer);
                bound.args.trace(tracer);
            }
        }
    }
}

/// El objeto con el que se creó una función en [`Context::new_function_with`], si es que sus datos eran un objeto.
pub(crate) fn attached_object(function: &Object) -> Option<Object> {
    match &*function.kind() {
        Kind::Native(NativeFunction { code: NativeCode::Stateful(callback), .. }) => {
            callback.data()?.downcast_ref::<Object>().cloned()
        }
        _ => None,
    }
}

/// `[[Call]]` de las funciones, desde Rust. Las llamadas entre funciones de JavaScript no pasan por aquí: las hace la
/// máquina virtual sin gastar pila.
pub(crate) fn call(ctx: &mut Context, function: &Object, this: &Value, args: &[Value]) -> JsResult {
    match &*function.kind() {
        Kind::Closure(closure) => vm::call_closure(ctx, function, closure, this, args),
        Kind::Native(native) => call_native(ctx, function, &native.code, &native.realm, this, args, None),
        _ => Err(ctx.type_error("object is not a function")),
    }
}

/// Ejecuta una función de Rust. `new_target` está si se ha llamado con `new`.
///
/// `code` y `realm` son los de la propia función, sin copiar. Se pueden tener prestados mientras se ejecuta: los datos de una función no cambian nunca, y el
/// recolector solo vacía lo que nadie usa.
pub(crate) fn call_native(
    ctx: &mut Context,
    function: &Object,
    code: &NativeCode,
    realm: &Realm,
    this: &Value,
    args: &[Value],
    new_target: Option<Object>,
) -> JsResult {
    ctx.check_native_stack()?;
    ctx.tick()?;
    ctx.enter_native(function, this, new_target.is_some());
    let old_target = std::mem::replace(&mut ctx.new_target, new_target);
    let old_realm = if realm.ptr_eq(ctx.current_realm()) { None } else { ctx.switch_realm(realm.clone()) };
    // Las del anfitrión se atienden donde diga su receptor.
    let home = match this {
        Value::Object(receiver) if function.has_flag(Flags::UNTRACED) => ctx.home_of(receiver),
        _ => None,
    };
    let own_realm = home.and_then(|home| ctx.switch_realm(home));
    let result = match code {
        NativeCode::Plain(call) => call(ctx, this, args),
        NativeCode::Class(call) if ctx.new_target.is_some() => call(ctx, this, args),
        NativeCode::Class(_) => {
            let name = crate::describe::function_name(function);
            Err(ctx.type_error(format!(
                "Failed to construct '{name}': Please use the 'new' operator, this DOM object constructor cannot be called as \
                 a function."
            )))
        }
        NativeCode::Abstract => Err(ctx.type_error("Illegal constructor")),
        NativeCode::Stateful(callback) => callback.call(ctx, this, args),
        NativeCode::Bound(bound) => {
            let all: Vec<Value> = bound.args.iter().chain(args).cloned().collect();
            bound.target.call(ctx, &bound.this, &all)
        }
    };
    ctx.restore_realm(own_realm);
    ctx.restore_realm(old_realm);
    ctx.new_target = old_target;
    ctx.leave_frame();
    result
}

/// Lo mismo, con una función sin datos del mundo en el que se está y sin `new`: no hay que cambiar nada.
#[inline]
pub(crate) fn call_own_native(
    ctx: &mut Context,
    function: &Object,
    code: NativeFn,
    this: &Value,
    args: &[Value],
) -> JsResult {
    ctx.check_native_stack()?;
    ctx.tick()?;
    ctx.enter_native(function, this, false);
    let old_target = ctx.new_target.take();
    let result = code(ctx, this, args);
    ctx.new_target = old_target;
    ctx.leave_frame();
    result
}

/// `[[Construct]]` de las funciones, desde Rust.
pub(crate) fn construct(ctx: &mut Context, function: &Object, args: &[Value], new_target: &Object) -> JsResult<Object> {
    let native = match &*function.kind() {
        Kind::Closure(_) => None,
        Kind::Native(native) => Some((native.code.clone(), native.realm.clone())),
        _ => return Err(ctx.type_error("object is not a constructor")),
    };
    let result = match native {
        None => return vm::construct_closure(ctx, function, args, new_target),
        Some((NativeCode::Bound(bound), _)) => {
            let all: Vec<Value> = bound.args.iter().chain(args).cloned().collect();
            let new_target = if new_target == function { &bound.target } else { new_target };
            return bound.target.construct_with(ctx, &all, new_target);
        }
        Some((code, realm)) => {
            call_native(ctx, function, &code, &realm, &Value::Undefined, args, Some(new_target.clone()))?
        }
    };
    match result {
        Value::Object(object) => Ok(object),
        // Solo puede pasar si un constructor del anfitrión no cumple su parte.
        _ => Err(ctx.type_error("Native constructor did not return an object")),
    }
}

/// Crea las propiedades `length`, `name` y `prototype` de una función, que su forma ya anuncia. La mayoría de las funciones
/// muere sin que nadie las mire.
pub(crate) fn materialize(function: &Object) {
    let (length, name, prototype) = match &*function.kind() {
        Kind::Closure(closure) => {
            let template = &closure.template;
            let prototype = template.has_prototype().then(|| (closure.realm.clone(), template.clone()));
            (template.length, template.name.clone(), prototype)
        }
        Kind::Native(native) => (native.length, native.name.clone(), None),
        _ => return,
    };
    let mut slots = vec![Slot::Data(Value::from(length)), Slot::Data(Value::String(name))];
    if let Some((realm, template)) = prototype {
        let intrinsics = realm.intrinsics();
        let parent = match (template.is_generator, template.is_async) {
            (true, false) => &intrinsics.generator_prototype,
            (true, true) => &intrinsics.async_generator_prototype,
            _ => &intrinsics.object_prototype,
        };
        let object = NewObject::with_proto(function.heap(), Some(parent)).alloc(function.heap());
        // El `prototype` de un generador no tiene `constructor`.
        if !template.is_generator {
            object.put_own(&realm.names().constructor, Property::data(function, Attrs::HIDDEN));
        }
        slots.push(Slot::Data(Value::Object(object)));
    }
    let mut props = function.props().borrow_mut();
    debug_assert!(props.slots.is_empty());
    let old = std::mem::replace(&mut props.slots, slots.into());
    drop(props);
    drop(old);
}

/// Crea la función que corresponde a `template` en el punto donde se ejecuta su definición.
pub(crate) fn new_closure(ctx: &mut Context, template: &Rc<Template>, env: Option<Env>) -> Object {
    let realm = ctx.realm();
    let shape = if template.is_class() {
        FunctionShape::Class
    } else if template.is_generator {
        FunctionShape::Generator
    } else if template.is_constructor() {
        FunctionShape::Constructor
    } else {
        FunctionShape::Method
    };
    let intrinsics = realm.intrinsics();
    let proto = match (template.is_generator, template.is_async) {
        (false, false) => &intrinsics.function_prototype,
        (true, false) => &intrinsics.generator_function_prototype,
        (false, true) => &intrinsics.async_function_prototype,
        (true, true) => &intrinsics.async_generator_function_prototype,
    };
    let mut flags = Flags::CALLABLE.with(Flags::LAZY);
    if template.is_constructor() {
        flags = flags.with(Flags::CONSTRUCTOR);
    }
    if template.is_class() {
        flags = flags.with(Flags::CLASS);
    }
    let mut new = NewObject::ordinary(realm.function_shape(proto, shape), Some(proto.clone()));
    new.slots = Vec::new();
    new.flags = flags;
    new.kind =
        Kind::Closure(Closure { template: template.clone(), env, realm: realm.clone(), extra: RefCell::default() });
    new.alloc(ctx.heap())
}

/// Crea una función de Rust en un mundo que puede estar aún a medio construir.
pub(crate) fn new_native(realm: &Realm, name: JsString, length: u32, code: NativeCode, is_constructor: bool) -> Object {
    let proto = &realm.intrinsics().function_prototype;
    let mut new = NewObject::ordinary(realm.function_shape(proto, FunctionShape::Method), Some(proto.clone()));
    new.slots = Vec::new();
    new.flags = Flags::CALLABLE.with(Flags::LAZY);
    if is_constructor {
        new.flags = new.flags.with(Flags::CONSTRUCTOR);
    }
    new.kind = Kind::Native(NativeFunction { code, name, length, realm: realm.clone() });
    new.alloc(proto.heap())
}

impl Context {
    /// Crea una función de Rust. `length` es el número de argumentos que se anuncia en su propiedad `length`.
    ///
    /// ```
    /// use faro_js::{Args, Context, Value};
    ///
    /// let mut ctx = Context::new();
    /// let double = ctx.new_function("double", 1, |ctx, _, args| {
    ///     Ok(Value::from(args.arg(0).to_number(ctx)? * 2.0))
    /// });
    /// ctx.global().set(&mut ctx, "double", double).unwrap();
    /// assert_eq!(ctx.eval("double(21)").unwrap().as_number(), Some(42.0));
    /// ```
    pub fn new_function(&mut self, name: &str, length: u32, call: NativeFn) -> Object {
        self.native_function(JsString::new(name), length, NativeCode::Plain(call), false)
    }

    /// Crea una función de Rust en el mundo actual. En las trazas solo salen las de la biblioteca del lenguaje: las del
    /// anfitrión no se ven, igual que en un navegador no se ve `querySelector`.
    pub(crate) fn native_function(
        &self,
        name: JsString,
        length: u32,
        code: NativeCode,
        is_constructor: bool,
    ) -> Object {
        let function = new_native(self.current_realm(), name, length, code, is_constructor);
        if !self.is_installing {
            function.set_flag(Flags::UNTRACED);
        }
        function
    }

    /// Crea una función a partir de un cierre de Rust.
    ///
    /// El recolector no ve lo que captura el cierre: si guarda un [`Value`], lo mantiene vivo siempre. Cuando eso pueda
    /// formar un ciclo hay que usar [`new_function_with`](Context::new_function_with).
    pub fn new_closure(
        &mut self,
        name: &str,
        length: u32,
        call: impl Fn(&mut Context, &Value, &[Value]) -> JsResult + 'static,
    ) -> Object {
        self.native_function(JsString::new(name), length, NativeCode::Stateful(Rc::new(Untraced(call))), false)
    }

    /// Crea una función de Rust con datos propios que el recolector puede recorrer.
    pub fn new_function_with<T: Trace + 'static>(
        &mut self,
        name: &str,
        length: u32,
        data: T,
        call: fn(&mut Context, &T, &Value, &[Value]) -> JsResult,
    ) -> Object {
        self.native_function(JsString::new(name), length, NativeCode::Stateful(Rc::new(WithData { data, call })), false)
    }

    /// Lo mismo, si la función es de la biblioteca del lenguaje y V8 la enseña en las trazas.
    pub(crate) fn library_function<T: Trace + 'static>(
        &mut self,
        name: &str,
        length: u32,
        data: T,
        call: fn(&mut Context, &T, &Value, &[Value]) -> JsResult,
    ) -> Object {
        let code = NativeCode::Stateful(Rc::new(WithData { data, call }));
        new_native(self.current_realm(), JsString::new(name), length, code, false)
    }

    /// `new.target` de la función de Rust que se está ejecutando: `None` si se ha llamado sin `new`.
    pub fn new_target(&self) -> Option<Object> {
        self.new_target.clone()
    }
}

/// El error de llamar a una clase como si fuera una función.
#[cold]
pub(crate) fn class_without_new(ctx: &mut Context, name: &JsString) -> Value {
    ctx.type_error(match name.is_empty() {
        true => "Class constructors cannot be invoked without 'new'".to_owned(),
        false => format!("Class constructor {name} cannot be invoked without 'new'"),
    })
}
