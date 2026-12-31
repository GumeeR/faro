//! `JSON.stringify`.

use faro_base::hash::HashSet;

use super::{RawJson, quote};
use crate::builtins::Wrapper;
use crate::describe::constructor_name;
use crate::key::PropertyKey;
use crate::object::{Object, Path};
use crate::string::StringBuilder;
use crate::{Context, JsResult, JsString, Value};

/// Convierte un valor en texto. `None` si no se puede representar, como una función.
///
/// # Errors
///
/// Un `TypeError` si hay un ciclo o un BigInt, o lo que lance el código del programa.
pub(crate) fn stringify(
    ctx: &mut Context,
    value: &Value,
    replacer: &Value,
    space: &Value,
) -> JsResult<Option<JsString>> {
    let (function, only) = match replacer {
        Value::Object(function) if function.is_callable() => (Some(function.clone()), None),
        Value::Object(list) if ctx.is_array(replacer)? => (None, Some(property_list(ctx, list)?)),
        _ => (None, None),
    };
    let gap = gap(ctx, space)?;
    let key = ctx.heap().key(&JsString::empty());
    // El objeto que contiene al valor solo lo puede ver la función.
    let holder = match &function {
        None => None,
        Some(_) => {
            let holder = ctx.new_object();
            holder.create_data_property(ctx, &key, value.clone())?;
            Some(holder)
        }
    };
    let mut writer = Writer {
        ctx,
        function,
        only,
        gap,
        out: StringBuilder::new(),
        indent: JsString::from_latin1(b"\n"),
        path: Path::default(),
    };
    if !writer.property(holder.as_ref(), &key, value.clone(), |_| {})? {
        return Ok(None);
    }
    let out = writer.out;
    ctx.finish_string(out).map(Some)
}

/// Las propiedades que se incluyen, si se han dado en una lista.
fn property_list(ctx: &mut Context, list: &Object) -> JsResult<Vec<PropertyKey>> {
    let mut keys = Vec::new();
    let mut seen = HashSet::default();
    for index in 0..ctx.length_of(list)? {
        ctx.tick()?;
        let item = list.get(ctx, index)?;
        let is_name = match &item {
            Value::String(_) | Value::Int(_) | Value::Number(_) => true,
            Value::Object(object) => object
                .data::<Wrapper>()
                .is_some_and(|w| matches!(w.0, Value::String(_) | Value::Int(_) | Value::Number(_))),
            _ => false,
        };
        if is_name {
            let name = item.to_js_string(ctx)?;
            let key = ctx.heap().key(&name);
            if seen.insert(key.clone()) {
                keys.push(key);
            }
        }
    }
    Ok(keys)
}

/// Lo que se repite en cada nivel de sangrado: como mucho diez unidades.
fn gap(ctx: &mut Context, space: &Value) -> JsResult<JsString> {
    let space = match space {
        Value::Object(object) => match object.data::<Wrapper>().map(|wrapper| wrapper.0.clone()) {
            Some(Value::Int(_) | Value::Number(_)) => Value::number(space.to_number(ctx)?),
            Some(Value::String(_)) => Value::String(space.to_js_string(ctx)?),
            _ => Value::Undefined,
        },
        _ => space.clone(),
    };
    Ok(match &space {
        Value::Int(_) | Value::Number(_) => {
            JsString::from_latin1(&b"          "[..space.to_integer(ctx)?.clamp(0.0, 10.0) as usize])
        }
        Value::String(text) => text.substring(0, text.len().min(10)),
        _ => JsString::empty(),
    })
}

struct Writer<'a> {
    ctx: &'a mut Context,
    function: Option<Object>,
    only: Option<Vec<PropertyKey>>,
    gap: JsString,
    out: StringBuilder,
    /// Salto de línea y sangrado del nivel actual.
    indent: JsString,
    /// Objetos que se están escribiendo, cada uno con la clave por la que se ha llegado a él.
    path: Path<PropertyKey>,
}

