//! Enteros de precisión arbitraria, el tipo `bigint` de JavaScript.
//!
//! Se guardan con signo y magnitud. Las operaciones de bits se definen sobre el complemento a dos con infinitas cifras a
//! la izquierda, así que los negativos se traducen al entrar y al salir con la identidad `-x = !(x - 1)`.

pub(crate) mod mag;
mod transform;

use std::cmp::Ordering;
use std::fmt;
use std::rc::Rc;

use mag::Mag;

use crate::JsString;
use crate::memory::Reservation;

/// Entero de precisión arbitraria. Clonarlo solo aumenta un contador.
#[derive(Clone)]
pub struct BigInt(Rc<Inner>);

struct Inner {
    /// El cero nunca es negativo.
    negative: bool,
    mag: Mag,
    _memory: Reservation,
}

/// Por qué no se ha podido hacer una operación. Todas son un `RangeError` en JavaScript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BigIntError {
    /// División o resto entre cero.
    DivisionByZero,
    /// El resultado pasaría de [`BigInt::MAX_BITS`].
    TooBig,
    /// Exponente negativo.
    NegativeExponent,
}

impl fmt::Display for BigIntError {
    /// Con el texto de V8.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BigIntError::DivisionByZero => "Division by zero",
            BigIntError::TooBig => "Maximum BigInt size exceeded",
            BigIntError::NegativeExponent => "Exponent must be positive",
        })
    }
}

impl std::error::Error for BigIntError {}

type Result<T> = std::result::Result<T, BigIntError>;

impl BigInt {
    /// Tamaño máximo en bits. V8 llega a 2³⁰; aquí el tope es menor porque una sola operación no se puede interrumpir, y
    /// con números así de grandes ya tarda segundos.
    pub const MAX_BITS: usize = 1 << 24;

    fn from_mag(negative: bool, mag: Mag) -> BigInt {
        let memory = Reservation::new(size_of::<Inner>() + mag.capacity() * 8);
        BigInt(Rc::new(Inner { negative: negative && !mag.is_empty(), mag, _memory: memory }))
    }

    fn checked(negative: bool, mag: Mag) -> Result<BigInt> {
        if mag::bit_len(&mag) > Self::MAX_BITS {
            return Err(BigIntError::TooBig);
        }
        Ok(BigInt::from_mag(negative, mag))
    }

    /// El cero.
    pub fn zero() -> BigInt {
        BigInt::from_mag(false, Vec::new())
    }

    /// El entero de valor exactamente igual a `n`, o `None` si `n` no es entero.
    pub fn from_f64(n: f64) -> Option<BigInt> {
        if !n.is_finite() || n.trunc() != n {
            return None;
        }
        let (mantissa, exponent) = decompose(n.abs());
        let mag = if exponent >= 0 {
            mag::shl(&[mantissa], exponent as usize)
        } else {
            mag::shr(&[mantissa], exponent.unsigned_abs() as usize)
        };
        Some(BigInt::from_mag(n < 0.0, mag::trim(mag)))
    }

