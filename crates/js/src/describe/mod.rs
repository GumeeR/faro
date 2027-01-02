//! Cómo se nombran los valores y las expresiones en los mensajes de error.
//!
//! Los programas leen estos textos (y las personas más), así que son los de V8. Nada de esto ejecuta JavaScript: describir un
//! valor no puede tener efectos.

mod call_site;

pub(crate) use self::call_site::is_constant;
use self::call_site::{CallSite, Wanted};
use crate::code::{
    CAUGHT_VALUE, Code, DELEGATED_VALUE, INTERMEDIATE_VALUE, LOOP_VALUE, OPTIONAL_ARGUMENT, Op, PATTERN_PART,
    SPREAD_CALL,
};
use crate::error::ErrorData;
use crate::function::NativeCode;
use crate::key::PropertyKey;
use crate::number;
use crate::object::{Kind, Object, Property, ProxyData};
use crate::vm::coroutine::Coroutine;
use crate::{Context, JsString, Value};

/// Las funciones más largas se citan solo por sus extremos.
const MAX_FUNCTION: usize = 128;
/// Prototipos que se miran. Una cadena más larga solo la construye alguien con malas intenciones.
const MAX_CHAIN: usize = 1000;

/// Busca una propiedad por la cadena de prototipos sin ejecutar nada: ni `get`, ni `Proxy`.
pub(crate) fn peek(object: &Object, key: &PropertyKey) -> Option<Property> {
    let mut current = Some(object.clone());
    for _ in 0..MAX_CHAIN {
        let object = current?;
        if let Some(property) = object.own(key) {
            return Some(property);
        }
        current = object.raw_proto();
    }
    None
}

/// Lo mismo, si es una propiedad con valor.
pub(crate) fn peek_value(object: &Object, key: &PropertyKey) -> Option<Value> {
    match peek(object, key)? {
        Property::Data { value, .. } => Some(value),
        Property::Accessor { .. } => None,
    }
}

/// Nombre de una función, si alguien se lo ha puesto o lo tiene desde el principio.
pub(crate) fn function_name(function: &Object) -> JsString {
    let original = match &*function.kind() {
        Kind::Closure(closure) => closure.template.name.clone(),
        Kind::Native(native) => native.label().0.clone(),
        _ => JsString::empty(),
    };
    if function.has_flag(crate::object::Flags::LAZY) {
        return original;
    }
    match function.own(&function.heap().key_from_str("name")) {
        Some(Property::Data { value: Value::String(name), .. }) => name,
        _ => original,
    }
}

/// Lo que devuelve `toString()` de una función.
pub(crate) fn function_source(function: &Object) -> String {
    let name = match &*function.kind() {
        Kind::Closure(closure) => return closure.template.source.slice(closure.template.span).to_owned(),
        Kind::Native(native) if !matches!(native.code, NativeCode::Bound(_)) => native.label().0.to_std_string(),
        _ => String::new(),
    };
    format!("function {name}() {{ [native code] }}")
}

/// Nombre del constructor de un objeto, que es como se le llama en las trazas: el de `Symbol.toStringTag`, el de su
/// `constructor` o el de su clase interna. El constructor de un generador es la función que lo ha creado.
pub(crate) fn constructor_name(ctx: &Context, object: &Object) -> String {
    let names = ctx.names_ref();
    if let Some(generator) = object.data::<Coroutine>()
        && let Some(name) = generator.function().map(function_name).filter(|name| !name.is_empty())
    {
        return name.to_std_string();
    }
    // V8 los crea con el constructor `Iterator`, y eso cuenta más que su `Symbol.toStringTag`.
    if matches!(object.class_name(), "Iterator Helper" | "Wrap for Iterator") {
        return "Iterator".to_owned();
    }
    let mut current = Some(object.clone());
    for step in 0..MAX_CHAIN {
        let Some(object) = current else { break };
        if let Some(Property::Data { value: Value::String(tag), .. }) = object.own(&names.symbol_to_string_tag) {
            return tag.to_std_string();
        }
        // El `constructor` de un prototipo es el de los objetos que se crean con él, no el suyo.
        if step > 0
            && let Some(Property::Data { value: Value::Object(constructor), .. }) = object.own(&names.constructor)
            && constructor.is_callable()
        {
            let name = function_name(&constructor);
            if !name.is_empty() {
                return name.to_std_string();
            }
        }
        current = object.raw_proto();
    }
    object.class_name().to_owned()
}

