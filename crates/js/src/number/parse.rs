//! De texto a número.

use crate::bigint::mag;
use crate::string::StrView;

/// `StringToNumber`: el texto entero, sin contar el espacio alrededor, tiene que ser un número. Vacío vale 0.
pub(crate) fn string_to_number(text: StrView<'_>) -> f64 {
    let text = text.trim(true, true);
    if text.is_empty() {
        return 0.0;
    }
    let Some(text) = text.as_ascii() else { return f64::NAN };
    if let &[b'0', prefix @ (b'x' | b'X' | b'o' | b'O' | b'b' | b'B'), ref digits @ ..] = text.as_bytes() {
        let radix = match prefix.to_ascii_lowercase() {
            b'x' => 16,
            b'o' => 8,
            _ => 2,
        };
        let valid = !digits.is_empty() && digits.iter().all(|&d| char::from(d).is_digit(radix));
        return if valid { digits_to_number(digits, radix) } else { f64::NAN };
    }
    match decimal_prefix(&text) {
        Some((value, len)) if len == text.len() => value,
        _ => f64::NAN,
    }
}

/// `parseFloat`: el prefijo más largo que sea un número.
pub(crate) fn parse_float(text: StrView<'_>) -> f64 {
    let text = text.trim(true, false);
    // Lo que no es ASCII no puede formar parte del número.
    let ascii: String = text.units().map_while(|u| u8::try_from(u).ok().filter(u8::is_ascii).map(char::from)).collect();
    decimal_prefix(&ascii).map_or(f64::NAN, |(value, _)| value)
}

/// Número decimal al principio de `text`, con signo opcional, y cuántos bytes ocupa.
fn decimal_prefix(text: &str) -> Option<(f64, usize)> {
    let bytes = text.as_bytes();
    let signed = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    if text[signed..].starts_with("Infinity") {
        let value = if bytes[0] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY };
        return Some((value, signed + 8));
    }
    let digits_from = |at: usize| bytes[at.min(bytes.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
    let whole = digits_from(signed);
    let mut end = signed + whole;
    let mut fraction = 0;
    if bytes.get(end) == Some(&b'.') {
        fraction = digits_from(end + 1);
        if whole + fraction > 0 {
            end += 1 + fraction;
        }
    }
    if whole + fraction == 0 {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exponent = digits_from(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    // Rust redondea bien cualquier longitud y acepta la misma gramática, incluidos `1.` y `.5`.
    text[..end].parse().ok().map(|value| (value, end))
}

/// `parseInt`. `radix` 0 significa que lo decide el texto.
pub(crate) fn parse_int(text: StrView<'_>, radix: i32) -> f64 {
    let mut rest = text.trim(true, false);
    let mut negative = false;
    if let Some(sign @ (0x2b | 0x2d)) = rest.get(0) {
        negative = sign == 0x2d;
        rest = rest.slice(1, rest.len());
    }
    let has_prefix = rest.get(0) == Some(0x30) && matches!(rest.get(1), Some(0x78 | 0x58));
    let radix = match radix {
        0 if has_prefix => 16,
        0 => 10,
        2..=36 => radix as u32,
        _ => return f64::NAN,
    };
    if radix == 16 && has_prefix {
        rest = rest.slice(2, rest.len());
    }
    let digits: Vec<u8> =
        rest.units().map_while(|u| u8::try_from(u).ok().filter(|&b| char::from(b).is_digit(radix))).collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    let value = digits_to_number(&digits, radix);
    if negative { -value } else { value }
}

/// Valor exacto de unas cifras ya comprobadas, redondeado una sola vez.
fn digits_to_number(digits: &[u8], radix: u32) -> f64 {
    // Doce cifras en base 36 caben en 64 bits, y son casi todos los casos.
    if digits.len() <= 12 {
        let value = digits
            .iter()
            .fold(0_u64, |n, &d| n * u64::from(radix) + u64::from(char::from(d).to_digit(radix).unwrap_or(0)));
        return value as f64;
    }
    // Con más de 1100 cifras significativas el resultado es infinito en cualquier base.
    let digits = &digits[digits.iter().position(|&d| d != b'0').unwrap_or(digits.len())..];
    if digits.len() > 1100 { f64::INFINITY } else { mag::to_f64(&mag::parse(digits, radix)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::JsString;

    #[test]
    fn el_texto_entero_tiene_que_ser_un_numero() {
        for (text, expected) in [
            ("", 0.0),
            (" \n\t ", 0.0),
            ("12", 12.0),
            (" -1.5e3 ", -1500.0),
            (".5", 0.5),
            ("5.", 5.0),
            ("+5", 5.0),
            ("0x1F", 31.0),
            ("0b101", 5.0),
            ("0O17", 15.0),
            ("Infinity", f64::INFINITY),
            ("-Infinity", f64::NEG_INFINITY),
            ("1e1000", f64::INFINITY),
            ("0x20000000000001", 9_007_199_254_740_992.0),
            ("0x20000000000003", 9_007_199_254_740_996.0),
            ("9007199254740993", 9_007_199_254_740_992.0),
            ("2.2250738585072011e-308", 2.225_073_858_507_201e-308),
        ] {
            assert_eq!(string_to_number(JsString::new(text).view()), expected, "{text:?}");
        }
        for text in
            ["a", "1a", "1 2", "0x", "-0x1", "0b2", "e5", ".", "+", "infinity", "1_000", "1e", "1e+", "٣", "--1"]
        {
            assert!(string_to_number(JsString::new(text).view()).is_nan(), "{text:?}");
        }
        assert!(string_to_number(JsString::new("-0").view()).is_sign_negative());
    }

    #[test]
    fn prefijos() {
        for (text, expected) in [
            ("2.75abc", 2.75),
            ("  -.5x", -0.5),
            ("1e", 1.0),
            ("1e+", 1.0),
            ("1.e2", 100.0),
            ("Infinityx", f64::INFINITY),
            ("0x10", 0.0),
            ("1.2.3", 1.2),
            ("7€", 7.0),
        ] {
            assert_eq!(parse_float(JsString::new(text).view()), expected, "{text:?}");
        }
        for (text, radix, expected) in [
            ("42px", 0, 42.0),
            ("0x1f", 0, 31.0),
            ("0x1f", 16, 31.0),
            ("0x1f", 10, 0.0),
            ("-12", 10, -12.0),
            ("zz", 36, 1295.0),
            ("102", 2, 2.0),
            ("100000000000000000000000", 10, 1e23),
            ("08", 0, 8.0),
        ] {
            assert_eq!(parse_int(JsString::new(text).view(), radix), expected, "{text:?} en base {radix}");
        }
        for (text, radix) in [("", 10), ("x", 10), ("5", 1), ("5", 37), ("9", 8), ("0x", 16)] {
            assert!(parse_int(JsString::new(text).view(), radix).is_nan(), "{text:?} en base {radix}");
        }
        assert!(parse_float(JsString::new("-").view()).is_nan());
        assert!(parse_int(JsString::new("-0").view(), 10).is_sign_negative());
    }
}
