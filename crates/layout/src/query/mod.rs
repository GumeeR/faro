//! Preguntas sobre la geometría ya calculada: las de JavaScript (`getBoundingClientRect`, `offsetTop`…), las de la selección y las del ratón.

mod anchor;
mod descent;
mod element;
mod hit;
mod sight;
mod text;

use faro_base::{FillRule, Lu, Path, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{
    AutoOr, BlendMode, ClipPath, ColumnSpan, Corners, Direction, GeometryBox, Isolation, LengthOrPercentage, Matrix4,
    NoneOr, PositionScheme, TextBoxTrim, TransformStyle,
};
use faro_dom::NodeId;

pub use hit::Hit;
pub use sight::{Ride, Sight};
pub use text::TextPosition;

use crate::scroll::ScrollOffsets;
use crate::sizing;
use crate::stacking::creates_stacking_context;
use crate::tree::{BoxId, BoxKind, ColumnSlice, LayoutTree, Line, LineItem};

/// Hasta dónde se sube al pasar unos rectángulos de las coordenadas de una caja a las de otra que la contiene.
#[derive(Clone, Copy)]
enum Until<'a> {
    /// Hasta la ventana, contando transformaciones y desplazamientos: donde se ve.
    Viewport(&'a ScrollOffsets),
    /// Hasta la caja de borde de un antepasado y sin contarlos: donde lo ha puesto la maquetación.
    Ancestor(BoxId, &'a ScrollOffsets),
    /// Hasta la caja de borde de una caja con barra, contándolo todo y también lo que se ha desplazado ella: dónde se ve dentro de ella.
    Scroller(BoxId, &'a ScrollOffsets),
    /// Hasta la caja de borde de un antepasado, contándolo todo menos lo que se ha desplazado él: dónde está entre lo que contiene.
    Content(BoxId, &'a ScrollOffsets),
}

impl LayoutTree {
    /// Lo que ocupa un nodo en la ventana (`getBoundingClientRect`). Vacío y en el origen si no tiene ninguna caja.
    pub fn bounding_rect(&self, node: NodeId, scroll: &ScrollOffsets) -> Rect {
        // Los vacíos no cuentan mientras haya alguno que no lo sea, y si lo son todos vale el último. Es lo que hace Chromium.
        self.client_rects(node, scroll)
            .into_iter()
            .reduce(|all, r| if all.is_empty() { r } else { all.union(&r) })
            .unwrap_or_default()
    }

    /// Cada trozo de un nodo en la ventana (`getClientRects`): uno por caja, por línea o por columna.
    pub fn client_rects(&self, node: NodeId, scroll: &ScrollOffsets) -> Vec<Rect> {
        self.pieces(node, scroll)
            .into_iter()
            .flat_map(|(id, rects)| {
                // Los trozos que están en las líneas de otra caja se mueven con lo que tiene dentro.
                let is_own = self.boxes_of(node).contains(&id);
                let moved = if is_own { Point::default() } else { self.scroll_offset(id, scroll) };
                let rects = rects.into_iter().map(|r| r.translate(-moved)).collect();
                self.raise(id, rects, Until::Viewport(scroll))
            })
            .collect()
    }

    /// Pasa un rectángulo de las coordenadas de una caja a las de la ventana. Da varios si lo parten las columnas.
    pub fn to_viewport(&self, id: BoxId, rect: Rect<Lu>, scroll: &ScrollOffsets) -> Vec<Rect> {
        self.raise(id, vec![rect], Until::Viewport(scroll))
    }

    /// Lo que ocupa una caja entre lo que contiene otra, con todos sus trozos y contando lo que la mueve y la transforma por el camino.
    pub(crate) fn rect_inside(&self, id: BoxId, ancestor: BoxId, scroll: &ScrollOffsets) -> Rect<Lu> {
        let (at, rect) = if self[id].is_fragmented() {
            let lines = self.whole_container(id).unwrap_or(ancestor);
            let moved = if lines == ancestor { Point::default() } else { self.scroll_offset(lines, scroll) };
            (lines, self.whole_inline(id).translate(self.stuck_offset(id, scroll) - moved))
        } else {
            (id, self[id].border_box())
        };
        self.seen_in(at, rect, Until::Content(ancestor, scroll))
    }

    /// Lo que ocupa un rectángulo de una caja tal como se ve por la ventanilla de otra que la contiene.
    pub(crate) fn rect_in_view(&self, id: BoxId, rect: Rect<Lu>, ancestor: BoxId, scroll: &ScrollOffsets) -> Rect<Lu> {
        self.seen_in(id, rect, Until::Scroller(ancestor, scroll))
    }

    fn seen_in(&self, id: BoxId, rect: Rect<Lu>, until: Until<'_>) -> Rect<Lu> {
        let whole = self.raise(id, vec![rect], until).into_iter().reduce(|all, r| all.union(&r)).unwrap_or_default();
        let (low, high) =
            (|v: f32| Lu::from_f32((v * 64.0).floor() / 64.0), |v: f32| Lu::from_f32((v * 64.0).ceil() / 64.0));
        Rect::from_edges(low(whole.x), low(whole.y), high(whole.right()), high(whole.bottom()))
    }

    /// Los trozos de un nodo, cada grupo en las coordenadas de la caja que lo acompaña.
    fn pieces(&self, node: NodeId, scroll: &ScrollOffsets) -> Vec<(BoxId, Vec<Rect<Lu>>)> {
        let boxes = self.boxes_of(node);
        let mut out = Vec::with_capacity(boxes.len());
        for (i, &id) in boxes.iter().enumerate() {
            if i > 0 && self[id].continues.0 {
                let stuck = self.stuck_offset(id, scroll);
                let strips = self.blocks_between(boxes[i - 1], id);
                out.extend(strips.map(|(at, rects)| {
                    let parts = rects.into_iter().flat_map(|r| self.slice(at, r));
                    (at, parts.map(|r| r.translate(stuck)).collect())
                }));
            }
            if self[id].is_fragmented() {
                // Las líneas que un contenedor reparte en columnas van enteras a la suya, aunque alguna letra sobresalga.
                out.extend(self.container(id).map(|container| {
                    let stuck = self.stuck_offset(id, scroll);
                    let shown = |(y, rect): (Lu, Rect<Lu>)| rect.translate(self.column_shift(container, y) + stuck);
                    let rects = if self.is_bare(id) {
                        let mut parts = Vec::new();
                        for (line, item) in self.places(id) {
                            self.parts_of(&self[container].lines[line], item, &mut parts);
                        }
                        parts.into_iter().map(shown).collect()
                    } else {
                        self.fragment_lines(id).map(shown).collect()
                    };
                    (container, rects)
                }));
            } else {
                out.push((id, vec![self[id].border_box()]));
            }
        }
        out
    }

    /// Es una caja en línea que no pinta nada suyo y en la que todo está a la misma altura. Chromium no la guarda: lo que mide es lo que miden las
    /// cosas que contiene, así que con un botón dentro mide lo que el botón, y no lo que sus letras como dice la norma.
    pub(crate) fn is_bare(&self, id: BoxId) -> bool {
        let b = &self[id];
        let s = &*b.style;
        matches!(b.kind, BoxKind::Inline)
            && !b.is_uneven
            && has_no_margin(s)
            && b.border == Sides::default()
            && [s.padding_top(), s.padding_right(), s.padding_bottom(), s.padding_left()].iter().all(|p| p.is_zero())
            && !s.has_decorations()
            && !b.is_positioned()
            && !creates_stacking_context(self, id)
            && b.continues == (false, false)
            && *s.text_box_trim() == TextBoxTrim::None
    }

    /// Lo que ocupa cada cosa que contiene el trozo de una caja en línea que está en ese lugar de una línea, con la altura a la que empieza la
    /// línea.
    fn parts_of(&self, line: &Line, at: usize, out: &mut Vec<(Lu, Rect<Lu>)>) {
        let LineItem::Inline(own) = &line.items[at] else { return };
        if !line.concealed.is_empty() {
            // Lo que tapan los puntos suspensivos también cuenta.
            out.push((line.rect.y, own.rect));
            return;
        }
        let inside = &line.items[at + 1..=at + own.inside as usize];
        let from = out.len();
        let mut k = 0;
        while let Some(item) = inside.get(k) {
            k += 1;
            match item {
                LineItem::Text(text) => out.push((line.rect.y, text.rect)),
                LineItem::Inline(fragment) if self.is_bare(fragment.id) && fragment.inside > 0 => {}
                LineItem::Inline(fragment) => {
                    out.push((line.rect.y, fragment.rect));
                    k += fragment.inside as usize;
                }
                LineItem::Atomic(_) => {}
            }
        }
        if out.len() == from {
            out.push((line.rect.y, own.rect));
        }
    }

    /// Los trozos de una caja en línea, de un texto o de un `<br>`, en las coordenadas de su contenedor.
    pub fn fragments(&self, id: BoxId) -> Vec<Rect<Lu>> {
        self.fragment_lines(id).map(|(_, rect)| rect).collect()
    }

    /// Lo que ocupa una caja en línea con los bloques que la han partido, en las coordenadas de su
    /// [`whole_container`](Self::whole_container).
    pub(crate) fn whole_inline(&self, inline: BoxId) -> Rect<Lu> {
        let pieces = self.pieces_of(inline);
        let mut rects = if pieces.is_empty() { self.fragments(inline) } else { Vec::new() };
        for (i, &piece) in pieces.iter().enumerate() {
            let at = self.container(piece).map_or(Point::default(), |lines| self[lines].rect.origin());
            rects.extend(self.fragments(piece).into_iter().map(|r| r.translate(at)));
            if i > 0 {
                rects.extend(self.blocks_between(pieces[i - 1], piece).into_iter().flat_map(|(_, strips)| strips));
            }
        }
        rects.into_iter().reduce(|a, b| a.union(&b)).unwrap_or_default()
    }

    /// Los bloques que parten en dos una caja en línea también son parte de ella: una franja de todo el ancho de su contenedor, o de una de sus columnas.
    pub(super) fn blocks_between(&self, before: BoxId, after: BoxId) -> Option<(BoxId, Vec<Rect<Lu>>)> {
        let block = |id| self.ancestors(id).find(|a| !self[*a].is_fragmented());
        let (first, last) = (block(before)?, block(after)?);
        let container = self[first].parent()?;
        let siblings = self[container].children();
        let from = siblings.iter().position(|c| *c == first)?;
        let to = siblings.iter().position(|c| *c == last)?;
        let in_flow = siblings
            .get(from + 1..to)?
            .iter()
            .copied()
            .filter(|c| !self[*c].is_out_of_flow() && self[*c].float.is_none());
        // Desde donde empieza el primero hasta donde acaba el último, aunque alguno suba o baje más. Los que están vacíos solo cuentan si no hay otros.
        let (first, last, _) = in_flow.map(|c| (c, c, self[c].is_collapsed)).reduce(|all, b| match (all.2, b.2) {
            (true, _) => b,
            (_, true) => all,
            _ => (all.0, b.1, false),
        })?;
        let (top, bottom) = (self.resting_rect(first).y - self[first].pushed, self.resting_rect(last).bottom());
        let column = self[container].columns.as_ref().and_then(|columns| columns.slices.first());
        let Rect { x, width, .. } = column.map_or_else(|| self[container].content_box(), |column| column.flow);
        // Se mueven con la caja en línea, y la franja también.
        let x = x + self[first].carried.x;
        Some((container, vec![Rect::new(x, top, width, (bottom - top).non_negative())]))
    }

    /// Lleva unos rectángulos de las coordenadas de una caja a otras de más arriba, y devuelve lo que ocupan allí.
    fn raise(&self, id: BoxId, mut rects: Vec<Rect<Lu>>, until: Until<'_>) -> Vec<Rect> {
        let (stop, scroll, moves) = match until {
            Until::Viewport(scroll) => (self.root(), scroll, true),
            Until::Ancestor(ancestor, scroll) => (ancestor, scroll, false),
            Until::Scroller(scroller, scroll) | Until::Content(scroller, scroll) => (scroller, scroll, true),
        };
        let is_inside = matches!(until, Until::Content(..));
        // Mientras no aparece ninguna transformación se suma en punto fijo, que es exacto.
        let mut matrix: Option<Matrix4> = None;
        let is_block = rects[..] == [self[id].border_box()];
        let mut at = id;
        while at != stop {
            if let Some(own) = self.transform(at).filter(|_| moves) {
                matrix = Some(matrix.map_or(own, |m| own.then_inner(&m)));
            }
            let Some(container) = self.step(at) else { break };
            let mut shift = self.position_in(at, container) + self.stuck_offset(at, scroll);
            let is_scrolled = moves && !(is_inside && container == stop) && !self.is_fixed_to_viewport(at);
            let scrolled = if is_scrolled { self.scroll_offset(container, scroll) } else { Point::default() };
            // En qué columna cae algo no depende de lo que se hayan desplazado.
            let in_columns = self.flows_in_columns(at, container);
            match &mut matrix {
                None if in_columns => {
                    let slice = if is_block { Self::slice_block } else { Self::slice };
                    let pieces = rects.into_iter().flat_map(|r| slice(self, container, r.translate(shift)));
                    rects = pieces.map(|r| r.translate(-scrolled)).collect();
                }
                None => rects.iter_mut().for_each(|r| *r = r.translate(shift - scrolled)),
                Some(m) => {
                    if in_columns {
                        shift = shift + self.column_shift(container, shift.y);
                    }
                    *m = translation(shift - scrolled).then_inner(m);
                    if !m.is_2d() {
                        if let Some(perspective) = self.perspective(container) {
                            *m = perspective.then_inner(m);
                        }
                        if !self.keeps_depth(container) {
                            *m = flattened(m);
                        }
                    }
                }
            }
            at = container;
        }
        rects
            .into_iter()
            .map(|r| match &matrix {
                None => r.to_f32(),
                Some(m) => bounds(m, r.to_f32()),
            })
            .collect()
    }

    /// Lo que contiene una caja no se aplasta en su plano: cada cosa está a su profundidad (`transform-style: preserve-3d`). No puede ser si hay que
    /// dibujarlo de una vez para recortarlo o para aplicarle algún efecto (CSS Transforms 2 §4.1).
    pub fn keeps_depth(&self, id: BoxId) -> bool {
        let b = &self[id];
        let s = &*b.style;
        *s.transform_style() == TransformStyle::Preserve3d
            && b.is_transformable()
            && !b.clips()
            && !matches!(s.clip(), AutoOr::Value(_) if b.is_out_of_flow())
            && *s.opacity() >= 1.0
            && *s.mix_blend_mode() == BlendMode::Normal
            && *s.isolation() == Isolation::Auto
            && s.filter().is_empty()
            && s.backdrop_filter().is_empty()
            && matches!(s.clip_path(), ClipPath::None)
            && s.mask_image().iter().all(|image| matches!(image, NoneOr::None))
    }

    /// El siguiente paso hacia arriba para saber dónde se ve una caja: su bloque contenedor o, si es una caja en línea, quien contiene sus líneas.
    /// Le afectan sus desplazamientos, sus columnas y lo que recorte. `None` en la raíz.
    pub fn step(&self, id: BoxId) -> Option<BoxId> {
        let block = self.containing_block(id)?;
        if self[block].is_fragmented() { self.whole_container(block) } else { Some(block) }
    }

    /// Lo que acaban valiendo `top`, `right`, `bottom` y `left` en una caja que se mueve sin salirse del flujo. Ninguno el lado por el que una `sticky` no se
    /// sujeta a nada.
    pub fn insets_in_flow(&self, id: BoxId) -> Option<Sides<Option<Lu>>> {
        let (b, s) = (&self[id], &*self[id].style);
        if b.position() == PositionScheme::Sticky {
            return b.sticky.as_ref().map(|sticky| sticky.insets);
        }
        let block =
            self.container(id).filter(|_| b.position() == PositionScheme::Relative).map(|block| &self[block])?;
        let room = block.content_box().size();
        let moved = if b.is_fragmented() {
            // Las que están hechas de trozos no apuntan cuánto se han movido.
            let height = (!block.style.height().is_auto()).then_some(room.height);
            sizing::relative_offset(self, id, Size::new(Some(room.width), height))
        } else {
            b.offset
        };
        // Un lado vale lo contrario que el de enfrente. Si se dan los dos, el que no manda vale lo suyo aunque no haya movido nada.
        let own = |side: &AutoOr<LengthOrPercentage>, other: &AutoOr<LengthOrPercentage>, base: Lu| {
            other.value().and(side.value()).map(|side| sizing::length(side, Some(base)))
        };
        let is_rtl = *block.style.direction() == Direction::Rtl;
        let left = own(s.left(), s.right(), room.width).filter(|_| is_rtl).unwrap_or(moved.x);
        let right = own(s.right(), s.left(), room.width).filter(|_| !is_rtl).unwrap_or(-moved.x);
        let bottom = own(s.bottom(), s.top(), room.height).unwrap_or(-moved.y);
        Some(Sides::new(moved.y, right, bottom, left).map(Some))
    }

    /// Está sujeta a la ventana: desplazar la página no la mueve.
    pub fn is_fixed_to_viewport(&self, id: BoxId) -> bool {
        self[id].position() == PositionScheme::Fixed && self.containing_block(id) == Some(self.root())
    }

    /// Está repartida por las columnas de su contenedor.
    pub fn flows_in_columns(&self, id: BoxId, container: BoxId) -> bool {
        self[container].columns.is_some()
            && !self[id].is_out_of_flow()
            && !(self[id].parent() == Some(container) && *self[id].style.column_span() == ColumnSpan::All)
    }

    /// Parte un rectángulo de la columna continua de un contenedor en los trozos que caen en cada columna, ya en su sitio.
    pub fn slice(&self, container: BoxId, rect: Rect<Lu>) -> Vec<Rect<Lu>> {
        let Some(columns) = &self[container].columns else { return vec![rect] };
        let mut out = Vec::new();
        // Van de arriba abajo. Con miles de columnas no se pueden mirar todas para cada línea.
        let from = columns.slices.partition_point(|s| s.flow.bottom() < rect.y).min(columns.slices.len().max(1) - 1);
        let to = columns.slices.partition_point(|s| s.flow.y <= rect.bottom()).max(from + 1);
        for (i, slice) in columns.slices.iter().enumerate().take(to).skip(from) {
            // De la primera se puede salir por arriba, y de la última, por abajo.
            let is_last = i + 1 == columns.slices.len();
            let top = if i == 0 { rect.y } else { rect.y.max(slice.flow.y) };
            let mut bottom = if is_last { rect.bottom() } else { rect.bottom().min(slice.flow.bottom()) };
            if !is_last && top < bottom && rect.bottom() > slice.flow.bottom() {
                bottom = bottom.max(slice.flow.y + slice.height);
            }
            // Lo que no tiene altura está en la columna en la que empieza.
            if top < bottom || (rect.height == Lu::ZERO && slice.flow.y <= rect.y && rect.y < slice.flow.bottom()) {
                out.push(Rect::from_edges(rect.x, top, rect.right(), bottom.max(top)).translate(slice.shift));
            }
        }
        if out.is_empty() {
            out.push(rect.translate(self.column_shift(container, rect.y)));
        }
        out
    }

    /// Lo mismo para la caja de un bloque. Uno sin altura que está justo en un corte se queda en la columna de arriba.
    fn slice_block(&self, container: BoxId, rect: Rect<Lu>) -> Vec<Rect<Lu>> {
        let slices = self[container].columns.as_ref().map_or(&[][..], |columns| &columns.slices);
        let at = slices.partition_point(|s| s.flow.bottom() < rect.y);
        match slices.get(at).filter(|s| s.flow.y <= rect.y) {
            Some(slice) if rect.height == Lu::ZERO => vec![rect.translate(slice.shift)],
            _ => self.slice(container, rect),
        }
    }

    /// Lo que crece una caja repartida en columnas: en cada corte llega hasta el final de la columna, aunque lo suyo se acabara antes.
    fn stretch(&self, id: BoxId) -> Lu {
        let mut rect = self[id].border_box();
        let mut at = id;
        while let Some(container) = self.step(at) {
            rect = rect.translate(self.position_in(at, container));
            if self.flows_in_columns(at, container) {
                let height = self.slice(container, rect).iter().map(|r| r.height).sum::<Lu>();
                return (height - rect.height).non_negative();
            }
            at = container;
        }
        Lu::ZERO
    }

    /// Lo que hay que sumar a una altura de la columna continua para llevarla a su columna.
    fn column_shift(&self, container: BoxId, y: Lu) -> Point<Lu> {
        let Some(columns) = &self[container].columns else { return Point::default() };
        let slices = &columns.slices;
        slices
            .get(slices.partition_point(|s| s.flow.bottom() <= y))
            .or(slices.last())
            .map_or(Point::default(), |s| s.shift)
    }

    /// Lo contrario: de un sitio de la caja al de la columna continua que se ve en él. `None` si ahí no llega ninguna columna. Entre dos, la más
    /// cercana.
    fn to_flow(&self, container: BoxId, p: Spot) -> Option<Spot> {
        let Some(columns) = &self[container].columns else { return Some(p) };
        let last = columns.slices.len().checked_sub(1)?;
        let far = |s: &ColumnSlice| {
            let (left, right) = ((s.flow.x + s.shift.x).to_f32(), (s.flow.right() + s.shift.x).to_f32());
            (left - p.at.x).max(p.at.x - right).max(0.0)
        };
        let here = columns.slices.iter().enumerate().filter(|(i, s)| {
            // Por encima de la primera y por debajo de la última solo puede haber lo que se salga de ellas.
            let top = s.flow.y + s.shift.y;
            (*i == 0 || p.at.y >= top.to_f32()) && (*i == last || p.at.y < (top + s.height.max(s.flow.height)).to_f32())
        });
        let (i, slice) = here.min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)))?;
        let p = p.moved(-slice.shift.to_f32());
        Some(if i == last { p } else { p.cut_at(slice.flow.bottom().to_f32()) })
    }

    /// Un punto de la ventana en las coordenadas de una caja, deshaciendo desplazamientos y transformaciones. `None` si en ese punto la
    /// recorta alguna de las que la contienen, si está de espaldas y no se ve, o si ahí no llega la columna en la que está.
    pub fn from_viewport(&self, id: BoxId, point: Point, scroll: &ScrollOffsets) -> Option<Point> {
        self.lower(id, Spot::point(point), scroll).map(|spot| spot.at)
    }

    /// El contenido de una caja se ve en ese sitio: no lo recorta ella. El sitio va en sus coordenadas.
    fn shows(&self, id: BoxId, spot: &Spot) -> bool {
        let Some(area) = self.content_clip(id) else { return true };
        let b = &self[id];
        // Las esquinas solo son redondas si recorta por los dos ejes y sin dejar asomar nada.
        spot.touches(&area.to_f32()) && (area != b.view_box() || self.is_in_corners(id, spot, b.border.map(Lu::to_f32)))
    }

    /// Radios de las esquinas de la caja de borde: arriba a la izquierda y sigue como las agujas del reloj, cada una `(horizontal, vertical)`.
    /// Ya van reducidos si no caben (CSS Backgrounds 3 §5.5).
    pub fn corner_radii(&self, id: BoxId) -> [(f32, f32); 4] {
        let b = &self[id];
        if matches!(b.kind, BoxKind::Table(_)) && b.collapsed_border.is_some() {
            return [(0.0, 0.0); 4];
        }
        let (s, size) = (&*b.style, b.decorated_box().to_f32().size());
        let corners = Corners {
            top_left: s.border_top_left_radius().clone(),
            top_right: s.border_top_right_radius().clone(),
            bottom_right: s.border_bottom_right_radius().clone(),
            bottom_left: s.border_bottom_left_radius().clone(),
        };
        // Una esquina a la que le falta un radio es recta.
        corners.resolve(size.width, size.height).map(|r| if r.0 <= 0.0 || r.1 <= 0.0 { (0.0, 0.0) } else { r })
    }

    /// El recorte de `clip`, la propiedad antigua, en las coordenadas de la caja. Solo cuenta en lo que está fuera del flujo, y recorta la caja con
    /// todo lo que contiene.
    pub fn clip_rect(&self, id: BoxId) -> Option<Rect<Lu>> {
        let b = &self[id];
        let AutoOr::Value(clip) = b.style.clip() else { return None };
        if !b.is_out_of_flow() {
            return None;
        }
        let area = b.border_box();
        let side = |i: usize, auto: Lu| clip.sides[i].value().map_or(auto, |v| Lu::from_f32(v.0));
        let (left, top) = (side(3, Lu::ZERO), side(0, Lu::ZERO));
        let (right, bottom) = (side(1, area.width), side(2, area.height));
        Some(Rect::new(left, top, (right - left).non_negative(), (bottom - top).non_negative()))
    }

    /// El recorte de `clip-path`, en las coordenadas de la caja o, si está hecha de trozos, en las de su contenedor. `None` si no tiene, o si es
    /// un `<clipPath>` de SVG.
    pub fn clip_path(&self, id: BoxId) -> Option<(Path, FillRule)> {
        let b = &self[id];
        let ClipPath::Shape(shape, reference) = b.style.clip_path() else { return None };
        let border_box = if b.is_fragmented() {
            self.fragments(id).into_iter().reduce(|a, b| a.union(&b)).unwrap_or_default()
        } else {
            b.decorated_box()
        };
        let area = match reference {
            GeometryBox::MarginBox => border_box.outset(b.margin),
            GeometryBox::PaddingBox => border_box.inset(b.border),
            GeometryBox::ContentBox | GeometryBox::FillBox => border_box.inset(b.border).inset(b.padding),
            _ => border_box,
        };
        Some(match shape {
            Some(shape) => shape.to_path(area.to_f32()),
            // La caja sola lleva sus esquinas redondeadas.
            None => {
                let inset = Sides::new(
                    area.y - border_box.y,
                    border_box.right() - area.right(),
                    border_box.bottom() - area.bottom(),
                    area.x - border_box.x,
                );
                let inset = inset.map(Lu::to_f32);
                let [tl, tr, br, bl] = self.corner_radii(id);
                let shrink =
                    |r: (f32, f32), x: f32, y: f32| if r.0 <= x || r.1 <= y { (0.0, 0.0) } else { (r.0 - x, r.1 - y) };
                let radii = [
                    shrink(tl, inset.left, inset.top),
                    shrink(tr, inset.right, inset.top),
                    shrink(br, inset.right, inset.bottom),
                    shrink(bl, inset.left, inset.bottom),
                ];
                (Path::elliptical_rect(area.to_f32(), radii), FillRule::NonZero)
            }
        })
    }

    /// Un sitio que está en el rectángulo de la caja, metido `inset` hacia dentro, está también dentro de sus esquinas redondeadas.
    fn is_in_corners(&self, id: BoxId, spot: &Spot, inset: Sides) -> bool {
        let radii = self.corner_radii(id);
        if radii.iter().all(|r| *r == (0.0, 0.0)) {
            return true;
        }
        let r = self[id].decorated_box().to_f32().inset(inset);
        let [tl, tr, br, bl] = radii;
        let is_inside = |p: Point| {
            let corners = [
                (tl.0 - inset.left, tl.1 - inset.top, p.x - r.x, p.y - r.y),
                (tr.0 - inset.right, tr.1 - inset.top, r.right() - p.x, p.y - r.y),
                (br.0 - inset.right, br.1 - inset.bottom, r.right() - p.x, r.bottom() - p.y),
                (bl.0 - inset.left, bl.1 - inset.bottom, p.x - r.x, r.bottom() - p.y),
            ];
            corners.iter().all(|&(rx, ry, dx, dy)| {
                if rx <= 0.0 || ry <= 0.0 || dx >= rx || dy >= ry {
                    return true;
                }
                let (x, y) = ((rx - dx) / rx, (ry - dy) / ry);
                x * x + y * y <= 1.0
            })
        };
        spot.corners().into_iter().any(is_inside)
    }
}

/// El sitio por el que se pregunta: un punto, o el píxel entero que empieza en él. Al deshacer transformaciones deja de ser un cuadrado.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Spot {
    at: Point,
    /// Sus dos lados. Cero si es un punto.
    sides: [Point; 2],
    /// Es el borde por el que se corta una columna: solo toca lo que sigue por los dos lados.
    is_cut: bool,
    /// Dónde está el origen de las coordenadas en las de la última transformación, o en las de la ventana si no hay ninguna.
    origin: Point,
}