impl Writer<'_> {
    /// `SerializeJSONProperty`. Falso, sin haber escrito nada, si el valor no se puede representar. `before` escribe lo que
    /// va delante cuando ya se sabe que sí.
    fn property(
        &mut self,
        holder: Option<&Object>,
        key: &PropertyKey,
        mut value: Value,
        before: impl FnOnce(&mut Self),
    ) -> JsResult<bool> {
        if matches!(value, Value::Object(_) | Value::BigInt(_)) {
            let to_json = self.ctx.names_ref().to_json.clone();
            if let Value::Object(function) = self.ctx.get_value(&value, &to_json)?
                && function.is_callable()
            {
                value = function.call(self.ctx, &value, &[key.to_value()])?;
            }
        }
        if let (Some(function), Some(holder)) = (&self.function, holder) {
            let function = function.clone();
            value = function.call(self.ctx, &Value::Object(holder.clone()), &[key.to_value(), value])?;
        }
        if let Value::Object(object) = &value {
            if let Some(wrapper) = object.data::<Wrapper>() {
                value = match &wrapper.0 {
                    Value::Int(_) | Value::Number(_) => Value::number(value.to_number(self.ctx)?),
                    Value::String(_) => Value::String(value.to_js_string(self.ctx)?),
                    Value::Symbol(_) => value.clone(),
                    primitive => primitive.clone(),
                };
            } else if let Some(raw) = object.data::<RawJson>() {
                before(self);
                self.out.push_js(&raw.0);
                return Ok(true);
            }
        }
        match &value {
            Value::Undefined | Value::Symbol(_) | Value::Empty => return Ok(false),
            Value::Object(object) if object.is_callable() => return Ok(false),
            Value::BigInt(_) => return Err(self.ctx.type_error("Do not know how to serialize a BigInt")),
            _ => before(self),
        }
        match value {
            Value::String(text) => quote(&mut self.out, &text),
            Value::Number(n) if !n.is_finite() => self.out.push_str("null"),
            Value::Object(object) => self.container(object, key)?,
            Value::Int(n) => self.out.push_int(n),
            Value::Bool(value) => self.out.push_str(if value { "true" } else { "false" }),
            Value::Null => self.out.push_str("null"),
            primitive => self.out.push_js(&primitive.primitive_to_string()),
        }
        Ok(true)
    }

    fn container(&mut self, object: Object, key: &PropertyKey) -> JsResult<()> {
        self.ctx.check_native_stack()?;
        if let Some(start) = self.path.position(&object) {
            return Err(self.circular_error(start, key));
        }
        let is_array = self.ctx.is_array(&Value::Object(object.clone()))?;
        self.path.enter(&object, key.clone());
        let outer = self.indent.clone();
        let deeper = outer.concat(&self.gap);
        self.indent = deeper.ok_or_else(|| self.ctx.string_too_long())?;
        if is_array {
            self.array(&object, &outer)?
        } else {
            self.object(&object, &outer)?
        }
        self.indent = outer;
        self.path.leave();
        Ok(())
    }

    /// Falla si no merece la pena seguir.
    fn check(&mut self) -> JsResult<()> {
        self.ctx.tick()?;
        if self.out.is_full() { Err(self.ctx.string_too_long()) } else { Ok(()) }
    }

    /// Lo que va delante de cada elemento.
    fn separate(&mut self, is_first: bool) {
        if !is_first {
            self.out.push_byte(b',');
        }
        if !self.gap.is_empty() {
            let indent = self.indent.clone();
            self.out.push_js(&indent);
        }
    }

    fn array(&mut self, object: &Object, outer: &JsString) -> JsResult<()> {
        self.out.push_byte(b'[');
        let length = self.ctx.length_of(object)?;
        for index in 0..length {
            self.check()?;
            let value = object.get(self.ctx, index)?;
            let key = self.ctx.heap().index_key(index);
            if !self.property(Some(object), &key, value, |writer| writer.separate(index == 0))? {
                self.separate(index == 0);
                self.out.push_str("null");
            }
        }
        if length > 0 && !self.gap.is_empty() {
            self.out.push_js(outer);
        }
        self.out.push_byte(b']');
        Ok(())
    }

    fn object(&mut self, object: &Object, outer: &JsString) -> JsResult<()> {
        self.out.push_byte(b'{');
        let keys = match &self.only {
            Some(keys) => keys.clone(),
            None => object.enumerable_names(self.ctx)?,
        };
        let mut is_first = true;
        for key in keys {
            self.check()?;
            let value = object.get(self.ctx, &key)?;
            let was_first = is_first;
            let written = self.property(Some(object), &key, value, |writer| {
                writer.separate(was_first);
                match &key {
                    PropertyKey::String(name) => quote(&mut writer.out, name.as_string()),
                    key => quote(&mut writer.out, &key.text()),
                }
                writer.out.push_byte(b':');
                if !writer.gap.is_empty() {
                    writer.out.push_byte(b' ');
                }
            })?;
            is_first &= !written;
        }
        if !is_first && !self.gap.is_empty() {
            self.out.push_js(outer);
        }
        self.out.push_byte(b'}');
        Ok(())
    }

    /// El mensaje de V8, que enseña el camino por el que se vuelve al mismo objeto.
    #[cold]
    fn circular_error(&mut self, start: usize, key: &PropertyKey) -> Value {
        let describe_key = |key: &PropertyKey| match key {
            PropertyKey::Index(index) => format!("index {index}"),
            _ => match key.to_string() {
                name if name.is_empty() => "<anonymous>".to_owned(),
                name => format!("property '{name}'"),
            },
        };
        let mut text = "Converting circular structure to JSON".to_owned();
        let first = self.path.from(start).first().map(|(object, _)| constructor_name(self.ctx, object));
        text.push_str(&format!("\n    --> starting at object with constructor '{}'", first.unwrap_or_default()));
        let rest = self.path.from(start + 1);
        // Se enseñan los dos primeros pasos y el último; lo de en medio se resume.
        let last = rest.len().saturating_sub(1);
        for (at, (object, key)) in rest.iter().enumerate() {
            if at < 2 || at == last {
                let name = constructor_name(self.ctx, object);
                text.push_str(&format!("\n    |     {} -> object with constructor '{name}'", describe_key(key)));
            } else if at == 2 {
                text.push_str("\n    |     ...");
            }
        }
        text.push_str(&format!("\n    --- {} closes the circle", describe_key(key)));
        self.ctx.type_error(text)
    }
}
