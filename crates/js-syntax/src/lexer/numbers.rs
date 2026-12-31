//! Literales numéricos.

use super::Lexer;
use super::chars::{is_identifier_start, is_word_start_byte};
use crate::ast::{Name, Span};
use crate::token::{Legacy, Tok, Value};

/// Cifras de un `BigInt` en hexadecimal, octal o binario a partir de las cuales se rechaza. Pasarlas a base 10 cuesta el
/// cuadrado de su número; con estas se tarda unas centésimas.
const MAX_BIGINT_DIGITS: usize = 1 << 16;

/// El número está mal escrito. Si hay algo mejor que decir que «símbolo incorrecto», ya está anotado.
struct Malformed;

impl Lexer<'_> {
    /// Lee un número que empieza en `start`, por una cifra o por un punto seguido de una cifra.
    pub(super) fn number(&mut self, start: usize) -> (Tok, Value) {
        self.scan_number(start).unwrap_or((Tok::Illegal, Value::None))
    }

    fn scan_number(&mut self, start: usize) -> Result<(Tok, Value), Malformed> {
        self.pos = start;
        let mut legacy = None;
        if self.byte(start) == b'0' {
            let radix = match self.byte(start + 1) {
                b'x' | b'X' => Some(16),
                b'o' | b'O' => Some(8),
                b'b' | b'B' => Some(2),
                b'_' => return self.malformed_at(start + 1, "Numeric separator can not be used after leading 0."),
                b'0'..=b'9' => {
                    let digits = self.bytes[start..].iter().take_while(|b| b.is_ascii_digit());
                    if digits.clone().all(|&b| b < b'8') {
                        self.pos = start + digits.count();
                        return self.old_octal(start);
                    }
                    legacy = Some(Legacy::LeadingZero);
                    None
                }
                _ => None,
            };
            if let Some(radix) = radix {
                return self.radix_number(start, radix);
            }
        }

        let mut is_integer = true;
        if self.byte(self.pos) != b'.' {
            match legacy {
                None => self.digits(10)?,
                // `08_1` no vale: aquí las cifras acaban en la raya baja, que no puede seguir a un número.
                Some(_) => self.pos += self.bytes[start..].iter().take_while(|b| b.is_ascii_digit()).count(),
            }
        }
        if self.byte(self.pos) == b'n' && legacy.is_none() {
            return self.finish_bigint(start);
        }
        if self.byte(self.pos) == b'.' {
            is_integer = false;
            self.pos += 1;
            match self.byte(self.pos) {
                b'_' => return Err(Malformed),
                b'0'..=b'9' => self.digits(10)?,
                _ => {}
            }
        }
        if matches!(self.byte(self.pos), b'e' | b'E') {
            is_integer = false;
            self.pos += 1;
            if matches!(self.byte(self.pos), b'+' | b'-') {
                self.pos += 1;
            }
            self.digits(10)?;
        }
        self.check_what_follows()?;

        let text = &self.source[start..self.pos];
        let value = decimal_value(text, is_integer);
        match legacy {
            None => Ok((Tok::Number, Value::Number(value))),
            Some(legacy) => Ok((Tok::Number, Value::LegacyNumber(legacy, value))),
        }
    }

    /// `017`: octal sin prefijo, del anexo B. No admite fracción, exponente ni `n`.
    fn old_octal(&mut self, start: usize) -> Result<(Tok, Value), Malformed> {
        self.check_what_follows()?;
        let value = radix_value(&self.bytes[start..self.pos], 8);
        Ok((Tok::Number, Value::LegacyNumber(Legacy::OctalNumber, value)))
    }

    /// `0x1f`, `0o17` y `0b11`, con o sin `n`.
    fn radix_number(&mut self, start: usize, radix: u32) -> Result<(Tok, Value), Malformed> {
        self.pos = start + 2;
        self.digits(radix)?;
        if self.byte(self.pos) == b'n' {
            return self.finish_bigint(start);
        }
        self.check_what_follows()?;
        Ok((Tok::Number, Value::Number(radix_value(&self.bytes[start + 2..self.pos], radix))))
    }

    /// La `n` final de un entero grande.
    fn finish_bigint(&mut self, start: usize) -> Result<(Tok, Value), Malformed> {
        let has_prefix = self.pos - start > 1 && self.byte(start) == b'0';
        if has_prefix && self.pos - start > MAX_BIGINT_DIGITS {
            return self.malformed_at(start, "Maximum BigInt size exceeded");
        }
        self.pos += 1;
        self.check_what_follows()?;
        Ok((Tok::BigInt, Value::None))
    }

    /// Una o más cifras, con rayas bajas sueltas entre ellas.
    fn digits(&mut self, radix: u32) -> Result<(), Malformed> {
        let is_digit = |byte: u8| (byte as char).is_digit(radix);
        if !is_digit(self.byte(self.pos)) {
            return Err(Malformed);
        }
        loop {
            while is_digit(self.byte(self.pos)) {
                self.pos += 1;
            }
            if self.byte(self.pos) != b'_' {
                return Ok(());
            }
            self.pos += 1;
            if self.byte(self.pos) == b'_' {
                return self.malformed_at(self.pos, "Only one underscore is allowed as numeric separator");
            }
            if !is_digit(self.byte(self.pos)) {
                return self
                    .malformed_at(self.pos, "Numeric separators are not allowed at the end of numeric literals");
            }
        }
    }

    /// Pegado a un número no puede ir ni una cifra ni el principio de un identificador: `3in x` es un error.
    fn check_what_follows(&self) -> Result<(), Malformed> {
        let next = self.byte(self.pos);
        let joined = match next {
            b'0'..=b'9' | b'\\' => true,
            0x80.. => self.char_at(self.pos).is_some_and(is_identifier_start),
            _ => is_word_start_byte(next),
        };
        if joined { Err(Malformed) } else { Ok(()) }
    }

    fn malformed_at<T>(&mut self, at: usize, message: &'static str) -> Result<T, Malformed> {
        self.error = Some((Span { start: at as u32, end: at as u32 + 1 }, message));
        Err(Malformed)
    }

    /// Cifras en base 10 de un entero grande cuyo texto, sin la `n`, es `digits`.
    pub(crate) fn bigint_digits(&self, digits: &str) -> Name {
        let radix = match digits.as_bytes() {
            [b'0', b'x' | b'X', ..] => 16,
            [b'0', b'o' | b'O', ..] => 8,
            [b'0', b'b' | b'B', ..] => 2,
            _ if digits.contains('_') => return Name::from(digits.replace('_', "")),
            _ => return Name::from(digits),
        };
        Name::from(to_decimal(&digits.as_bytes()[2..], radix))
    }
}