impl Spot {
    fn point(at: Point) -> Spot {
        Spot { at, sides: [Point::default(); 2], is_cut: false, origin: Point::default() }
    }

    /// Un píxel. Es lo que mira el navegador: con un punto, una raya más fina que un píxel no se podría pulsar casi nunca.
    fn pixel(at: Point) -> Spot {
        Spot { at, sides: [Point::new(1.0, 0.0), Point::new(0.0, 1.0)], is_cut: false, origin: Point::default() }
    }

    fn moved(self, by: Point) -> Spot {
        Spot { at: self.at + by, origin: self.origin - by, ..self }
    }

    /// Lo mismo que [`touches`](Self::touches) con un texto, que cuenta por píxeles enteros.
    fn touches_text(&self, r: &Rect) -> bool {
        let snap = |v: f32, origin: f32| (v + origin + 0.5).floor() - origin;
        let (x, y) = (snap(r.x, self.origin.x), snap(r.y, self.origin.y));
        self.touches(&Rect::from_edges(x, y, snap(r.right(), self.origin.x), snap(r.bottom(), self.origin.y)))
    }

    /// El mismo sitio en una columna que se corta a la altura `end`. Lo que hay más abajo hasta el final de la columna es de lo que sigue en
    /// la siguiente, que se estira para llenarlo.
    fn cut_at(self, end: f32) -> Spot {
        let [across, down] = self.sides;
        let down = Point::new(down.x, down.y.min((end - self.at.y).max(0.0)));
        let at = Point::new(self.at.x, self.at.y.min(end));
        Spot { at, sides: [across, down], is_cut: self.is_cut || self.at.y >= end, ..self }
    }

