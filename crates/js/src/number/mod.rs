//! Conversión de números a enteros y a texto, y de texto a números, con el resultado exacto que pide la norma.

mod parse;

use std::cmp::Ordering;

use crate::JsString;
use crate::bigint::{decompose, mag};

pub(crate) use parse::{parse_float, parse_int, string_to_number};

/// `ToInt32`: los 32 bits de menor peso de la parte entera.
#[inline]
pub(crate) fn to_int32(n: f64) -> i32 {
    let fast = n as i32;
    if f64::from(fast) == n { fast } else { to_int32_slow(n) }
}

fn to_int32_slow(n: f64) -> i32 {
    if !n.is_finite() {
        0
    } else if n.abs() < 9e18 {
        n as i64 as i32
    } else {
        (n % 4_294_967_296.0) as i64 as i32
    }
}

/// Texto de un número en base 10, el de `String(n)`.
pub(crate) fn to_js_string(n: f64) -> JsString {
    JsString::from_latin1(to_text(n).as_bytes())
}

/// Texto de un número en base 10: las cifras justas para distinguirlo de cualquier otro número.
pub(crate) fn to_text(n: f64) -> String {
    // El cero negativo también se escribe `0`.
    if n == 0.0 {
        return "0".to_owned();
    }
    if n.is_nan() {
        return "NaN".to_owned();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if n.trunc() == n && n.abs() < 1e15 {
        return (n as i64).to_string();
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let (digits, exponent) = shortest(n.abs());
    if (-6..21).contains(&exponent) {
        format!("{sign}{}", positional(&digits, exponent, 0))
    } else {
        format!("{sign}{}", scientific(&digits, exponent))
    }
}

/// Las cifras más cortas que identifican a `n > 0`, y el exponente de la primera.
fn shortest(n: f64) -> (String, i32) {
    let parts = |text: &str| {
        let (mantissa, exponent) = text.split_once('e').unwrap_or((text, "0"));
        (mantissa.replace('.', ""), exponent.parse().unwrap_or(0))
    };
    // Rust da la cadena más corta y, entre las más cortas, la más cercana.
    let (digits, exponent) = parts(&format!("{n:e}"));
    // Si dos quedan igual de cerca, la norma recomienda la que acaba en cifra par, que es lo que da redondear a esa longitud. Un
    // número solo puede estar justo en medio de dos cadenas que lo identifican si son así de largas.
    if digits.len() >= 16 {
        let even = format!("{n:.*e}", digits.len() - 1);
        if even.parse() == Ok(n) {
            return parts(&even);
        }
    }
    (digits, exponent)
}

/// Escribe las cifras sin exponente y con al menos `min_fraction` cifras detrás del punto.
fn positional(digits: &str, exponent: i32, min_fraction: usize) -> String {
    let mut out = String::new();
    let fraction = if exponent < 0 {
        out.push('0');
        format!("{}{digits}", "0".repeat(exponent.unsigned_abs() as usize - 1))
    } else {
        let whole = exponent as usize + 1;
        let split = whole.min(digits.len());
        out.push_str(&digits[..split]);
        out.extend(std::iter::repeat_n('0', whole - split));
        digits[split..].to_owned()
    };
    if !fraction.is_empty() || min_fraction > 0 {
        out.push('.');
        out.push_str(&fraction);
        out.extend(std::iter::repeat_n('0', min_fraction.saturating_sub(fraction.len())));
    }
    out
}

fn scientific(digits: &str, exponent: i32) -> String {
    let (first, rest) = digits.split_at(1);
    let point = if rest.is_empty() { "" } else { "." };
    format!("{first}{point}{rest}e{}{}", if exponent < 0 { '-' } else { '+' }, exponent.abs())
}

/// `n · 10^power` redondeado al entero más cercano, con los empates hacia arriba.
fn scaled(n: f64, power: i32) -> mag::Mag {
    let (mantissa, exponent) = decompose(n);
    let ten = mag::pow(&[10], u64::from(power.unsigned_abs()));
    let (mut numerator, mut denominator) = (mag::trim(vec![mantissa]), vec![1]);
    if power >= 0 {
        numerator = mag::mul(&numerator, &ten);
    } else {
        denominator = ten;
    }
    if exponent >= 0 {
        numerator = mag::shl(&numerator, exponent as usize);
    } else {
        denominator = mag::shl(&denominator, exponent.unsigned_abs() as usize);
    }
    // floor(numerador / denominador + 1/2)
    mag::div_rem(&mag::add(&mag::shl(&numerator, 1), &denominator), &mag::shl(&denominator, 1)).0
}

/// Las `count` cifras más significativas de `n > 0`, redondeadas, y el exponente de la primera.
fn rounded(n: f64, count: i32) -> (String, i32) {
    let (shortest, exponent) = shortest(n);
    // Lo que se escribe como una potencia de diez puede ser algo menos (`1e-6` lo es), y entonces empieza una cifra después.
    let mut exponent = exponent - i32::from(shortest == "1");
    loop {
        let value = scaled(n, count - 1 - exponent);
        let digits = mag::to_digits(&value, 10);
        // El exponente de partida es el de las cifras más cortas, que han podido redondear a la potencia siguiente.
        match (digits.len() as i32).cmp(&count) {
            Ordering::Less => exponent -= 1,
            Ordering::Greater => exponent += 1,
            Ordering::Equal => return (digits, exponent),
        }
    }
}

/// `n.toFixed(digits)`, para cualquier `n`.
pub(crate) fn to_fixed(n: f64, digits: usize) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return to_text(n);
    }
    // El signo se conserva aunque el resultado sea cero: `(-0.1).toFixed(0)` es `-0`. El de `-0` no.
    let sign = if n < 0.0 { "-" } else { "" };
    let text = mag::to_digits(&scaled(n.abs(), digits as i32), 10);
    let text = format!("{text:0>width$}", width = digits + 1);
    let (whole, fraction) = text.split_at(text.len() - digits);
    if digits == 0 { format!("{sign}{whole}") } else { format!("{sign}{whole}.{fraction}") }
}