/// `Error.prototype.toString`, sin ejecutar nada.
pub(crate) fn error_text(ctx: &Context, error: &Object) -> String {
    let names = ctx.names_ref();
    let read = |key: &PropertyKey, default: &str| match peek_value(error, key) {
        None | Some(Value::Undefined) => default.to_owned(),
        Some(Value::Object(object)) => describe_object(ctx, &object, false),
        Some(value) => describe(ctx, &value),
    };
    let (name, message) = (read(&names.name, "Error"), read(&names.message, ""));
    match (name.is_empty(), message.is_empty()) {
        (true, _) => message,
        (_, true) => name,
        _ => format!("{name}: {message}"),
    }
}

/// Un valor, como sale en un mensaje.
pub(crate) fn describe(ctx: &Context, value: &Value) -> String {
    match value {
        Value::Symbol(symbol) => symbol.to_string(),
        Value::Object(object) => describe_object(ctx, object, true),
        _ => value.primitive_to_string().to_std_string(),
    }
}

/// Una clave, o `None` si es un objeto con su propia manera de convertirse en texto: no se sabe qué clave sería.
fn describe_key(ctx: &Context, key: &Value) -> Option<String> {
    match key {
        Value::Object(object) if !object.is_callable() && !object.is::<ProxyData>() => describe_plainly(ctx, object),
        _ => Some(describe(ctx, key)),
    }
}

/// `follow_errors` evita dar vueltas si el mensaje de un error es él mismo.
fn describe_object(ctx: &Context, object: &Object, follow_errors: bool) -> String {
    // De un proxy se cuenta lo que tiene detrás, que se puede mirar sin que se entere.
    let mut object = object.clone();
    while let Some(proxy) = object.data::<ProxyData>() {
        let Some((target, _)) = proxy.peek() else { return "null".to_owned() };
        object = target;
    }
    let object = &object;
    if matches!(&*object.kind(), Kind::Closure(_) | Kind::Native(_)) {
        let source = function_source(object);
        let units = source.encode_utf16().count();
        if units <= MAX_FUNCTION {
            return source;
        }
        let head: String = source.chars().take(111).collect();
        let tail: Vec<char> = source.chars().rev().take(2).collect();
        return format!("{head}...<omitted>...{}{}", tail[1], tail[0]);
    }
    let names = ctx.names_ref();
    let to_string = peek_value(object, &names.to_string);
    let intrinsics = ctx.current_realm().intrinsics();
    let is = |function: &Object| matches!(&to_string, Some(Value::Object(f)) if f == function);
    if follow_errors && (object.is::<ErrorData>() || is(&intrinsics.error_to_string)) {
        return error_text(ctx, object);
    }
    if let Some(text) = describe_plainly(ctx, object) {
        return text;
    }
    match peek_value(object, &names.symbol_to_string_tag) {
        Some(Value::String(tag)) => format!("[object {tag}]"),
        _ => format!("[object {}]", object.class_name()),
    }
}

/// `#<Clase>`, si el objeto no tiene un `toString` propio.
fn describe_plainly(ctx: &Context, object: &Object) -> Option<String> {
    let names = ctx.names_ref();
    let Some(Value::Object(to_string)) = peek_value(object, &names.to_string) else { return None };
    let Some(Value::Object(constructor)) = peek_value(object, &names.constructor) else { return None };
    if to_string != ctx.current_realm().intrinsics().object_to_string || !constructor.is_callable() {
        return None;
    }
    let name = function_name(&constructor);
    (!name.is_empty()).then(|| format!("#<{name}>"))
}

/// Un valor del que no se sabe de qué expresión ha salido: su tipo y, si es un primitivo, cuál es.
fn describe_typed(value: &Value) -> String {
    let kind = value.type_of();
    match value {
        Value::String(text) => format!("string \"{text}\""),
        Value::Null => "object null".to_owned(),
        Value::Bool(b) => format!("{kind} {b}"),
        Value::Int(_) | Value::Number(_) => {
            format!("{kind} {}", number::to_text(value.as_number().unwrap_or(f64::NAN)))
        }
        _ => kind.to_owned(),
    }
}

impl Context {
    /// Un valor, como sale en un mensaje de error de V8: `#<Object>`, `[object Array]`, el código de una función…
    pub fn describe(&self, value: &Value) -> String {
        describe(self, value)
    }

    /// El error de leer una propiedad de `undefined` o `null`.
    #[cold]
    pub(crate) fn unreadable(&mut self, value: &Value, key: &Value) -> Value {
        let is_iteration = matches!(key, Value::Symbol(symbol)
            if self.names().symbol_iterator == PropertyKey::Symbol(symbol.clone()));
        if is_iteration {
            let what = describe_typed(value);
            return self.type_error(format!("{what} is not iterable (cannot read property Symbol(Symbol.iterator))"));
        }
        let key = describe_key(self, key).map(|key| format!(" (reading '{key}')")).unwrap_or_default();
        self.type_error(format!("Cannot read properties of {}{key}", describe(self, value)))
    }

