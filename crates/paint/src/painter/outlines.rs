//! Contornos (`outline`): no ocupan sitio y van encima del contenido de su capa.

use faro_base::hash::HashMap;
use std::sync::Arc;

use faro_base::{Color, Path, Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::{BorderStyle, OutlineStyle};
use faro_gfx::{LineJoin, Stroke};
use faro_layout::{BoxId, LineItem};

use super::borders::Side;
use super::boxes::{Frame, radii};
use super::{Painter, Place};
use crate::list::{Draw, Paint, Radii, SQUARE};

/// El anillo de foco no es más fino que esto.
const MIN_FOCUS_RING: f32 = 3.0;

impl Painter<'_> {
    /// El contorno de un bloque.
    pub(super) fn outline(&mut self, id: BoxId, place: &Place) {
        let tree = self.tree;
        let b = &tree[id];
        if b.is_fragmented() || !has_outline(&b.style) || !self.is_visible(id) || id == tree.root() || self.only_text {
            return;
        }
        let area = b.border_box().translate(place.at);
        if !self.is_in_column(area, place) || self.is_outline_out_of_sight(&b.style, area, place) {
            return;
        }
        let rect = self.snap(self.stretched(area, place));
        let corners = radii(&b.style, rect.width, rect.height);
        self.outline_around(&b.style, &[rect], corners, place);
    }

    /// Los de lo que se ha pintado con un bloque: el suyo, si `own`, y los de las cajas en línea de sus líneas.
    pub(super) fn block_outlines(&mut self, id: BoxId, place: &Place, own: bool) {
        if own {
            self.outline(id, place);
        }
        if self.tree[id].lines.iter().any(|line| line.items.iter().any(|item| self.item_has_outline(item))) {
            for at in self.line_places(id, place) {
                self.inline_outlines(id, &at, None);
            }
        }
    }

    fn item_has_outline(&self, item: &LineItem) -> bool {
        matches!(item, LineItem::Inline(fragment) if has_outline(self.style(fragment.id)))
    }

    /// Los de las cajas en línea de un bloque. Una caja que ocupa varias líneas lleva uno que rodea todos sus trozos. Con `only`, solo los de esa
    /// caja en línea y lo que lleva dentro, y `id` es ella misma.
    pub(super) fn inline_outlines(&mut self, id: BoxId, place: &Place, only: Option<BoxId>) {
        let tree = self.tree;
        let Some(owner) = (if only.is_some() { tree.container(id) } else { Some(id) }).filter(|_| !self.only_text)
        else {
            return;
        };
        let mut found: Vec<(BoxId, Vec<Rect>)> = Vec::new();
        if let Some(only) = only {
            if has_outline(self.style(only)) && self.is_visible(only) {
                let lines = tree.places(only).map(|(n, item)| (&tree[owner].lines[n], item));
                let lines = lines.filter(|(line, _)| self.is_in_column(line.rect.translate(place.at), place));
                let rects = lines.filter_map(|(line, item)| match &line.items[item] {
                    LineItem::Inline(fragment) => Some(self.snap(fragment.rect.translate(place.at))),
                    _ => None,
                });
                found.push((only, rects.collect()));
                found.retain(|(_, rects)| !rects.is_empty());
            }
            return self.outlines_of(found, place);
        }
        // Dónde está cada una en la lista.
        let mut known: HashMap<BoxId, usize> = HashMap::default();
        for line in &tree[owner].lines {
            if !self.is_in_column(line.rect.translate(place.at), place) {
                continue;
            }
            let mut skip = 0;
            for item in &line.items {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let LineItem::Inline(fragment) = item else { continue };
                if self.scene.stacking.layer_at(fragment.id).is_some() {
                    skip = fragment.inside;
                    continue;
                }
                if has_outline(self.style(fragment.id)) && self.is_visible(fragment.id) {
                    let rect = self.snap(fragment.rect.translate(place.at));
                    let at = *known.entry(fragment.id).or_insert(found.len());
                    match found.get_mut(at) {
                        Some((_, rects)) => rects.push(rect),
                        None => found.push((fragment.id, vec![rect])),
                    }
                }
            }
        }
        self.outlines_of(found, place);
    }

    fn outlines_of(&mut self, found: Vec<(BoxId, Vec<Rect>)>, place: &Place) {
        for (id, rects) in found {
            let style = self.style(id);
            let corners = rects.first().map_or(SQUARE, |r| radii(style, r.width, r.height));
            self.outline_around(style, &rects, corners, place);
        }
    }

    fn outline_around(&mut self, style: &ComputedStyle, rects: &[Rect], corners: Radii, place: &Place) {
        let is_ring = *style.outline_style() == OutlineStyle::Auto;
        let width = if is_ring { style.outline_width().0.max(MIN_FOCUS_RING) } else { style.outline_width().0 };
        let color = style.outline_color().to_srgb(*style.color());
        let offset = style.outline_offset().0;
        if is_ring {
            self.focus_ring(rects, corners, offset, width, color, place);
            return;
        }
        if let [rect] = rects {
            // Hacia dentro no se puede encoger más que la caja.
            let offset = offset.max(-(rect.width.min(rect.height) / 2.0) - width);
            let outer = rect.outset(Sides::all(offset + width));
            if outer.width <= 0.0 || outer.height <= 0.0 {
                return;
            }
            let border = Sides::all(width.min(outer.width / 2.0).min(outer.height / 2.0));
            let radii = grown(corners, offset + width);
            let frame = Frame { rect: outer, radii, border, padding: Sides::default() };
            let side = Side { width, style: border_style(*style.outline_style()), color }.simplified();
            self.border_lines(&frame, &[side; 4], place);
            return;
        }
        // Varios trozos: una sola línea por el borde de todos juntos.
        let grown: Vec<Rect> = rects.iter().map(|r| r.outset(Sides::all(offset + width))).collect();
        let path = union_outline(&grown, width / 2.0);
        let stroke = Stroke { join: LineJoin::Miter, ..Stroke::new(width) };
        let draw = Draw::Stroke(Arc::new(path), stroke, Paint::Color(color));
        self.out.add(place.space, self.cut_clip(place), draw);
    }

    /// El anillo de foco del navegador: redondeado, y con una línea clara por fuera para que se vea también sobre fondos oscuros.
    fn focus_ring(&mut self, rects: &[Rect], corners: Radii, offset: f32, width: f32, color: Color, place: &Place) {
        // La mitad de la línea cae por dentro del contorno, menos un poco.
        let reach = offset + width / 2.0 - 1.0;
        let path = if let [rect] = rects {
            let radii = if corners == SQUARE { [(2.0, 2.0); 4] } else { grown(corners, reach) };
            Path::elliptical_rect(rect.outset(Sides::all(reach)), radii)
        } else {
            let grown: Vec<Rect> = rects.iter().map(|r| r.outset(Sides::all(offset + width))).collect();
            union_outline(&grown, offset + width - reach)
        };
        let line = |width: f32| Stroke { join: LineJoin::Round, ..Stroke::new(width) };
        let path = Arc::new(path);
        let clip = self.cut_clip(place);
        self.out.add(place.space, clip, Draw::Stroke(path, line(width - 1.0), Paint::Color(color)));
    }
}

