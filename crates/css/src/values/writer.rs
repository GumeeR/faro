//! Escritura de valores como texto CSS (CSSOM §2.1), con los mismos redondeos que Chromium.

use std::fmt::{self, Write};

use super::color::AbsoluteColor;

/// Destino al que se escribe un valor.
#[derive(Debug, Default)]
pub struct CssWriter {
    text: String,
    /// Dónde acaba el último nombre escrito. Lo que haya justo antes es suyo, aunque sea un espacio o un paréntesis: `a\ `, `\31 `.
    name_end: usize,
    /// Si está, `currentcolor` se escribe como este color: es lo que enseña `getComputedStyle`.
    pub(crate) current_color: Option<AbsoluteColor>,
}

/// Lo que se puede escribir como CSS.
pub trait ToCss {
    /// Escribe el valor.
    fn to_css(&self, w: &mut CssWriter);

    /// El valor como texto.
    fn to_css_string(&self) -> String {
        let mut w = CssWriter::default();
        self.to_css(&mut w);
        w.finish()
    }
}

impl CssWriter {
    /// Escritor que resuelve `currentcolor`.
    pub(crate) fn resolving(current_color: AbsoluteColor) -> CssWriter {
        CssWriter { current_color: Some(current_color), ..CssWriter::default() }
    }

    /// El texto escrito.
    pub fn finish(self) -> String {
        self.text
    }

    /// Verdadero si todavía no se ha escrito nada.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Cuánto se ha escrito, para saber después si se ha añadido algo.
    pub(crate) fn position(&self) -> usize {
        self.text.len()
    }

    /// Quita los espacios del final.
    pub(crate) fn trim_end(&mut self) {
        self.text.truncate(self.text.trim_end().len());
    }

    /// Añade texto tal cual.
    pub fn raw(&mut self, text: &str) {
        self.text.push_str(text);
    }

    /// Añade un carácter tal cual.
    pub fn char(&mut self, c: char) {
        self.text.push(c);
    }

    /// Número con seis cifras significativas, como `%g` de C: así escribe Chromium las longitudes.
    pub fn number(&mut self, value: f64) {
        write_g6(&mut self.text, value, false);
    }

    /// Número con seis cifras significativas y el formato de JavaScript, que es el de los componentes de color.
    pub fn number_js(&mut self, value: f64) {
        write_g6(&mut self.text, value, true);
    }

    /// Entero.
    pub fn integer(&mut self, value: i32) {
        let _ = write!(self.text, "{value}");
    }

    /// Identificador, escapando lo que haga falta.
    pub fn ident(&mut self, name: &str) {
        serialize_identifier(&mut self.text, name);
        self.name_end = self.text.len();
    }

    /// Cadena entre comillas dobles.
    pub fn string(&mut self, value: &str) {
        serialize_string(&mut self.text, value);
    }

    /// Los valores, con `separator` en medio.
    pub fn list<'a, T: ToCss + 'a>(&mut self, items: impl IntoIterator<Item = &'a T>, separator: &str) {
        for (i, item) in items.into_iter().enumerate() {
            if i > 0 {
                self.raw(separator);
            }
            item.to_css(self);
        }
    }

    /// Un espacio si ya hay algo escrito y no acaba en espacio ni en paréntesis: separa partes que pueden faltar.
    pub(crate) fn space(&mut self) {
        let after_name = self.text.len() == self.name_end;
        let separated = self.text.is_empty() || (!after_name && self.text.ends_with([' ', '(']));
        if !separated {
            self.text.push(' ');
        }
    }

    /// Escribe una parte optativa separada por un espacio de lo anterior.
    pub(crate) fn part(&mut self, value: &(impl ToCss + ?Sized)) {
        self.space();
        value.to_css(self);
    }

    /// Escribe una palabra separada por un espacio de lo anterior.
    pub(crate) fn word(&mut self, word: &str) {
        self.space();
        self.raw(word);
    }
}

/// Seis cifras significativas. Con `js`, los umbrales y el exponente son los de `Number.prototype.toString`.
fn write_g6(out: &mut String, value: f64, js: bool) {
    if value == 0.0 {
        out.push('0');
        return;
    }
    if !value.is_finite() {
        out.push_str(if value.is_nan() {
            "NaN"
        } else if value > 0.0 {
            "infinity"
        } else {
            "-infinity"
        });
        return;
    }
    // Lo corriente: un número entero que cabe en las seis.
    if value.fract() == 0.0 && value.abs() < 1e6 {
        let _ = write!(out, "{}", value as i32);
        return;
    }
    // Primero se redondea a seis cifras, porque al redondear puede cambiar el exponente: 999999.9 es 1e+06.
    let scientific = format!("{:.5e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    if value < 0.0 {
        out.push('-');
    }
    let fixed = if js { (-7..21).contains(&exponent) } else { (-4..6).contains(&exponent) };
    if !fixed {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let sign = if exponent < 0 { '-' } else { '+' };
        let _ = if js { write!(out, "e{sign}{}", exponent.abs()) } else { write!(out, "e{sign}{:02}", exponent.abs()) };
    } else if exponent < 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-exponent - 1) as usize));
        out.push_str(digits);
    } else {
        let whole = exponent as usize + 1;
        if digits.len() <= whole {
            out.push_str(digits);
            out.extend(std::iter::repeat_n('0', whole - digits.len()));
        } else {
            out.push_str(&digits[..whole]);
            out.push('.');
            out.push_str(&digits[whole..]);
        }
    }
}

