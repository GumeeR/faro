//! El error de sintaxis y cómo se traduce un byte del fuente a línea y columna.

use std::fmt;

use crate::ast::Span;

/// Por qué no se ha podido analizar un texto, y dónde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    /// Explicación en inglés, con el texto de V8: es lo que JavaScript lee en `error.message`.
    pub message: String,
    /// Trozo del fuente al que se refiere, en bytes.
    pub span: Span,
    /// Línea donde empieza, desde 1.
    pub line: u32,
    /// Columna donde empieza, desde 1 y en unidades UTF-16.
    pub column: u32,
    /// Lo que falla es un límite de este analizador y no el programa.
    pub(crate) is_limit: bool,
}

impl SyntaxError {
    /// Sitúa un mensaje en el fuente.
    ///
    /// Quien detecta un error en un carácter suelto lo anota como un trozo de un byte, sin mirar cuánto ocupa ni si está
    /// más allá del final. Aquí se ajusta a caracteres enteros.
    pub(crate) fn new(source: &str, span: Span, message: String, is_limit: bool) -> SyntaxError {
        let start = source.floor_char_boundary(span.start as usize);
        let end = source.ceil_char_boundary(span.end as usize).max(start);
        let span = Span { start: start as u32, end: end as u32 };
        let (line, column) = line_and_column(source, span.start);
        SyntaxError { message, span, line, column, is_limit }
    }

    /// Verdadero si el programa puede ser correcto pero anida demasiado. En JavaScript es un `RangeError`, no un
    /// `SyntaxError`.
    pub fn is_range_error(&self) -> bool {
        self.is_limit
    }
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}:{})", self.message, self.line, self.column)
    }
}

impl std::error::Error for SyntaxError {}

/// Línea y columna (desde 1, en unidades UTF-16) de un byte del fuente.
///
/// Se recorre el texto entero cada vez porque solo hace falta al fallar: mantener la cuenta durante el análisis
/// costaría tiempo en todos los guiones correctos.
fn line_and_column(source: &str, offset: u32) -> (u32, u32) {
    let before = &source[..offset as usize];
    let (mut line, mut line_start) = (1, 0);
    let mut chars = before.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends_line = match c {
            '\n' | '\u{2028}' | '\u{2029}' => true,
            // `\r\n` es un solo final de línea, que cuenta en `\n`.
            '\r' => source.as_bytes().get(at + 1) != Some(&b'\n'),
            _ => false,
        };
        if ends_line {
            line += 1;
            line_start = chars.peek().map_or(before.len(), |&(next, _)| next);
        }
    }
    (line, before[line_start..].encode_utf16().count() as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuenta_lineas_y_columnas_como_un_navegador() {
        let cases = [
            ("abc", 0, (1, 1)),
            ("abc", 3, (1, 4)),
            ("a\nb", 2, (2, 1)),
            ("a\r\nb", 3, (2, 1)),
            ("a\rb", 2, (2, 1)),
            ("a\u{2028}b", 4, (2, 1)),
            ("a\u{2029}\nb", 5, (3, 1)),
            // «ñ» ocupa dos bytes y una unidad; «😀», cuatro bytes y dos unidades.
            ("ñ😀x", 6, (1, 4)),
            ("\n\n", 2, (3, 1)),
        ];
        for (source, offset, expected) in cases {
            assert_eq!(line_and_column(source, offset), expected, "{source:?} en el byte {offset}");
        }
    }

    #[test]
    fn ajusta_el_trozo_a_caracteres_enteros() {
        let span = |start, end| SyntaxError::new("añb", Span { start, end }, String::new(), false).span;
        assert_eq!(span(1, 2), Span { start: 1, end: 3 });
        assert_eq!(span(2, 3), Span { start: 1, end: 3 });
        assert_eq!(span(4, 5), Span { start: 4, end: 4 });
        assert_eq!(span(9, 10), Span { start: 4, end: 4 });
    }
}
