//! `JSON.parse`, con los mensajes de error de V8.
//!
//! No es recursivo: los arrays y objetos abiertos están en una lista, así que ni el texto más anidado agota la pila.

use faro_base::hash::HashMap;

use super::is_special;
use crate::key::PropertyKey;
use crate::memory::List;
use crate::number;
use crate::object::{Object, Property};
use crate::shape::Attrs;
use crate::string::{StrView, StringBuilder};
use crate::{Context, JsResult, JsString, Value};

/// Caracteres que se citan a cada lado del que ha fallado.
const CONTEXT: usize = 10;

/// Convierte un texto en un valor.
///
/// # Errors
///
/// Un `SyntaxError` si no es JSON.
pub(crate) fn parse(ctx: &mut Context, text: &JsString) -> JsResult {
    Parser { ctx, text, view: text.view(), at: 0, sources: None }.document()
}

/// `JSON.parse` con una función que revisa cada valor.
pub(super) fn revive(ctx: &mut Context, text: &JsString, reviver: &Object) -> JsResult {
    let mut parser = Parser { ctx, text, view: text.view(), at: 0, sources: Some(Sources::default()) };
    let value = parser.document()?;
    let sources = parser.sources.take().unwrap_or_default();
    let root = ctx.new_object();
    let key = ctx.heap().key(&JsString::empty());
    root.put_own(&key, Property::data(value, Attrs::ALL));
    let whole = sources.open.last().copied();
    internalize(ctx, &root, &key, &Revision { reviver, sources }, whole)
}

/// El error de que el primer carácter no puede empezar nada.
pub(super) fn unexpected_start(ctx: &mut Context, text: &JsString) -> Value {
    Parser { ctx, text, view: text.view(), at: 0, sources: None }.unexpected()
}

/// Cómo estaba escrito un valor. Sirve para dar a la función el texto original de los primitivos, mientras nadie los haya
/// cambiado.
struct Snapshot {
    value: Value,
    parts: Parts,
}

/// Lo que hay dentro de un valor: el texto de un primitivo o los números de las partes en [`Sources`].
enum Parts {
    Primitive(JsString),
    Array(Vec<usize>),
    Object(HashMap<PropertyKey, usize>),
}

/// Todo lo que se recuerda de un texto. Es una lista, y no un árbol, para que soltarla no sea recursivo.
#[derive(Default)]
struct Sources {
    all: Vec<Snapshot>,
    /// Los contenedores abiertos y, el último, lo que se acaba de leer.
    open: Vec<usize>,
}

impl Sources {
    fn open(&mut self, parts: Parts) {
        self.open.push(self.all.len());
        self.all.push(Snapshot { value: Value::Undefined, parts });
    }

    /// Apunta en qué valor ha quedado lo último que se ha leído.
    fn finish(&mut self, value: &Value) {
        if let Some(&last) = self.open.last() {
            self.all[last].value = value.clone();
        }
    }

    /// Mete lo último que se ha leído en el contenedor que lo rodea.
    fn close(&mut self, key: Option<&PropertyKey>) {
        let Some(done) = self.open.pop() else { return };
        let parent = self.open.last().map(|&parent| &mut self.all[parent].parts);
        match (parent, key) {
            (Some(Parts::Array(items)), _) => items.push(done),
            (Some(Parts::Object(entries)), Some(key)) => drop(entries.insert(key.clone(), done)),
            _ => {}
        }
    }
}

struct Parser<'a> {
    ctx: &'a mut Context,
    text: &'a JsString,
    view: StrView<'a>,
    at: usize,
    /// Está si hay que recordar cómo estaba escrito cada valor.
    sources: Option<Sources>,
}

/// Array u objeto a medio leer.
enum Open {
    Array(List<Value>),
    Object(Object, PropertyKey),
}