/// Valor de un literal decimal que ya se sabe bien escrito.
fn decimal_value(text: &str, is_integer: bool) -> f64 {
    // Hasta 19 cifras caben en 64 bits, y convertirlos a `f64` ya redondea como pide la norma.
    if is_integer && text.len() <= 19 && !text.contains('_') {
        return text.bytes().fold(0u64, |n, b| n * 10 + u64::from(b - b'0')) as f64;
    }
    let clean = if text.contains('_') { text.replace('_', "").into() } else { std::borrow::Cow::Borrowed(text) };
    clean.parse().unwrap_or(f64::NAN)
}

/// Valor de unas cifras en base 2, 8 o 16, redondeado al `f64` más cercano (y, a igual distancia, al par).
fn radix_value(digits: &[u8], radix: u32) -> f64 {
    let bits_per_digit = radix.trailing_zeros();
    let (mut mantissa, mut exponent, mut lost) = (0u64, 0u32, false);
    for digit in digits.iter().filter_map(|&b| (b as char).to_digit(radix)) {
        if mantissa >> (64 - bits_per_digit) == 0 {
            mantissa = mantissa << bits_per_digit | u64::from(digit);
        } else {
            // Ya no caben más: basta con recordar si alguna de las que faltan no es cero.
            exponent = exponent.saturating_add(bits_per_digit);
            lost |= digit != 0;
        }
    }
    // Un bit perdido solo importa para deshacer un empate, y para eso vale ponerlo en el último lugar: la mantisa tiene
    // entonces más de 60 bits significativos y un `f64` solo conserva 53.
    let rounded = (mantissa | u64::from(lost)) as f64;
    if exponent > 1100 { f64::INFINITY } else { rounded * 2f64.powi(exponent as i32) }
}

/// Pasa a base 10 unas cifras en base 2, 8 o 16.
fn to_decimal(digits: &[u8], radix: u32) -> String {
    const LIMB: u64 = 1_000_000_000;
    let bits_per_digit = radix.trailing_zeros();
    // Cifras en base mil millones, de la menos a la más significativa.
    let mut limbs = vec![0u64];
    let mut push = |chunk: u64, bits: u32| {
        let mut carry = chunk;
        for limb in &mut limbs {
            let value = (*limb << bits) + carry;
            *limb = value % LIMB;
            carry = value / LIMB;
        }
        while carry > 0 {
            limbs.push(carry % LIMB);
            carry /= LIMB;
        }
    };
    let (mut chunk, mut bits) = (0, 0);
    for digit in digits.iter().filter_map(|&b| (b as char).to_digit(radix)) {
        chunk = chunk << bits_per_digit | u64::from(digit);
        bits += bits_per_digit;
        if bits > 28 {
            push(chunk, bits);
            (chunk, bits) = (0, 0);
        }
    }
    push(chunk, bits);
    let mut out = limbs.last().map_or_else(String::new, u64::to_string);
    for limb in limbs.iter().rev().skip(1) {
        out.push_str(&format!("{limb:09}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valores_en_otras_bases() {
        assert_eq!(radix_value(b"ff", 16), 255.0);
        assert_eq!(radix_value(b"F_f", 16), 255.0);
        assert_eq!(radix_value(b"0", 2), 0.0);
        // 2^53 + 1 está justo en medio: gana el par.
        assert_eq!(radix_value(b"20000000000001", 16), 9_007_199_254_740_992.0);
        assert_eq!(radix_value(b"20000000000003", 16), 9_007_199_254_740_996.0);
        // El empate lo deshace un uno muy lejano.
        assert_eq!(radix_value(b"200000000000010000000000", 16), 2f64.powi(53) * 2f64.powi(40));
        assert_eq!(radix_value(b"200000000000010000000001", 16), (2f64.powi(53) + 2.0) * 2f64.powi(40));
        assert_eq!(radix_value(&[b'f'; 300], 16), f64::INFINITY);
        assert_eq!(radix_value(&[b'0'; 3000], 16), 0.0);
        assert_eq!(radix_value(&[b'1'; 1024], 2), f64::INFINITY);
        assert_eq!(radix_value(&[b'1'; 1023], 2), 2f64.powi(1023));
    }

    #[test]
    fn enteros_grandes() {
        assert_eq!(to_decimal(b"ff", 16), "255");
        assert_eq!(to_decimal(b"0", 16), "0");
        assert_eq!(to_decimal(b"000", 8), "0");
        assert_eq!(to_decimal(b"1_0000_0000_0000_0000", 16), "18446744073709551616");
        assert_eq!(to_decimal(b"3b9aca00", 16), "1000000000");
        assert_eq!(to_decimal(b"11111111", 2), "255");
        assert_eq!(to_decimal(b"777777777777777777777777", 8), "4722366482869645213695");
    }
}