    /// El error de escribir una propiedad de `undefined` o `null`.
    #[cold]
    pub(crate) fn unwritable(&mut self, value: &Value, key: &Value) -> Value {
        let key = describe_key(self, key).map(|key| format!(" (setting '{key}')")).unwrap_or_default();
        self.type_error(format!("Cannot set properties of {}{key}", describe(self, value)))
    }

    /// Un nombre privado, como `#x`, y a quién hay que pedírselo si es un método.
    pub(crate) fn describe_private(&self, name: &Value) -> (String, Option<String>) {
        let text = match name {
            Value::Symbol(symbol) => symbol.description().map(JsString::to_std_string).unwrap_or_default(),
            _ => self.describe(name),
        };
        match text.split_once('\n') {
            Some((name, owner)) => (name.to_owned(), Some(owner.to_owned())),
            None => (text, None),
        }
    }

    /// La expresión de la que habla la instrucción en marcha. `None` si no se está ejecutando JavaScript, o si no tiene un
    /// texto que la represente.
    pub(crate) fn call_site(&self) -> Option<String> {
        self.current_expression().map(|site| site.text())
    }

    fn current_expression(&self) -> Option<CallSite> {
        let (code, pc) = self.current_instruction()?;
        match code.position(pc)?.span {
            LOOP_VALUE => Some(CallSite::Unnamed(".for".to_owned())),
            CAUGHT_VALUE => Some(CallSite::Unnamed(".catch".to_owned())),
            OPTIONAL_ARGUMENT => Some(CallSite::Unnamed(call_site::UNKNOWN.repeat(3))),
            DELEGATED_VALUE => Some(CallSite::Unnamed(format!("yield* {}", call_site::UNKNOWN))),
            INTERMEDIATE_VALUE => Some(CallSite::Unnamed(call_site::UNKNOWN.to_owned())),
            PATTERN_PART | SPREAD_CALL => None,
            span => CallSite::new(code.source.slice(span)),
        }
    }

    /// La instrucción en marcha, si se está ejecutando JavaScript.
    fn current_instruction(&self) -> Option<(&Code, usize)> {
        let frame = self.frames.last()?;
        Some((frame.code.as_ref()?, frame.pc.checked_sub(1)? as usize))
    }

    /// Lo que no era una función, un constructor…: la expresión del programa, si se conoce, o el valor.
    pub(crate) fn describe_operand(&self, value: &Value) -> String {
        self.call_site().unwrap_or_else(|| describe_typed(value))
    }

    /// El error de llamar a algo que no ha escrito el programa, como un método que busca el propio lenguaje.
    #[cold]
    pub(crate) fn not_a_function(&mut self, value: &Value) -> Value {
        self.type_error(format!("{} is not a function", describe_typed(value)))
    }

    /// El error de llamar a algo que no es una función.
    #[cold]
    pub(crate) fn not_callable(&mut self, value: &Value) -> Value {
        if self.is_spread_call() {
            return self.not_applicable(value, "Function.prototype.apply");
        }
        let message = match self.current_expression() {
            Some(site) => match self.wanted_from_call(&site) {
                Some(wanted) => site.is_not(wanted),
                None => format!("{} is not a function", site.text()),
            },
            None => format!("{} is not a function", describe_typed(value)),
        };
        self.type_error(message)
    }

    /// Lo que tenía que devolver la llamada en marcha, si la expresión a la que se culpa es ella misma y no la función.
    fn wanted_from_call(&self, site: &CallSite) -> Option<Wanted> {
        let (code, pc) = self.current_instruction()?;
        let position = code.position(pc)?;
        let is_inside = (position.span.start..position.span.end).contains(&position.at);
        let is_itself = position.span == DELEGATED_VALUE || (site.callee().is_some() && is_inside);
        // La instrucción siguiente dice qué se quería hacer con el resultado, o con el `next` de un `yield*`.
        let is_async = matches!(code.ops.get(pc + 1), Some(Op::GetAsyncIterator { .. } | Op::Await { .. }));
        is_itself.then_some(if is_async { Wanted::AsyncIterable } else { Wanted::Iterable })
    }

