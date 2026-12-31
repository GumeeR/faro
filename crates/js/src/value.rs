//! El tipo [`Value`] y todo lo que se puede preguntar sin ejecutar JavaScript.

use std::fmt;

use crate::{BigInt, JsString, Object, Symbol};

/// Resultado de lo que puede lanzar una excepción: en `Err` va el valor lanzado.
pub type JsResult<T = Value> = Result<T, Value>;

/// Valor de JavaScript. Ocupa 16 bytes y clonarlo no copia su contenido.
///
/// Los números pequeños y enteros se representan a menudo como [`Int`](Value::Int), pero es solo una optimización: `Int(1)`
/// y `Number(1.0)` son el mismo valor, y quien los distinga se equivoca. Para leer un número están
/// [`as_number`](Value::as_number) y [`to_number`](Value::to_number).
///
/// La representación está fijada porque el código máquina que genera el motor lee y escribe los valores directamente: el primer octeto dice la clase.
#[derive(Default)]
#[repr(u8)]
pub enum Value {
    /// `undefined`
    #[default]
    Undefined,
    /// `null`
    Null,
    /// `true` o `false`
    Bool(bool),
    /// Número entero de 32 bits.
    Int(i32),
    /// Número.
    Number(f64),
    /// Cadena.
    String(JsString),
    /// Símbolo.
    Symbol(Symbol),
    /// Entero de precisión arbitraria.
    BigInt(BigInt),
    /// Objeto, sea del tipo que sea.
    Object(Object),
    /// Marca interna: hueco de un array o variable sin inicializar. Ninguna función pública la devuelve.
    #[doc(hidden)]
    Empty,
}

const _: () = assert!(size_of::<Value>() == 16);

impl Clone for Value {
    // Escrita a mano para que se expanda dentro de la máquina virtual: copiar un número no debe costar una llamada.
    #[inline(always)]
    fn clone(&self) -> Value {
        match self {
            Value::Int(n) => Value::Int(*n),
            Value::Number(n) => Value::Number(*n),
            Value::Object(object) => Value::Object(object.clone()),
            Value::String(text) => Value::String(text.clone()),
            Value::Bool(b) => Value::Bool(*b),
            Value::Undefined => Value::Undefined,
            Value::Null => Value::Null,
            Value::Empty => Value::Empty,
            Value::Symbol(symbol) => Value::Symbol(symbol.clone()),
            Value::BigInt(n) => Value::BigInt(n.clone()),
        }
    }
}

impl Value {
    /// El número `n`, como entero si lo es.
    #[inline]
    pub fn number(n: f64) -> Value {
        let int = n as i32;
        // El cero negativo no es el entero cero.
        if f64::from(int) == n && (int != 0 || n.is_sign_positive()) { Value::Int(int) } else { Value::Number(n) }
    }

    /// Verdadero para la marca interna.
    #[inline]
    pub(crate) fn is_empty_marker(&self) -> bool {
        matches!(self, Value::Empty)
    }

    /// Verdadero si soltarlo tiene algún efecto: los demás son solo un número.
    #[inline(always)]
    pub(crate) fn is_heap(&self) -> bool {
        matches!(self, Value::String(_) | Value::Symbol(_) | Value::BigInt(_) | Value::Object(_))
    }

    /// Verdadero si es ese entero.
    #[inline(always)]
    pub(crate) fn is_int(&self, value: i16) -> bool {
        match self {
            Value::Int(n) => *n == i32::from(value),
            Value::Number(n) => *n == f64::from(value),
            _ => false,
        }
    }

    /// Verdadero si es `undefined`.
    #[inline]
    pub fn is_undefined(&self) -> bool {
        matches!(self, Value::Undefined)
    }

    /// Verdadero si es `null` o `undefined`.
    #[inline]
    pub fn is_nullish(&self) -> bool {
        matches!(self, Value::Undefined | Value::Null)
    }