    /// Lee las cifras de un literal o de un texto, sin signo ni prefijo. `None` si hay algo que no es una cifra o si no
    /// hay ninguna.
    pub fn parse(digits: &str, radix: u32) -> Option<BigInt> {
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return None;
        }
        Some(BigInt::from_mag(false, mag::parse(digits.as_bytes(), radix)))
    }

    /// `StringToBigInt`: admite espacio alrededor, signo si es decimal y los prefijos `0x`, `0o` y `0b`.
    pub fn from_js_string(text: &JsString) -> Option<BigInt> {
        let view = text.view().trim(true, true);
        if view.is_empty() {
            return Some(BigInt::zero());
        }
        let text = view.as_ascii()?;
        for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
            if let Some(digits) = text.strip_prefix(prefix) {
                return BigInt::parse(digits, radix);
            }
        }
        match text.strip_prefix('-') {
            Some(digits) => BigInt::parse(digits, 10).map(|n| n.negate()),
            None => BigInt::parse(text.strip_prefix('+').unwrap_or(&text), 10),
        }
    }

    /// Verdadero si es cero.
    pub fn is_zero(&self) -> bool {
        self.0.mag.is_empty()
    }

    /// Verdadero si es menor que cero.
    pub fn is_negative(&self) -> bool {
        self.0.negative
    }

    /// El real más cercano, con los empates hacia el par.
    pub fn to_f64(&self) -> f64 {
        let n = mag::to_f64(&self.0.mag);
        if self.0.negative { -n } else { n }
    }

    /// Los 64 bits de menor peso en complemento a dos: lo que guarda un `BigUint64Array`.
    pub fn to_u64_wrapping(&self) -> u64 {
        let low = self.0.mag.first().copied().unwrap_or(0);
        if self.0.negative { low.wrapping_neg() } else { low }
    }

    /// Texto en la base pedida, de 2 a 36.
    pub fn to_string_radix(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".to_owned();
        }
        let digits = mag::to_digits(&self.0.mag, radix);
        if self.0.negative { format!("-{digits}") } else { digits }
    }

    /// `-self`
    pub fn negate(&self) -> BigInt {
        BigInt::from_mag(!self.0.negative, self.0.mag.clone())
    }

    /// `self + other`
    pub fn add(&self, other: &BigInt) -> Result<BigInt> {
        self.add_signed(other, other.0.negative)
    }

    /// `self - other`
    pub fn sub(&self, other: &BigInt) -> Result<BigInt> {
        self.add_signed(other, !other.0.negative)
    }

    fn add_signed(&self, other: &BigInt, negative: bool) -> Result<BigInt> {
        let (a, b) = (&self.0.mag, &other.0.mag);
        if self.0.negative == negative {
            return BigInt::checked(negative, mag::add(a, b));
        }
        Ok(match mag::cmp(a, b) {
            Ordering::Less => BigInt::from_mag(negative, mag::sub(b, a)),
            _ => BigInt::from_mag(self.0.negative, mag::sub(a, b)),
        })
    }

    /// `self * other`
    pub fn mul(&self, other: &BigInt) -> Result<BigInt> {
        let (a, b) = (&self.0.mag, &other.0.mag);
        if mag::bit_len(a) + mag::bit_len(b) > Self::MAX_BITS + 1 {
            return Err(BigIntError::TooBig);
        }
        BigInt::checked(self.0.negative != other.0.negative, mag::mul(a, b))
    }

    /// Cociente truncado hacia cero y resto con el signo de `self`.
    pub fn div_rem(&self, other: &BigInt) -> Result<(BigInt, BigInt)> {
        if other.is_zero() {
            return Err(BigIntError::DivisionByZero);
        }
        let (quotient, rem) = mag::div_rem(&self.0.mag, &other.0.mag);
        Ok((BigInt::from_mag(self.0.negative != other.0.negative, quotient), BigInt::from_mag(self.0.negative, rem)))
    }

    /// `self ** exponent`
    pub fn pow(&self, exponent: &BigInt) -> Result<BigInt> {
        if exponent.0.negative {
            return Err(BigIntError::NegativeExponent);
        }
        let odd = exponent.0.mag.first().is_some_and(|d| d & 1 == 1);
        match self.0.mag[..] {
            _ if exponent.is_zero() => return Ok(BigInt::from(1)),
            [] => return Ok(BigInt::zero()),
            [1] => return Ok(BigInt::from_mag(self.0.negative && odd, vec![1])),
            _ => {}
        }
        let &[exponent] = &exponent.0.mag[..] else { return Err(BigIntError::TooBig) };
        // `|self| >= 2^(bits - 1)`, así que esto acota por debajo el tamaño del resultado antes de calcularlo.
        let least = (mag::bit_len(&self.0.mag) as u64 - 1).saturating_mul(exponent);
        if least >= Self::MAX_BITS as u64 {
            return Err(BigIntError::TooBig);
        }
        BigInt::checked(self.0.negative && odd, mag::pow(&self.0.mag, exponent))
    }

    /// `self << bits`; con `bits` negativo desplaza a la derecha, redondeando hacia menos infinito.
    pub fn shl(&self, bits: &BigInt) -> Result<BigInt> {
        self.shift(bits, bits.0.negative)
    }

    /// `self >> bits`
    pub fn shr(&self, bits: &BigInt) -> Result<BigInt> {
        self.shift(bits, !bits.0.negative)
    }

    fn shift(&self, bits: &BigInt, right: bool) -> Result<BigInt> {
        if self.is_zero() || bits.is_zero() {
            return Ok(self.clone());
        }
        let amount = match bits.0.mag[..] {
            [n] if n <= Self::MAX_BITS as u64 => n as usize,
            _ if right => Self::MAX_BITS,
            _ => return Err(BigIntError::TooBig),
        };
        if !right {
            if mag::bit_len(&self.0.mag) + amount > Self::MAX_BITS {
                return Err(BigIntError::TooBig);
            }
            return Ok(BigInt::from_mag(self.0.negative, mag::shl(&self.0.mag, amount)));
        }
        if !self.0.negative {
            return Ok(BigInt::from_mag(false, mag::shr(&self.0.mag, amount)));
        }
        // -x >> n = !((x - 1) >> n) = -(((x - 1) >> n) + 1)
        let shifted = mag::shr(&mag::sub(&self.0.mag, &[1]), amount);
        Ok(BigInt::from_mag(true, mag::add(&shifted, &[1])))
    }

    /// `~self`, que es `-self - 1`.
    pub fn not(&self) -> Result<BigInt> {
        if self.0.negative {
            Ok(BigInt::from_mag(false, mag::sub(&self.0.mag, &[1])))
        } else {
            BigInt::checked(true, mag::add(&self.0.mag, &[1]))
        }
    }

    /// Cifras en complemento a dos: las de `|x|` si es positivo y las de `!(|x| - 1)` si es negativo. A partir de la
    /// longitud de la lista, todas valen lo que devuelve la segunda parte.
    fn twos_complement(&self) -> (Mag, u64) {
        if self.0.negative {
            (mag::sub(&self.0.mag, &[1]).into_iter().map(|d| !d).collect(), u64::MAX)
        } else {
            (self.0.mag.clone(), 0)
        }
    }

    fn from_twos_complement(mut digits: Mag, fill: u64) -> Result<BigInt> {
        if fill == 0 {
            return Ok(BigInt::from_mag(false, mag::trim(digits)));
        }
        for d in &mut digits {
            *d = !*d;
        }
        BigInt::checked(true, mag::add(&mag::trim(digits), &[1]))
    }

    fn bitwise(&self, other: &BigInt, op: impl Fn(u64, u64) -> u64) -> Result<BigInt> {
        let ((a, fill_a), (b, fill_b)) = (self.twos_complement(), other.twos_complement());
        let digit = |v: &Mag, i: usize, fill: u64| v.get(i).copied().unwrap_or(fill);
        let digits = (0..a.len().max(b.len())).map(|i| op(digit(&a, i, fill_a), digit(&b, i, fill_b))).collect();
        BigInt::from_twos_complement(digits, op(fill_a, fill_b))
    }

    /// `self & other`
    pub fn and(&self, other: &BigInt) -> Result<BigInt> {
        self.bitwise(other, |a, b| a & b)
    }

    /// `self | other`
    pub fn or(&self, other: &BigInt) -> Result<BigInt> {
        self.bitwise(other, |a, b| a | b)
    }

    /// `self ^ other`
    pub fn xor(&self, other: &BigInt) -> Result<BigInt> {
        self.bitwise(other, |a, b| a ^ b)
    }

    /// `BigInt.asUintN`: el resto de dividir entre `2^bits`, siempre positivo.
    pub fn as_uint_n(&self, bits: u64) -> Result<BigInt> {
        if !self.0.negative && mag::bit_len(&self.0.mag) as u64 <= bits {
            return Ok(self.clone());
        }
        if bits > Self::MAX_BITS as u64 {
            return Err(BigIntError::TooBig);
        }
        let bits = bits as usize;
        let (mut digits, fill) = self.twos_complement();
        digits.resize(bits.div_ceil(64), fill);
        if !bits.is_multiple_of(64)
            && let Some(top) = digits.last_mut()
        {
            *top &= (1 << (bits % 64)) - 1;
        }
        Ok(BigInt::from_mag(false, mag::trim(digits)))
    }

    /// `BigInt.asIntN`: igual, pero interpretando el bit más alto como signo.
    pub fn as_int_n(&self, bits: u64) -> Result<BigInt> {
        if bits == 0 {
            return Ok(BigInt::zero());
        }
        // Con un bit de margen para el signo no hay nada que recortar.
        if (mag::bit_len(&self.0.mag) as u64) < bits {
            return Ok(self.clone());
        }
        let low = self.as_uint_n(bits)?;
        if (mag::bit_len(&low.0.mag) as u64) < bits {
            return Ok(low);
        }
        low.sub(&BigInt::from_mag(false, mag::shl(&[1], bits as usize)))
    }

    /// Compara con un número. `None` si es `NaN`.
    pub fn partial_cmp_f64(&self, n: f64) -> Option<Ordering> {
        if n.is_nan() {
            return None;
        }
        if n.is_infinite() {
            return Some(if n > 0.0 { Ordering::Less } else { Ordering::Greater });
        }
        let whole = BigInt::from_f64(n.trunc())?;
        Some(self.cmp(&whole).then_with(|| n.trunc().total_cmp(&n)))
    }
}

