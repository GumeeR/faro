//! Qué archivo toca de los que ofrece un `<img>` con `srcset`, `sizes` y `<picture>` (HTML §4.8.4.3).

use faro_css::{Device, MediaList};
use faro_dom::{Document, Name, NodeId, names};

/// Una dirección tal como está escrita, con los píxeles de imagen que lleva por píxel de CSS.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Choice {
    pub url: String,
    pub density: f32,
}

/// Elige la imagen de un `<img>`. `supports` dice si se entiende un tipo MIME.
pub(crate) fn choose(
    document: &Document,
    img: NodeId,
    device: &Device,
    supports: impl Fn(&str) -> bool,
) -> Option<Choice> {
    if let Some(picture) = document.parent(img).filter(|p| document.is_html(*p, &names::PICTURE)) {
        // Solo cuentan los `<source>` que tiene delante.
        let before = document.children(picture).take_while(|c| *c != img);
        for source in before.filter(|c| document.is_html(*c, &names::SOURCE)) {
            let attr = |name: Name| document.attr(source, &name);
            let Some(set) = attr(names::SRCSET) else { continue };
            let suits = attr(names::MEDIA).is_none_or(|m| MediaList::parse(m).matches(device))
                && attr(names::TYPE).is_none_or(&supports);
            if !suits {
                continue;
            }
            if let Some(choice) = best(parse(set), attr(names::SIZES), device) {
                return Some(choice);
            }
        }
    }
    let attr = |name: Name| document.attr(img, &name);
    let mut candidates = attr(names::SRCSET).map(parse).unwrap_or_default();
    let has_widths = candidates.iter().any(|c| matches!(c.1, Size::Width(_)));
    if let Some(src) = attr(names::SRC).map(str::trim).filter(|s| !s.is_empty())
        && !has_widths
        && !candidates.iter().any(|c| c.1 == Size::Density(1.0))
    {
        candidates.push((src.to_owned(), Size::Density(1.0)));
    }
    best(candidates, attr(names::SIZES), device)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Size {
    Density(f32),
    /// Ancho del archivo en píxeles.
    Width(f32),
}

fn best(candidates: Vec<(String, Size)>, sizes: Option<&str>, device: &Device) -> Option<Choice> {
    let slot = slot_width(sizes.unwrap_or(""), device);
    let choices = candidates.into_iter().map(|(url, size)| Choice {
        url,
        density: match size {
            Size::Density(d) => d,
            Size::Width(w) => w / slot.max(1.0),
        },
    });
    // La menor que llegue a la densidad de la pantalla o, si no llega ninguna, la mayor. Entre iguales, la primera.
    let screen = device.device_pixel_ratio;
    choices.reduce(|a, b| {
        let better =
            if a.density >= screen { b.density >= screen && b.density < a.density } else { b.density > a.density };
        if better { b } else { a }
    })
}

/// Analiza `srcset`. Una dirección puede llevar comas dentro; la que tiene al final separa candidatos.
fn parse(text: &str) -> Vec<(String, Size)> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return out;
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace()).unwrap_or(rest.len());
        let (url, after) = rest.split_at(end);
        if let Some(url) = url.strip_suffix(',') {
            out.push((url.trim_end_matches(',').to_owned(), Size::Density(1.0)));
            rest = after;
            continue;
        }
        let end = descriptors_end(after);
        if let Some(size) = descriptor(&after[..end]) {
            out.push((url.to_owned(), size));
        }
        rest = &after[end..];
    }
}

/// Donde acaban los descriptores: en la primera coma que no esté entre paréntesis.
fn descriptors_end(text: &str) -> usize {
    let mut depth = 0u32;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return i,
            _ => {}
        }
    }
    text.len()
}

fn descriptor(text: &str) -> Option<Size> {
    let mut found = Size::Density(1.0);
    for word in text.split_ascii_whitespace() {
        let (number, unit) = word.split_at(word.len() - word.chars().next_back().map_or(0, char::len_utf8));
        let value: f32 = number.parse().ok().filter(|v: &f32| v.is_finite() && *v >= 0.0)?;
        match unit {
            "x" => found = Size::Density(value),
            "w" if value > 0.0 => found = Size::Width(value),
            // El alto se lee para no perder el candidato, pero no sirve para elegir.
            "h" => {}
            _ => return None,
        }
    }
    Some(found)
}

