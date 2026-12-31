//! Un número decimal exacto: lo que se redondea y se escribe.
//!
//! JavaScript puede pedir que se escriba un `number`, un `bigint` o una cadena con cientos de cifras, y ninguna se puede perder. De un
//! `f64` se toman las cifras más cortas que lo identifican, que son las que enseña `String(x)`: por eso 1,005 redondea a 1,01 aunque
//! el `f64` más cercano quede un poco por debajo.

use super::options::RoundingMode;
use std::cmp::Ordering;
use std::fmt;
use std::io::Write;

/// Un número decimal con signo, infinito o `NaN`.
///
/// ```
/// use faro_intl::Decimal;
/// assert_eq!(Decimal::from(0.1).to_string(), "0.1");
/// assert_eq!(Decimal::parse(" 0x10 ").to_string(), "16");
/// assert_eq!(Decimal::parse("123456789012345678901234567890.5").to_string(), "123456789012345678901234567890.5");
/// assert!(Decimal::parse("doce").is_nan());
/// ```
#[derive(Debug, Clone)]
pub struct Decimal {
    kind: Kind,
    negative: bool,
    /// Cifras de 0 a 9, de la más significativa a la menos, sin ceros en los extremos. Vacío: cero.
    digits: Vec<u8>,
    /// La potencia de diez de la última cifra.
    exponent: i32,
    /// Si es un entero de 64 bits que no viene de un `number`. ICU los guarda como enteros y los compara de otra manera.
    is_int64: bool,
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Decimal) -> bool {
        (self.kind, self.negative, self.exponent) == (other.kind, other.negative, other.exponent)
            && self.digits == other.digits
    }
}

impl Eq for Decimal {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Finite,
    Infinite,
    Nan,
}

/// Escribe en un búfer y dice cuánto ha ocupado.
fn write_into(buffer: &mut [u8], text: fmt::Arguments) -> usize {
    let size = buffer.len();
    let mut rest = buffer;
    let written = rest.write_fmt(text);
    debug_assert!(written.is_ok(), "un f64 en notación científica cabe en 32 bytes");
    size - rest.len()
}

impl From<f64> for Decimal {
    fn from(value: f64) -> Decimal {
        let kind = match value {
            v if v.is_nan() => Kind::Nan,
            v if v.is_infinite() => Kind::Infinite,
            _ => Kind::Finite,
        };
        let mut out = Decimal {
            kind,
            negative: value.is_sign_negative() && !value.is_nan(),
            digits: Vec::new(),
            exponent: 0,
            is_int64: false,
        };
        if kind == Kind::Finite && value != 0.0 {
            // `{:e}` da las cifras más cortas que identifican el número: como mucho diecisiete.
            let mut buffer = [0u8; 32];
            let length = write_into(&mut buffer, format_args!("{:e}", value.abs()));
            out.read_plain(&buffer[..length]);
            // Si hay dos igual de cortas e igual de cerca, Rust y JavaScript no eligen la misma. Solo puede
            // pasar si hacen falta casi todas.
            if let places @ 15.. = out.digits.len() - 1 {
                let length = write_into(&mut buffer, format_args!("{:.places$e}", value.abs()));
                let even = std::str::from_utf8(&buffer[..length]).unwrap_or("");
                if even.parse() == Ok(value.abs()) {
                    out.digits.clear();
                    out.read_plain(even.as_bytes());
                }
            }
        }
        out
    }
}

impl Decimal {
    /// `NaN`.
    pub fn nan() -> Decimal {
        Decimal { kind: Kind::Nan, negative: false, digits: Vec::new(), exponent: 0, is_int64: false }
    }

