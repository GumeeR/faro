//! Cómo se definen objetos y clases desde Rust.
//!
//! Hay dos constructores encadenables. [`Definer`] añade miembros a un objeto que ya existe, y es lo que usan todos los objetos
//! predefinidos. [`ClassBuilder`] crea una clase del anfitrión, con su constructor y su prototipo, y la relaciona con un tipo
//! de Rust.

use std::any::TypeId;
use std::rc::Rc;

use crate::function::NativeCode;
use crate::key::{PropertyKey, ToKey};
use crate::object::{Flags, NativeData, NewObject, Object, Property};
use crate::shape::Attrs;
use crate::vm::prototype_for;
use crate::{Context, JsResult, JsString, NativeFn, Value};

/// Añade miembros a un objeto. Se obtiene con [`Context::define`].
///
/// ```
/// use faro_js::{Args, Context, Value};
///
/// let mut ctx = Context::new();
/// let temperature = ctx.new_object();
/// ctx.define(&temperature)
///     .method("toFahrenheit", 1, |ctx, _, args| Ok(Value::from(args.arg(0).to_number(ctx)? * 1.8 + 32.0)))
///     .constant("ABSOLUTE_ZERO", -273.15);
/// ctx.global().set(&mut ctx, "Temperature", temperature).unwrap();
/// assert_eq!(ctx.eval("Temperature.toFahrenheit(100)").unwrap().as_number(), Some(212.0));
/// ```
pub struct Definer<'a> {
    ctx: &'a mut Context,
    target: Object,
    attrs: Attrs,
}

impl Definer<'_> {
    /// Atributos de lo que se defina a partir de aquí con [`method`](Self::method), [`getter`](Self::getter) y
    /// [`accessor`](Self::accessor). Al principio son [`Attrs::HIDDEN`], los de los objetos de JavaScript; los de Web IDL
    /// son [`Attrs::ALL`].
    pub fn attrs(mut self, attrs: Attrs) -> Self {
        self.attrs = attrs;
        self
    }

    /// Un método. `length` es el número de argumentos que se anuncia.
    pub fn method(self, key: impl ToKey, length: u32, call: NativeFn) -> Self {
        let key = key.to_key(self.ctx);
        let property = Property::data(self.function(&key, "", length, call), self.attrs);
        self.put(&key, property)
    }

    /// Una propiedad que se calcula al leerla y no se puede escribir.
    pub fn getter(self, key: impl ToKey, get: NativeFn) -> Self {
        self.pair(key, Some(get), None)
    }

    /// Una propiedad con una función para leerla y otra para escribirla. La segunda recibe el valor como primer argumento.
    pub fn accessor(self, key: impl ToKey, get: NativeFn, set: NativeFn) -> Self {
        self.pair(key, Some(get), Some(set))
    }

    fn pair(self, key: impl ToKey, get: Option<NativeFn>, set: Option<NativeFn>) -> Self {
        let key = key.to_key(self.ctx);
        let get = get.map(|call| self.function(&key, "get ", 0, call));
        let set = set.map(|call| self.function(&key, "set ", 1, call));
        let attrs = self.attrs.without(Attrs::WRITABLE);
        self.put(&key, Property::Accessor { get, set, attrs })
    }

    /// Un valor corriente, que no sale al enumerar.
    pub fn value(self, key: impl ToKey, value: impl Into<Value>) -> Self {
        self.property(key, Property::data(value, Attrs::HIDDEN))
    }

    /// Un valor que no se puede cambiar ni borrar. Sale al enumerar si lo hacen los demás miembros.
    pub fn constant(self, key: impl ToKey, value: impl Into<Value>) -> Self {
        let attrs = self.attrs.without(Attrs::WRITABLE).without(Attrs::CONFIGURABLE);
        self.property(key, Property::data(value, attrs))
    }

    /// `Symbol.toStringTag`: lo que sale en `Object.prototype.toString`.
    pub fn tag(self, name: &str) -> Self {
        let key = self.ctx.names().symbol_to_string_tag.clone();
        self.property(&key, Property::data(name, Attrs::READONLY))
    }

    /// Una propiedad con los atributos que se quiera.
    pub fn property(self, key: impl ToKey, property: Property) -> Self {
        let key = key.to_key(self.ctx);
        self.put(&key, property)
    }

    /// Otro nombre para un miembro que ya existe: el mismo objeto, no una copia.
    pub fn alias(self, key: impl ToKey, existing: impl ToKey) -> Self {
        let (key, existing) = (key.to_key(self.ctx), existing.to_key(self.ctx));
        let property = self.target.own(&existing).expect("solo se da otro nombre a lo que ya se ha definido");
        self.put(&key, property)
    }

    /// Como [`method`](Self::method), pero la función es un objeto que ya existía vacío: uno de los que el motor necesita
    /// reconocer aunque el programa cambie la propiedad.
    pub(crate) fn intrinsic(self, key: impl ToKey, function: &Object, length: u32, call: NativeFn) -> Self {
        let key = key.to_key(self.ctx);
        self.ctx.fill_function(function, key.function_name(), length, call);
        let property = Property::data(function, self.attrs);
        self.put(&key, property)
    }

    fn function(&self, key: &PropertyKey, prefix: &str, length: u32, call: NativeFn) -> Object {
        let name = key.function_name();
        let name = if prefix.is_empty() { name } else { JsString::new(&format!("{prefix}{name}")) };
        self.ctx.native_function(name, length, NativeCode::Plain(call), false)
    }

    fn put(self, key: &PropertyKey, property: Property) -> Self {
        self.target.put_own(key, property);
        self
    }
}

