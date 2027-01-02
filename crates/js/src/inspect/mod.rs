//! El texto con el que la consola enseña los valores: el mismo que `util.inspect` de Node.
//!
//! Es un algoritmo con muchos detalles que no tienen más razón de ser que haberse hecho así: qué se pone en una línea, cómo se
//! agrupan los números en columnas, qué se dice de una clase. Seguirlo al pie de la letra permite comparar la salida de un
//! programa con la de Node, y es la que la gente espera ver.

mod binary;
mod error;
mod format;
mod layout;
mod object;

use faro_base::hash::HashMap;

use crate::key::PropertyKey;
use crate::object::{Object, Path, Property, ProxyData};
use crate::string::StrView;
use crate::{Attrs, Context, JsResult, JsString, Value};

pub(crate) use layout::width;

/// Lo que mide como mucho una línea.
const BREAK_LENGTH: usize = 80;
/// Elementos de una lista que se enseñan.
const MAX_ITEMS: usize = 100;
/// Unidades de un texto que se enseñan.
const MAX_STRING: usize = 10_000;
/// Un texto más corto que esto no se parte en líneas.
const MIN_LINE: usize = 16;
/// Niveles que se juntan en una sola línea.
const COMPACT: i32 = 3;
/// Si el texto pasa de aquí, ya no se entra en más objetos.
const MAX_OUTPUT: usize = 1 << 27;

/// Lo que enseña la consola de un objeto con datos propios.
///
/// ```
/// use faro_js::{Context, NativeData, Object, Preview};
///
/// struct Moment(String);
/// faro_js::no_trace!(Moment);
/// impl NativeData for Moment {
///     fn class_name(&self) -> &'static str { "Moment" }
///     fn preview(&self, _: &mut Context, _: &Object) -> Option<Preview> { Some(Preview::Text(self.0.clone())) }
/// }
///
/// let mut ctx = Context::new();
/// let moment = ctx.new_instance(Moment("2024-05-01".into()));
/// assert_eq!(ctx.format_log(&[moment.into()]).unwrap(), "Object 2024-05-01");
/// ```
#[derive(Debug, Clone)]
pub enum Preview {
    /// Un texto que lo dice todo, como el de una fecha o el de una expresión regular.
    Text(String),
    /// Elementos, como los de un `Uint8Array`.
    List(Vec<Value>),
    /// Datos internos con su nombre. Salen entre corchetes delante de las propiedades.
    Fields(Vec<(&'static str, Value)>),
}

/// Qué se enseña.
#[derive(Debug, Clone, Copy)]
pub struct InspectOptions {
    /// Niveles de objetos dentro de objetos: 2 si no se dice otra cosa. `i32::MAX` son todos.
    pub depth: i32,
    /// También las propiedades que no se enumeran.
    pub show_hidden: bool,
    /// Los `Proxy` como tales, con su destino y su manejador.
    pub show_proxy: bool,
}

impl Default for InspectOptions {
    fn default() -> InspectOptions {
        InspectOptions { depth: 2, show_hidden: false, show_proxy: false }
    }
}

impl InspectOptions {
    /// Las que dice un programa: `{ depth: null, showHidden: true }`.
    pub(crate) fn read(ctx: &mut Context, given: &Value) -> JsResult<InspectOptions> {
        let mut options = InspectOptions::default();
        if let Value::Object(given) = given {
            match given.get(ctx, "depth")? {
                Value::Undefined => {}
                Value::Null => options.depth = i32::MAX,
                depth => options.depth = depth.to_number(ctx)?.min(f64::from(i32::MAX)) as i32,
            }
            options.show_hidden = given.get(ctx, "showHidden")?.to_boolean();
            options.show_proxy = given.get(ctx, "showProxy")?.to_boolean();
        }
        Ok(options)
    }
}

/// Un texto en construcción.
struct Inspector<'a> {
    ctx: &'a mut Context,
    options: InspectOptions,
    /// Espacios de sangrado del nivel actual.
    indentation: usize,
    /// Nivel más profundo al que se ha llegado.
    current_depth: i32,
    /// Objetos en los que se está.
    seen: Path,
    /// Objetos a los que se ha vuelto, en el orden en que se numeran.
    circular: Vec<Object>,
    /// Texto que se lleva escrito en cada nivel de sangrado.
    written: HashMap<usize, usize>,
    /// `Symbol.for('nodejs.util.inspect.custom')`
    custom: PropertyKey,
}

/// Longitud de un texto como la cuenta JavaScript.
fn length(text: &str) -> usize {
    if text.is_ascii() { text.len() } else { text.encode_utf16().count() }
}

/// Un texto entre comillas, eligiendo las que obliguen a escapar menos.
fn quote(text: StrView<'_>) -> String {
    let has = |c: u8| text.units().any(|unit| unit == u16::from(c));
    let mark = if !has(b'\'') {
        '\''
    } else if !has(b'"') {
        '"'
    } else if !has(b'`') && text.find(StrView::Latin1(b"${"), 0).is_none() {
        '`'
    } else {
        '\''
    };
    format!("{mark}{}{mark}", escape(text, mark == '\''))
}

/// Escapa los caracteres de control, la barra invertida y, si hace falta, la comilla simple.
fn escape(text: StrView<'_>, with_quote: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for point in text.code_points() {
        match char::from_u32(point) {
            Some('\\') => out.push_str("\\\\"),
            Some('\'') if with_quote => out.push_str("\\'"),
            Some('\n') => out.push_str("\\n"),
            Some('\t') => out.push_str("\\t"),
            Some('\r') => out.push_str("\\r"),
            Some('\u{8}') => out.push_str("\\b"),
            Some('\u{c}') => out.push_str("\\f"),
            Some(c) if c.is_control() => out.push_str(&format!("\\x{:02X}", u32::from(c))),
            Some(c) => out.push(c),
            // Un sustituto suelto.
            None => out.push_str(&format!("\\u{point:x}")),
        }
    }
    out
}

