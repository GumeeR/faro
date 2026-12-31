//! Sombras de cualquier silueta.

use faro_base::{Color, Rect, Sides};

use super::blur::{self, Boxes};
use super::lines::{LineFilter, along_columns, along_rows};
use super::zone::Zone;
use super::{Reach, morphology, shorter};
use crate::pixel::{CLEAR, Pixel, div255, put_under, scale};
use crate::rect::{grow, shift};
use crate::vector::{Vec2, floor_i32};

/// Una sombra con las medidas en píxeles.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cast {
    /// Lo que se mueve, en píxeles enteros, y la fracción que queda, en 255 partes.
    whole: [i32; 2],
    part: [u8; 2],
    /// Lo que crece (o mengua) la silueta antes de desenfocarla.
    spread: [i32; 2],
    boxes: [Option<Boxes>; 2],
    color: Pixel,
    only: bool,
}

impl Cast {
    pub fn new(by: Vec2, spread: [i32; 2], boxes: [Option<Boxes>; 2], color: Color, only: bool) -> Cast {
        let (whole, part) = split(by);
        Cast { whole, part, spread, boxes, color: color.to_premultiplied8(), only }
    }

    /// Lo que se mira alrededor de un punto de la silueta.
    fn around(&self) -> [i32; 2] {
        let blur = blur::reach(&self.boxes);
        // También para adelgazar hay que mirar los vecinos.
        [blur[0] + self.spread[0].abs(), blur[1] + self.spread[1].abs()]
    }

    pub fn reach(&self) -> Reach {
        // Una sombra que se mueve a la derecha sale de lo que hay a la izquierda.
        let [x, y] = self.around();
        let (dx, dy) = (i32::from(self.part[0] > 0), i32::from(self.part[1] > 0));
        let sides = Sides::new(y + dy, x, y, x + dx);
        if self.only {
            return Reach { shift: self.whole, sides };
        }
        // Lo que la proyecta sigue en su sitio: hacen falta las dos zonas y todo lo que haya entre ellas.
        let [x, y] = self.whole;
        let sides = Sides::new(
            sides.top.saturating_add(y),
            sides.right.saturating_sub(x),
            sides.bottom.saturating_sub(y),
            sides.left.saturating_add(x),
        );
        Reach { shift: [0, 0], sides: sides.map(|v| v.max(0)) }
    }

    /// Reduce lo que se mira: primero el desenfoque y la extensión, y si ni así, la sombra desaparece.
    pub fn shrink(&mut self) {
        if self.around() != [0, 0] {
            self.boxes = self.boxes.map(|b| b.and_then(Boxes::smaller));
            self.spread = self.spread.map(shorter);
        } else {
            *self = Cast { whole: [0, 0], part: [0, 0], color: CLEAR, ..*self };
        }
    }

    /// Pone la sombra bajo lo dibujado, o en su lugar, y da lo que cae en `wanted`.
    pub fn run(&self, drawn: Zone<4>, wanted: Rect<i32>) -> Zone<4> {
        // Se trabaja con la sombra sin mover, que cae cerca de lo dibujado: así cuesta lo mismo por lejos que vaya.
        let still = shift(wanted, self.whole.map(|v| v.saturating_neg()));
        let [dx, dy] = self.part.map(|v| i32::from(v > 0));
        let soft = grow_back(still, [dx, dy]);
        // Solo importa el alfa, y con un canal el desenfoque cuesta la cuarta parte.
        let source = drawn.part(grow(soft, self.around()));
        let mut mask = source.map_to(source.rect(), |p| [p[3]]);
        if self.spread != [0, 0] {
            mask = morphology::spread(mask.view(), self.spread, grow(soft, blur::reach(&self.boxes)));
        }
        mask = blur::blur(mask.view(), &self.boxes, soft);
        mask = nudge(mask, self.part, still).translated(self.whole);

        let area = mask.rect();
        if self.only {
            return mask.view().map_to(area, |[v]| scale(self.color, v));
        }
        let around = drawn.rect().union(&area).intersect(&wanted).unwrap_or_default();
        let mut out = drawn.moved_to(around);
        for y in area.y..area.bottom() {
            for (above, [v]) in out.span_mut(y, area.x, area.right()).iter_mut().zip(mask.view().row(y)) {
                put_under(above, scale(self.color, *v));
            }
        }
        out
    }
}