/// Mantisa entera y exponente de un real finito y no negativo: `n = mantisa · 2^exponente`.
pub(crate) fn decompose(n: f64) -> (u64, i32) {
    let bits = n.to_bits();
    let (fraction, exponent) = (bits & ((1 << 52) - 1), (bits >> 52 & 0x7ff) as i32);
    if exponent == 0 { (fraction, -1074) } else { (fraction | 1 << 52, exponent - 1075) }
}

impl From<i64> for BigInt {
    fn from(n: i64) -> BigInt {
        BigInt::from_mag(n < 0, mag::trim(vec![n.unsigned_abs()]))
    }
}

impl From<u64> for BigInt {
    fn from(n: u64) -> BigInt {
        BigInt::from_mag(false, mag::trim(vec![n]))
    }
}

impl From<i32> for BigInt {
    fn from(n: i32) -> BigInt {
        BigInt::from(i64::from(n))
    }
}

impl PartialEq for BigInt {
    fn eq(&self, other: &BigInt) -> bool {
        self.0.negative == other.0.negative && self.0.mag == other.0.mag
    }
}

impl Eq for BigInt {}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &BigInt) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &BigInt) -> Ordering {
        match (self.0.negative, other.0.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => mag::cmp(&self.0.mag, &other.0.mag),
            (true, true) => mag::cmp(&other.0.mag, &self.0.mag),
        }
    }
}