impl Parser<'_> {
    #[inline]
    fn peek(&self) -> Option<u8> {
        self.view.get(self.at).map(|unit| u8::try_from(unit).unwrap_or(0xff))
    }

    #[inline]
    fn skip_blanks(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.at += 1;
        }
    }

    fn document(&mut self) -> JsResult {
        let mut open: Vec<Open> = Vec::new();
        loop {
            self.ctx.tick()?;
            // Aquí toca un valor.
            self.skip_blanks();
            let mut value = match self.peek() {
                Some(b'[') => {
                    self.at += 1;
                    self.skip_blanks();
                    if self.peek() != Some(b']') {
                        open.push(Open::Array(List::default()));
                        self.remember(|| Parts::Array(Vec::new()));
                        continue;
                    }
                    self.at += 1;
                    self.remember(|| Parts::Array(Vec::new()));
                    Value::Object(self.ctx.new_array(Vec::new()))
                }
                Some(b'{') => {
                    self.at += 1;
                    let object = self.ctx.new_object();
                    self.remember(|| Parts::Object(HashMap::default()));
                    self.skip_blanks();
                    if self.peek() != Some(b'}') {
                        let key = self.property_name("Expected property name or '}'")?;
                        open.push(Open::Object(object, key));
                        continue;
                    }
                    self.at += 1;
                    Value::Object(object)
                }
                _ => {
                    let start = self.at;
                    let value = self.primitive()?;
                    let (text, end) = (self.text, self.at);
                    self.remember(|| Parts::Primitive(text.substring(start, end)));
                    value
                }
            };
            // Y aquí ya hay uno terminado, que puede cerrar lo que estaba abierto.
            loop {
                if let Some(sources) = &mut self.sources {
                    sources.finish(&value);
                }
                self.skip_blanks();
                let Some(parent) = open.last_mut() else {
                    if self.at < self.view.len() {
                        return Err(self.fail_here("Unexpected non-whitespace character after JSON"));
                    }
                    return Ok(value);
                };
                let next = self.view.get(self.at);
                match parent {
                    Open::Array(items) => {
                        items.push(value);
                        if let Some(sources) = &mut self.sources {
                            sources.close(None);
                        }
                        match next {
                            Some(0x2c) => {
                                self.at += 1;
                                break;
                            }
                            Some(0x5d) => self.at += 1,
                            _ => return Err(self.fail_at("Expected ',' or ']' after array element")),
                        }
                    }
                    Open::Object(object, key) => {
                        object.put_own(key, Property::Data { value, attrs: Attrs::ALL });
                        if let Some(sources) = &mut self.sources {
                            sources.close(Some(key));
                        }
                        match next {
                            Some(0x2c) => {
                                self.at += 1;
                                self.skip_blanks();
                                let name = self.property_name("Expected double-quoted property name")?;
                                if let Some(Open::Object(_, key)) = open.last_mut() {
                                    *key = name;
                                }
                                break;
                            }
                            Some(0x7d) => self.at += 1,
                            _ => return Err(self.fail_at("Expected ',' or '}' after property value")),
                        }
                    }
                }
                value = match open.pop() {
                    Some(Open::Array(mut items)) => Value::Object(self.ctx.new_array(items.take())),
                    Some(Open::Object(object, _)) => Value::Object(object),
                    None => unreachable!("se acaba de mirar el último"),
                };
            }
        }
    }

    /// Recuerda lo que se está leyendo, si hace falta.
    fn remember(&mut self, parts: impl FnOnce() -> Parts) {
        if let Some(sources) = &mut self.sources {
            sources.open(parts());
        }
    }

    /// Un nombre de propiedad y los dos puntos.
    fn property_name(&mut self, expected: &str) -> JsResult<PropertyKey> {
        if self.peek() != Some(b'"') {
            return Err(self.fail_at(expected));
        }
        let key = self.name()?;
        self.skip_blanks();
        if self.peek() != Some(b':') {
            return Err(self.fail_at("Expected ':' after property name"));
        }
        self.at += 1;
        Ok(key)
    }

    fn primitive(&mut self) -> JsResult {
        match self.peek() {
            Some(b'"') => self.string().map(Value::String),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't') => self.word(b"true", Value::Bool(true)),
            Some(b'f') => self.word(b"false", Value::Bool(false)),
            Some(b'n') => self.word(b"null", Value::Null),
            _ => Err(self.unexpected()),
        }
    }

    fn word(&mut self, word: &[u8], value: Value) -> JsResult {
        for &byte in word {
            if self.peek() != Some(byte) {
                return Err(self.unexpected());
            }
            self.at += 1;
        }
        Ok(value)
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while let Some(b'0'..=b'9') = self.peek() {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> JsResult {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        let first = self.peek();
        let count = self.digits();
        if count == 0 {
            return Err(self.fail_at("No number after minus sign"));
        }
        if first == Some(b'0') && count > 1 {
            // Un cero delante no se admite. El que está de más es el segundo.
            self.at -= count - 1;
            return Err(self.fail_at("Unexpected number"));
        }
        let is_plain = !matches!(self.peek(), Some(b'.' | b'e' | b'E'));
        if self.peek() == Some(b'.') {
            self.at += 1;
            if self.digits() == 0 {
                return Err(self.fail_at("Unterminated fractional number"));
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.at += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.at += 1;
            }
            if self.digits() == 0 {
                return Err(self.fail_at("Exponent part is missing a number"));
            }
        }
        // Lo corriente son enteros cortos.
        if is_plain && count <= 9 {
            let is_negative = first != self.view.get(start).and_then(|unit| u8::try_from(unit).ok());
            let digits = start + usize::from(is_negative)..self.at;
            let digit = |at| self.view.get(at).map_or(0, |unit| i32::from(unit) - 0x30);
            let magnitude = digits.fold(0, |n, at| n * 10 + digit(at));
            return Ok(match (is_negative, magnitude) {
                (true, 0) => Value::Number(-0.0),
                (true, n) => Value::Int(-n),
                (false, n) => Value::Int(n),
            });
        }
        Ok(Value::number(number::string_to_number(self.view.slice(start, self.at))))
    }

    /// El texto de un nombre, como clave. Los nombres se repiten en cada objeto: casi siempre basta con buscarlo, sin crear la cadena.
    fn name(&mut self) -> JsResult<PropertyKey> {
        let start = self.at + 1;
        let end = start + self.plain_length(start);
        if self.view.get(end) == Some(0x22) {
            self.at = end + 1;
            return Ok(self.ctx.heap().key_from_view(self.view.slice(start, end)));
        }
        let name = self.string()?;
        Ok(self.ctx.heap().key(&name))
    }

    /// Cuántas unidades hay desde una posición hasta la primera comilla, barra o carácter de control. Puede quedarse corto.
    #[inline]
    fn plain_length(&self, start: usize) -> usize {
        match self.view {
            StrView::Latin1(bytes) => {
                let rest = bytes.get(start..).unwrap_or_default();
                rest.iter().position(|&byte| is_special(byte)).unwrap_or(rest.len())
            }
            StrView::Utf16(_) => 0,
        }
    }

    /// Un texto entre comillas. `at` está en la primera.
    fn string(&mut self) -> JsResult<JsString> {
        self.at += 1;
        let start = self.at;
        self.at += self.plain_length(start);
        loop {
            match self.view.get(self.at) {
                None => return Err(self.fail_at("Unterminated string")),
                Some(0x22) => {
                    self.at += 1;
                    return Ok(self.text.substring(start, self.at - 1));
                }
                Some(0x5c) => break,
                Some(0..0x20) => return Err(self.fail_at("Bad control character in string literal")),
                Some(_) => self.at += 1,
            }
        }
        let mut out = StringBuilder::new();
        let mut copied = start;
        loop {
            match self.view.get(self.at) {
                None => return Err(self.fail_at("Unterminated string")),
                Some(0x22) => {
                    out.push_view(self.view.slice(copied, self.at));
                    self.at += 1;
                    return self.ctx.finish_string(out);
                }
                Some(0x5c) => {
                    out.push_view(self.view.slice(copied, self.at));
                    self.at += 1;
                    let unit = self.escape()?;
                    out.push_unit(unit);
                    copied = self.at;
                }
                Some(0..0x20) => return Err(self.fail_at("Bad control character in string literal")),
                Some(_) => self.at += 1,
            }
        }
    }

    /// Lo que va detrás de una barra invertida.
    fn escape(&mut self) -> JsResult<u16> {
        let unit = match self.peek() {
            Some(c @ (b'"' | b'\\' | b'/')) => u16::from(c),
            Some(b'b') => 0x08,
            Some(b'f') => 0x0c,
            Some(b'n') => 0x0a,
            Some(b'r') => 0x0d,
            Some(b't') => 0x09,
            Some(b'u') => {
                let mut value = 0;
                for _ in 0..4 {
                    self.at += 1;
                    let digit = self.peek().and_then(|c| char::from(c).to_digit(16));
                    let Some(digit) = digit else { return Err(self.fail_at("Bad Unicode escape")) };
                    value = value * 16 + digit as u16;
                }
                value
            }
            None => return Err(self.unexpected()),
            Some(_) => return Err(self.fail_at("Bad escaped character")),
        };
        self.at += 1;
        Ok(unit)
    }

    /// Error de sintaxis en la posición actual.
    #[cold]
    fn fail_at(&mut self, what: &str) -> Value {
        self.fail_here(&format!("{what} in JSON"))
    }

    /// Igual, con el mensaje entero salvo la posición.
    #[cold]
    fn fail_here(&mut self, message: &str) -> Value {
        let at = self.at;
        let (mut line, mut column) = (1, 1);
        let mut previous = 0;
        for unit in self.view.slice(0, at).units() {
            match unit {
                0x0a if previous == 0x0d => {}
                0x0a | 0x0d => (line, column) = (line + 1, 1),
                _ => column += 1,
            }
            previous = unit;
        }
        self.ctx.syntax_error(format!("{message} at position {at} (line {line} column {column})"))
    }

    /// Error porque en la posición actual hay algo que no puede empezar un valor.
    #[cold]
    fn unexpected(&mut self) -> Value {
        let length = self.view.len();
        let Some(unit) = self.view.get(self.at) else {
            return self.ctx.syntax_error("Unexpected end of JSON input");
        };
        match u8::try_from(unit) {
            Ok(b'0'..=b'9' | b'-') => return self.fail_at("Unexpected number"),
            Ok(b'"') => return self.fail_at("Unexpected string"),
            _ => {}
        }
        let token = StrView::Utf16(&[unit]).to_std_string();
        let quoted = if length <= 2 * CONTEXT {
            let text = self.view.to_std_string();
            if matches!(text.as_str(), "NaN" | "Infinity" | "undefined" | "[object Object]") {
                return self.ctx.syntax_error(format!("\"{text}\" is not valid JSON"));
            }
            format!("\"{text}\"")
        } else {
            let (start, end) = (self.at.saturating_sub(CONTEXT), (self.at + CONTEXT).min(length));
            let piece = self.view.slice(start, end).to_std_string();
            let (before, after) =
                (if self.at < CONTEXT { "" } else { "..." }, if self.at + CONTEXT < length { "..." } else { "" });
            format!("{before}\"{piece}\"{after}")
        };
        self.ctx.syntax_error(format!("Unexpected token '{token}', {quoted} is not valid JSON"))
    }
}

/// Lo que no cambia mientras se revisa un valor.
struct Revision<'a> {
    reviver: &'a Object,
    sources: Sources,
}