/// Serializa un identificador (CSSOM §2.1), que es también lo que hace `CSS.escape()`.
///
/// ```
/// let mut out = String::new();
/// faro_css::serialize_identifier(&mut out, "1 raro");
/// assert_eq!(out, r"\31 \ raro");
/// ```
pub fn serialize_identifier(out: &mut String, name: &str) {
    let _ = write!(out, "{}", Identifier(name));
}

/// Un identificador con los escapes que necesite al escribirlo.
pub(crate) struct Identifier<'a>(pub &'a str);

impl fmt::Display for Identifier<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.0;
        if name == "-" {
            return f.write_str("\\-");
        }
        for (i, c) in name.chars().enumerate() {
            let leading_digit = c.is_ascii_digit() && (i == 0 || (i == 1 && name.starts_with('-')));
            match c {
                '\0' => f.write_char(char::REPLACEMENT_CHARACTER)?,
                '\u{1}'..='\u{1f}' | '\u{7f}' => write!(f, "\\{:x} ", c as u32)?,
                _ if leading_digit => write!(f, "\\{:x} ", c as u32)?,
                '-' | '_' | 'a'..='z' | 'A'..='Z' | '0'..='9' | '\u{80}'.. => f.write_char(c)?,
                c => write!(f, "\\{c}")?,
            }
        }
        Ok(())
    }
}

/// Serializa una cadena entre comillas dobles (CSSOM §2.1).
pub fn serialize_string(out: &mut String, value: &str) {
    let _ = write!(out, "{}", Quoted(value));
}

/// Un texto entre comillas dobles, con los escapes que necesite al escribirlo.
pub(crate) struct Quoted<'a>(pub &'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_char('"')?;
        for c in self.0.chars() {
            match c {
                '\0' => f.write_char(char::REPLACEMENT_CHARACTER)?,
                '\u{1}'..='\u{1f}' | '\u{7f}' => write!(f, "\\{:x} ", c as u32)?,
                '"' | '\\' => write!(f, "\\{c}")?,
                c => f.write_char(c)?,
            }
        }
        f.write_char('"')
    }
}

impl ToCss for f32 {
    fn to_css(&self, w: &mut CssWriter) {
        w.number(f64::from(*self));
    }
}

impl ToCss for i32 {
    fn to_css(&self, w: &mut CssWriter) {
        w.integer(*self);
    }
}

impl<T: ToCss + ?Sized> ToCss for Box<T> {
    fn to_css(&self, w: &mut CssWriter) {
        (**self).to_css(w);
    }
}

impl<T: ToCss + ?Sized> ToCss for std::sync::Arc<T> {
    fn to_css(&self, w: &mut CssWriter) {
        (**self).to_css(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros_como_chromium() {
        let g = |v: f64| {
            let mut w = CssWriter::default();
            w.number(v);
            w.finish()
        };
        for (value, expected) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (0.1, "0.1"),
            (f64::from(0.1f32), "0.1"),
            (100.0 / 3.0, "33.3333"),
            (123456.789, "123457"),
            (999999.0, "999999"),
            (999999.9, "1e+06"),
            (1234567.0, "1.23457e+06"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (0.00001234, "1.234e-05"),
            (-2.5, "-2.5"),
            (1e100, "1e+100"),
            (120.0, "120"),
        ] {
            assert_eq!(g(value), expected, "{value}");
        }
    }

    #[test]
    fn numeros_como_javascript() {
        let js = |v: f64| {
            let mut w = CssWriter::default();
            w.number_js(v);
            w.finish()
        };
        assert_eq!(js(-6.85395e-9), "-6.85395e-9");
        assert_eq!(js(0.0000248993), "0.0000248993");
        assert_eq!(js(1234567.0), "1234570");
        assert_eq!(js(0.5), "0.5");
    }

    #[test]
    fn identificadores_y_cadenas() {
        let ident = |s| {
            let mut out = String::new();
            serialize_identifier(&mut out, s);
            out
        };
        assert_eq!(ident("a-b_ñ"), "a-b_ñ");
        assert_eq!(ident("-"), "\\-");
        assert_eq!(ident("-1"), "-\\31 ");
        assert_eq!(ident("--1"), "--1");
        assert_eq!(ident("a b.c"), "a\\ b\\.c");
        assert_eq!(ident("a\nb"), "a\\a b");
        let mut out = String::new();
        serialize_string(&mut out, "a\"b\\c\nñ");
        assert_eq!(out, "\"a\\\"b\\\\c\\a ñ\"");
    }
}