/// `n.toExponential(digits)`. Sin `digits`, las cifras justas.
pub(crate) fn to_exponential(n: f64, digits: Option<usize>) -> String {
    if !n.is_finite() {
        return to_text(n);
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let (text, exponent) = match digits {
        _ if n == 0.0 => ("0".repeat(digits.unwrap_or(0) + 1), 0),
        None => shortest(n.abs()),
        Some(digits) => rounded(n.abs(), digits as i32 + 1),
    };
    format!("{sign}{}", scientific(&text, exponent))
}

/// `n.toPrecision(precision)`, con `precision` mayor que cero.
pub(crate) fn to_precision(n: f64, precision: usize) -> String {
    if !n.is_finite() {
        return to_text(n);
    }
    let sign = if n < 0.0 { "-" } else { "" };
    if n == 0.0 {
        return positional("0", 0, precision - 1);
    }
    let (text, exponent) = rounded(n.abs(), precision as i32);
    if exponent < -6 || exponent >= precision as i32 {
        format!("{sign}{}", scientific(&text, exponent))
    } else {
        format!("{sign}{}", positional(&text, exponent, 0))
    }
}

/// `n.toString(radix)` con una base que no sea 10.
///
/// La norma deja libre el número de cifras. Se usa el algoritmo de V8, que para cuando las que lleva ya distinguen a `n`
/// de sus vecinos, para que el resultado sea el mismo que en Chromium.
pub(crate) fn to_radix(n: f64, radix: u32) -> String {
    if n == 0.0 || !n.is_finite() {
        return to_text(n);
    }
    let base = f64::from(radix);
    let digit = |d: u32| char::from_digit(d, radix).unwrap_or('0');
    let value = n.abs();
    let (mut whole, mut fraction) = (value.floor(), value - value.floor());
    let mut delta = (0.5 * (value.next_up() - value)).max(f64::from_bits(1));
    let mut fraction_digits: Vec<u32> = Vec::new();
    if fraction >= delta {
        loop {
            fraction *= base;
            delta *= base;
            let d = fraction as u32;
            fraction_digits.push(d);
            fraction -= f64::from(d);
            // Redondea al par, y se detiene si el acarreo ya no cambia el número.
            if (fraction > 0.5 || (fraction == 0.5 && d & 1 == 1)) && fraction + delta > 1.0 {
                loop {
                    match fraction_digits.pop() {
                        None => {
                            whole += 1.0;
                            break;
                        }
                        Some(last) if last + 1 < radix => {
                            fraction_digits.push(last + 1);
                            break;
                        }
                        Some(_) => {}
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    let mut reversed = Vec::new();
    // Las cifras por debajo de la precisión del número son ceros: se para cuando el cociente cabe en 53 bits.
    while decompose(whole / base).1 > 0 {
        whole /= base;
        reversed.push('0');
    }
    loop {
        let rem = whole % base;
        reversed.push(digit(rem as u32));
        whole = (whole - rem) / base;
        if whole <= 0.0 {
            break;
        }
    }
    let mut out = String::new();
    if n < 0.0 {
        out.push('-');
    }
    out.extend(reversed.iter().rev());
    if !fraction_digits.is_empty() {
        out.push('.');
        out.extend(fraction_digits.into_iter().map(digit));
    }
    out
}

/// Sitio para un entero escrito en decimal, con su signo.
pub(crate) type IntDigits = [u8; 11];

/// Escribe un entero al final de `digits` y devuelve la parte usada.
#[inline]
pub(crate) fn write_int(n: i32, digits: &mut IntDigits) -> &[u8] {
    let mut rest = n.unsigned_abs();
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if n < 0 {
        at -= 1;
        digits[at] = b'-';
    }
    &digits[at..]
}

#[cfg(test)]
mod tests {
    use super::*;

    // Los valores esperados son los que da Node.

    #[test]
    fn a_texto() {
        for (n, expected) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (-1.5, "-1.5"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (123_456_789_012_345_680_000.0, "123456789012345680000"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1.234e-7, "1.234e-7"),
            (5e-324, "5e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
            (4_294_967_296.0, "4294967296"),
            (1e15, "1000000000000000"),
            (123_456.789, "123456.789"),
        ] {
            assert_eq!(to_text(n), expected);
        }
    }

    #[test]
    fn a_fijo() {
        for (n, digits, expected) in [
            (0.5, 0, "1"),
            (2.5, 0, "3"),
            (1.5, 0, "2"),
            (-2.5, 0, "-3"),
            (1.005, 2, "1.00"),
            (1.45, 1, "1.4"),
            (8.345, 2, "8.35"),
            (-0.1, 0, "-0"),
            (-0.0, 2, "0.00"),
            (0.000001, 7, "0.0000010"),
            (123.456, 1, "123.5"),
            (1e21, 2, "1e+21"),
            (999.995, 2, "1000.00"),
            (0.1, 20, "0.10000000000000000555"),
        ] {
            assert_eq!(to_fixed(n, digits), expected, "({n}).toFixed({digits})");
        }
    }

    #[test]
    fn a_exponencial_y_precision() {
        for (n, digits, expected) in [
            (0.0, Some(2), "0.00e+0"),
            (12345.0, Some(2), "1.23e+4"),
            (12345.0, None, "1.2345e+4"),
            (1e23, Some(0), "1e+23"),
            (9.999e22, Some(2), "1.00e+23"),
            (25.0, Some(0), "3e+1"),
            (1e-7, Some(3), "1.000e-7"),
        ] {
            assert_eq!(to_exponential(n, digits), expected, "({n}).toExponential({digits:?})");
        }
        for (n, precision, expected) in [
            (0.0, 1, "0"),
            (0.0, 4, "0.000"),
            (123.456, 4, "123.5"),
            (0.000001, 2, "0.0000010"),
            (0.0000001, 2, "1.0e-7"),
            (123456.0, 2, "1.2e+5"),
            (1e21, 22, "1000000000000000000000"),
            (1.25, 2, "1.3"),
            (99.99, 3, "100"),
            (35.0, 1, "4e+1"),
        ] {
            assert_eq!(to_precision(n, precision), expected, "({n}).toPrecision({precision})");
        }
    }

    #[test]
    fn a_otras_bases() {
        for (n, radix, expected) in [
            (255.0, 16, "ff"),
            (-255.5, 16, "-ff.8"),
            (0.1, 2, "0.0001100110011001100110011001100110011001100110011001101"),
            (0.1, 3, "0.0022002200220022002200220022002201"),
            (1e21, 36, "5v1j4f4ds7c000"),
            (1e21, 7, "5135235413265003022600000"),
            (0.5, 36, "0.i"),
            (3.75, 5, "3.3333333333333333333334"),
            (9_007_199_254_740_994.0, 3, "1121202011211211122211100012101111"),
            (123.456, 36, "3f.gez4w97ry"),
            (1e-7, 16, "0.000001ad7f29abcaf48"),
            (0.999_999_999_999_999_9, 11, "0.aaaaaaaaaaaaaaa4"),
        ] {
            assert_eq!(to_radix(n, radix), expected, "{n} en base {radix}");
        }
    }

    #[test]
    fn a_entero_de_32_bits() {
        for (n, expected) in [
            (4_294_967_296.0, 0),
            (2_147_483_648.0, i32::MIN),
            (-2_147_483_649.0, i32::MAX),
            (1e21, -559_939_584),
            (-1.9, -1),
            (f64::NAN, 0),
            (f64::INFINITY, 0),
            (1.8446744073709552e19, 0),
            (3e9, -1_294_967_296),
        ] {
            assert_eq!(to_int32(n), expected, "{n} | 0");
        }
    }

    #[test]
    fn los_enteros_se_escriben_como_siempre() {
        for n in [0, 7, -7, 10, 99, 100, 1_234_567_890, i32::MAX, i32::MIN, i32::MIN + 1] {
            assert_eq!(write_int(n, &mut Default::default()), n.to_string().as_bytes());
        }
    }
}
