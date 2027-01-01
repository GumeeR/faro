//! Bordes de todas las clases, con sus esquinas (CSS Backgrounds 3 §4).

use std::sync::Arc;

use faro_base::{Color, FillRule, Path, Point, Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::BorderStyle;
use faro_gfx::{Layer, LineCap, Stroke};

use super::boxes::{Frame, inset};
use super::{Painter, Place, inner_radii};
use crate::list::{Draw, Group, Paint, Radii, SQUARE, Shape};

/// Los lados, en el orden de CSS.
const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

/// Un lado de un borde.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Side {
    /// Grosor.
    pub width: f32,
    /// Estilo.
    pub style: BorderStyle,
    /// Color.
    pub color: Color,
}

impl Side {
    /// Los cuatro lados de un estilo, con los anchos de verdad: arriba, derecha, abajo, izquierda.
    pub fn all(style: &ComputedStyle, widths: Sides) -> [Side; 4] {
        let current = *style.color();
        [
            (widths.top, style.border_top_style(), style.border_top_color()),
            (widths.right, style.border_right_style(), style.border_right_color()),
            (widths.bottom, style.border_bottom_style(), style.border_bottom_color()),
            (widths.left, style.border_left_style(), style.border_left_color()),
        ]
        .map(|(width, style, color)| Side { width, style: *style, color: color.to_srgb(current) }.simplified())
    }

    /// Un borde demasiado fino para que se note su estilo es liso.
    pub fn simplified(mut self) -> Side {
        let is_thin = match self.style {
            BorderStyle::Double => self.width < 3.0,
            BorderStyle::Ridge | BorderStyle::Groove => self.width < 2.0,
            _ => false,
        };
        if is_thin {
            self.style = BorderStyle::Solid;
        }
        self
    }

    fn is_visible(&self) -> bool {
        self.width > 0.0 && !self.style.is_none() && !self.color.is_transparent()
    }

    /// Las franjas de un lado, de fuera adentro: dónde empieza y acaba cada una, y su color. Vacío si va a trazos.
    fn stripes(&self, side: usize) -> Vec<(f32, f32, Color)> {
        let w = self.width;
        let shade = |style: BorderStyle| shaded(self.color, side, style);
        match self.style {
            BorderStyle::Double => {
                let line = (w / 3.0).round();
                vec![(0.0, line, self.color), (w - line, w, self.color)]
            }
            BorderStyle::Groove | BorderStyle::Ridge => {
                let middle = (w / 2.0).ceil();
                let (first, second) = if self.style == BorderStyle::Groove {
                    (BorderStyle::Inset, BorderStyle::Outset)
                } else {
                    (BorderStyle::Outset, BorderStyle::Inset)
                };
                vec![(0.0, middle, shade(first)), (middle, w, shade(second))]
            }
            BorderStyle::Inset | BorderStyle::Outset => vec![(0.0, w, shade(self.style))],
            BorderStyle::Dotted | BorderStyle::Dashed => Vec::new(),
            _ => vec![(0.0, w, self.color)],
        }
    }
}

/// El color de un lado de un borde en relieve. La luz viene de arriba a la izquierda.
///
/// Un lado se oscurece y el otro se aclara. Un color casi negro no se puede oscurecer más: entonces se aclaran los dos, uno el doble que el otro.
/// Un color casi blanco ya es todo lo claro que hace falta. Los límites son los de Chromium.
fn shaded(color: Color, side: usize, style: BorderStyle) -> Color {
    /// La luminancia de `#202020`.
    const ALMOST_BLACK: f32 = 0.014_443_845;
    /// La de `#ebebeb`.
    const ALMOST_WHITE: f32 = 0.830_77;
    let is_lit_side = side == TOP || side == LEFT;
    let is_dark = is_lit_side == (style == BorderStyle::Inset);
    match relative_luminance(color) {
        light if light <= ALMOST_BLACK => {
            if is_dark {
                lighter(color)
            } else {
                lighter(lighter(color))
            }
        }
        _ if is_dark => darker(color),
        light if light >= ALMOST_WHITE => color,
        _ => lighter(color),
    }
}

