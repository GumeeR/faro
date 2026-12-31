//! Secuencias de escape de cadenas, plantillas e identificadores.

use crate::ast::Span;
use crate::token::Legacy;

/// Por qué y dónde está mal una secuencia.
pub(super) type EscapeError = (Span, &'static str);

/// Lo que vale una secuencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Escape {
    /// Un punto de código, que puede ser un sustituto suelto: `"\ud800"` es una cadena válida.
    Code(u32),
    /// Una barra al final de la línea no aporta nada: `"a\⏎b"` es `"ab"`.
    Continuation,
}

/// Una secuencia ya leída.
pub(super) struct Escaped {
    pub(super) escape: Escape,
    /// Byte siguiente al último.
    pub(super) end: usize,
    /// Es de las que prohíbe el modo estricto, y la señalaría en este byte.
    pub(super) legacy: Option<(Legacy, u32)>,
}

const INVALID_UNICODE: &str = "Invalid Unicode escape sequence";
const INVALID_HEXADECIMAL: &str = "Invalid hexadecimal escape sequence";
const UNDEFINED_CODE_POINT: &str = "Undefined Unicode code-point";

/// Lee la secuencia cuya barra invertida está en el byte `at`.
pub(super) fn read_escape(source: &str, at: usize) -> Result<Escaped, EscapeError> {
    let bytes = source.as_bytes();
    let Some(&first) = bytes.get(at + 1) else {
        // El texto se acaba en la barra. Lo que lo contiene está sin cerrar, y ese es el error que se comunicará.
        return Ok(Escaped { escape: Escape::Continuation, end: at + 1, legacy: None });
    };
    let after = at + 2;
    let simple = |code: u32| Ok(Escaped { escape: Escape::Code(code), end: after, legacy: None });
    match first {
        b'b' => simple(0x08),
        b't' => simple(0x09),
        b'n' => simple(0x0a),
        b'v' => simple(0x0b),
        b'f' => simple(0x0c),
        b'r' => simple(0x0d),
        b'x' => match hex_digits(bytes, after, 2) {
            Some(code) => Ok(Escaped { escape: Escape::Code(code), end: after + 2, legacy: None }),
            None => Err((span(at, after + 2, bytes.len()), INVALID_HEXADECIMAL)),
        },
        b'u' => {
            let (code, end) = read_unicode_escape(source, at)?;
            Ok(Escaped { escape: Escape::Code(code), end, legacy: None })
        }
        b'0'..=b'7' => Ok(read_octal(bytes, at, first)),
        b'8' | b'9' => Ok(Escaped {
            escape: Escape::Code(u32::from(first)),
            end: after,
            legacy: Some((Legacy::EightOrNine, at as u32)),
        }),
        b'\r' if bytes.get(after) == Some(&b'\n') => {
            Ok(Escaped { escape: Escape::Continuation, end: after + 1, legacy: None })
        }
        b'\r' | b'\n' => Ok(Escaped { escape: Escape::Continuation, end: after, legacy: None }),
        _ => {
            // Cualquier otro carácter se vale a sí mismo. Puede ocupar varios bytes.
            let c = source[at + 1..].chars().next().unwrap_or('\\');
            let escape = match c {
                '\u{2028}' | '\u{2029}' => Escape::Continuation,
                c => Escape::Code(c as u32),
            };
            Ok(Escaped { escape, end: at + 1 + c.len_utf8(), legacy: None })
        }
    }
}

/// Lee `\uXXXX` o `\u{X…}`, cuya barra está en `at`. Devuelve el punto de código y dónde acaba.
pub(super) fn read_unicode_escape(source: &str, at: usize) -> Result<(u32, usize), EscapeError> {
    let bytes = source.as_bytes();
    let digits = at + 2;
    if bytes.get(digits) != Some(&b'{') {
        return match hex_digits(bytes, digits, 4) {
            Some(code) => Ok((code, digits + 4)),
            None => Err((span(at, digits + 4, bytes.len()), INVALID_UNICODE)),
        };
    }
    let (mut end, mut code) = (digits + 1, 0u32);
    while let Some(digit) = bytes.get(end).and_then(|&b| (b as char).to_digit(16)) {
        code = code * 16 + digit;
        end += 1;
        if code > 0x10_ffff {
            return Err((span(at, end, bytes.len()), UNDEFINED_CODE_POINT));
        }
    }
    if end == digits + 1 || bytes.get(end) != Some(&b'}') {
        // Aquí lo que está mal es el carácter que no es ni una cifra ni la llave.
        return Err((span(end, end + 1, bytes.len()), INVALID_UNICODE));
    }
    Ok((code, end + 1))
}

/// Hasta tres cifras octales, sin pasar de 255. `\0` sola es el carácter nulo y vale siempre; `\08` no.
fn read_octal(bytes: &[u8], at: usize, first: u8) -> Escaped {
    let mut code = u32::from(first - b'0');
    let mut end = at + 2;
    while end < at + 4 {
        match bytes.get(end) {
            Some(digit @ b'0'..=b'7') if code * 8 + u32::from(digit - b'0') < 256 => {
                code = code * 8 + u32::from(digit - b'0');
                end += 1;
            }
            _ => break,
        }
    }
    let is_null = first == b'0' && end == at + 2 && !matches!(bytes.get(end), Some(b'8' | b'9'));
    let legacy = if is_null { None } else { Some((Legacy::OctalEscape, at as u32 + 1)) };
    Escaped { escape: Escape::Code(code), end, legacy }
}

fn hex_digits(bytes: &[u8], at: usize, count: usize) -> Option<u32> {
    let digits = bytes.get(at..at + count)?;
    digits.iter().try_fold(0, |code, &b| Some(code * 16 + (b as char).to_digit(16)?))
}

fn span(start: usize, end: usize, len: usize) -> Span {
    Span { start: start as u32, end: end.min(len) as u32 }
}