/// Un número, distinguiendo el cero negativo.
fn number(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() { "-0".to_owned() } else { crate::number::to_text(n) }
}

impl<'a> Inspector<'a> {
    fn new(ctx: &'a mut Context, options: InspectOptions) -> Inspector<'a> {
        let custom = ctx.symbol_for(&JsString::new("nodejs.util.inspect.custom"));
        Inspector {
            ctx,
            options,
            indentation: 0,
            current_depth: 0,
            seen: Path::default(),
            circular: Vec::new(),
            written: HashMap::default(),
            custom: PropertyKey::Symbol(custom),
        }
    }

    /// Hace algo con más sangrado.
    fn indented<T>(&mut self, spaces: usize, action: impl FnOnce(&mut Self) -> T) -> T {
        self.indentation += spaces;
        let result = action(self);
        self.indentation -= spaces;
        result
    }

    /// Cualquier valor. `depth` es el nivel en el que está.
    fn value(&mut self, value: &Value, depth: i32) -> JsResult<String> {
        match value {
            Value::Object(object) => self.object(object, depth),
            _ => Ok(self.primitive(value)),
        }
    }

    fn primitive(&self, value: &Value) -> String {
        match value {
            Value::String(text) => self.string(text),
            Value::Int(_) | Value::Number(_) => number(value.as_number().unwrap_or(f64::NAN)),
            Value::BigInt(n) => format!("{n}n"),
            Value::Symbol(symbol) => symbol.to_string(),
            _ => value.primitive_to_string().to_std_string(),
        }
    }

    fn string(&self, text: &JsString) -> String {
        let shown = text.view().slice(0, text.len().min(MAX_STRING));
        let rest = text.len() - shown.len();
        let trailer = match rest {
            0 => String::new(),
            _ => format!("... {rest} more character{}", if rest > 1 { "s" } else { "" }),
        };
        // Un texto largo se parte por sus saltos de línea.
        if shown.len() <= MIN_LINE || (shown.len() + self.indentation + 4) <= BREAK_LENGTH {
            return quote(shown) + &trailer;
        }
        let mut lines = Vec::new();
        let mut start = 0;
        while let Some(end) = shown.find(StrView::Latin1(b"\n"), start) {
            lines.push(quote(shown.slice(start, end + 1)));
            start = end + 1;
        }
        if start < shown.len() || lines.is_empty() {
            lines.push(quote(shown.slice(start, shown.len())));
        }
        lines.join(&format!(" +\n{}", " ".repeat(self.indentation + 2))) + &trailer
    }

    fn object(&mut self, object: &Object, depth: i32) -> JsResult<String> {
        let mut target = object.clone();
        let mut proxies = 0;
        while let Some(proxy) = target.data::<ProxyData>() {
            let Some((inner, handler)) = proxy.peek() else {
                return Ok(format!("{}<Revoked Proxy>{}", "Proxy(".repeat(proxies), ")".repeat(proxies)));
            };
            if self.options.show_proxy {
                return self.proxy(&inner, &handler, depth);
            }
            target = inner;
            proxies += 1;
        }
        if let Some(text) = self.custom_text(object, &target, depth)? {
            return Ok(text);
        }
        if self.seen.contains(&target) {
            let index = self.circular.iter().position(|seen| *seen == target).unwrap_or_else(|| {
                self.circular.push(target.clone());
                self.circular.len() - 1
            });
            return Ok(format!("[Circular *{}]", index + 1));
        }
        self.ctx.check_native_stack()?;
        let text = self.raw_object(&target, depth)?;
        Ok(format!("{}{text}{}", "Proxy(".repeat(proxies), ")".repeat(proxies)))
    }

    fn proxy(&mut self, target: &Object, handler: &Object, depth: i32) -> JsResult<String> {
        if depth > self.options.depth {
            return Ok("Proxy [Array]".to_owned());
        }
        let items = self.indented(2, |own| -> JsResult<_> {
            Ok(vec![own.object(target, depth + 1)?, own.object(handler, depth + 1)?])
        })?;
        let braces = ("Proxy [".to_owned(), "]");
        Ok(self.lay_out(items, String::new(), &braces, layout::Kind::List, depth + 1, None))
    }

    /// Lo que diga el propio objeto, si tiene un método para eso.
    fn custom_text(&mut self, object: &Object, target: &Object, depth: i32) -> JsResult<Option<String>> {
        let method = target.get(self.ctx, &self.custom)?;
        let Some(method) = method.as_callable() else { return Ok(None) };
        // Un prototipo tiene el método, pero para sus instancias.
        let names = self.ctx.names();
        if let Some(Property::Data { value: Value::Object(constructor), .. }) = target.own(&names.constructor)
            && constructor.is_callable()
            && matches!(constructor.get(self.ctx, &names.prototype)?, Value::Object(proto) if proto == *target)
        {
            return Ok(None);
        }
        let left = self.options.depth.saturating_sub(depth);
        let options = self.ctx.new_object();
        for (name, value) in [
            ("depth", Value::Int(self.options.depth)),
            ("showHidden", Value::Bool(self.options.show_hidden)),
            ("colors", Value::Bool(false)),
            ("customInspect", Value::Bool(true)),
            ("showProxy", Value::Bool(self.options.show_proxy)),
            ("maxArrayLength", Value::from(MAX_ITEMS)),
            ("maxStringLength", Value::from(MAX_STRING)),
            ("breakLength", Value::from(BREAK_LENGTH)),
            ("compact", Value::Int(COMPACT)),
        ] {
            options.set(self.ctx, name, value)?;
        }
        let stylize = self
            .ctx
            .new_function("stylize", 2, |ctx, _, args| Ok(Value::String(crate::Args::arg(args, 0).to_js_string(ctx)?)));
        options.set(self.ctx, "stylize", stylize)?;
        let inspect = self.ctx.inspect_function();
        let args = [Value::Int(left), Value::Object(options), Value::Object(inspect)];
        let result = method.call(self.ctx, &Value::Object(object.clone()), &args)?;
        if matches!(&result, Value::Object(same) if same == object) {
            return Ok(None);
        }
        let Value::String(text) = &result else { return self.value(&result, depth).map(Some) };
        Ok(Some(text.to_std_string().replace('\n', &format!("\n{}", " ".repeat(self.indentation)))))
    }

    /// Una propiedad con su nombre.
    fn property(&mut self, object: &Object, key: &PropertyKey, depth: i32, is_item: bool) -> JsResult<String> {
        match object.own_property(self.ctx, key)? {
            Some(property) => self.known_property(key, property, depth, is_item),
            None => Ok(format!("{}: undefined", self.property_name(key, Attrs::ALL))),
        }
    }

    fn known_property(&mut self, key: &PropertyKey, property: Property, depth: i32, is_item: bool) -> JsResult<String> {
        let attrs = property.attrs();
        let text = match property {
            Property::Data { value, .. } => self.indented(2, |own| own.value(&value, depth))?,
            Property::Accessor { get: Some(_), set: Some(_), .. } => "[Getter/Setter]".to_owned(),
            Property::Accessor { get: Some(_), .. } => "[Getter]".to_owned(),
            Property::Accessor { set: Some(_), .. } => "[Setter]".to_owned(),
            Property::Accessor { .. } => "undefined".to_owned(),
        };
        // Los elementos de una lista no llevan nombre.
        Ok(if is_item { text } else { format!("{}: {text}", self.property_name(key, attrs)) })
    }

    fn property_name(&self, key: &PropertyKey, attrs: Attrs) -> String {
        let name = match key {
            PropertyKey::Symbol(symbol) => escape(JsString::new(&symbol.to_string()).view(), true),
            _ => {
                let text = key.as_string().unwrap_or_else(JsString::empty);
                let mut units = text.view().units();
                let is_start = |unit: u16| matches!(u8::try_from(unit), Ok(b'a'..=b'z' | b'A'..=b'Z' | b'_'));
                let is_plain = units.next().is_some_and(is_start)
                    && units.all(|unit| is_start(unit) || (0x30..=0x39).contains(&unit));
                match is_plain {
                    true if *key == self.ctx.names_ref().proto => "['__proto__']".to_owned(),
                    true => text.to_std_string(),
                    false => quote(text.view()),
                }
            }
        };
        if attrs.is_enumerable() { name } else { format!("[{name}]") }
    }
}

impl Context {
    /// El texto con el que la consola de Node enseñaría un valor: `[ 1, 2 ]`, `{ a: 'x' }`, `[Function: f]`…
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// let value = ctx.eval("({a: [1, 'dos'], b: new Map([[1, {}]]), f() {}})").unwrap();
    /// assert_eq!(ctx.inspect(&value).unwrap(), "{ a: [ 1, 'dos' ], b: Map(1) { 1 => {} }, f: [Function: f] }");
    /// ```
    ///
    /// # Errors
    ///
    /// Lo que lance un método `nodejs.util.inspect.custom` del programa.
    pub fn inspect(&mut self, value: &Value) -> JsResult<String> {
        self.inspect_with(value, InspectOptions::default())
    }

    /// Igual que [`inspect`](Context::inspect), diciendo cuánto se enseña.
    ///
    /// # Errors
    ///
    /// Los de [`inspect`](Context::inspect).
    pub fn inspect_with(&mut self, value: &Value, options: InspectOptions) -> JsResult<String> {
        Inspector::new(self, options).value(value, 0)
    }

    /// La función `util.inspect`, para dársela a los métodos del programa que dicen cómo se enseñan.
    fn inspect_function(&mut self) -> Object {
        self.new_function("inspect", 2, |ctx, _, args| {
            let options = InspectOptions::read(ctx, crate::Args::arg(args, 1))?;
            ctx.inspect_with(crate::Args::arg(args, 0), options).map(Value::from)
        })
    }
}