    /// Lee una cadena como la convierte JavaScript en número (`StringNumericLiteral`), pero sin perder cifras. Lo que no sea un número
    /// da `NaN`; lo que no quepa en el intervalo de un `number`, infinito o cero.
    pub fn parse(text: &str) -> Decimal {
        let text = text.trim_matches(|c: char| c.is_whitespace() && c != '\u{85}' || c == '\u{feff}');
        if text.is_empty() {
            return Decimal::from(0.0);
        }
        for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
            if let Some(digits) = text.strip_prefix(prefix) {
                return Decimal::from_radix(digits, radix).unwrap_or_else(Decimal::nan);
            }
        }
        let (negative, body) = match text.as_bytes()[0] {
            b'-' => (true, &text[1..]),
            b'+' => (false, &text[1..]),
            _ => (false, text),
        };
        if body == "Infinity" {
            return Decimal { kind: Kind::Infinite, negative, ..Decimal::nan() };
        }
        let mut out = Decimal { kind: Kind::Finite, negative, digits: Vec::new(), exponent: 0, is_int64: false };
        if !is_plain_number(body.as_bytes()) {
            return Decimal::nan();
        }
        out.read_plain(body.as_bytes());
        // La norma lo redondea a un `number` para saber si se sale de su intervalo. De paso, nada puede pedir mil millones de ceros.
        match body.parse::<f64>() {
            Ok(v) if v.is_infinite() => Decimal { kind: Kind::Infinite, negative, ..Decimal::nan() },
            Ok(0.0) => Decimal { kind: Kind::Finite, negative, ..Decimal::nan() },
            _ => Decimal { is_int64: text.parse::<i64>().is_ok(), ..out },
        }
    }

    fn from_radix(digits: &str, radix: u32) -> Option<Decimal> {
        if digits.is_empty() {
            return None;
        }
        let digits = digits.trim_start_matches('0');
        // Con más cifras que estas, un número en cualquiera de las tres bases ya no cabe en un `number`.
        if digits.len() > 1100 {
            let valid = digits.chars().all(|c| c.is_digit(radix));
            return valid.then(|| Decimal { kind: Kind::Infinite, ..Decimal::nan() });
        }
        let mut little: Vec<u8> = Vec::new();
        for c in digits.chars() {
            let mut carry = c.to_digit(radix)?;
            for d in &mut little {
                let v = u32::from(*d) * radix + carry;
                *d = (v % 10) as u8;
                carry = v / 10;
            }
            while carry > 0 {
                little.push((carry % 10) as u8);
                carry /= 10;
            }
        }
        if little.len() > 309 {
            return Some(Decimal { kind: Kind::Infinite, ..Decimal::nan() });
        }
        little.reverse();
        let mut out = Decimal { kind: Kind::Finite, negative: false, digits: little, exponent: 0, is_int64: false };
        out.trim();
        Some(out)
    }

    /// Un entero en decimal, con signo o sin él: el texto de un `bigint`.
    pub fn from_integer_text(text: &str) -> Decimal {
        let (negative, body) = text.strip_prefix('-').map_or((false, text), |body| (true, body));
        if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
            return Decimal::nan();
        }
        let mut out = Decimal { kind: Kind::Finite, negative, digits: Vec::new(), exponent: 0, is_int64: false };
        out.read_plain(body.as_bytes());
        out.negative &= !out.is_zero();
        out.is_int64 = text.parse::<i64>().is_ok();
        out
    }

    /// Lee cifras con punto y exponente opcionales. Ya se sabe que el texto tiene esa forma.
    fn read_plain(&mut self, text: &[u8]) {
        let (mantissa, exponent) = match text.iter().position(|b| matches!(b, b'e' | b'E')) {
            Some(i) => (&text[..i], &text[i + 1..]),
            None => (text, &b""[..]),
        };
        let negative = exponent.first() == Some(&b'-');
        let magnitude = exponent
            .iter()
            .filter(|b| b.is_ascii_digit())
            .fold(0i32, |n, b| n.saturating_mul(10).saturating_add(i32::from(b - b'0')))
            // Más allá, el número es cero o infinito, y así las cuentas con exponentes no se desbordan.
            .min(1 << 28);
        self.exponent = if negative { -magnitude } else { magnitude };
        if let Some(point) = mantissa.iter().position(|b| *b == b'.') {
            self.exponent = self.exponent.saturating_sub(i32::try_from(mantissa.len() - point - 1).unwrap_or(i32::MAX));
        }
        self.digits.extend(mantissa.iter().filter(|b| **b != b'.').map(|b| b - b'0'));
        self.trim();
    }

    /// Quita los ceros de los extremos.
    fn trim(&mut self) {
        let end = self.digits.iter().rposition(|d| *d != 0).map_or(0, |i| i + 1);
        self.exponent = self.exponent.saturating_add((self.digits.len() - end) as i32);
        self.digits.truncate(end);
        let start = self.digits.iter().position(|d| *d != 0).unwrap_or(0);
        if start > 0 {
            self.digits.drain(..start);
        }
        if self.digits.is_empty() {
            self.exponent = 0;
        }
    }

    /// Si es `NaN`.
    pub fn is_nan(&self) -> bool {
        self.kind == Kind::Nan
    }

    /// Si es infinito, con cualquier signo.
    pub fn is_infinite(&self) -> bool {
        self.kind == Kind::Infinite
    }

    /// Si es cero, con cualquier signo.
    pub fn is_zero(&self) -> bool {
        self.kind == Kind::Finite && self.digits.is_empty()
    }

    /// Si lleva signo menos. El cero también puede llevarlo.
    pub fn is_negative(&self) -> bool {
        self.negative
    }

    /// La potencia de diez de la primera cifra. La del cero es 0.
    pub(crate) fn magnitude(&self) -> i32 {
        if self.digits.is_empty() { 0 } else { self.exponent + self.digits.len() as i32 - 1 }
    }

    /// La potencia de diez de la última cifra que no es cero.
    pub(crate) fn lowest_magnitude(&self) -> i32 {
        self.exponent
    }

    /// La cifra que acompaña a una potencia de diez.
    pub(crate) fn digit_at(&self, magnitude: i32) -> u8 {
        let from_top = self.magnitude() - magnitude;
        usize::try_from(from_top).ok().and_then(|i| self.digits.get(i)).copied().unwrap_or(0)
    }

    /// Multiplica por una potencia de diez.
    pub(crate) fn shift(&mut self, power: i32) {
        if !self.digits.is_empty() {
            self.exponent += power;
        }
    }

    /// Redondea a un múltiplo de `increment` × 10^`magnitude`.
    pub(super) fn round(&mut self, magnitude: i32, increment: u32, mode: RoundingMode) {
        if self.kind != Kind::Finite || self.digits.is_empty() || (increment == 1 && self.exponent >= magnitude) {
            return;
        }
        // Las cifras que se quedan. Si el número es menor que la unidad de redondeo, ninguna.
        let kept = usize::try_from(self.magnitude() - magnitude + 1).unwrap_or(0);
        let below_top = self.magnitude() + 1 < magnitude;
        let (whole, dropped) = self.digits.split_at(kept.min(self.digits.len()));
        let mut whole = whole.to_vec();
        whole.resize(kept, 0);
        // Cuánto sobra respecto al múltiplo de abajo, comparado con medio incremento.
        let (last, over) = remainder(&whole, increment);
        let half = 5 * increment;
        let first = if below_top { 0 } else { dropped.first().copied().unwrap_or(0) };
        let tenths = last * 10 + u32::from(first);
        let beyond = if below_top { !self.digits.is_empty() } else { dropped.iter().skip(1).any(|d| *d != 0) };
        if tenths == 0 && !beyond {
            return self.replace(whole, magnitude);
        }
        let versus_half = tenths.cmp(&half).then(if beyond { Ordering::Greater } else { Ordering::Equal });
        subtract(&mut whole, last);
        if rounds_away(mode, self.negative, versus_half, over) {
            add(&mut whole, increment);
        }
        self.replace(whole, magnitude);
    }

    fn replace(&mut self, digits: Vec<u8>, exponent: i32) {
        self.digits = digits;
        self.exponent = exponent;
        self.trim();
    }

    /// Si ICU los tiene por iguales en los extremos de un intervalo: compara dos `number`, y nunca un entero de 64 bits con uno.
    pub(super) fn same_number(&self, other: &Decimal) -> bool {
        !self.is_int64 && !other.is_int64 && self.to_f64() == other.to_f64()
    }

    /// El `number` más cercano.
    pub fn to_f64(&self) -> f64 {
        let magnitude = match self.kind {
            Kind::Nan => return f64::NAN,
            Kind::Infinite => f64::INFINITY,
            Kind::Finite => {
                let mut text: String = self.digits.iter().map(|d| char::from(b'0' + d)).collect();
                text.push_str(&format!("0e{}", self.exponent - 1));
                text.parse().unwrap_or(f64::NAN)
            }
        };
        if self.negative { -magnitude } else { magnitude }
    }

    /// Si es exactamente uno.
    pub(super) fn is_one(&self) -> bool {
        self.kind == Kind::Finite && !self.negative && self.exponent == 0 && self.digits == [1]
    }
}