/// Clase del anfitrión en construcción. Se obtiene con [`Context::class`].
///
/// Los miembros se definen como manda Web IDL: los métodos y atributos salen al enumerar, y las constantes están tanto en el
/// constructor como en el prototipo.
///
/// ```
/// use faro_js::{Args, Context, NativeData, Value};
/// use std::cell::Cell;
///
/// struct Counter { count: Cell<f64> }
/// faro_js::no_trace!(Counter);
/// impl NativeData for Counter {
///     fn class_name(&self) -> &'static str { "Counter" }
/// }
///
/// let mut ctx = Context::new();
/// let counter = ctx
///     .class::<Counter>("Counter", 1, |ctx, _, args| {
///         let count = Cell::new(args.arg(0).to_number(ctx)?);
///         ctx.construct_instance(Counter { count }).map(Value::from)
///     })
///     .method("add", 1, |ctx, this, args| {
///         let step = args.arg(0).to_number(ctx)?;
///         let counter = ctx.receiver::<Counter>(this)?;
///         counter.count.set(counter.count.get() + step);
///         Ok(Value::Undefined)
///     })
///     .getter("count", |ctx, this, _| Ok(Value::from(ctx.receiver::<Counter>(this)?.count.get())))
///     .finish();
/// ctx.global().set(&mut ctx, "Counter", counter).unwrap();
///
/// // Se puede heredar de ella desde JavaScript, y crear instancias desde Rust.
/// let value = ctx.eval("class Twice extends Counter { add(n) { super.add(2 * n) } }
///                       const c = new Twice(1); c.add(3); c.count").unwrap();
/// assert_eq!(value.as_number(), Some(7.0));
/// let native = ctx.new_instance(Counter { count: Cell::new(5.0) });
/// assert_eq!(native.get(&mut ctx, "count").unwrap().as_number(), Some(5.0));
/// ```
pub struct ClassBuilder<'a> {
    ctx: &'a mut Context,
    constructor: Object,
    prototype: Object,
}

