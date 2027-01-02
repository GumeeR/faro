//! Conversiones de la norma. Las que reciben un `Context` pueden ejecutar JavaScript (`valueOf`, `toString`).

use crate::builtins::Wrapper;
use crate::key::PropertyKey;
use crate::memory::List;
use crate::number::{self, string_to_number};
use crate::object::{new_string_object, untouched_arguments};
use crate::{BigInt, Context, JsResult, JsString, Object, Value};

/// Mayor entero que un número representa sin saltos: 2⁵³−1.
pub(crate) const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Qué prefiere quien convierte un objeto en primitivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// Le da igual: `+` y `==`.
    Default,
    /// Un número.
    Number,
    /// Un texto.
    String,
}

impl Value {
    /// `ToPrimitive`
    ///
    /// # Errors
    ///
    /// Un `TypeError` si el objeto no da un primitivo, o lo que lance su código.
    #[inline]
    pub fn to_primitive(&self, ctx: &mut Context, hint: Hint) -> JsResult {
        match self {
            Value::Object(object) => object_to_primitive(ctx, object, hint),
            _ => Ok(self.clone()),
        }
    }

    /// `ToNumber`
    ///
    /// # Errors
    ///
    /// Un `TypeError` con símbolos y BigInt, o lo que lance `valueOf`.
    #[inline]
    pub fn to_number(&self, ctx: &mut Context) -> JsResult<f64> {
        match self {
            Value::Int(n) => Ok(f64::from(*n)),
            Value::Number(n) => Ok(*n),
            _ => self.to_number_slow(ctx),
        }
    }

    fn to_number_slow(&self, ctx: &mut Context) -> JsResult<f64> {
        match self {
            Value::Undefined | Value::Empty => Ok(f64::NAN),
            Value::Null => Ok(0.0),
            Value::Bool(b) => Ok(f64::from(u8::from(*b))),
            Value::Int(n) => Ok(f64::from(*n)),
            Value::Number(n) => Ok(*n),
            Value::String(text) => Ok(string_to_number(text.view())),
            Value::Symbol(_) => Err(ctx.type_error("Cannot convert a Symbol value to a number")),
            Value::BigInt(_) => Err(ctx.type_error("Cannot convert a BigInt value to a number")),
            Value::Object(_) => self.to_primitive(ctx, Hint::Number)?.to_number(ctx),
        }
    }

    /// `ToNumeric`: un número o un BigInt.
    ///
    /// # Errors
    ///
    /// Los de [`to_number`](Value::to_number).
    pub fn to_numeric(&self, ctx: &mut Context) -> JsResult {
        match self {
            Value::Int(_) | Value::Number(_) | Value::BigInt(_) => Ok(self.clone()),
            Value::Object(_) => self.to_primitive(ctx, Hint::Number)?.to_numeric(ctx),
            _ => self.to_number(ctx).map(Value::number),
        }
    }

    /// `ToString`
    ///
    /// # Errors
    ///
    /// Un `TypeError` con símbolos, o lo que lance `toString`.
    pub fn to_js_string(&self, ctx: &mut Context) -> JsResult<JsString> {
        match self {
            Value::String(text) => Ok(text.clone()),
            Value::Symbol(_) => Err(ctx.type_error("Cannot convert a Symbol value to a string")),
            Value::Object(_) => self.to_primitive(ctx, Hint::String)?.to_js_string(ctx),
            _ => Ok(self.primitive_to_string()),
        }
    }

    /// Texto de un primitivo que no es un símbolo.
    pub(crate) fn primitive_to_string(&self) -> JsString {
        match self {
            Value::String(text) => text.clone(),
            Value::Int(n) if (0..10).contains(n) => JsString::from_unit(0x30 + *n as u16),
            Value::Int(n) => JsString::from_latin1(number::write_int(*n, &mut Default::default())),
            Value::Number(n) => number::to_js_string(*n),
            Value::Bool(true) => JsString::from_latin1(b"true"),
            Value::Bool(false) => JsString::from_latin1(b"false"),
            Value::Null => JsString::from_latin1(b"null"),
            Value::BigInt(n) => JsString::new(&n.to_string()),
            Value::Undefined | Value::Empty | Value::Symbol(_) | Value::Object(_) => {
                JsString::from_latin1(b"undefined")
            }
        }
    }

    /// [`to_js_string`](Value::to_js_string), copiado a un `String` de Rust. Los sustitutos sueltos salen como U+FFFD.
    ///
    /// # Errors
    ///
    /// Los de [`to_js_string`](Value::to_js_string).
    pub fn to_std_string(&self, ctx: &mut Context) -> JsResult<String> {
        Ok(self.to_js_string(ctx)?.to_std_string())
    }

