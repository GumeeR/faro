//! Los objetos de error y la traza de la pila.
//!
//! Crear un error apunta por dónde iba la ejecución, y eso es barato. Convertirlo en texto no lo es (hay que averiguar líneas y
//! nombres), así que se espera a que alguien lea `stack`.

use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;

use crate::builtins::error::header;
use crate::builtins::promise::{self, Waiter};
use crate::code::{Code, Op, Source};
use crate::describe::{constructor_name, function_name, is_identifier, peek};
use crate::key::PropertyKey;
use crate::object::{Flags, NativeData, Object, Property};
use crate::shape::Attrs;
use crate::vm::Frame;
use crate::vm::coroutine;
use crate::{Context, JsResult, Trace, Tracer, Value};

/// Promesas encadenadas que se siguen para saber quién espera.
const MAX_WAITERS: usize = 1000;

/// Lo que distingue a un error de cualquier otro objeto.
pub(crate) struct ErrorData {
    trace: StackTrace,
    /// Punto del programa en el que se creó.
    place: RefCell<Option<Place>>,
}

/// Punto de un programa.
type Place = (Rc<Source>, u32);

/// Dónde se produjo un error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorLocation {
    /// El guion o el módulo.
    pub name: String,
    /// Línea, desde 1.
    pub line: u32,
    /// Columna, desde 1 y en unidades UTF-16.
    pub column: u32,
}

/// Traza de la pila, sin escribir todavía.
pub(crate) struct StackTrace(RefCell<State>);

enum State {
    Captured(Vec<Site>),
    /// Ya se ha escrito, o el programa ha puesto otra cosa.
    Value(Value),
}

/// Un renglón de la traza.
enum Site {
    /// Una llamada en curso.
    Call(Call),
    /// `Promise.all` o parecido, que tiene lo de encima en el puesto `index`.
    Combined { name: &'static str, index: usize },
}

/// Una llamada en curso, o detenida.
struct Call {
    function: Option<Object>,
    this: Value,
    /// `None` en las funciones de Rust.
    code: Option<Rc<Code>>,
    pc: u32,
    is_construct: bool,
    /// Función asíncrona que está esperando a la que hay encima.
    is_waiting: bool,
}

impl Trace for StackTrace {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        match self.0.try_borrow().as_deref() {
            Ok(State::Captured(sites)) => {
                for site in sites {
                    if let Site::Call(call) = site {
                        call.function.trace(tracer);
                        call.this.trace(tracer);
                    }
                }
            }
            Ok(State::Value(value)) => value.trace(tracer),
            Err(_) => {}
        }
    }
}

impl NativeData for StackTrace {
    fn class_name(&self) -> &'static str {
        "StackTrace"
    }
}

impl Trace for ErrorData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.trace.trace(tracer);
    }
}

impl NativeData for ErrorData {
    fn class_name(&self) -> &'static str {
        "Error"
    }
}

impl Call {
    fn new(frame: &Frame) -> Call {
        Call {
            function: frame.function.clone(),
            this: frame.this.clone(),
            code: frame.code.clone(),
            pc: frame.pc.saturating_sub(1),
            is_construct: frame.is_construct,
            is_waiting: false,
        }
    }

    /// Una función detenida en un `await`. El de un `yield` señala al `yield`, que es la instrucción siguiente.
    fn waiting(frame: &Frame) -> Call {
        let next = frame.code.as_ref().and_then(|code| code.ops.get(frame.pc as usize));
        let is_yield = matches!(next, Some(Op::Yield { .. }));
        Call { is_waiting: true, pc: if is_yield { frame.pc } else { frame.pc.saturating_sub(1) }, ..Call::new(frame) }
    }
}