    /// Verdadero si es un objeto, incluidas las funciones.
    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_))
    }

    /// Verdadero si es una función.
    pub fn is_callable(&self) -> bool {
        matches!(self, Value::Object(object) if object.is_callable())
    }

    /// El objeto, si lo es.
    pub fn as_object(&self) -> Option<&Object> {
        if let Value::Object(object) = self { Some(object) } else { None }
    }

    /// La función, si lo es.
    pub fn as_callable(&self) -> Option<&Object> {
        self.as_object().filter(|object| object.is_callable())
    }

    /// La cadena, si lo es.
    pub fn as_string(&self) -> Option<&JsString> {
        if let Value::String(text) = self { Some(text) } else { None }
    }

    /// El número, si lo es.
    #[inline]
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(f64::from(*n)),
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Lo que devuelve `typeof`.
    pub fn type_of(&self) -> &'static str {
        match self {
            Value::Undefined | Value::Empty => "undefined",
            Value::Null => "object",
            Value::Bool(_) => "boolean",
            Value::Int(_) | Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Symbol(_) => "symbol",
            Value::BigInt(_) => "bigint",
            Value::Object(object) if object.is_phantom() => "undefined",
            Value::Object(object) if object.is_callable() => "function",
            Value::Object(_) => "object",
        }
    }

    /// Verdadero si es `==` a `null`.
    #[inline]
    pub(crate) fn equals_nullish(&self) -> bool {
        self.is_nullish() || matches!(self, Value::Object(object) if object.is_phantom())
    }

    /// `ToBoolean`: si vale como cierto en una condición.
    #[inline]
    pub fn to_boolean(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Undefined | Value::Null | Value::Empty => false,
            Value::Int(n) => *n != 0,
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::String(text) => !text.is_empty(),
            Value::BigInt(n) => !n.is_zero(),
            Value::Symbol(_) => true,
            Value::Object(object) => !object.is_phantom(),
        }
    }

    /// `===`
    #[inline]
    pub fn strict_equals(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Object(a), Value::Object(b)) => a.ptr_eq(b),
            (Value::String(a), Value::String(b)) => a == b,
            _ => self.strict_equals_rare(other),
        }
    }

    fn strict_equals_rare(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Symbol(a), Value::Symbol(b)) => a == b,
            (Value::BigInt(a), Value::BigInt(b)) => a == b,
            _ => match (self.as_number(), other.as_number()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        }
    }

    /// `SameValueZero`: como `===`, pero `NaN` es igual a sí mismo. Es la igualdad de `Map` y de `includes`.
    pub fn same_value_zero(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) if a.is_nan() && b.is_nan() => true,
            _ => self.strict_equals(other),
        }
    }

    /// `Object.is`: además distingue `0` de `-0`.
    pub fn same_value(&self, other: &Value) -> bool {
        match (self.as_number(), other.as_number()) {
            (Some(a), Some(b)) => a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
            _ => self.strict_equals(other),
        }
    }
}

/// Muestra el valor como lo haría un depurador, sin ejecutar nada.
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Undefined => f.write_str("undefined"),
            Value::Null => f.write_str("null"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(n) => write!(f, "{n}"),
            Value::Number(n) if n.to_bits() == (-0.0_f64).to_bits() => f.write_str("-0"),
            Value::Number(n) => f.write_str(&crate::number::to_text(*n)),
            Value::String(text) => fmt::Debug::fmt(text, f),
            Value::Symbol(symbol) => fmt::Debug::fmt(symbol, f),
            Value::BigInt(n) => fmt::Debug::fmt(n, f),
            Value::Object(object) => fmt::Debug::fmt(object, f),
            Value::Empty => f.write_str("<vacío>"),
        }
    }
}

macro_rules! from {
    ($($from:ty => |$x:ident| $body:expr;)+) => {
        $(impl From<$from> for Value {
            #[inline]
            fn from($x: $from) -> Value {
                $body
            }
        })+
    };
}

from! {
    () => |_unit| Value::Undefined;
    bool => |b| Value::Bool(b);
    i32 => |n| Value::Int(n);
    u32 => |n| i32::try_from(n).map_or(Value::Number(f64::from(n)), Value::Int);
    f64 => |n| Value::number(n);
    // Las longitudes caben de sobra en los 53 bits exactos de un número.
    usize => |n| Value::number(n as f64);
    &str => |s| Value::String(JsString::new(s));
    String => |s| Value::String(JsString::new(&s));
    JsString => |s| Value::String(s);
    &JsString => |s| Value::String(s.clone());
    Symbol => |s| Value::Symbol(s);
    BigInt => |n| Value::BigInt(n);
    Object => |o| Value::Object(o);
    &Object => |o| Value::Object(o.clone());
    &Value => |v| v.clone();
}

/// `None` es `undefined`.
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(option: Option<T>) -> Value {
        option.map_or(Value::Undefined, Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_tres_igualdades() {
        let (nan, zero, minus) = (Value::Number(f64::NAN), Value::Int(0), Value::Number(-0.0));
        assert!(!nan.strict_equals(&nan) && nan.same_value_zero(&nan) && nan.same_value(&nan));
        assert!(zero.strict_equals(&minus) && zero.same_value_zero(&minus) && !zero.same_value(&minus));
        assert!(Value::Int(3).same_value(&Value::Number(3.0)));
        assert!(!Value::Int(1).strict_equals(&Value::Bool(true)));
        assert!(!Value::Undefined.strict_equals(&Value::Null));
        assert!(Value::from("a").strict_equals(&Value::from("a")));
    }

    #[test]
    fn los_enteros_se_normalizan_sin_perder_el_cero_negativo() {
        assert!(matches!(Value::number(5.0), Value::Int(5)));
        assert!(matches!(Value::number(-0.0), Value::Number(_)));
        assert!(matches!(Value::number(2_147_483_648.0), Value::Number(_)));
        assert!(matches!(Value::from(u32::MAX), Value::Number(_)));
    }
}