    /// `ToObject`: los primitivos se envuelven en un objeto de su clase.
    ///
    /// # Errors
    ///
    /// Un `TypeError` con `undefined` y `null`.
    pub fn to_object(&self, ctx: &mut Context) -> JsResult<Object> {
        let realm = ctx.realm();
        let protos = realm.intrinsics();
        let proto = match self {
            Value::Object(object) => return Ok(object.clone()),
            Value::Undefined | Value::Null | Value::Empty => {
                return Err(ctx.type_error("Cannot convert undefined or null to object"));
            }
            Value::String(text) => return Ok(new_string_object(ctx, text.clone(), &protos.string_prototype)),
            Value::Bool(_) => &protos.boolean_prototype,
            Value::Int(_) | Value::Number(_) => &protos.number_prototype,
            Value::Symbol(_) => &protos.symbol_prototype,
            Value::BigInt(_) => &protos.bigint_prototype,
        };
        Ok(ctx.new_object_with(proto, Wrapper(self.clone())))
    }

    /// `ToPropertyKey`
    ///
    /// # Errors
    ///
    /// Lo que lance `toString`.
    #[inline]
    pub fn to_property_key(&self, ctx: &mut Context) -> JsResult<PropertyKey> {
        match self {
            Value::Int(n) if *n >= 0 => Ok(PropertyKey::Index(*n as u32)),
            Value::String(text) => Ok(ctx.heap().key(text)),
            Value::Symbol(symbol) => Ok(PropertyKey::Symbol(symbol.clone())),
            _ => self.to_property_key_slow(ctx),
        }
    }

    fn to_property_key_slow(&self, ctx: &mut Context) -> JsResult<PropertyKey> {
        if let Value::Number(n) = self {
            let index = *n as u32;
            if f64::from(index) == *n && index != u32::MAX {
                return Ok(PropertyKey::Index(index));
            }
        }
        match self.to_primitive(ctx, Hint::String)? {
            Value::Symbol(symbol) => Ok(PropertyKey::Symbol(symbol)),
            other => {
                let text = other.to_js_string(ctx)?;
                Ok(ctx.heap().key(&text))
            }
        }
    }

    /// `ToInt32`
    ///
    /// # Errors
    ///
    /// Los de [`to_number`](Value::to_number).
    #[inline]
    pub fn to_int32(&self, ctx: &mut Context) -> JsResult<i32> {
        match self {
            Value::Int(n) => Ok(*n),
            _ => self.to_number(ctx).map(number::to_int32),
        }
    }

    /// `ToUint32`
    ///
    /// # Errors
    ///
    /// Los de [`to_number`](Value::to_number).
    pub fn to_uint32(&self, ctx: &mut Context) -> JsResult<u32> {
        self.to_int32(ctx).map(|n| n as u32)
    }

    /// `ToIntegerOrInfinity`: sin parte decimal, y `NaN` vale 0.
    ///
    /// # Errors
    ///
    /// Los de [`to_number`](Value::to_number).
    pub fn to_integer(&self, ctx: &mut Context) -> JsResult<f64> {
        let n = self.to_number(ctx)?;
        // Sumar cero quita el signo a `-0`.
        Ok(if n.is_nan() { 0.0 } else { n.trunc() + 0.0 })
    }

    /// `ToLength`: entre 0 y 2⁵³−1.
    ///
    /// # Errors
    ///
    /// Los de [`to_number`](Value::to_number).
    pub fn to_length(&self, ctx: &mut Context) -> JsResult<u64> {
        if let Value::Int(n) = self {
            return Ok((*n).max(0) as u64);
        }
        Ok(self.to_integer(ctx)?.clamp(0.0, MAX_SAFE_INTEGER) as u64)
    }

    /// `ToIndex`: entero entre 0 y 2⁵³−1.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si se sale, con `what` en el mensaje, o los de [`to_number`](Value::to_number).
    pub fn to_index(&self, ctx: &mut Context, what: &str) -> JsResult<u64> {
        let n = self.to_integer(ctx)?;
        if (0.0..=MAX_SAFE_INTEGER).contains(&n) {
            Ok(n as u64)
        } else {
            Err(ctx.range_error(format!("Invalid {what}")))
        }
    }

    /// `ToBigInt`
    ///
    /// # Errors
    ///
    /// Un `TypeError` con números, `undefined`, `null` y símbolos; un `SyntaxError` si el texto no es un entero.
    pub fn to_bigint(&self, ctx: &mut Context) -> JsResult<BigInt> {
        match self.to_primitive(ctx, Hint::Number)? {
            Value::BigInt(n) => Ok(n),
            Value::Bool(b) => Ok(BigInt::from(i32::from(b))),
            Value::String(text) => BigInt::from_js_string(&text)
                .ok_or_else(|| ctx.syntax_error(format!("Cannot convert {text} to a BigInt"))),
            other => {
                let what = ctx.describe(&other);
                Err(ctx.type_error(format!("Cannot convert {what} to a BigInt")))
            }
        }
    }

    /// `GetMethod`: una función guardada en una propiedad, o `None` si es `undefined` o `null`.
    ///
    /// # Errors
    ///
    /// Un `TypeError` si es otra cosa, o lo que lance leerla.
    pub fn get_method(&self, ctx: &mut Context, key: &PropertyKey) -> JsResult<Option<Object>> {
        match ctx.get_value(self, key)? {
            Value::Undefined | Value::Null => Ok(None),
            found => self.check_method(ctx, key, found).map(Some),
        }
    }