    /// El error de llamar con `Function.prototype.apply` y similares a algo que no es una función.
    #[cold]
    pub(crate) fn not_applicable(&mut self, value: &Value, method: &str) -> Value {
        let kind = match value {
            Value::Undefined | Value::Null => describe(self, value),
            Value::Object(_) => "an object".to_owned(),
            _ => format!("a {}", value.type_of()),
        };
        let what = describe(self, value);
        self.type_error(format!("{method} was called on {what}, which is {kind} and not a function"))
    }

    /// El error de usar `new` con algo que no es un constructor.
    #[cold]
    pub(crate) fn not_a_constructor(&mut self, value: &Value) -> Value {
        let what = match self.is_spread_call() {
            true => describe(self, value),
            false => self.describe_operand(value),
        };
        self.type_error(format!("{what} is not a constructor"))
    }

    /// Verdadero si la llamada en marcha tiene un `...` que no es su último argumento. V8 las hace con `Reflect.apply` y
    /// `Reflect.construct`, y los errores son los suyos.
    fn is_spread_call(&self) -> bool {
        self.current_instruction()
            .and_then(|(code, pc)| code.position(pc))
            .is_some_and(|position| position.span == SPREAD_CALL)
    }

    /// El error de recorrer algo que no se puede.
    #[cold]
    pub(crate) fn not_iterable(&mut self, value: &Value) -> Value {
        const KEY: &str = "Symbol(Symbol.iterator)";
        let is_part = self
            .current_instruction()
            .is_some_and(|(code, pc)| matches!(code.ops.get(pc), Some(Op::GetIterator { is_part: true, .. })));
        let message = match self.current_expression() {
            Some(site) if !is_part => site.is_not(Wanted::Iterable),
            site => {
                let what = site.map_or_else(|| describe_typed(value), |site| site.text());
                if is_part && value.is_nullish() {
                    let value = describe(self, value);
                    format!("Cannot destructure property '{KEY}' of '{what}' as it is {value}.")
                } else {
                    format!("{what} is not iterable (cannot read property {KEY})")
                }
            }
        };
        self.type_error(message)
    }

    /// Lo mismo, con `for await`. `method` es lo que tenía que dar el iterador.
    #[cold]
    pub(crate) fn not_async_iterable(&mut self, method: &Value) -> Value {
        match self.current_expression() {
            Some(site) => self.type_error(site.is_not(Wanted::AsyncIterable)),
            None => self.not_a_function(method),
        }
    }

    /// El error de repartir `undefined` o `null` en un patrón. `name` es la primera propiedad que se iba a leer.
    #[cold]
    pub(crate) fn not_destructurable(&mut self, value: &Value, name: &JsString) -> Value {
        let is_part = self
            .current_instruction()
            .and_then(|(code, pc)| code.position(pc))
            .is_some_and(|position| position.span == PATTERN_PART);
        let (subject, what) = (self.describe_operand(value), describe(self, value));
        let message = match (is_part, name.is_empty()) {
            (true, true) => format!("Cannot read properties of {what}"),
            (true, false) => format!("Cannot read properties of {what} (reading '{name}')"),
            (false, true) => format!("Cannot destructure '{subject}' as it is {what}."),
            (false, false) => format!("Cannot destructure property '{name}' of '{subject}' as it is {what}."),
        };
        self.type_error(message)
    }

    /// Un argumento que tiene que ser una función.
    ///
    /// ```
    /// use faro_js::{Args, Context, Value};
    ///
    /// let mut ctx = Context::new();
    /// let twice = ctx.new_function("twice", 1, |ctx, _, args| {
    ///     let callback = ctx.callable(args.arg(0))?;
    ///     callback.call(ctx, &Value::Undefined, &[])?;
    ///     callback.call(ctx, &Value::Undefined, &[])
    /// });
    /// ctx.global().set(&mut ctx, "twice", twice).unwrap();
    /// assert_eq!(ctx.eval("let n = 0; twice(() => ++n)").unwrap().as_number(), Some(2.0));
    /// assert!(ctx.eval("twice(1)").is_err());
    /// ```
    ///
    /// # Errors
    ///
    /// Un `TypeError` si no lo es.
    pub fn callable(&mut self, value: &Value) -> crate::JsResult<Object> {
        match value {
            Value::Object(object) if object.is_callable() => Ok(object.clone()),
            _ => Err(self.not_callable(value)),
        }
    }
}

/// Verdadero si un texto se puede escribir tal cual como nombre de propiedad: `a.nombre` en vez de `a['nombre']`.
pub(crate) fn is_identifier(text: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '\u{200c}' | '\u{200d}');
    text.chars().next().is_some_and(|c| is_part(c) && !c.is_numeric()) && text.chars().all(is_part)
}