/// Los píxeles enteros de un desplazamiento y la fracción que queda, en 255 partes.
pub(super) fn split(by: Vec2) -> ([i32; 2], [u8; 2]) {
    let whole = [by.x, by.y].map(floor_i32);
    (whole, [by.x - f64::from(whole[0]), by.y - f64::from(whole[1])].map(|v| (v * 255.0 + 0.5) as u8))
}

/// Un rectángulo que empieza unos píxeles antes.
fn grow_back(r: Rect<i32>, [x, y]: [i32; 2]) -> Rect<i32> {
    if r.is_empty() { r } else { Rect::from_edges(r.x - x, r.y - y, r.right(), r.bottom()) }
}

/// Mueve unos píxeles una fracción de píxel hacia la derecha y hacia abajo.
pub(super) fn nudge<const C: usize>(mut mask: Zone<C>, [x, y]: [u8; 2], wanted: Rect<i32>) -> Zone<C> {
    if x > 0 && !mask.rect().is_empty() {
        let r = mask.rect();
        mask = along_rows(&Nudge(x), mask.view(), Rect { width: r.width + 1, ..r });
    }
    if y > 0 && !mask.rect().is_empty() {
        let r = mask.rect();
        mask = along_columns(&Nudge(y), mask.view(), Rect { height: r.height + 1, ..r });
    }
    let r = mask.rect().intersect(&wanted).unwrap_or_default();
    mask.moved_to(r)
}

/// Reparte cada píxel de una línea entre su sitio y el siguiente.
struct Nudge(u8);

impl LineFilter for Nudge {
    fn apply<const N: usize>(&self, input: &[[u8; N]], output: &mut [[u8; N]], shift: isize) {
        let at = |i: isize| usize::try_from(i).ok().and_then(|i| input.get(i)).copied().unwrap_or([0; N]);
        let k = u16::from(self.0);
        for (i, out) in output.iter_mut().enumerate() {
            let (here, before) = (at(i as isize + shift), at(i as isize + shift - 1));
            *out = std::array::from_fn(|l| div255(u16::from(here[l]) * (255 - k) + u16::from(before[l]) * k));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Pixel = [0, 0, 0, 255];

    fn square() -> Zone<4> {
        Zone::from_pixels(Rect::new(10, 10, 4, 4), vec![BLACK; 16])
    }

    fn cast(x: f64, y: f64, only: bool) -> Cast {
        Cast::new(Vec2::new(x, y), [0, 0], [None; 2], Color::BLACK, only)
    }

    #[test]
    fn una_sombra_lejana_no_ocupa_mas_que_su_silueta() {
        let shadow = cast(1e7, -1e7, true);
        let wanted = Rect::new(10_000_000, -10_000_000, 100, 100);
        let out = shadow.run(square(), wanted);
        assert_eq!(out.rect(), Rect::new(10_000_010, -9_999_990, 4, 4));
        assert!(out.pixels().iter().all(|p| *p == BLACK));
        assert_eq!(shadow.reach().sides, Sides::all(0), "basta con mover la zona");
        assert!(cast(1e300, 0.0, true).run(square(), wanted).rect().is_empty());
        assert!(cast(f64::NEG_INFINITY, f64::NAN, false).run(square(), wanted).rect().is_empty());
    }

    #[test]
    fn una_fraccion_de_pixel_se_reparte() {
        let out = cast(0.25, 0.0, true).run(square(), Rect::new(0, 0, 50, 50));
        let row: Vec<u8> = out.view().row(11).iter().map(|p| p[3]).collect();
        assert_eq!((out.rect().x, row), (10, vec![191, 255, 255, 255, 64]));
    }

    #[test]
    fn debajo_de_lo_opaco_no_se_ve() {
        let red = Cast::new(Vec2::new(2.0, 0.0), [0, 0], [None; 2], Color::rgb(1.0, 0.0, 0.0), false);
        let out = red.run(square(), Rect::new(0, 0, 50, 50));
        assert_eq!(out.view().row(10), [BLACK, BLACK, BLACK, BLACK, [255, 0, 0, 255], [255, 0, 0, 255]]);
    }
}