pub(super) fn has_outline(style: &ComputedStyle) -> bool {
    *style.outline_style() != OutlineStyle::None && style.outline_width().0 > 0.0
}

fn border_style(style: OutlineStyle) -> BorderStyle {
    BorderStyle::from_keyword(style.as_str()).unwrap_or(BorderStyle::Solid)
}

/// Los radios de una caja que crece `by` por cada lado. Las esquinas rectas siguen siendo rectas.
fn grown(radii: Radii, by: f32) -> Radii {
    radii.map(|(x, y)| if x > 0.0 && y > 0.0 { ((x + by).max(0.0), (y + by).max(0.0)) } else { (0.0, 0.0) })
}

/// El borde de la unión de unos rectángulos, encogido `by` hacia dentro.
fn union_outline(rects: &[Rect], by: f32) -> Path {
    // Se reparte el plano en una cuadrícula con todos los bordes y se recorren las aristas entre una casilla llena y una vacía.
    let sorted = |values: Vec<f32>| {
        let mut values = values;
        values.sort_by(f32::total_cmp);
        values.dedup();
        values
    };
    let xs = sorted(rects.iter().flat_map(|r| [r.x, r.right()]).collect());
    let ys = sorted(rects.iter().flat_map(|r| [r.y, r.bottom()]).collect());
    let (columns, rows) = (xs.len().saturating_sub(1), ys.len().saturating_sub(1));
    if columns == 0 || rows == 0 || columns.saturating_mul(rows) > 1 << 16 {
        let mut path = Path::new();
        rects.iter().for_each(|r| path.add_rect(r.inset(Sides::all(by))));
        return path;
    }
    // Cuántos rectángulos tapan cada casilla. En las esquinas de cada uno se apunta dónde empieza y dónde acaba, y se suma todo al final: así da
    // igual cuántas tape.
    let mut depth = vec![0_i32; (columns + 1) * (rows + 1)];
    let place = |sorted: &[f32], value: f32| sorted.partition_point(|v| v.total_cmp(&value).is_lt());
    for r in rects {
        let (left, right) = (place(&xs, r.x), place(&xs, r.right()));
        let (top, bottom) = (place(&ys, r.y), place(&ys, r.bottom()));
        if left < right && top < bottom {
            for (i, j, by) in [(left, top, 1), (right, top, -1), (left, bottom, -1), (right, bottom, 1)] {
                depth[j * (columns + 1) + i] += by;
            }
        }
    }
    for at in 0..depth.len() {
        let (i, j) = (at % (columns + 1), at / (columns + 1));
        let left = if i > 0 { depth[at - 1] } else { 0 };
        let above = if j > 0 { depth[at - columns - 1] } else { 0 };
        let both = if i > 0 && j > 0 { depth[at - columns - 2] } else { 0 };
        depth[at] += left + above - both;
    }
    let is_full = |i: isize, j: isize| {
        let is_inside = i >= 0 && j >= 0 && (i as usize) < columns && (j as usize) < rows;
        is_inside && depth[j as usize * (columns + 1) + i as usize] > 0
    };
    // Cada arista va con lo lleno a su derecha: así los contornos salen en el sentido de las agujas del reloj.
    let mut edges: Vec<((usize, usize), (usize, usize))> = Vec::new();
    for j in 0..rows as isize {
        for i in 0..columns as isize {
            if !is_full(i, j) {
                continue;
            }
            let (x, y) = (i as usize, j as usize);
            if !is_full(i, j - 1) {
                edges.push(((x, y), (x + 1, y)));
            }
            if !is_full(i + 1, j) {
                edges.push(((x + 1, y), (x + 1, y + 1)));
            }
            if !is_full(i, j + 1) {
                edges.push(((x + 1, y + 1), (x, y + 1)));
            }
            if !is_full(i - 1, j) {
                edges.push(((x, y + 1), (x, y)));
            }
        }
    }
    // Por dónde se sigue desde cada punto. De los que tocan dos casillas en diagonal salen dos aristas.
    let mut next: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::default();
    for (from, to) in &edges {
        next.entry(*from).or_default().push(*to);
    }
    let mut path = Path::new();
    let mut corners: Vec<(usize, usize)> = Vec::new();
    while let Some((start, _)) = edges.pop() {
        let Some(mut at) = next.get_mut(&start).and_then(Vec::pop) else { continue };
        corners.clear();
        corners.push(start);
        while at != start {
            corners.push(at);
            let Some(to) = next.get_mut(&at).and_then(Vec::pop) else { break };
            at = to;
        }
        // Los puntos de en medio de una recta sobran: solo cuentan las esquinas.
        let len = corners.len();
        let mut is_first = true;
        for i in 0..len {
            let (before, at, after) = (corners[(i + len - 1) % len], corners[i], corners[(i + 1) % len]);
            if (before.0 == at.0) == (at.0 == after.0) {
                continue;
            }
            // Hacia dentro es a la derecha de cada arista: una de las dos es vertical y la otra horizontal.
            let (mut x, mut y) = (xs[at.0], ys[at.1]);
            for (from, to) in [(before, at), (at, after)] {
                if from.1 == to.1 {
                    y += if to.0 > from.0 { by } else { -by };
                } else {
                    x -= if to.1 > from.1 { by } else { -by };
                }
            }
            let point = faro_base::Point::new(x, y);
            if std::mem::take(&mut is_first) { path.move_to(point) } else { path.line_to(point) }
        }
        path.close();
    }
    path
}

#[cfg(test)]
mod tests {
    use faro_base::FillRule;

    use super::*;

    #[test]
    fn el_borde_de_dos_lineas_es_uno_solo() {
        let lines = [Rect::new(50.0, 0.0, 50.0, 11.0), Rect::new(0.0, 10.0, 70.0, 10.0)];
        let path = union_outline(&lines, 0.0);
        let moves = path.cmds().iter().filter(|c| matches!(c, faro_base::PathCmd::MoveTo(_))).count();
        assert_eq!(moves, 1);
        assert_eq!(path.bounds(), Some(Rect::new(0.0, 0.0, 100.0, 20.0)));
        assert!(path.contains(faro_base::Point::new(60.0, 5.0), FillRule::NonZero));
        assert!(!path.contains(faro_base::Point::new(20.0, 5.0), FillRule::NonZero));
        // Encogido, sigue siendo uno solo aunque los dos trozos ya no se toquen.
        let inner = union_outline(&lines, 1.0);
        assert_eq!(inner.bounds(), Some(Rect::new(1.0, 1.0, 98.0, 18.0)));
        assert!(inner.contains(faro_base::Point::new(60.0, 10.5), FillRule::NonZero));
    }
}
