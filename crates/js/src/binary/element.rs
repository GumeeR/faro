//! Los tipos de elemento de los arrays con tipo: cuánto ocupan y cómo se convierten.
//!
//! Entre un valor de JavaScript y los octetos hay un paso intermedio, los *bits*: el elemento tal como se guarda, en los octetos bajos de un
//! `u64`. Convertir en bits puede ejecutar JavaScript; guardarlos, no. Así cada método convierte primero y comprueba después si el
//! elemento sigue existiendo, que es el orden de la norma.
//!
//! Los octetos se guardan con el menos significativo delante, como en todos los procesadores en los que funciona un navegador.

use crate::number::to_int32;
use crate::realm::Intrinsics;
use crate::{BigInt, Context, JsResult, Object, Value};

macro_rules! element_types {
    ($($(#[$doc:meta])* $variant:ident $name:literal $size:literal $constructor:ident $prototype:ident,)+) => {
        /// Tipo de los elementos de un array con tipo.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum ElementType {
            $($(#[$doc])* $variant,)+
        }

        impl ElementType {
            /// Todos, en el orden en que V8 define sus constructores.
            pub const ALL: [ElementType; 12] = [$(ElementType::$variant),+];

            /// Nombre de la clase de sus arrays: `Uint8Array`…
            pub const fn array_name(self) -> &'static str {
                match self {
                    $(ElementType::$variant => $name,)+
                }
            }

            /// Octetos que ocupa cada uno.
            #[inline(always)]
            pub const fn size(self) -> usize {
                match self {
                    $(ElementType::$variant => $size,)+
                }
            }

            pub(crate) fn constructor(self, intrinsics: &Intrinsics) -> &Object {
                match self {
                    $(ElementType::$variant => &intrinsics.$constructor,)+
                }
            }

            pub(crate) fn prototype(self) -> fn(&Intrinsics) -> &Object {
                match self {
                    $(ElementType::$variant => |intrinsics| &intrinsics.$prototype,)+
                }
            }
        }
    };
}

element_types! {
    /// Entero de 8 bits sin signo.
    Uint8 "Uint8Array" 1 uint8_array uint8_array_prototype,
    /// Entero de 8 bits con signo.
    Int8 "Int8Array" 1 int8_array int8_array_prototype,
    /// Entero de 16 bits sin signo.
    Uint16 "Uint16Array" 2 uint16_array uint16_array_prototype,
    /// Entero de 16 bits con signo.
    Int16 "Int16Array" 2 int16_array int16_array_prototype,
    /// Entero de 32 bits sin signo.
    Uint32 "Uint32Array" 4 uint32_array uint32_array_prototype,
    /// Entero de 32 bits con signo.
    Int32 "Int32Array" 4 int32_array int32_array_prototype,
    /// `BigInt` de 64 bits sin signo.
    BigUint64 "BigUint64Array" 8 biguint64_array biguint64_array_prototype,
    /// `BigInt` de 64 bits con signo.
    BigInt64 "BigInt64Array" 8 bigint64_array bigint64_array_prototype,
    /// Entero de 8 bits sin signo que no da la vuelta: lo que se sale se queda en 0 o en 255. Es el de los píxeles de un `canvas`.
    Uint8Clamped "Uint8ClampedArray" 1 uint8_clamped_array uint8_clamped_array_prototype,
    /// Número de precisión simple.
    Float32 "Float32Array" 4 float32_array float32_array_prototype,
    /// Número de precisión doble.
    Float64 "Float64Array" 8 float64_array float64_array_prototype,
    /// Número de media precisión.
    Float16 "Float16Array" 2 float16_array float16_array_prototype,
}

/// Un elemento recién leído, todavía sin ser un [`Value`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Element {
    Int(i32),
    Number(f64),
    Signed(i64),
    Unsigned(u64),
}

impl From<Element> for Value {
    #[inline]
    fn from(element: Element) -> Value {
        match element {
            Element::Int(n) => Value::Int(n),
            Element::Number(n) => Value::Number(n),
            Element::Signed(n) => Value::BigInt(BigInt::from(n)),
            Element::Unsigned(n) => Value::BigInt(BigInt::from(n)),
        }
    }
}

/// Los `N` octetos que hay a partir de `at`.
#[inline(always)]
fn chunk<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk().copied()
}