impl ClassBuilder<'_> {
    /// Hereda de otra clase, que se da por su constructor.
    pub fn extends(self, parent: &Object) -> Self {
        let proto = match parent.own(&self.ctx.names().prototype) {
            Some(Property::Data { value: Value::Object(proto), .. }) => Some(proto),
            _ => None,
        };
        self.constructor.set_raw_proto(Some(parent.clone()));
        self.prototype.set_raw_proto(proto);
        self
    }

    fn on_prototype(self, define: impl FnOnce(Definer<'_>)) -> Self {
        let definer = self.ctx.define(&self.prototype).attrs(Attrs::ALL);
        define(definer);
        self
    }

    fn on_constructor(self, define: impl FnOnce(Definer<'_>)) -> Self {
        let definer = self.ctx.define(&self.constructor).attrs(Attrs::ALL);
        define(definer);
        self
    }

    /// Un método de las instancias.
    pub fn method(self, key: impl ToKey, length: u32, call: NativeFn) -> Self {
        self.on_prototype(|to| drop(to.method(key, length, call)))
    }

    /// Un atributo de solo lectura.
    pub fn getter(self, key: impl ToKey, get: NativeFn) -> Self {
        self.on_prototype(|to| drop(to.getter(key, get)))
    }

    /// Un atributo que se puede escribir.
    pub fn accessor(self, key: impl ToKey, get: NativeFn, set: NativeFn) -> Self {
        self.on_prototype(|to| drop(to.accessor(key, get, set)))
    }

    /// Una propiedad cualquiera del prototipo.
    pub fn property(self, key: impl ToKey, property: Property) -> Self {
        self.on_prototype(|to| drop(to.property(key, property)))
    }

    /// Un método del constructor.
    pub fn static_method(self, key: impl ToKey, length: u32, call: NativeFn) -> Self {
        self.on_constructor(|to| drop(to.method(key, length, call)))
    }

    /// Un atributo de solo lectura del constructor.
    pub fn static_getter(self, key: impl ToKey, get: NativeFn) -> Self {
        self.on_constructor(|to| drop(to.getter(key, get)))
    }

    /// Una constante, en el constructor y en el prototipo.
    pub fn constant(self, key: &str, value: impl Into<Value>) -> Self {
        let value = value.into();
        self.on_constructor(|to| drop(to.constant(key, value.clone())))
            .on_prototype(|to| drop(to.constant(key, value.clone())))
    }

    /// El prototipo, para lo que no se pueda hacer desde aquí.
    pub fn prototype(&self) -> &Object {
        &self.prototype
    }

    /// Termina y devuelve el constructor. Falta ponerlo donde se quiera, normalmente en el objeto global.
    pub fn finish(self) -> Object {
        self.constructor
    }
}

/// Atributos del `prototype` de un constructor.
const PROTOTYPE_ATTRS: Attrs = Attrs::NONE;

impl Context {
    /// Empieza a añadir miembros a un objeto.
    pub fn define(&mut self, target: &Object) -> Definer<'_> {
        Definer { ctx: self, target: target.clone(), attrs: Attrs::HIDDEN }
    }

    /// Crea una clase cuyas instancias llevan dentro un `T`. `construct` solo se ejecuta con `new` (o con `super()`): sin él,
    /// JavaScript recibe un `TypeError`.
    pub fn class<T: NativeData>(&mut self, name: &str, length: u32, construct: NativeFn) -> ClassBuilder<'_> {
        self.new_class::<T>(name, length, NativeCode::Class(construct))
    }

    /// Crea una clase que JavaScript puede nombrar pero no crear, como `Node`: su constructor siempre falla con `Illegal
    /// constructor`. Las instancias las hace Rust con [`new_instance`](Context::new_instance).
    pub fn abstract_class<T: NativeData>(&mut self, name: &str) -> ClassBuilder<'_> {
        self.new_class::<T>(name, 0, NativeCode::Abstract)
    }

    fn new_class<T: NativeData>(&mut self, name: &str, length: u32, code: NativeCode) -> ClassBuilder<'_> {
        let prototype = self.new_object();
        let constructor = self.native_function(JsString::new(name), length, code, true);
        constructor.put_own(&self.names().prototype, Property::data(&prototype, PROTOTYPE_ATTRS));
        prototype.put_own(&self.names().constructor, Property::data(&constructor, Attrs::HIDDEN));
        self.define(&prototype).tag(name);
        self.set_class::<T>(prototype.clone(), Some(constructor.clone()));
        ClassBuilder { ctx: self, constructor, prototype }
    }

    /// Dice qué prototipo tienen los objetos con datos de tipo `T` en el mundo actual.
    pub(crate) fn set_class<T: NativeData>(&mut self, prototype: Object, constructor: Option<Object>) {
        let realm = self.realm();
        let old = realm.inner().classes.borrow_mut().insert(TypeId::of::<T>(), (prototype, constructor));
        drop(old);
    }

    /// El prototipo de los objetos con datos de tipo `T`, si la clase está definida en el mundo actual.
    pub fn class_prototype<T: NativeData>(&self) -> Option<Object> {
        self.current_realm().inner().classes.borrow().get(&TypeId::of::<T>()).map(|(prototype, _)| prototype.clone())
    }

    /// El constructor de la clase de `T`.
    pub fn class_constructor<T: NativeData>(&self) -> Option<Object> {
        self.current_realm().inner().classes.borrow().get(&TypeId::of::<T>())?.1.clone()
    }

    /// Crea una instancia de la clase de `T` sin pasar por su constructor. Si la clase no está definida, el objeto es
    /// corriente en todo lo demás.
    pub fn new_instance<T: NativeData>(&mut self, data: T) -> Object {
        match self.class_prototype::<T>() {
            Some(proto) => self.new_object_with(&proto, data),
            None => {
                let proto = self.current_realm().intrinsics().object_prototype.clone();
                self.new_object_with(&proto, data)
            }
        }
    }

    /// Crea la instancia que debe devolver el constructor en marcha. Respeta a las clases de JavaScript que heredan de la
    /// nativa: su prototipo es el de ellas.
    ///
    /// # Errors
    ///
    /// Lo que lance leer `prototype` de una subclase.
    pub fn construct_instance<T: NativeData>(&mut self, data: T) -> JsResult<Object> {
        let Some(new_target) = self.new_target() else { return Ok(self.new_instance(data)) };
        let key = self.names().prototype.clone();
        match new_target.get(self, &key)? {
            Value::Object(proto) => Ok(self.new_object_with(&proto, data)),
            _ => Ok(self.new_instance(data)),
        }
    }

    /// Los datos de `this`, que tiene que ser una instancia de la clase de `T`.
    ///
    /// # Errors
    ///
    /// El `TypeError` que dan los navegadores al llamar a un método sobre otra cosa: `Illegal invocation`.
    pub fn receiver<T: NativeData>(&mut self, this: &Value) -> JsResult<Rc<T>> {
        match this.as_object().and_then(Object::data::<T>) {
            Some(data) => Ok(data),
            None => Err(self.type_error("Illegal invocation")),
        }
    }

    // ------------------------------------------------------------------ objetos predefinidos

    /// Convierte en función de Rust un objeto que se creó vacío.
    pub(crate) fn fill_function(&mut self, object: &Object, name: JsString, length: u32, call: NativeFn) {
        let realm = self.realm();
        let native = crate::function::NativeFunction { code: NativeCode::Plain(call), name, length, realm };
        self.fill(object, native, Flags::CALLABLE);
    }

    fn fill(&mut self, object: &Object, native: crate::function::NativeFunction, flags: Flags) {
        let names = self.names();
        let (length, name) = (native.length, native.name.clone());
        object.set_raw_proto(Some(self.current_realm().intrinsics().function_prototype.clone()));
        object.set_flag(flags);
        object.replace_kind(crate::object::Kind::Native(native));
        object.put_own(&names.length, Property::data(length, Attrs::READONLY));
        object.put_own(&names.name, Property::data(name, Attrs::READONLY));
    }

    /// Prepara un constructor predefinido: lo convierte en función, lo relaciona con su prototipo y lo publica como global.
    /// `call` recibe tanto las llamadas como los `new`, que distingue por [`new_target`](Self::new_target).
    pub(crate) fn install_constructor(
        &mut self,
        constructor: &Object,
        prototype: &Object,
        name: &str,
        length: u32,
        call: NativeFn,
    ) {
        self.install_function_constructor(constructor, name, length, call);
        let realm = self.realm();
        let names = self.names();
        constructor.put_own(&names.prototype, Property::data(prototype, PROTOTYPE_ATTRS));
        prototype.put_own(&names.constructor, Property::data(constructor, Attrs::HIDDEN));
        if prototype.raw_proto().is_none() && *prototype != realm.intrinsics().object_prototype {
            prototype.set_raw_proto(Some(realm.intrinsics().object_prototype.clone()));
        }
    }

    /// Igual, para un constructor sin prototipo.
    pub(crate) fn install_function_constructor(
        &mut self,
        constructor: &Object,
        name: &str,
        length: u32,
        call: NativeFn,
    ) {
        self.fill_constructor(constructor, name, length, call);
        self.publish(name, constructor.clone());
    }

    /// Igual, sin hacerlo global: solo se llega a él por otros objetos.
    pub(crate) fn fill_constructor(&mut self, constructor: &Object, name: &str, length: u32, call: NativeFn) {
        let (code, realm) = (NativeCode::Plain(call), self.realm());
        let native = crate::function::NativeFunction { code, name: JsString::new(name), length, realm };
        self.fill(constructor, native, Flags::CALLABLE.with(Flags::CONSTRUCTOR));
    }

    /// Crea una variable global como las de los objetos predefinidos.
    pub(crate) fn publish(&mut self, name: &str, value: impl Into<Value>) {
        let key = self.heap().key_from_str(name);
        self.global().put_own(&key, Property::data(value, Attrs::HIDDEN));
    }

    /// `OrdinaryCreateFromConstructor`: el objeto que crea un constructor predefinido, con el prototipo de `new.target`.
    pub(crate) fn construct_with(
        &mut self,
        default: fn(&crate::realm::Intrinsics) -> &Object,
        data: impl NativeData,
    ) -> JsResult<Object> {
        let proto = self.prototype_of_new(default)?;
        Ok(NewObject::with_proto(self.heap(), Some(&proto)).data(data).alloc(self.heap()))
    }

    /// El prototipo que debe tener lo que crea el constructor predefinido en marcha.
    pub(crate) fn prototype_of_new(&mut self, default: fn(&crate::realm::Intrinsics) -> &Object) -> JsResult<Object> {
        match self.new_target() {
            Some(target) => prototype_for(self, &target, default),
            None => Ok(default(self.current_realm().intrinsics()).clone()),
        }
    }

    /// Los datos de `this` en un método predefinido, con el mensaje de V8 si no es lo que toca.
    pub(crate) fn this_data<T: NativeData>(&mut self, this: &Value, method: &str) -> JsResult<Rc<T>> {
        match this.as_object().and_then(Object::data::<T>) {
            Some(data) => Ok(data),
            None => {
                let what = self.describe(this);
                Err(self.type_error(format!("Method {method} called on incompatible receiver {what}")))
            }
        }
    }

    /// Falla si el constructor predefinido en marcha se ha llamado sin `new`.
    pub(crate) fn require_new(&mut self, name: &str) -> JsResult<()> {
        if self.new_target.is_some() {
            return Ok(());
        }
        Err(self.type_error(format!("Constructor {name} requires 'new'")))
    }
}