fn relative_luminance(c: Color) -> f32 {
    let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

fn scaled(c: Color, k: f32) -> Color {
    // Con los mismos redondeos que en Blink: se trunca a 8 bits.
    let channel = |v: f32| (v * k * 255.996).floor().clamp(0.0, 255.0) / 255.0;
    Color::rgba(channel(c.r), channel(c.g), channel(c.b), c.a)
}

fn darker(c: Color) -> Color {
    if (c.r, c.g, c.b) == (1.0, 1.0, 1.0) {
        return Color::from_hex(0xababab).with_alpha(c.a);
    }
    let v = c.r.max(c.g).max(c.b);
    scaled(c, if v > 0.0 { ((v - 0.33) / v).max(0.0) } else { 0.0 })
}

fn lighter(c: Color) -> Color {
    let v = c.r.max(c.g).max(c.b);
    if v == 0.0 {
        return Color::from_hex(0x545454).with_alpha(c.a);
    }
    scaled(c, (v + 0.33).min(1.0) / v)
}

/// Lo que mide el hueco entre guiones para que quepa un número entero de ellos (`SelectBestDashGap` de Blink).
pub(super) fn best_gap(length: f32, dash: f32, gap: f32, is_closed: bool) -> f32 {
    let available = if is_closed { length } else { length + gap };
    let fewer = (available / (dash + gap)).floor();
    let gaps = |dashes: f32| if is_closed { dashes } else { dashes - 1.0 };
    let gap_with = |dashes: f32| (length - dashes * dash) / gaps(dashes);
    let (wide, narrow) = (gap_with(fewer), gap_with(fewer + 1.0));
    if narrow <= 0.0 || narrow.is_nan() || (wide - gap).abs() < (narrow - gap).abs() { wide } else { narrow }
}

/// Los guiones de una línea de ese largo y ese grosor. `None` si no caben y es continua.
pub(super) fn dashes(style: BorderStyle, width: f32, length: f32, is_closed: bool) -> Option<(Vec<f32>, LineCap)> {
    if style == BorderStyle::Dotted && width > 3.0 {
        // Puntos redondos: guiones sin longitud con los extremos redondeados.
        if length < width * 2.0 {
            return Some((vec![0.0, width * 2.0], LineCap::Round));
        }
        let gap = best_gap(length, width, width, is_closed);
        return Some((vec![0.0, gap + width - 0.01], LineCap::Round));
    }
    let is_dashed = style == BorderStyle::Dashed;
    let (dash, gap) = match (is_dashed, width >= 3.0) {
        (true, true) => (width * 2.0, width),
        (true, false) => (width * 3.0, width * 2.0),
        (false, _) => (width, width),
    };
    if length <= dash * 2.0 {
        return None;
    }
    let pair = 2.0 * dash + gap + if is_closed { gap } else { 0.0 };
    if length <= pair {
        let k = length / pair;
        return Some((vec![dash * k, gap * k], LineCap::Butt));
    }
    let gap = if is_dashed { best_gap(length, dash, gap, is_closed) } else { gap };
    Some((vec![dash, gap], LineCap::Butt))
}

impl Painter<'_> {
    /// Los cuatro lados de un borde.
    pub(super) fn border_lines(&mut self, frame: &Frame, sides: &[Side; 4], place: &Place) {
        let visible: Vec<usize> = (0..4).filter(|i| sides[*i].is_visible()).collect();
        let Some(&first) = visible.first() else { return };
        let (outer, radii) = frame.border_box();
        if outer.width <= 0.0 || outer.height <= 0.0 {
            return;
        }
        let present = |i: usize| sides[i].width > 0.0;
        let one = sides[first];
        let is_uniform = visible.iter().all(|i| (sides[*i].style, sides[*i].color) == (one.style, one.color))
            && (0..4).all(|i| visible.contains(&i) || !present(i));
        let is_dashed = matches!(one.style, BorderStyle::Dotted | BorderStyle::Dashed);
        if is_uniform && matches!(one.style, BorderStyle::Solid | BorderStyle::Double) {
            // Anillos enteros: no hay ninguna junta que disimular.
            for band in 0..one.stripes(first).len() {
                let edge = |i: usize, end: bool| {
                    let stripe = sides[i].stripes(i).get(band).copied().filter(|_| visible.contains(&i));
                    stripe.map_or(0.0, |(from, to, _)| if end { to } else { from })
                };
                let at = |end: bool| Sides::new(edge(TOP, end), edge(RIGHT, end), edge(BOTTOM, end), edge(LEFT, end));
                self.fill(place, ring(outer, radii, at(false), at(true)), one.color);
            }
            return;
        }
        let widths = frame.border;
        if is_uniform && is_dashed && frame.is_rounded() {
            let half = widths.map(|w| w / 2.0);
            let line = Path::elliptical_rect(inset(outer, half), inner_radii(radii, half));
            if [widths.top, widths.right, widths.bottom, widths.left].iter().all(|w| *w == one.width) {
                self.dashed_path(line, one, true, place);
                return;
            }
        }
        // Con transparencia, los lados se pintan opacos en un grupo: en las juntas no se suman.
        let alpha = one.color.a;
        let is_faded = visible.iter().all(|i| sides[*i].color.a == alpha) && alpha < 1.0;
        let mut sides = *sides;
        if is_faded {
            sides.iter_mut().for_each(|side| side.color.a = 1.0);
            self.out.begin(place.space, place.clip, Group { layer: Layer::with_opacity(alpha), ..Group::default() });
        }
        // El orden de Blink: primero los que van a trazos, después los de relieve y al final los lisos.
        let rank = |i: usize| match sides[i].style {
            BorderStyle::Dotted | BorderStyle::Dashed => 1,
            BorderStyle::Solid | BorderStyle::Double => 3,
            _ => 2,
        };
        let turn = |i: usize| [0, 2, 1, 3][i];
        let mut order = visible;
        order.sort_by_key(|i| (rank(*i), turn(*i)));
        for (k, &i) in order.iter().enumerate() {
            let side = sides[i];
            // La esquina que va a tapar otro lado que se pinta después se llena entera: así no se ve el fondo por la junta.
            let is_covered = |other: usize| {
                order[k + 1..].contains(&other)
                    && sides[other].color.is_opaque()
                    && !matches!(sides[other].style, BorderStyle::Dotted | BorderStyle::Dashed | BorderStyle::Double)
            };
            let (before, after) = ((i + 3) % 4, (i + 1) % 4);
            let same = |other: usize| (sides[other].style, sides[other].color) == (side.style, side.color);
            let joins = |other: usize| !present(other) || is_covered(other) || (same(other) && is_plain(side.style));
            let clip = if joins(before) && joins(after) && !frame.is_rounded() {
                None
            } else {
                Some(side_area(i, outer, widths, radii, [joins(before), joins(after)]))
            };
            let mut at = *place;
            if let Some(area) = clip {
                let clip =
                    self.out.clip(self.cut_clip(place), place.space, Shape::Path(Arc::new(area), FillRule::NonZero));
                at.clip = clip;
                at.column = None;
            }
            if matches!(side.style, BorderStyle::Dotted | BorderStyle::Dashed) {
                if frame.is_rounded() {
                    let half = widths.map(|w| w / 2.0);
                    let line = Path::elliptical_rect(inset(outer, half), inner_radii(radii, half));
                    self.dashed_path(line, side, true, &at);
                } else {
                    let line = side_strip(i, outer, 0.0, side.width);
                    self.straight_line(line, i == TOP || i == BOTTOM, i == TOP || i == LEFT, side, &at);
                }
                continue;
            }
            for (from, to, color) in side.stripes(i) {
                if frame.is_rounded() {
                    let scale = |k: f32| widths.map(|w| w * k / side.width.max(1e-3));
                    self.fill(&at, ring(outer, radii, scale(from), scale(to)), color);
                } else {
                    self.fill(&at, Shape::Rect(side_strip(i, outer, from, to)), color);
                }
            }
        }
        if is_faded {
            self.out.end();
        }
    }

    /// Una línea recta de borde que ocupa todo un rectángulo: un lado, la raya entre dos columnas o un borde de tabla.
    pub(super) fn straight_line(&mut self, rect: Rect, is_horizontal: bool, is_lit: bool, line: Side, place: &Place) {
        let line = Side { width: if is_horizontal { rect.height } else { rect.width }, ..line }.simplified();
        if !line.is_visible() || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let side = match (is_horizontal, is_lit) {
            (true, true) => TOP,
            (true, false) => BOTTOM,
            (false, true) => LEFT,
            (false, false) => RIGHT,
        };
        if !matches!(line.style, BorderStyle::Dotted | BorderStyle::Dashed) {
            for (from, to, color) in line.stripes(side) {
                self.fill(place, Shape::Rect(side_strip(side, rect, from, to)), color);
            }
            return;
        }
        let length = if is_horizontal { rect.width } else { rect.height };
        let width = line.width;
        let square = |from: f32, to: f32| {
            if is_horizontal {
                Rect::new(rect.x + from, rect.y, to - from, width)
            } else {
                Rect::new(rect.x, rect.y + from, width, to - from)
            }
        };
        let (mut start, mut end) = (0.0, length);
        if line.style == BorderStyle::Dotted && width <= 3.0 {
            // Los puntos finos son cuadrados de píxeles enteros. Lo que sobre se reparte en los extremos.
            let dots = small_dots(width as i32, length as i32);
            if let Some((growth, offset)) = dots.0 {
                self.fill(place, Shape::Rect(square(0.0, width + growth)), line.color);
                start = 2.0 * width + offset;
            }
            if let Some((growth, offset)) = dots.1 {
                self.fill(place, Shape::Rect(square(length - width - growth, length)), line.color);
                end = length - (width + growth + offset + width);
            }
        } else if line.style == BorderStyle::Dotted {
            (start, end) = (width / 2.0, length - width / 2.0);
        }
        if end < start {
            return;
        }
        let middle = width / 2.0;
        let mut path = Path::new();
        let point = |along: f32| {
            if is_horizontal {
                Point::new(rect.x + along, rect.y + middle)
            } else {
                Point::new(rect.x + middle, rect.y + along)
            }
        };
        path.move_to(point(start));
        path.line_to(point(end.max(start + 0.001)));
        let (dash, cap) = dashes(line.style, width, length, false).unwrap_or_default();
        let stroke = Stroke { dash, cap, ..line_of(width) };
        let draw = Draw::Stroke(Arc::new(path), stroke, Paint::Color(line.color));
        self.out.add(place.space, self.cut_clip(place), draw);
    }

    /// Un trazado cerrado o abierto con guiones o puntos.
    fn dashed_path(&mut self, path: Path, line: Side, is_closed: bool, place: &Place) {
        let mut length = 0.0;
        path.flatten(0.1, |a, b| length += (b - a).length());
        let (dash, cap) = dashes(line.style, line.width, length, is_closed).unwrap_or_default();
        let stroke = Stroke { dash, cap, ..line_of(line.width) };
        let draw = Draw::Stroke(Arc::new(path), stroke, Paint::Color(line.color));
        self.out.add(place.space, self.cut_clip(place), draw);
    }
}