/// Cambia los `N` octetos que hay a partir de `at`. Falso si no están.
#[inline(always)]
fn put<const N: usize>(bytes: &mut [u8], at: usize, value: [u8; N]) -> bool {
    match bytes.get_mut(at..).and_then(<[u8]>::first_chunk_mut) {
        Some(place) => {
            *place = value;
            true
        }
        None => false,
    }
}

/// `ToUint8Clamp`: con los empates al par, y `NaN` como 0.
#[inline]
fn clamp(n: f64) -> u8 {
    // La conversión de Rust ya satura y ya convierte `NaN` en 0.
    n.round_ties_even() as u8
}

impl ElementType {
    /// Nombre del tipo, sin `Array`.
    pub(crate) fn name(self) -> &'static str {
        self.array_name().trim_end_matches("Array")
    }

    /// Verdadero si sus elementos son `BigInt`.
    #[inline]
    pub const fn is_bigint(self) -> bool {
        matches!(self, ElementType::BigInt64 | ElementType::BigUint64)
    }

    /// Verdadero si son números con parte decimal.
    pub const fn is_float(self) -> bool {
        matches!(self, ElementType::Float16 | ElementType::Float32 | ElementType::Float64)
    }

    /// Lee el elemento que empieza en el octeto `at`.
    #[inline(always)]
    pub(crate) fn load(self, bytes: &[u8], at: usize) -> Option<Element> {
        Some(match self {
            ElementType::Uint8 | ElementType::Uint8Clamped => Element::Int(i32::from(*bytes.get(at)?)),
            ElementType::Int8 => Element::Int(i32::from(*bytes.get(at)? as i8)),
            ElementType::Uint16 => Element::Int(i32::from(u16::from_le_bytes(chunk(bytes, at)?))),
            ElementType::Int16 => Element::Int(i32::from(i16::from_le_bytes(chunk(bytes, at)?))),
            ElementType::Uint32 => {
                let n = u32::from_le_bytes(chunk(bytes, at)?);
                i32::try_from(n).map_or(Element::Number(f64::from(n)), Element::Int)
            }
            ElementType::Int32 => Element::Int(i32::from_le_bytes(chunk(bytes, at)?)),
            ElementType::Float32 => Element::Number(f64::from(f32::from_le_bytes(chunk(bytes, at)?))),
            ElementType::Float64 => Element::Number(f64::from_le_bytes(chunk(bytes, at)?)),
            ElementType::Float16 => Element::Number(from_half(u16::from_le_bytes(chunk(bytes, at)?))),
            ElementType::BigInt64 => Element::Signed(i64::from_le_bytes(chunk(bytes, at)?)),
            ElementType::BigUint64 => Element::Unsigned(u64::from_le_bytes(chunk(bytes, at)?)),
        })
    }

    /// El valor que representan unos bits.
    pub(crate) fn decode(self, bits: u64) -> Value {
        self.load(&bits.to_le_bytes(), 0).map_or(Value::Undefined, Value::from)
    }

    /// Los bits del elemento que empieza en el octeto `at`.
    pub(crate) fn load_bits(self, bytes: &[u8], at: usize) -> Option<u64> {
        let mut bits = [0; 8];
        bits[..self.size()].copy_from_slice(bytes.get(at..at + self.size())?);
        Some(u64::from_le_bytes(bits))
    }

    /// Guarda unos bits a partir del octeto `at`. Falso si no caben.
    #[inline(always)]
    pub(crate) fn store_bits(self, bytes: &mut [u8], at: usize, bits: u64) -> bool {
        match self.size() {
            1 => put(bytes, at, (bits as u8).to_le_bytes()),
            2 => put(bytes, at, (bits as u16).to_le_bytes()),
            4 => put(bytes, at, (bits as u32).to_le_bytes()),
            _ => put(bytes, at, bits.to_le_bytes()),
        }
    }

    /// Los bits de un número. En los tipos `BigInt` no significa nada.
    #[inline]
    pub(crate) fn encode_number(self, n: f64) -> u64 {
        match self {
            ElementType::Uint8 | ElementType::Int8 => u64::from(to_int32(n) as u8),
            ElementType::Uint8Clamped => u64::from(clamp(n)),
            ElementType::Uint16 | ElementType::Int16 => u64::from(to_int32(n) as u16),
            ElementType::Uint32 | ElementType::Int32 => u64::from(to_int32(n) as u32),
            ElementType::Float16 => u64::from(to_half(n)),
            ElementType::Float32 => u64::from((n as f32).to_bits()),
            ElementType::Float64 | ElementType::BigInt64 | ElementType::BigUint64 => n.to_bits(),
        }
    }

    /// Igual, para un entero.
    #[inline]
    pub(crate) fn encode_int(self, n: i32) -> u64 {
        match self {
            ElementType::Uint8 | ElementType::Int8 => u64::from(n as u8),
            ElementType::Uint8Clamped => n.clamp(0, 255) as u64,
            ElementType::Uint16 | ElementType::Int16 => u64::from(n as u16),
            ElementType::Uint32 | ElementType::Int32 => u64::from(n as u32),
            _ => self.encode_number(f64::from(n)),
        }
    }

    /// Los bits de un valor que ya es de la clase que toca, sin ejecutar nada.
    #[inline]
    pub(crate) fn encode_plain(self, value: &Value) -> Option<u64> {
        match value {
            Value::Int(n) if !self.is_bigint() => Some(self.encode_int(*n)),
            Value::Number(n) if !self.is_bigint() => Some(self.encode_number(*n)),
            Value::BigInt(n) if self.is_bigint() => Some(n.to_u64_wrapping()),
            _ => None,
        }
    }

    /// Los bits de un valor cualquiera, que se convierte en número o en `BigInt`.
    ///
    /// # Errors
    ///
    /// Los de esa conversión.
    pub(crate) fn encode(self, ctx: &mut Context, value: &Value) -> JsResult<u64> {
        match self.encode_plain(value) {
            Some(bits) => Ok(bits),
            None if self.is_bigint() => Ok(value.to_bigint(ctx)?.to_u64_wrapping()),
            None => Ok(self.encode_number(value.to_number(ctx)?)),
        }
    }

    /// Los bits de un elemento que se ha leído de un array de otro tipo.
    #[inline]
    fn encode_element(self, element: Element) -> u64 {
        match element {
            Element::Int(n) => self.encode_int(n),
            Element::Number(n) => self.encode_number(n),
            Element::Signed(n) => n as u64,
            Element::Unsigned(n) => n,
        }
    }

    /// Llena un trozo con el mismo elemento.
    pub(crate) fn fill(self, bytes: &mut [u8], bits: u64) {
        fn repeat<const N: usize>(bytes: &mut [u8], value: [u8; N]) {
            bytes.as_chunks_mut().0.fill(value);
        }
        match self.size() {
            1 => bytes.fill(bits as u8),
            2 => repeat(bytes, (bits as u16).to_le_bytes()),
            4 => repeat(bytes, (bits as u32).to_le_bytes()),
            _ => repeat(bytes, bits.to_le_bytes()),
        }
    }

    /// Verdadero si convertir un elemento de `source` en uno de este tipo no cambia sus octetos.
    pub(crate) fn has_same_bytes(self, source: ElementType) -> bool {
        self == source
            || (self.size() == source.size()
                && !self.is_float()
                && !source.is_float()
                // Un entero con signo sí puede tener que recortarse.
                && (self != ElementType::Uint8Clamped || source != ElementType::Int8))
    }

    /// Copia todos los elementos de `source`, que son de otro tipo. Los dos trozos tienen los mismos.
    pub(crate) fn convert_from(self, target: &mut [u8], source_type: ElementType, source: &[u8]) {
        if self.has_same_bytes(source_type) {
            target.copy_from_slice(source);
            return;
        }
        let places = target.chunks_exact_mut(self.size());
        for (place, item) in places.zip(source.chunks_exact(source_type.size())) {
            if let Some(element) = source_type.load(item, 0) {
                self.store_bits(place, 0, self.encode_element(element));
            }
        }
    }

    /// Un número que ordena como el elemento: con los negativos delante, `-0` antes que `0` y `NaN` al final.
    pub(crate) fn sort_key(self, bits: u64) -> u64 {
        let sign = 1 << (self.size() * 8 - 1);
        match self {
            ElementType::Int8 | ElementType::Int16 | ElementType::Int32 | ElementType::BigInt64 => bits ^ sign,
            _ if !self.is_float() => bits,
            // Un `NaN` puede tener signo, y cualquiera es el mismo.
            _ if matches!(self.load(&bits.to_le_bytes(), 0), Some(Element::Number(n)) if n.is_nan()) => {
                self.encode_number(f64::NAN) | sign
            }
            _ if bits & sign != 0 => !bits & (sign | (sign - 1)),
            _ => bits | sign,
        }
    }

    /// Los bits que dieron un número con [`sort_key`](Self::sort_key).
    pub(crate) fn bits_of_key(self, key: u64) -> u64 {
        let sign = 1 << (self.size() * 8 - 1);
        match self {
            ElementType::Int8 | ElementType::Int16 | ElementType::Int32 | ElementType::BigInt64 => key ^ sign,
            _ if !self.is_float() => key,
            _ if key & sign != 0 => key ^ sign,
            _ => !key & (sign | (sign - 1)),
        }
    }
}