/// Resto de dividir por el incremento, y si el cociente es impar.
fn remainder(digits: &[u8], increment: u32) -> (u32, bool) {
    let mut rest = 0;
    let mut last_quotient = 0;
    for d in digits {
        let value = rest * 10 + u32::from(*d);
        last_quotient = value / increment;
        rest = value % increment;
    }
    (rest, last_quotient % 2 == 1)
}

fn subtract(digits: &mut [u8], mut amount: u32) {
    for d in digits.iter_mut().rev() {
        let take = (amount % 10) as u8;
        amount /= 10;
        if *d >= take {
            *d -= take;
        } else {
            *d += 10 - take;
            amount += 1;
        }
        if amount == 0 {
            break;
        }
    }
}

fn add(digits: &mut Vec<u8>, mut amount: u32) {
    for d in digits.iter_mut().rev() {
        if amount == 0 {
            return;
        }
        amount += u32::from(*d);
        *d = (amount % 10) as u8;
        amount /= 10;
    }
    while amount > 0 {
        digits.insert(0, (amount % 10) as u8);
        amount /= 10;
    }
}

/// Si, habiendo resto, se redondea alejándose de cero.
fn rounds_away(mode: RoundingMode, negative: bool, versus_half: Ordering, is_odd: bool) -> bool {
    let on_tie = match mode {
        RoundingMode::Ceil => return !negative,
        RoundingMode::Floor => return negative,
        RoundingMode::Expand => return true,
        RoundingMode::Trunc => return false,
        RoundingMode::HalfCeil => !negative,
        RoundingMode::HalfFloor => negative,
        RoundingMode::HalfExpand => true,
        RoundingMode::HalfTrunc => false,
        RoundingMode::HalfEven => is_odd,
    };
    match versus_half {
        Ordering::Greater => true,
        Ordering::Equal => on_tie,
        Ordering::Less => false,
    }
}