/// `InternalizeJSONProperty`. `source` es dónde se ha apuntado cómo estaba escrito.
fn internalize(
    ctx: &mut Context,
    holder: &Object,
    key: &PropertyKey,
    revision: &Revision<'_>,
    source: Option<usize>,
) -> JsResult {
    ctx.check_native_stack()?;
    let value = holder.get(ctx, key)?;
    // De lo que ya no es lo que se leyó no se sabe nada, ni de lo que lleva dentro.
    let snapshot = source.map(|source| &revision.sources.all[source]);
    let parts = snapshot.filter(|snapshot| snapshot.value.same_value(&value)).map(|snapshot| &snapshot.parts);
    let details = ctx.new_object();
    match &value {
        Value::Object(object) if ctx.is_array(&value)? => {
            let length = ctx.length_of(object)?;
            for index in 0..length {
                let inner = match parts {
                    Some(Parts::Array(items)) => items.get(index as usize).copied(),
                    _ => None,
                };
                let key = ctx.heap().index_key(index);
                internalize_member(ctx, object, &key, revision, inner)?;
            }
        }
        Value::Object(object) => {
            for key in object.enumerable_names(ctx)? {
                let inner = match parts {
                    Some(Parts::Object(entries)) => entries.get(&key).copied(),
                    _ => None,
                };
                internalize_member(ctx, object, &key, revision, inner)?;
            }
        }
        _ => {
            if let Some(Parts::Primitive(source)) = parts {
                details.set(ctx, "source", source)?;
            }
        }
    }
    let args = [key.to_value(), value, Value::Object(details)];
    revision.reviver.call(ctx, &Value::Object(holder.clone()), &args)
}

fn internalize_member(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    revision: &Revision<'_>,
    source: Option<usize>,
) -> JsResult<()> {
    match internalize(ctx, object, key, revision, source)? {
        Value::Undefined => object.delete_property(ctx, key)?,
        value => object.create_data_property(ctx, key, value)?,
    };
    Ok(())
}