    fn through(self, m: &Matrix4) -> Option<Spot> {
        let at = m.project(self.at)?;
        let [a, b] = self.sides;
        let sides = [m.project(self.at + a)? - at, m.project(self.at + b)? - at];
        Some(Spot { at, sides, origin: Point::default(), ..self })
    }

    fn corners(&self) -> [Point; 4] {
        let [a, b] = self.sides;
        [self.at, self.at + a, self.at + a + b, self.at + b]
    }

    /// Tiene algo en común con un rectángulo. Tocarse solo por el borde de la derecha o por el de abajo no cuenta.
    fn touches(&self, r: &Rect) -> bool {
        if r.width <= 0.0 || r.height <= 0.0 {
            return false;
        }
        let corners = self.corners();
        let range = |f: &dyn Fn(Point) -> f32| {
            corners
                .iter()
                .map(|c| f(*c))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)))
        };
        // Dos figuras convexas no se tocan si hay un eje en el que sus sombras están separadas.
        let apart = |(low, high): (f32, f32), from: f32, to: f32| {
            low >= to || high < from || (high == from && (low < high || self.is_cut))
        };
        if apart(range(&|p| p.x), r.x, r.right()) || apart(range(&|p| p.y), r.y, r.bottom()) {
            return false;
        }
        let [a, b] = self.sides;
        let is_upright = (a.x == 0.0 || a.y == 0.0) && (b.x == 0.0 || b.y == 0.0);
        let box_corners =
            [r.origin(), Point::new(r.right(), r.y), Point::new(r.right(), r.bottom()), Point::new(r.x, r.bottom())];
        is_upright
            || [a, b].iter().all(|side| {
                let axis = |p: Point| p.x * -side.y + p.y * side.x;
                let shade = box_corners.iter().map(|c| axis(*c));
                let (from, to) =
                    shade.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
                !apart(range(&axis), from, to)
            })
    }
}

