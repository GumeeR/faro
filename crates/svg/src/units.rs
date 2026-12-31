//! Números y longitudes de los atributos que no son propiedades de CSS.

use faro_base::{Affine, Size};
use faro_css::ComputedStyle;

/// Los números de una lista, separados por espacios, comas o nada: `1-2.5.5` son tres. Se queda con los que haya delante de un error.
pub fn numbers(text: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        let Some((value, after)) = number(rest) else { return out };
        out.push(value);
        rest = after;
    }
}

/// El número con el que empieza un texto, y lo que le sigue.
fn number(text: &str) -> Option<(f32, &str)> {
    let bytes = text.as_bytes();
    let digits = |from: usize| bytes[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let whole = digits(end);
    end += whole;
    let mut has_digits = whole > 0;
    if bytes.get(end) == Some(&b'.') {
        let decimals = digits(end + 1);
        if decimals > 0 {
            has_digits = true;
            end += 1 + decimals;
        }
    }
    if !has_digits {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    let value: f32 = text[..end].parse().ok()?;
    value.is_finite().then_some((value, &text[end..]))
}

/// Respecto a qué se cuenta un tanto por ciento.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Axis {
    X,
    Y,
    /// Ni a lo ancho ni a lo alto, como un radio.
    Both,
}

/// Lo que mide el cien por cien en un sitio de ese tamaño.
pub(crate) fn percent_base(axis: Axis, viewport: Size) -> f32 {
    match axis {
        Axis::X => viewport.width,
        Axis::Y => viewport.height,
        Axis::Both => (viewport.width * viewport.width + viewport.height * viewport.height).sqrt() / 2f32.sqrt(),
    }
}

/// Las longitudes de un atributo, en unidades del usuario. `base` es el cien por cien.
pub(crate) fn lengths(text: &str, base: f32, style: &ComputedStyle) -> Vec<f32> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        let Some((value, after)) = number(rest) else { return out };
        let end = after.find(|c: char| !(c.is_ascii_alphabetic() || c == '%')).unwrap_or(after.len());
        let em = style.font_size().px;
        let unit = match after[..end].to_ascii_lowercase().as_str() {
            "" | "px" => 1.0,
            "%" => base / 100.0,
            "em" => em,
            "ex" => em / 2.0,
            "rem" => 16.0,
            "in" => 96.0,
            "cm" => 96.0 / 2.54,
            "mm" => 96.0 / 25.4,
            "pt" => 96.0 / 72.0,
            "pc" => 16.0,
            _ => return out,
        };
        out.push(value * unit);
        rest = &after[end..];
    }
}

/// Una sola longitud.
pub(crate) fn length(text: Option<&str>, base: f32, style: &ComputedStyle) -> Option<f32> {
    lengths(text?, base, style).first().copied()
}

/// Un número o un tanto por ciento, como el `offset` de una parada: `50%` es 0,5.
pub(crate) fn fraction(text: Option<&str>) -> Option<f32> {
    let (value, rest) = number(text?.trim())?;
    match rest {
        "" => Some(value),
        "%" => Some(value / 100.0),
        _ => None,
    }
}

/// Una lista de transformaciones como la de `gradientTransform`. `None` si tiene algún error.
pub(crate) fn transform(text: &str) -> Option<Affine> {
    let mut out = Affine::IDENTITY;
    let mut rest = text.trim_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    while !rest.is_empty() {
        let (name, after) = rest.split_once('(')?;
        let (args, after) = after.split_once(')')?;
        rest = after.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        let step = match (name.trim_end(), &numbers(args)[..]) {
            ("matrix", &[a, b, c, d, e, f]) => Affine::new(a, b, c, d, e, f),
            ("translate", &[x]) => Affine::translate(x, 0.0),
            ("translate", &[x, y]) => Affine::translate(x, y),
            ("scale", &[s]) => Affine::scale(s, s),
            ("scale", &[x, y]) => Affine::scale(x, y),
            ("rotate", &[a]) => Affine::rotate(a.to_radians()),
            ("rotate", &[a, x, y]) => Affine::translate(x, y)
                .then_inner(&Affine::rotate(a.to_radians()))
                .then_inner(&Affine::translate(-x, -y)),
            ("skewX", &[a]) => Affine::skew(a.to_radians(), 0.0),
            ("skewY", &[a]) => Affine::skew(0.0, a.to_radians()),
            _ => return None,
        };
        out = out.then_inner(&step);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros_pegados() {
        assert_eq!(numbers("1-2.5.5,3e1 4"), [1.0, -2.5, 0.5, 30.0, 4.0]);
        assert_eq!(numbers("1 2 x 3"), [1.0, 2.0]);
        assert_eq!(numbers("  "), []);
        assert_eq!(numbers("- 1"), []);
    }

    #[test]
    fn transformaciones() {
        let at = |text: &str| transform(text).map(|m| m.apply(faro_base::Point::new(1.0, 0.0))).map(|p| (p.x, p.y));
        assert_eq!(at("translate(10) scale(2, 3)"), Some((12.0, 0.0)));
        assert_eq!(at("scale(2),translate(1,1)"), Some((4.0, 2.0)));
        assert!(at("rotate(90 1 1)").is_some_and(|(x, y)| (x - 2.0).abs() < 1e-5 && (y - 1.0).abs() < 1e-5));
        assert_eq!(at("girar(3)"), None);
        assert_eq!(at(""), Some((1.0, 0.0)));
    }

    #[test]
    fn unidades() {
        let style = ComputedStyle::initial();
        assert_eq!(lengths("10 1in 50% 2em", 300.0, style), [10.0, 96.0, 150.0, 32.0]);
        assert_eq!(length(Some("3furlongs"), 1.0, style), None);
        assert_eq!(fraction(Some("25%")), Some(0.25));
        assert_eq!(fraction(Some(".5")), Some(0.5));
    }
}