/// Una raya que no se dobla más que en ángulo recto. Decirlo ajusta lo que se cuenta que ocupa: sus esquinas no acaban lejos de ella.
pub(super) fn line_of(width: f32) -> Stroke {
    Stroke { miter_limit: 2.0, ..Stroke::new(width) }
}

fn is_plain(style: BorderStyle) -> bool {
    matches!(style, BorderStyle::Solid | BorderStyle::Dotted | BorderStyle::Dashed)
}

/// Un punto de un extremo: lo que crece y lo que hay que mover la línea.
type EndDot = Option<(f32, f32)>;

/// Los puntos de los extremos de una línea de puntos finos que hay que dibujar aparte (`EnforceDotsAtEndpoints` de Blink).
fn small_dots(width: i32, length: i32) -> (EndDot, EndDot) {
    let (by_4, by_6) = (length.rem_euclid(4), length.rem_euclid(6));
    let start = match (width, by_4, by_6) {
        (1, _, _) if length % 2 == 0 => Some((1.0, 1.0)),
        (3, _, 0) => Some((1.0, 1.0)),
        (2, 0 | 1, _) | (3, _, 1 | 2) => Some((0.0, -1.0)),
        (2, 3, _) | (3, _, 4 | 5) => Some((0.0, 1.0)),
        _ => None,
    };
    let end = match (width, by_4, by_6) {
        (2, 0, _) | (3, _, 1) => Some((0.0, -1.0)),
        (3, _, 5) => Some((0.0, 1.0)),
        (3, _, 0) => Some((1.0, 1.0)),
        _ => None,
    };
    (start, end)
}