/// No tiene márgenes, ni siquiera automáticos.
pub(crate) fn has_no_margin(s: &ComputedStyle) -> bool {
    let is_none = |m: &AutoOr<LengthOrPercentage>| m.value().is_some_and(LengthOrPercentage::is_zero);
    [s.margin_top(), s.margin_right(), s.margin_bottom(), s.margin_left()].into_iter().all(is_none)
}

fn translation(shift: Point<Lu>) -> Matrix4 {
    Matrix4::translate(shift.x.to_f32().into(), shift.y.to_f32().into(), 0.0)
}

/// Lo que se ve de una transformación en el plano de quien la contiene: se pierde la profundidad.
fn flattened(m: &Matrix4) -> Matrix4 {
    let mut out = *m;
    for i in 0..4 {
        out.0[8 + i] = 0.0;
        out.0[4 * i + 2] = 0.0;
    }
    out.0[10] = 1.0;
    out
}

/// Se ve por detrás.
fn is_facing_away(m: &Matrix4) -> bool {
    m.invert().is_some_and(|inverse| inverse.0[10] < 0.0)
}

/// Rectángulo que envuelve a otro ya transformado.
fn bounds(m: &Matrix4, r: Rect) -> Rect {
    let corners = [(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())];
    let points = corners.into_iter().filter_map(|(x, y)| m.project(Point::new(x, y)));
    points
        .map(|p| Rect::new(p.x, p.y, 0.0, 0.0))
        .reduce(|a, b| {
            Rect::from_edges(a.x.min(b.x), a.y.min(b.y), a.right().max(b.right()), a.bottom().max(b.bottom()))
        })
        .unwrap_or_default()
}