impl std::hash::Hash for BigInt {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.negative.hash(state);
        self.0.mag.hash(state);
    }
}

impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_radix(10))
    }
}

impl fmt::Debug for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn big(text: &str) -> BigInt {
        BigInt::from_js_string(&JsString::new(text)).unwrap_or_else(|| panic!("no es un entero: {text}"))
    }

    #[test]
    fn coincide_con_i128_en_numeros_pequenos() {
        let mut state = 99_u64;
        let mut next = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let n = (state >> 8) as i64;
            i128::from(if state.is_multiple_of(3) { n % 1000 } else { n })
        };
        let from = |n: i128| big(&n.to_string());
        for _ in 0..3000 {
            let (x, y) = (next(), next());
            let (a, b) = (from(x), from(y));
            assert_eq!(a.add(&b).unwrap(), from(x + y));
            assert_eq!(a.sub(&b).unwrap(), from(x - y));
            assert_eq!(a.mul(&b).unwrap(), from(x * y));
            assert_eq!(a.and(&b).unwrap(), from(x & y), "{x} & {y}");
            assert_eq!(a.or(&b).unwrap(), from(x | y), "{x} | {y}");
            assert_eq!(a.xor(&b).unwrap(), from(x ^ y), "{x} ^ {y}");
            assert_eq!(a.not().unwrap(), from(!x));
            assert_eq!(a.cmp(&b), x.cmp(&y));
            if y != 0 {
                let (q, r) = a.div_rem(&b).unwrap();
                assert_eq!((q, r), (from(x / y), from(x % y)));
            }
            let n = (y.unsigned_abs() % 90) as u32;
            assert_eq!(a.shr(&BigInt::from(n as i32)).unwrap(), from(x >> n), "{x} >> {n}");
            assert_eq!(a.shl(&BigInt::from(n as i32 % 60)).unwrap(), from(x << (n % 60)));
            assert_eq!(a.as_int_n(64).unwrap(), from(i128::from(x as i64)));
            assert_eq!(a.as_uint_n(32).unwrap(), from(i128::from(x as u32)));
            assert_eq!(a.as_int_n(7).unwrap(), from((x << 121) >> 121));
            assert_eq!(a.to_u64_wrapping(), x as u64);
        }
    }

    #[test]
    fn rechaza_lo_que_no_cabe_sin_calcularlo() {
        let two = BigInt::from(2);
        assert_eq!(two.pow(&big("100000000000000000000")), Err(BigIntError::TooBig));
        assert_eq!(two.pow(&BigInt::from(1 << 30)), Err(BigIntError::TooBig));
        assert_eq!(two.shl(&BigInt::from(1 << 30)), Err(BigIntError::TooBig));
        assert_eq!(two.shr(&BigInt::from(1 << 30)).unwrap(), BigInt::zero());
        assert_eq!(BigInt::from(-1).pow(&big("100000000000000000001")).unwrap(), BigInt::from(-1));
        assert_eq!(BigInt::from(-2).shr(&big("99999999999999999999999")).unwrap(), BigInt::from(-1));
        assert_eq!(two.div_rem(&BigInt::zero()), Err(BigIntError::DivisionByZero));
        assert_eq!(two.pow(&BigInt::from(-1)), Err(BigIntError::NegativeExponent));
    }

    #[test]
    fn conversion_exacta_desde_numeros() {
        assert_eq!(BigInt::from_f64(1e21).unwrap().to_string(), "1000000000000000000000");
        assert_eq!(BigInt::from_f64(-1e23).unwrap().to_string(), "-99999999999999991611392");
        assert_eq!(BigInt::from_f64(-0.0).unwrap(), BigInt::zero());
        assert!(BigInt::from_f64(1.5).is_none() && BigInt::from_f64(f64::NAN).is_none());
        assert_eq!(BigInt::from_f64(f64::MAX).unwrap().to_f64(), f64::MAX);
    }

    #[test]
    fn compara_con_numeros() {
        let n = big("9007199254740993");
        assert_eq!(n.partial_cmp_f64(9_007_199_254_740_992.0), Some(Ordering::Greater));
        assert_eq!(BigInt::from(1).partial_cmp_f64(1.5), Some(Ordering::Less));
        assert_eq!(BigInt::from(-1).partial_cmp_f64(-1.5), Some(Ordering::Greater));
        assert_eq!(BigInt::zero().partial_cmp_f64(-0.0), Some(Ordering::Equal));
        assert_eq!(BigInt::zero().partial_cmp_f64(f64::NAN), None);
        assert_eq!(BigInt::zero().partial_cmp_f64(f64::INFINITY), Some(Ordering::Less));
    }

    #[test]
    fn textos() {
        assert_eq!(big(" 0xfF \n"), BigInt::from(255));
        assert_eq!(big("-12"), BigInt::from(-12));
        assert_eq!(big("0b101").to_string(), "5");
        assert_eq!(big("+007").to_string(), "7");
        assert_eq!(big(""), BigInt::zero());
        for bad in ["-0x1", "+0b101", "1n", "1.0", "0x", "--1", "1 2", "é"] {
            assert!(BigInt::from_js_string(&JsString::new(bad)).is_none(), "{bad:?}");
        }
        assert_eq!(BigInt::from(-255).to_string_radix(16), "-ff");
    }
}