/// El ancho que va a ocupar la imagen según `sizes`: el de la primera condición que se cumpla, o la ventana entera.
fn slot_width(sizes: &str, device: &Device) -> f32 {
    let mut rest = sizes;
    while !rest.is_empty() {
        let end = descriptors_end(rest);
        let entry = rest[..end].trim();
        rest = rest.get(end + 1..).unwrap_or("");
        let at = value_start(entry);
        let (condition, value) = entry.split_at(at);
        if (condition.trim().is_empty() || MediaList::parse(condition.trim()).matches(device))
            && let Some(width) = length(value, device)
        {
            return width;
        }
    }
    device.viewport.width
}

/// Donde empieza la última palabra, que puede ser una función con espacios dentro.
fn value_start(entry: &str) -> usize {
    let mut depth = 0u32;
    for (i, c) in entry.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => depth = depth.saturating_sub(1),
            c if depth == 0 && c.is_ascii_whitespace() => return i + 1,
            _ => {}
        }
    }
    0
}

/// Una longitud, con sumas y restas dentro de `calc()`. Los `em` son los de la letra inicial.
fn length(text: &str, device: &Device) -> Option<f32> {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix("calc(").and_then(|t| t.strip_suffix(')')) {
        let mut total = 0.0;
        let mut sign = 1.0;
        for word in inner.split_ascii_whitespace() {
            match word {
                "+" => sign = 1.0,
                "-" => sign = -1.0,
                _ => total += sign * length(word, device)?,
            }
        }
        return Some(total);
    }
    let digits = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(text.len());
    let value: f32 = text[..digits].parse().ok()?;
    let unit = match text[digits..].to_ascii_lowercase().as_str() {
        "px" => 1.0,
        "vw" => device.viewport.width / 100.0,
        "vh" => device.viewport.height / 100.0,
        "em" | "rem" => 16.0,
        "" if value == 0.0 => 1.0,
        _ => return None,
    };
    Some(value * unit).filter(|v| *v >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(set: &str, sizes: &str, width: f32, ratio: f32) -> String {
        let mut device = Device::new(faro_base::Size::new(width, 600.0));
        device.device_pixel_ratio = ratio;
        best(parse(set), Some(sizes), &device).map_or_else(String::new, |c| format!("{} {}", c.url, c.density))
    }

    #[test]
    fn por_densidad() {
        assert_eq!(pick("a.png, b.png 2x", "", 800.0, 1.0), "a.png 1");
        assert_eq!(pick("a.png, b.png 2x", "", 800.0, 2.0), "b.png 2");
        assert_eq!(pick("a.png 1x,b.png 3x", "", 800.0, 2.0), "b.png 3");
        assert_eq!(pick("a.png, b.png 1.5x", "", 800.0, 2.0), "b.png 1.5");
    }

    #[test]
    fn por_ancho() {
        let set = "s.jpg 400w, m.jpg 800w, l.jpg 1600w";
        assert_eq!(pick(set, "", 800.0, 1.0), "m.jpg 1");
        assert_eq!(pick(set, "50vw", 800.0, 1.0), "s.jpg 1");
        assert_eq!(pick(set, "(max-width: 600px) 100vw, 400px", 800.0, 2.0), "m.jpg 2");
        assert_eq!(pick(set, "calc(100vw - 400px)", 800.0, 1.0), "s.jpg 1");
    }

    #[test]
    fn comas_dentro_de_la_direccion() {
        assert_eq!(
            parse("a,b.png 2x, c.png,"),
            [("a,b.png".to_owned(), Size::Density(2.0)), ("c.png".to_owned(), Size::Density(1.0))]
        );
        assert_eq!(parse("malo 3q, bueno 2x"), [("bueno".to_owned(), Size::Density(2.0))]);
    }
}
