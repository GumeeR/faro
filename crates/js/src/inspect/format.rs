//! `util.format`: lo que hace `console.log` con sus argumentos.

use super::{InspectOptions, number};
use crate::describe::function_name;
use crate::object::{Object, Property, ProxyData};
use crate::string::StringBuilder;
use crate::{Context, JsResult, JsString, Value};

/// Clases del lenguaje cuyo `toString` no dice nada útil.
const BUILT_IN: &[&str] = &[
    "Object",
    "Function",
    "Array",
    "Number",
    "Boolean",
    "String",
    "Symbol",
    "BigInt",
    "Error",
    "EvalError",
    "RangeError",
    "ReferenceError",
    "SyntaxError",
    "TypeError",
    "URIError",
    "AggregateError",
    "SuppressedError",
    "Promise",
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "WeakRef",
    "FinalizationRegistry",
    "Proxy",
    "Iterator",
    "RegExp",
    "Date",
    "ArrayBuffer",
    "SharedArrayBuffer",
    "DataView",
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
];

pub(super) fn is_built_in(name: &str) -> bool {
    BUILT_IN.contains(&name)
}

impl Context {
    /// El texto que escribiría `console.log` con estos argumentos: los separa con espacios, enseña los objetos como
    /// [`inspect`](Context::inspect) y resuelve `%s`, `%d`, `%o`… si el primero es un texto.
    ///
    /// ```
    /// use faro_js::{Context, Value};
    ///
    /// let mut ctx = Context::new();
    /// let list = ctx.eval("[1, , 'x']").unwrap();
    /// assert_eq!(ctx.format_log(&["a".into(), list]).unwrap(), "a [ 1, <1 empty item>, 'x' ]");
    /// assert_eq!(ctx.format_log(&["%d de %s".into(), 3.into(), "10".into(), true.into()]).unwrap(), "3 de 10 true");
    /// ```
    ///
    /// # Errors
    ///
    /// Los de [`inspect`](Context::inspect).
    pub fn format_log(&mut self, args: &[Value]) -> JsResult<String> {
        let mut out = String::new();
        let mut next = 0;
        if let Some(Value::String(first)) = args.first() {
            if args.len() == 1 {
                return Ok(first.to_std_string());
            }
            let (text, used) = self.expand(first, args)?;
            out = text;
            next = used + 1;
        }
        for (at, value) in args.iter().enumerate().skip(next) {
            if at > 0 {
                out.push(' ');
            }
            match value {
                Value::String(text) => out.push_str(&text.to_std_string()),
                _ => out.push_str(&self.inspect(value)?),
            }
        }
        Ok(out)
    }

    /// Resuelve los `%` del primer argumento. Devuelve también cuántos de los demás se han gastado.
    fn expand(&mut self, template: &JsString, args: &[Value]) -> JsResult<(String, usize)> {
        let view = template.view();
        let mut out = StringBuilder::new();
        let mut used = 0;
        let mut copied = 0;
        let mut at = 0;
        while at + 1 < view.len() {
            if view.get(at) != Some(u16::from(b'%')) {
                at += 1;
                continue;
            }
            let letter = view.get(at + 1).and_then(|unit| u8::try_from(unit).ok()).unwrap_or(0);
            at += 2;
            if letter == b'%' {
                out.push_view(view.slice(copied, at - 1));
                copied = at;
                continue;
            }
            // Si no quedan argumentos, se deja como está.
            let Some(value) = args.get(used + 1) else { continue };
            let text = match letter {
                b's' => self.as_text(value)?,
                b'j' => self.as_json(value)?,
                b'd' => match value {
                    Value::Symbol(_) => "NaN".to_owned(),
                    Value::BigInt(n) => format!("{n}n"),
                    _ => number(value.to_number(self)?),
                },
                b'i' => match value {
                    Value::Symbol(_) => "NaN".to_owned(),
                    Value::BigInt(n) => format!("{n}n"),
                    _ => number(crate::number::parse_int(value.to_js_string(self)?.view(), 0)),
                },
                b'f' => match value {
                    Value::Symbol(_) => "NaN".to_owned(),
                    _ => number(crate::number::parse_float(value.to_js_string(self)?.view())),
                },
                b'O' => self.inspect(value)?,
                b'o' => self.inspect_with(value, InspectOptions { depth: 4, show_hidden: true, show_proxy: true })?,
                b'c' => String::new(),
                _ => continue,
            };
            out.push_view(view.slice(copied, at - 2));
            out.push_str(&text);
            copied = at;
            used += 1;
        }
        out.push_view(view.slice(copied, view.len()));
        let text = self.finish_string(out)?;
        Ok((text.to_std_string(), used))
    }

    fn as_text(&mut self, value: &Value) -> JsResult<String> {
        match value {
            Value::Int(_) | Value::Number(_) => Ok(number(value.as_number().unwrap_or(f64::NAN))),
            Value::BigInt(n) => Ok(format!("{n}n")),
            Value::Symbol(symbol) => Ok(symbol.to_string()),
            Value::Object(object) if !object.is_callable() && self.has_built_in_text(object)? => {
                self.inspect_with(value, InspectOptions { depth: 0, ..InspectOptions::default() })
            }
            _ => value.to_std_string(self),
        }
    }

    fn as_json(&mut self, value: &Value) -> JsResult<String> {
        let result = crate::builtins::json::stringify(self, value, &Value::Undefined, &Value::Undefined);
        match result {
            Ok(text) => Ok(text.map_or_else(|| "undefined".to_owned(), |text| text.to_std_string())),
            Err(Value::Object(error))
                if crate::describe::error_text(self, &error)
                    .starts_with("TypeError: Converting circular structure to JSON") =>
            {
                Ok("[Circular]".to_owned())
            }
            Err(error) => Err(error),
        }
    }

    /// Verdadero si convertir el objeto en texto solo daría el de una clase del lenguaje, como `[object Object]`.
    fn has_built_in_text(&mut self, object: &Object) -> JsResult<bool> {
        let mut object = object.clone();
        while let Some(proxy) = object.data::<ProxyData>() {
            match proxy.peek() {
                Some((target, _)) => object = target,
                None => return Ok(true),
            }
        }
        let names = self.names();
        let has_function = |ctx: &mut Context, key| -> JsResult<bool> { Ok(object.get(ctx, key)?.is_callable()) };
        let by_string = has_function(self, &names.to_string)?;
        let by_symbol = has_function(self, &names.symbol_to_primitive)?;
        if !by_string && !by_symbol {
            return Ok(true);
        }
        let mut current = Some(object.clone());
        while let Some(holder) = current {
            let holds = (by_string && holder.has_own_property(self, &names.to_string)?)
                || (by_symbol && holder.has_own_property(self, &names.symbol_to_primitive)?);
            if holds {
                return Ok(match holder.own(&names.constructor) {
                    _ if holder == object => false,
                    Some(Property::Data { value: Value::Object(constructor), .. }) if constructor.is_callable() => {
                        is_built_in(&function_name(&constructor).to_std_string())
                    }
                    _ => false,
                });
            }
            current = holder.raw_proto();
        }
        Ok(false)
    }
}