/// Lo que hay entre dos encogimientos de una caja.
fn ring(outer: Rect, radii: Radii, from: Sides, to: Sides) -> Shape {
    let (a, b) = (inset(outer, from), inset(outer, to));
    if radii == SQUARE && (b.width <= 0.0 || b.height <= 0.0) {
        return Shape::Rect(a);
    }
    Shape::ring(a, inner_radii(radii, from), b, inner_radii(radii, to))
}

/// La franja de un lado entre dos distancias del borde de fuera, de esquina a esquina.
fn side_strip(side: usize, r: Rect, from: f32, to: f32) -> Rect {
    match side {
        TOP => Rect::new(r.x, r.y + from, r.width, to - from),
        BOTTOM => Rect::new(r.x, r.bottom() - to, r.width, to - from),
        LEFT => Rect::new(r.x + from, r.y, to - from, r.height),
        _ => Rect::new(r.right() - to, r.y, to - from, r.height),
    }
}

/// La parte de un borde que le toca a un lado: hasta la diagonal de cada esquina, o la esquina entera si `whole` lo dice (la de antes y la de
/// después, en el sentido de las agujas del reloj).
fn side_area(side: usize, outer: Rect, widths: Sides, radii: Radii, whole: [bool; 2]) -> Path {
    // Las esquinas de fuera, y hacia dónde va la diagonal de cada una. Tiene que pasar de la curva de dentro sin llegar a la de enfrente.
    let half = Point::new(outer.width / 2.0, outer.height / 2.0);
    let corner = |i: usize| {
        let (x, y) = match i {
            0 => (widths.left, widths.top),
            1 => (widths.right, widths.top),
            2 => (widths.right, widths.bottom),
            _ => (widths.left, widths.bottom),
        };
        let mut reach = 1.0f32;
        if x > 0.0 && y > 0.0 {
            reach = reach.max(radii[i].0 / x).max(radii[i].1 / y).min((half.x / x).min(half.y / y).max(1.0));
        }
        let (dx, dy) = (x * reach, y * reach);
        let at = match i {
            0 => outer.origin(),
            1 => Point::new(outer.right(), outer.y),
            2 => Point::new(outer.right(), outer.bottom()),
            _ => Point::new(outer.x, outer.bottom()),
        };
        let inward = match i {
            0 => Point::new(dx, dy),
            1 => Point::new(-dx, dy),
            2 => Point::new(-dx, -dy),
            _ => Point::new(dx, -dy),
        };
        (at, at + inward)
    };
    // El lado `i` va de la esquina `i` a la siguiente.
    let ((a, a_in), (b, b_in)) = (corner(side), corner((side + 1) % 4));
    let is_horizontal = side == TOP || side == BOTTOM;
    let straight = |at: Point, inner: Point| {
        if is_horizontal { Point::new(at.x, inner.y) } else { Point::new(inner.x, at.y) }
    };
    let mut path = Path::new();
    path.move_to(a);
    path.line_to(b);
    let b_in = if whole[1] { straight(b, b_in) } else { b_in };
    let a_in = if whole[0] { straight(a, a_in) } else { a_in };
    path.line_to(b_in);
    path.line_to(a_in);
    path.close();
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_guiones_caben_enteros() {
        for length in [50.0f32, 61.0, 99.5, 200.0, 333.0] {
            let gap = best_gap(length, 8.0, 4.0, false);
            let count = (length + gap) / (8.0 + gap);
            assert!((count - count.round()).abs() < 1e-3, "{length}: {count} guiones");
        }
    }

    #[test]
    fn un_relieve_negro_se_aclara_por_donde_le_da_la_luz() {
        assert_eq!(shaded(Color::BLACK, TOP, BorderStyle::Outset).to_rgba8(), Color::from_hex(0xa8a8a8).to_rgba8());
        assert_eq!(shaded(Color::BLACK, BOTTOM, BorderStyle::Outset).to_rgba8(), Color::from_hex(0x545454).to_rgba8());
        // Medidos en Chromium: el color, el lado oscuro y el claro.
        for (color, dark, light) in [
            (0x000000, 0x545454, 0xa8a8a8),
            (0x1a1a1a, 0x6e6e6e, 0xc2c2c2),
            (0x222222, 0x000000, 0x767676),
            (0x666666, 0x111111, 0xbababa),
            (0xdddddd, 0x898989, 0xffffff),
            (0xeeeeee, 0x9a9a9a, 0xeeeeee),
            (0xffffff, 0xababab, 0xffffff),
            (0xff0000, 0xab0000, 0xff0000),
            (0x440000, 0x980000, 0xed0000),
            (0x3366cc, 0x1e3c78, 0x3f7fff),
            (0x55bb22, 0x2e6712, 0x74ff2e),
        ] {
            let shade = |side| shaded(Color::from_hex(color), side, BorderStyle::Inset).to_rgba8();
            assert_eq!(shade(LEFT), Color::from_hex(dark).to_rgba8(), "lado oscuro de {color:06x}");
            assert_eq!(shade(RIGHT), Color::from_hex(light).to_rgba8(), "lado claro de {color:06x}");
        }
    }

    #[test]
    fn las_franjas_de_un_borde_doble() {
        let side = |width| Side { width, style: BorderStyle::Double, color: Color::BLACK };
        let bands = |width| side(width).stripes(TOP).iter().map(|s| (s.0, s.1)).collect::<Vec<_>>();
        assert_eq!(bands(3.0), [(0.0, 1.0), (2.0, 3.0)]);
        assert_eq!(bands(4.0), [(0.0, 1.0), (3.0, 4.0)]);
        assert_eq!(bands(6.0), [(0.0, 2.0), (4.0, 6.0)]);
    }
}