    /// Igual que [`get_method`](Value::get_method), con un error si no hay ninguna.
    pub(crate) fn required_method(&self, ctx: &mut Context, key: &PropertyKey) -> JsResult<Object> {
        let found = ctx.get_value(self, key)?;
        self.check_method(ctx, key, found)
    }

    /// Lo que se ha leído de `self[key]`, si es una función.
    fn check_method(&self, ctx: &mut Context, key: &PropertyKey, found: Value) -> JsResult<Object> {
        match found {
            Value::Object(function) if function.is_callable() => Ok(function),
            other => {
                let (what, of) = (ctx.describe(&other), ctx.describe(self));
                Err(ctx
                    .type_error(format!("'{what}' returned for property '{key}' of object '{of}' is not a function")))
            }
        }
    }
}

/// `ToPrimitive` de un objeto: primero `Symbol.toPrimitive` y, si no lo tiene, `valueOf` y `toString`.
fn object_to_primitive(ctx: &mut Context, object: &Object, hint: Hint) -> JsResult {
    let names = ctx.names();
    let this = Value::Object(object.clone());
    let method = object.get(ctx, &names.symbol_to_primitive)?;
    if !method.is_nullish() {
        let Some(method) = method.as_callable() else {
            return Err(ctx.not_a_function(&method));
        };
        let hint = match hint {
            Hint::Default => "default",
            Hint::Number => "number",
            Hint::String => "string",
        };
        let result = method.call(ctx, &this, &[Value::from(hint)])?;
        if !result.is_object() {
            return Ok(result);
        }
        return Err(ctx.type_error("Cannot convert object to primitive value"));
    }
    ordinary_to_primitive(ctx, object, hint)
}

/// `OrdinaryToPrimitive`
pub(crate) fn ordinary_to_primitive(ctx: &mut Context, object: &Object, hint: Hint) -> JsResult {
    let names = ctx.names();
    let this = Value::Object(object.clone());
    let order =
        if hint == Hint::String { [&names.to_string, &names.value_of] } else { [&names.value_of, &names.to_string] };
    for name in order {
        if let Value::Object(method) = object.get(ctx, name)?
            && method.is_callable()
        {
            let result = method.call(ctx, &this, &[])?;
            if !result.is_object() {
                return Ok(result);
            }
        }
    }
    Err(ctx.type_error("Cannot convert object to primitive value"))
}

impl Context {
    /// `valor[clave]`, para cualquier valor: los primitivos leen de su prototipo.
    ///
    /// # Errors
    ///
    /// Un `TypeError` con `undefined` y `null`, o lo que lance un `get`.
    pub fn get_value(&mut self, value: &Value, key: &PropertyKey) -> JsResult {
        let proto = match value {
            Value::Object(object) => return object.get(self, key),
            Value::Undefined | Value::Null | Value::Empty => {
                return Err(self.unreadable(value, &key.to_value()));
            }
            Value::String(text) => {
                if let PropertyKey::Index(index) = key {
                    if let Some(unit) = text.unit(*index as usize) {
                        return Ok(Value::String(JsString::from_unit(unit)));
                    }
                } else if *key == self.names().length {
                    return Ok(Value::from(text.len()));
                }
                self.realm().intrinsics().string_prototype.clone()
            }
            Value::Bool(_) => self.realm().intrinsics().boolean_prototype.clone(),
            Value::Int(_) | Value::Number(_) => self.realm().intrinsics().number_prototype.clone(),
            Value::Symbol(_) => self.realm().intrinsics().symbol_prototype.clone(),
            Value::BigInt(_) => self.realm().intrinsics().bigint_prototype.clone(),
        };
        proto.get_for(self, key, value)
    }

    /// `CreateListFromArrayLike`
    pub(crate) fn list_from_array_like(&mut self, value: &Value) -> JsResult<Vec<Value>> {
        let Value::Object(object) = value else {
            return Err(self.type_error("CreateListFromArrayLike called on non-object"));
        };
        if let Some(items) = object.packed_elements() {
            return Ok(items);
        }
        if let Some(items) = untouched_arguments(self, object) {
            return Ok(items);
        }
        let length = self.length_of(object)?;
        if length > MAX_ARGUMENTS {
            return Err(self.range_error("Invalid array length"));
        }
        let mut items = List::default();
        for index in 0..length {
            self.tick()?;
            items.push(object.get(self, index)?);
        }
        Ok(items.take())
    }

    /// `LengthOfArrayLike`
    pub(crate) fn length_of(&mut self, object: &Object) -> JsResult<u64> {
        if object.is_array() {
            return Ok(u64::from(object.array_length()));
        }
        let key = self.names().length.clone();
        object.get(self, &key)?.to_length(self)
    }
}

/// Elementos que se aceptan al convertir un objeto con `length` en una lista. Sin tope, `f.apply(0, {length: 2 ** 53})`
/// pediría toda la memoria.
const MAX_ARGUMENTS: u64 = 1 << 24;