/// `12`, `1.5`, `.5`, `5.`, `1e-7`.
fn is_plain_number(text: &[u8]) -> bool {
    let digits = |s: &[u8]| s.iter().take_while(|b| b.is_ascii_digit()).count();
    let whole = digits(text);
    let mut rest = &text[whole..];
    let mut fraction = 0;
    if rest.first() == Some(&b'.') {
        fraction = digits(&rest[1..]);
        rest = &rest[1 + fraction..];
    }
    if whole + fraction == 0 {
        return false;
    }
    if matches!(rest.first(), Some(b'e' | b'E')) {
        rest = &rest[1..];
        if matches!(rest.first(), Some(b'+' | b'-')) {
            rest = &rest[1..];
        }
        let exponent = digits(rest);
        return exponent > 0 && exponent == rest.len();
    }
    rest.is_empty()
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negative {
            f.write_str("-")?;
        }
        match self.kind {
            Kind::Nan => return f.write_str("NaN"),
            Kind::Infinite => return f.write_str("Infinity"),
            Kind::Finite => {}
        }
        for m in (self.exponent.min(0)..=self.magnitude().max(0)).rev() {
            if m == -1 {
                f.write_str(".")?;
            }
            write!(f, "{}", self.digit_at(m))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_leen_los_literales_de_javascript() {
        let cases = [
            ("", "0"),
            ("  12.50\n", "12.5"),
            (".5", "0.5"),
            ("5.", "5"),
            ("-0", "-0"),
            ("1e3", "1000"),
            ("1E-3", "0.001"),
            ("0x1F", "31"),
            ("0b101", "5"),
            ("0o17", "15"),
            ("Infinity", "Infinity"),
            ("-Infinity", "-Infinity"),
            ("+7", "7"),
            ("1e400", "Infinity"),
            ("-1e-400", "-0"),
            ("1e999999999999", "Infinity"),
            ("0e999999999999", "0"),
            ("00012", "12"),
            ("9007199254740993", "9007199254740993"),
            ("0xFFFFFFFFFFFFFFFFFFFF", "1208925819614629174706175"),
        ];
        for (text, expected) in cases {
            assert_eq!(Decimal::parse(text).to_string(), expected, "«{text}»");
        }
        for bad in ["a", "1a", "--1", "-0x1", "1_000", "e5", ".", "1e", "infinity", "0x", "0b2", "1 2"] {
            assert!(Decimal::parse(bad).is_nan(), "«{bad}»");
        }
    }

    #[test]
    fn redondear_a_un_multiplo_es_lo_que_dice_la_division() {
        faro_base::rng::check("redondeo contra enteros", 20_000, |rng| {
            let value = rng.between(-2_000_000, 2_000_000);
            let (increment, places) = (*rng.pick(&[1u32, 2, 5, 10, 25, 50, 250, 5000]), rng.below(4) as i32);
            let mode = *rng.pick(RoundingMode::ALL);
            let unit = i64::from(increment) * 10i64.pow(places as u32);
            let (low, rest) = (value.div_euclid(unit), value.rem_euclid(unit));
            let toward_zero = if value < 0 && rest > 0 { low + 1 } else { low };
            let away = if value < 0 { low } else { low + 1 };
            let tie = |chosen: i64| match (2 * rest).cmp(&unit) {
                Ordering::Less => low,
                Ordering::Greater => low + 1,
                Ordering::Equal => chosen,
            };
            let quotient = if rest == 0 {
                low
            } else {
                match mode {
                    RoundingMode::Ceil => low + 1,
                    RoundingMode::Floor => low,
                    RoundingMode::Expand => away,
                    RoundingMode::Trunc => toward_zero,
                    RoundingMode::HalfCeil => tie(low + 1),
                    RoundingMode::HalfFloor => tie(low),
                    RoundingMode::HalfExpand => tie(away),
                    RoundingMode::HalfTrunc => tie(toward_zero),
                    RoundingMode::HalfEven => tie(low + low.rem_euclid(2)),
                }
            };
            let mut got = Decimal::from(value as f64);
            got.round(places, increment, mode);
            let expected = quotient * unit;
            let text = got.to_string();
            assert_eq!(
                text.trim_start_matches("-0").parse::<i64>().unwrap_or(0),
                expected,
                "{value} {unit} {mode} → {text}"
            );
        });
    }
}
