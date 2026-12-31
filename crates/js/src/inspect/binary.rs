//! Los búferes y las vistas de sus octetos.

use super::layout::Kind;
use super::object::{Contents, Parts, prefix, remaining};
use super::{Inspector, MAX_ITEMS, number};
use crate::binary::{BufferData, DataViewData, View};
use crate::object::Object;
use crate::{JsResult, NativeData, Value};

impl Inspector<'_> {
    /// Un array con tipo, que se enseña como una lista. Da directamente el texto entero (`Err`) si está vacío.
    pub(super) fn classify_typed(
        &mut self,
        object: &Object,
        view: View,
        constructor: Option<&str>,
        tag: &str,
    ) -> JsResult<Result<Parts, String>> {
        let length = view.len().unwrap_or(0);
        let fallback = if constructor.is_none() { view.element().array_name() } else { "" };
        let head = prefix(constructor, tag, fallback, &format!("({length})"));
        let keys = self.keys_of(object, true)?;
        if length == 0 && keys.is_empty() {
            return Ok(Err(format!("{head}[]")));
        }
        let braces = (format!("{head}["), "]");
        Ok(Ok(Parts { base: String::new(), braces, kind: Kind::List, contents: Contents::Typed(view), keys }))
    }

    /// Lo que se enseña de un búfer o de un `DataView`, y cómo se llama su clase.
    pub(super) fn binary_contents(&mut self, object: &Object) -> JsResult<Option<(&'static str, Contents)>> {
        if let Some(data) = object.data::<BufferData>() {
            let shown = match data.is_detached() {
                true => "(detached)".to_owned(),
                false => format!("[Uint8Contents]: <{}>", hexadecimal(&data.bytes())),
            };
            let length = object.get(self.ctx, "byteLength")?;
            let lines = vec![shown, format!("[byteLength]: {}", self.primitive(&length))];
            return Ok(Some((data.class_name(), Contents::Lines(lines))));
        }
        let Some(data) = object.data::<DataViewData>() else { return Ok(None) };
        // Fuera de su búfer, preguntarle dónde está es un error.
        let (length, offset) = match data.0.len() {
            Some(_) => (object.get(self.ctx, "byteLength")?, object.get(self.ctx, "byteOffset")?),
            None => (Value::Int(0), Value::Undefined),
        };
        let buffer = object.get(self.ctx, "buffer")?;
        let fields = vec![("byteLength", length), ("byteOffset", offset), ("buffer", buffer)];
        Ok(Some((data.class_name(), Contents::Fields(fields))))
    }

    /// Los elementos de un array con tipo. Con todo a la vista, también lo que dicen sus prototipos.
    pub(super) fn typed_items(&self, view: &View) -> Vec<String> {
        let length = view.len().unwrap_or(0);
        let mut output: Vec<String> =
            (0..length.min(MAX_ITEMS)).map(|index| self.primitive(&view.get(index))).collect();
        if length > MAX_ITEMS {
            output.push(remaining(length - MAX_ITEMS));
        }
        if self.options.show_hidden {
            let size = view.element().size();
            for (name, value) in [
                ("BYTES_PER_ELEMENT", size),
                ("length", length),
                ("byteLength", length * size),
                ("byteOffset", view.len().map_or(0, |_| view.offset())),
            ] {
                output.push(format!("[{name}]: {}", number(value as f64)));
            }
            let data = view.data();
            output.push(format!("[buffer]: {} {{ [byteLength]: {} }}", data.class_name(), data.len()));
        }
        output
    }
}

/// Los primeros octetos, separados por espacios.
fn hexadecimal(bytes: &[u8]) -> String {
    let shown: Vec<String> = bytes.iter().take(MAX_ITEMS).map(|byte| format!("{byte:02x}")).collect();
    let rest = match bytes.len().saturating_sub(MAX_ITEMS) {
        0 => String::new(),
        1 => " ... 1 more byte".to_owned(),
        rest => format!(" ... {rest} more bytes"),
    };
    shown.join(" ") + &rest
}
