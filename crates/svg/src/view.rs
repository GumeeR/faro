//! `viewBox` y `preserveAspectRatio`: cómo encaja un dibujo en su sitio (SVG 2 §8).

use faro_base::{Affine, Rect, Size};

use crate::units::numbers;

/// Dónde se pega el dibujo si sobra sitio, y si se recorta o se deja el hueco.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Fit {
    /// Parte del hueco que queda antes, en cada eje. `None` si se estira.
    align: Option<(f32, f32)>,
    /// Llena todo el sitio aunque se salga.
    is_slice: bool,
}

impl Default for Fit {
    fn default() -> Fit {
        Fit { align: Some((0.5, 0.5)), is_slice: false }
    }
}

impl Fit {
    /// Se estira hasta llenar el sitio.
    pub const STRETCH: Fit = Fit { align: None, is_slice: false };

    pub fn parse(text: Option<&str>) -> Fit {
        let mut words = text.unwrap_or("").split_ascii_whitespace();
        let align = match words.next() {
            Some("none") => None,
            Some(word) if word.len() == 8 => {
                let part = |name: &str| match name {
                    "Min" => Some(0.0),
                    "Mid" => Some(0.5),
                    "Max" => Some(1.0),
                    _ => None,
                };
                let x = word.strip_prefix('x').and_then(|w| part(w.get(..3)?));
                let y = word.get(4..).and_then(|w| part(w.strip_prefix('Y')?));
                let (Some(x), Some(y)) = (x, y) else { return Fit::default() };
                Some((x, y))
            }
            _ => return Fit::default(),
        };
        Fit { align, is_slice: words.next() == Some("slice") }
    }

    /// Lleva `view` a un sitio de tamaño `size` con la esquina en el origen.
    pub fn transform(self, view: Rect, size: Size) -> Affine {
        let (sx, sy) = (size.width / view.width, size.height / view.height);
        let Some((x, y)) = self.align else {
            return Affine::new(sx, 0.0, 0.0, sy, -view.x * sx, -view.y * sy);
        };
        let scale = if self.is_slice { sx.max(sy) } else { sx.min(sy) };
        let left = (size.width - view.width * scale) * x - view.x * scale;
        let top = (size.height - view.height * scale) * y - view.y * scale;
        Affine::new(scale, 0.0, 0.0, scale, left, top)
    }
}

/// Lee un `viewBox`. `None` si falta, está mal o no mide nada.
pub(crate) fn view_box(text: Option<&str>) -> Option<Rect> {
    let list = numbers(text?);
    let [x, y, width, height] = list[..] else { return None };
    (width > 0.0 && height > 0.0).then(|| Rect::new(x, y, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(fit: &str, size: (f32, f32)) -> [f32; 4] {
        let r = Fit::parse(Some(fit))
            .transform(Rect::new(10.0, 0.0, 100.0, 50.0), Size::new(size.0, size.1))
            .apply_rect(&Rect::new(10.0, 0.0, 100.0, 50.0));
        [r.x, r.y, r.width, r.height]
    }

    #[test]
    fn encaja_centra_y_recorta() {
        assert_eq!(at("xMidYMid", (200.0, 200.0)), [0.0, 50.0, 200.0, 100.0]);
        assert_eq!(at("xMinYMax meet", (200.0, 200.0)), [0.0, 100.0, 200.0, 100.0]);
        assert_eq!(at("xMidYMid slice", (200.0, 200.0)), [-100.0, 0.0, 400.0, 200.0]);
        assert_eq!(at("none", (200.0, 200.0)), [0.0, 0.0, 200.0, 200.0]);
        assert_eq!(at("mal", (200.0, 200.0)), at("", (200.0, 200.0)));
    }

    #[test]
    fn viewbox_que_no_vale() {
        assert_eq!(view_box(Some("0,0 10-5")), None);
        assert_eq!(view_box(Some("0 0 10")), None);
        assert_eq!(view_box(Some(" 1 2,3 4 ")), Some(Rect::new(1.0, 2.0, 3.0, 4.0)));
    }
}