macro_rules! constructors {
    ($($(#[$doc:meta])* $name:ident => $proto:ident;)+) => {
        impl Context {
            $($(#[$doc])*
            #[cold]
            pub fn $name(&mut self, message: impl Into<String>) -> Value {
                let realm = self.realm();
                Value::Object(self.new_error(&realm.intrinsics().$proto, &message.into()))
            })+
        }
    };
}

constructors! {
    /// Un `Error`, listo para devolverlo en `Err`.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// let fail = ctx.new_function("fail", 0, |ctx, _, _| Err(ctx.error("no")));
    /// ctx.global().set(&mut ctx, "fail", fail).unwrap();
    /// let text = ctx.eval("try { fail() } catch (e) { `${e}, ${e instanceof Error}` }").unwrap();
    /// assert_eq!(text.to_std_string(&mut ctx).unwrap(), "Error: no, true");
    /// ```
    error => error_prototype;
    /// Un `TypeError`: el valor no es de la clase que hacía falta.
    type_error => type_error_prototype;
    /// Un `RangeError`: es de la clase correcta, pero se sale de lo admitido.
    range_error => range_error_prototype;
    /// Un `SyntaxError`.
    syntax_error => syntax_error_prototype;
    /// Un `ReferenceError`.
    reference_error => reference_error_prototype;
    /// Un `URIError`.
    uri_error => uri_error_prototype;
}

impl Context {
    /// Un error con el prototipo dado.
    #[cold]
    pub(crate) fn new_error(&mut self, proto: &Object, message: &str) -> Object {
        let error = self.new_error_object(proto, None);
        let key = self.names().message.clone();
        error.put_own(&key, Property::data(message, Attrs::HIDDEN));
        error
    }

    /// Un error sin mensaje. Con `skip`, la traza empieza por quien llamó a esa función.
    pub(crate) fn new_error_object(&mut self, proto: &Object, skip: Option<&Object>) -> Object {
        let trace = self.capture_stack(skip);
        let place = RefCell::new(self.current_place());
        let error = self.new_object_with(proto, ErrorData { trace, place });
        self.define_stack(&error);
        error
    }

    /// Dónde está la función de JavaScript que se está ejecutando.
    fn current_place(&self) -> Option<Place> {
        let frame = self.frames.iter().rev().find(|frame| frame.code.is_some() && is_shown(frame))?;
        let code = frame.code.as_ref()?;
        let position = code.position(frame.pc.saturating_sub(1) as usize)?;
        Some((code.source.clone(), position.at))
    }

    /// Un error de sintaxis no está donde se llama a `eval`, sino dentro del texto.
    pub(crate) fn set_error_location(&mut self, error: &Value, source: Rc<Source>, at: u32) {
        if let Some(data) = error.as_object().and_then(Object::data::<ErrorData>) {
            data.place.replace(Some((source, at)));
        }
    }

    /// Apunta dónde se ha lanzado un valor: los que no son errores no lo saben.
    pub(crate) fn note_throw(&mut self) {
        self.thrown_at = self.current_place();
    }

    /// Dónde se produjo un error que ha llegado hasta el anfitrión. Con un valor que no es un objeto de error, dónde está el
    /// último `throw` que se ha ejecutado.
    pub fn error_location(&self, error: &Value) -> Option<ErrorLocation> {
        let place = match error.as_object().and_then(Object::data::<ErrorData>) {
            Some(data) => data.place.borrow().clone(),
            None => self.thrown_at.clone(),
        };
        let (source, at) = place?;
        let (line, column) = source.locate(at);
        Some(ErrorLocation { name: source.name.to_string(), line: line as u32, column: column as u32 })
    }

    /// Define la propiedad `stack`. Es un accesor para no escribir la traza de los errores que nadie mira.
    fn define_stack(&mut self, object: &Object) {
        let realm = self.realm();
        let (get, set) = (realm.intrinsics().stack_getter.clone(), realm.intrinsics().stack_setter.clone());
        let property = Property::Accessor { get: Some(get), set: Some(set), attrs: Attrs::CONFIGURABLE };
        object.put_own(&self.names().stack, property);
    }

    /// `Error.captureStackTrace`: da una propiedad `stack` a un objeto cualquiera.
    pub(crate) fn attach_stack(&mut self, object: &Object, skip: Option<&Object>) {
        let trace = self.capture_stack(skip);
        match object.data::<ErrorData>() {
            Some(data) => {
                let old = data.trace.0.replace(trace.0.into_inner());
                drop(old);
            }
            None => {
                let holder = self.new_object_with_data(trace);
                object.put_own(&self.names().private_stack, Property::data(holder, Attrs::HIDDEN));
            }
        }
        self.define_stack(object);
    }

    /// Cuántas llamadas se apuntan: `Error.stackTraceLimit`. `None` si han puesto algo que no es un número.
    fn stack_trace_limit(&self) -> Option<usize> {
        let key = self.heap().key_from_str("stackTraceLimit");
        match self.current_realm().intrinsics().error.own(&key) {
            Some(Property::Data { value, .. }) => value.as_number().map(|n| n.max(0.0) as usize),
            _ => None,
        }
    }

    fn capture_stack(&self, skip: Option<&Object>) -> StackTrace {
        let Some(limit) = self.stack_trace_limit() else {
            return StackTrace(RefCell::new(State::Value(Value::Undefined)));
        };
        let mut frames = self.frames.iter().rev();
        if let Some(function) = skip {
            // Si no está en la pila, no queda nada.
            frames.by_ref().find(|frame| frame.function.as_ref() == Some(function));
        }
        let mut frames = frames.filter(|frame| is_shown(frame)).peekable();
        let mut sites = Vec::new();
        while sites.len() < limit
            && let Some(frame) = frames.next()
        {
            sites.push(Site::Call(Call::new(frame)));
            // Un `for…of` avanza los generadores sin pasar por su `next`, pero en la traza sale como si lo hubiera llamado.
            if let Some(generator) = frame.owner().filter(|_| frame.is_generator() && !frame.is_async())
                && !frames.peek().is_some_and(|caller| caller.this.as_object() == Some(generator))
                && sites.len() < limit
            {
                sites.push(Site::Call(Call {
                    function: Some(self.current_realm().intrinsics().generator_next.clone()),
                    this: Value::Object(generator.clone()),
                    code: None,
                    ..Call::new(frame)
                }));
            }
        }
        if sites.len() < limit {
            self.capture_waiting(&mut sites, limit);
        }
        StackTrace(RefCell::new(State::Captured(sites)))
    }

    /// Añade las funciones asíncronas que esperan a lo que está al fondo de la pila: son quienes lo habrían llamado si el código
    /// no fuera asíncrono. Se llega a ellas de promesa en promesa.
    fn capture_waiting(&self, sites: &mut Vec<Site>, limit: usize) {
        let owner = || self.frames.first().and_then(Frame::owner).and_then(coroutine::promise_of);
        let mut promise = self.jobs.settling.clone().or_else(owner);
        // Se puede hacer que una promesa se espere a sí misma, y con eso no se acabaría nunca.
        for _ in 0..MAX_WAITERS {
            let Some(waiter) = promise.take().as_ref().and_then(promise::waiter) else { return };
            promise = match waiter {
                Waiter::Promise(next) => Some(next),
                Waiter::Combined { name, index, promise } => {
                    sites.push(Site::Combined { name, index });
                    Some(promise)
                }
                Waiter::Function(owner) => {
                    let call = coroutine::with_frame(&owner, |frame| is_shown(frame).then(|| Call::waiting(frame)));
                    let Some(Some(call)) = call else { return };
                    sites.push(Site::Call(call));
                    coroutine::promise_of(&owner)
                }
            };
            if sites.len() >= limit {
                return;
            }
        }
    }

    /// El objeto que guarda la traza de `object`, que puede ser uno de sus prototipos.
    fn stack_holder(&self, object: &Object) -> Option<(Object, bool)> {
        let key = &self.names_ref().private_stack;
        let mut current = Some(object.clone());
        while let Some(object) = current {
            if object.is::<ErrorData>() {
                return Some((object, true));
            }
            if let Some(Property::Data { value: Value::Object(holder), .. }) = object.own(key) {
                return Some((holder, false));
            }
            current = object.raw_proto();
        }
        None
    }

    /// Trabaja con la traza de un objeto, si la tiene.
    fn with_stack<T>(&self, object: &Object, action: impl FnOnce(&mut State) -> T) -> Option<T> {
        let (holder, is_error) = self.stack_holder(object)?;
        if is_error {
            holder.data::<ErrorData>().map(|data| action(&mut data.trace.0.borrow_mut()))
        } else {
            holder.data::<StackTrace>().map(|data| action(&mut data.0.borrow_mut()))
        }
    }

    /// Lo que da `error.stack`. La primera vez que se lee se escribe la traza, y desde entonces no cambia.
    ///
    /// # Errors
    ///
    /// Lo que lancen `name` y `message`, si son accesores. La traza queda para otra ocasión.
    pub(crate) fn read_stack(&mut self, object: &Object) -> JsResult {
        let written = self.with_stack(object, |state| match state {
            State::Value(value) => Some(value.clone()),
            State::Captured(_) => None,
        });
        match written {
            None => return Ok(Value::Undefined),
            Some(Some(value)) => return Ok(value),
            Some(None) => {}
        }
        let mut text = header(self, object)?.to_std_string();
        let sites = self.with_stack(object, |state| match state {
            State::Captured(sites) => std::mem::take(sites),
            State::Value(_) => Vec::new(),
        });
        for site in sites.iter().flatten() {
            text.push_str("\n    at ");
            // Escribir en un texto no falla.
            let _ = match site {
                Site::Call(call) => self.write_call(&mut text, call),
                Site::Combined { name, index } => write!(text, "async {name} (index {index})"),
            };
        }
        let text = Value::from(text);
        self.write_to_stack(object, text.clone());
        Ok(text)
    }

    pub(crate) fn write_to_stack(&self, object: &Object, value: Value) {
        let old = self.with_stack(object, |state| std::mem::replace(state, State::Value(value)));
        drop(old);
    }

    /// Deja a un error sin traza: lo que no lanza ninguna función no viene de ninguna parte.
    pub(crate) fn clear_stack(&self, object: &Object) {
        let old = self.with_stack(object, |state| std::mem::replace(state, State::Captured(Vec::new())));
        drop(old);
    }

    fn write_call(&self, text: &mut String, site: &Call) -> std::fmt::Result {
        let location = match &site.code {
            None => "<anonymous>".to_owned(),
            Some(code) => {
                let offset = code.position(site.pc as usize).map_or(0, |position| position.at);
                code.source.describe(offset)
            }
        };
        let name = self.site_name(site);
        let prefix = if site.is_waiting { "async " } else { "" };
        match name.is_empty() {
            true => write!(text, "{prefix}{location}"),
            false => write!(text, "{prefix}{name} ({location})"),
        }
    }

    /// Cómo se llama lo que se estaba ejecutando: `new Foo`, `Foo.bar [as baz]`…
    fn site_name(&self, site: &Call) -> String {
        let mut name = site.function.as_ref().map(|f| function_name(f).to_std_string()).unwrap_or_default();
        // `anonymous` es el nombre de lo que crea `new Function`.
        if (name.is_empty() || name == "anonymous") && site.code.as_ref().is_some_and(|code| code.source.is_eval()) {
            name = "eval".to_owned();
        }
        if site.is_construct {
            let name = if name.is_empty() { "<anonymous>" } else { &name };
            return format!("new {name}");
        }
        let Some(kind) = self.receiver_name(site) else { return name };
        let method = self.method_name(site, &name);
        let is_alias = method.as_ref().is_some_and(|method| !ends_with_method(&name, method));
        match (name.is_empty(), method) {
            (true, method) => format!("{kind}.{}", method.as_deref().unwrap_or("<anonymous>")),
            (false, Some(method)) if is_alias => format!("{} [as {method}]", qualified(&kind, &name)),
            _ => qualified(&kind, &name),
        }
    }

    /// Clase del objeto sobre el que se ha llamado, o `None` si no era un método.
    fn receiver_name(&self, site: &Call) -> Option<String> {
        site.function.as_ref()?;
        let realm = self.current_realm();
        match &site.this {
            Value::Undefined | Value::Null | Value::Empty => None,
            Value::Object(object) if *object == realm.global_this() || object == realm.global() => None,
            Value::Object(object) if object.is_callable() => {
                let name = function_name(object).to_std_string();
                Some(if name.is_empty() { "Function".to_owned() } else { name })
            }
            Value::Object(object) => Some(constructor_name(self, object)),
            Value::String(_) => Some("String".to_owned()),
            Value::Bool(_) => Some("Boolean".to_owned()),
            Value::Int(_) | Value::Number(_) => Some("Number".to_owned()),
            Value::Symbol(_) => Some("Symbol".to_owned()),
            Value::BigInt(_) => Some("BigInt".to_owned()),
        }
    }

    /// Nombre de la propiedad por la que se ha llegado a la función.
    fn method_name(&self, site: &Call, name: &str) -> Option<String> {
        let (Some(function), Value::Object(receiver)) = (&site.function, &site.this) else { return None };
        let holds = |property: &Property| match property {
            Property::Data { value: Value::Object(value), .. } => value == function,
            Property::Accessor { get, set, .. } => get.as_ref() == Some(function) || set.as_ref() == Some(function),
            Property::Data { .. } => false,
        };
        let bare = name.strip_prefix("get ").or_else(|| name.strip_prefix("set ")).unwrap_or(name);
        if !bare.is_empty() && peek(receiver, &self.heap().key_from_str(bare)).is_some_and(|p| holds(&p)) {
            return Some(bare.to_owned());
        }
        // Como en V8, una función de acceso que no lleva el nombre de su propiedad no dice cuál es.
        let calls = |property: &Property| matches!(property, Property::Data { .. }) && holds(property);
        let mut found: Option<PropertyKey> = None;
        let mut current = Some(receiver.clone());
        while let Some(object) = current {
            for key in object.stored_keys() {
                // De los elementos de un array no se dice en qué lugar están.
                if matches!(key, PropertyKey::String(_)) && object.own(&key).is_some_and(|property| calls(&property)) {
                    // Con dos nombres no se sabe cuál se ha usado.
                    if found.is_some() {
                        return None;
                    }
                    found = Some(key);
                }
            }
            current = object.raw_proto();
        }
        found.map(|key| key.to_string())
    }

    /// El texto con el que se cuenta un error que nadie ha capturado: su traza, si la tiene.
    pub fn format_error(&mut self, error: &Value) -> String {
        if let Value::Object(object) = error
            && let Ok(Value::String(text)) = self.read_stack(object)
        {
            return text.to_std_string();
        }
        self.inspect(error).unwrap_or_else(|_| self.describe(error))
    }

    /// Verdadero si es un objeto creado por un constructor de error.
    pub(crate) fn is_error(value: &Value) -> bool {
        matches!(value, Value::Object(object) if object.is::<ErrorData>())
    }
}

/// Falso para lo que no se enseña al programa: las funciones del anfitrión y las que la biblioteca usa por dentro.
fn is_shown(frame: &Frame) -> bool {
    !frame.function.as_ref().is_some_and(|function| function.has_flag(Flags::UNTRACED))
}

/// `Foo.bar`. La clase solo se pone delante de lo que se podría escribir así: no de `get bar`, `[Symbol.iterator]` ni `#bar`.
fn qualified(kind: &str, name: &str) -> String {
    if is_identifier(name) { format!("{kind}.{name}") } else { name.to_owned() }
}

/// Verdadero si el nombre de la función ya dice el del método: `get size` para `size`.
fn ends_with_method(name: &str, method: &str) -> bool {
    name.strip_suffix(method).is_some_and(|rest| rest.is_empty() || rest.ends_with(['.', ' ']))
}

/// `get stack`
pub(crate) fn stack_getter(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    this.as_object().map_or(Ok(Value::Undefined), |object| ctx.read_stack(object))
}

/// `set stack`
pub(crate) fn stack_setter(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    if let Value::Object(object) = this {
        ctx.write_to_stack(object, args.first().cloned().unwrap_or_default());
    }
    Ok(Value::Undefined)
}