/// El número de media precisión más cercano, con los empates al par.
pub(crate) fn to_half(n: f64) -> u16 {
    let sign = (n.to_bits() >> 48) as u16 & 0x8000;
    let magnitude = n.abs();
    if n.is_nan() {
        return 0x7e00;
    }
    // El mayor finito es 65504, y a partir de 65520 se redondea a infinito.
    if magnitude >= 65520.0 {
        return sign | 0x7c00;
    }
    // Por debajo de 2⁻¹⁴ ya no hay más precisión que la del menor paso, 2⁻²⁴.
    let exponent = ((magnitude.to_bits() >> 52) as i32 - 1023).max(-14);
    let steps = (magnitude * 2.0_f64.powi(10 - exponent)).round_ties_even() as u16;
    // Los pasos llevan su propio 1 inicial, que se suma al exponente. Si al redondear dan una vuelta, también.
    sign | (((exponent + 14) as u16) << 10).wrapping_add(steps)
}

/// El valor de un número de media precisión.
pub(crate) fn from_half(bits: u16) -> f64 {
    let (exponent, fraction) = (i32::from(bits >> 10 & 0x1f), f64::from(bits & 0x3ff));
    let magnitude = match exponent {
        0 => fraction * 2.0_f64.powi(-24),
        0x1f if fraction == 0.0 => f64::INFINITY,
        0x1f => return f64::NAN,
        _ => (1024.0 + fraction) * 2.0_f64.powi(exponent - 25),
    };
    if bits & 0x8000 == 0 { magnitude } else { -magnitude }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_media_precision_va_y_vuelve() {
        for bits in 0..=u16::MAX {
            let n = from_half(bits);
            if n.is_nan() {
                assert_eq!(to_half(n), 0x7e00);
                continue;
            }
            assert_eq!(to_half(n), bits, "{n}");
            // Justo en medio de dos gana el par, y a cada lado el que está más cerca.
            if bits & 0x7fff < 0x7bff && bits & 0x8000 == 0 {
                let middle = (n + from_half(bits + 1)) / 2.0;
                assert_eq!(to_half(middle), bits + (bits & 1), "{middle}");
                assert_eq!(to_half(middle.next_down()), bits, "{middle}");
                assert_eq!(to_half(middle.next_up()), bits + 1, "{middle}");
            }
        }
        assert_eq!((to_half(65519.99), to_half(65520.0), to_half(-1e300)), (0x7bff, 0x7c00, 0xfc00));
        assert_eq!((to_half(f64::MIN_POSITIVE), to_half(-0.0)), (0, 0x8000));
    }

    #[test]
    fn la_clave_ordena_como_los_numeros() {
        let floats = [f64::NEG_INFINITY, -65504.0, -1.5, -0.0, 0.0, 6e-8, 1.0, 1.5, 65504.0, f64::INFINITY, f64::NAN];
        for element in ElementType::ALL {
            let bits: Vec<u64> = match element {
                _ if element.is_float() => floats.iter().map(|n| element.encode_number(*n)).collect(),
                ElementType::Int8 | ElementType::Int16 | ElementType::Int32 | ElementType::BigInt64 => {
                    let mask = u64::MAX >> (64 - element.size() * 8);
                    [-128_i64, -1, 0, 1, 127].iter().map(|n| *n as u64 & mask).collect()
                }
                _ => vec![0, 1, 127, 128, 255],
            };
            let keys: Vec<u64> = bits.iter().map(|bits| element.sort_key(*bits)).collect();
            assert!(keys.is_sorted_by(|a, b| a < b), "{element:?}: {keys:x?}");
            assert!(keys.iter().zip(&bits).all(|(key, bits)| element.bits_of_key(*key) == *bits), "{element:?}");
        }
        let negative_nan = (-f64::NAN).to_bits() | 1 << 63;
        assert!(ElementType::Float64.sort_key(negative_nan) > ElementType::Float64.sort_key(f64::INFINITY.to_bits()));
    }
}
