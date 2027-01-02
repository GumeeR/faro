//! Lo que se hace cuando todo está ya colocado: hasta dónde llega el contenido de cada caja y por dónde se mueven las pegajosas.

use std::collections::BinaryHeap;

use faro_base::hash::HashMap;
use faro_base::{Lu, Point, Rect, Sides};
use faro_css::values::{
    AutoOr, BorderCollapse, Contain, Direction, LengthOrPercentage, Matrix4, Overflow, PositionScheme,
};

use crate::sizing;
use crate::tree::{BoxId, BoxKind, FieldText, LayoutBox, LayoutTree, LineItem, Source, Sticky};

/// Calcula [`scrollable`](LayoutBox::scrollable) y [`sticky`](LayoutBox::sticky) de todas las cajas (CSS Overflow 3 §3.2). Un padre va siempre antes
/// que sus hijos en el árbol: del último al primero, cada caja ya sabe hasta dónde llega todo lo que contiene.
pub(crate) fn finish(tree: &mut LayoutTree) {
    let mut reach = vec![Reach::default(); tree.len()];
    for id in tree.ids().rev() {
        if tree[id].is_fragmented() {
            continue;
        }
        let mut own = reach[id.index()];
        add_lines(tree, id, &mut own);
        close(tree, id, own);
        if let Some(target) = target(tree, id) {
            add_child(tree, id, target, &mut reach[target.index()]);
        }
    }
    peg(tree);
}

/// Lo mismo, solo de las cajas que se han vuelto a colocar y de las que las contienen, mientras cambie algo.
pub(crate) fn finish_stale(tree: &mut LayoutTree) {
    // Lo que está fuera del flujo no cuenta para su madre, sino para su bloque contenedor.
    let mut adrift: HashMap<BoxId, Vec<BoxId>> = HashMap::default();
    for i in 0..tree.adrift.len() {
        let (id, container) = tree.adrift[i];
        if tree.waiting.contains(&id) {
            continue;
        }
        if let Some(target) = target_in(tree, id, container) {
            adrift.entry(target).or_default().push(id);
        }
    }
    // Las de más adentro van siempre detrás en el árbol: de la última a la primera, cada una se mide una sola vez.
    let mut pending = BinaryHeap::from(std::mem::take(&mut tree.stale));
    let mut last = None;
    while let Some(id) = pending.pop() {
        if last.replace(id) == Some(id) || tree[id].is_fragmented() {
            continue;
        }
        let mut reach = Reach::default();
        add_lines(tree, id, &mut reach);
        let mut open = vec![id];
        while let Some(owner) = open.pop() {
            for child in tree[owner].children() {
                let b = &tree[*child];
                if b.is_fragmented() {
                    if !b.children().is_empty() {
                        open.push(*child);
                    }
                } else if !b.is_out_of_flow() {
                    add_child(tree, *child, id, &mut reach);
                }
            }
        }
        for child in adrift.get(&id).into_iter().flatten() {
            add_child(tree, *child, id, &mut reach);
        }
        let before = (tree[id].seen, tree[id].extent);
        close(tree, id, reach);
        if (tree[id].seen, tree[id].extent) != before {
            pending.extend(target(tree, id));
        }
    }
    peg(tree);
}

fn peg(tree: &mut LayoutTree) {
    for i in 0..tree.pegged.len() {
        let id = tree.pegged[i];
        tree[id].sticky = sticky(tree, id).map(Box::new);
    }
}

/// Lo que se puede recorrer de una caja con barra contando solo lo que está en el flujo, en las coordenadas de su caja de borde.
pub(crate) fn flow_area(tree: &LayoutTree, id: BoxId) -> Rect<Lu> {
    let mut reach = Reach::default();
    add_lines(tree, id, &mut reach);
    let mut open = vec![id];
    while let Some(owner) = open.pop() {
        for child in tree[owner].children() {
            let b = &tree[*child];
            if b.is_fragmented() {
                open.push(*child);
            } else if !b.is_out_of_flow() {
                add_child(tree, *child, id, &mut reach);
            }
        }
    }
    let b = &tree[id];
    let rtl = *b.style.direction() == Direction::Rtl;
    let (left, right) = if rtl { (b.padding.left, Lu::ZERO) } else { (Lu::ZERO, b.padding.right) };
    let padded = reach.in_flow.map(|area| area.outset(Sides::new(Lu::ZERO, right, b.padding.bottom, left)));
    reachable(b, padded.filter(|area| !area.is_empty()).unwrap_or(b.padding_box()))
}

/// Lo que llena una caja por dentro, en las coordenadas de su caja de borde.
#[derive(Clone, Copy, Default)]
struct Reach {
    /// Todo lo que se ve de lo que contiene, incluido lo que se sale. Lo que no tiene área no cuenta.
    all: Option<Rect<Lu>>,
    /// Solo lo que está en el flujo, con sus márgenes y aunque no tenga área: un hueco alto y sin ancho hace que se pueda bajar hasta él. A esto
    /// se le añade el relleno del final al desplazar.
    in_flow: Option<Rect<Lu>>,
    /// Lo que se ve, sin el hueco que dejan las líneas a los lados.
    extent: Option<Rect<Lu>>,
}

/// Añade lo que ocupan las líneas y las columnas de una caja, y sus pistas si es una rejilla.
fn add_lines(tree: &LayoutTree, id: BoxId, r: &mut Reach) {
    let b = &tree[id];
    if b.field == Some(FieldText::Hint) {
        // El texto de ejemplo no se desplaza, por largo que sea.
        return;
    }
    if let Some(columns) = &b.columns {
        // Las líneas y los bloques que contiene están en la columna continua: lo que ocupan de verdad son las columnas.
        for slice in &columns.slices {
            let shown = slice.flow.translate(slice.shift);
            r.add(b, shown);
            r.add_in_flow(shown);
        }
    }
    for line in &b.lines {
        let in_columns = b.columns.is_some();
        if !in_columns {
            r.add(b, line.rect);
            r.add_in_flow(line.rect);
            let filled = Rect::new(line.filled.0, line.rect.y, line.filled.1, line.rect.height);
            r.add(b, filled);
            r.add_in_flow(filled);
        }
        for item in line.items.iter().chain(&line.concealed) {
            let rect = match item {
                LineItem::Text(text) => text.rect,
                LineItem::Inline(fragment) => fragment.rect,
                LineItem::Atomic(_) => continue,
            };

            if in_columns {
                tree.slice(id, rect).into_iter().for_each(|rect| r.show(rect));
                continue;
            }
            r.show(rect);
            // Los espacios que cuelgan no alargan lo que se desplaza.
            let end = (line.filled.0 + line.filled.1).max(rect.x);
            let width = if line.hangs { rect.width.min(end - rect.x) } else { rect.width };
            r.add(b, Rect::new(rect.x, rect.y, width, rect.height));
        }
    }
    if let Some(end) = b.flow_end.filter(|_| b.columns.is_none()) {
        let content = b.content_box();
        r.add_in_flow(Rect::new(content.x, content.y.min(end), Lu::ZERO, (end - content.y).non_negative()));
    }
    if let Some(area) = b.grid_area {
        r.add_in_flow(area);
    }
}

/// Apunta lo que se sabe de una caja cuando ya está todo lo que contiene.
fn close(tree: &mut LayoutTree, id: BoxId, mut reach: Reach) {
    let b = &mut tree[id];
    let own = b.border_box();
    b.scrollable = scrollable(b, &reach);
    reach.show(own);
    b.extent = clip(b, reach.extent.unwrap_or(own));
    b.seen = clip(b, reach.all.map_or(own, |all| cover(all, own)));
}

/// La caja en la que cuenta otra: su bloque contenedor o, si es una caja en línea, la que contiene sus líneas.
pub(crate) fn target(tree: &LayoutTree, id: BoxId) -> Option<BoxId> {
    target_in(tree, id, tree.containing_block(id)?)
}

/// Lo mismo, si ya se sabe cuál es su bloque contenedor.
fn target_in(tree: &LayoutTree, id: BoxId, container: BoxId) -> Option<BoxId> {
    if tree[id].position() == PositionScheme::Fixed && container == tree.root() {
        // Lo que no se mueve al desplazar la página tampoco la alarga.
        return None;
    }
    let is_split = tree[container].is_fragmented();
    Some(if is_split { tree.whole_container(container).unwrap_or(tree.root()) } else { container })
}

/// Añade una caja ya medida a lo que llena `target`.
fn add_child(tree: &LayoutTree, id: BoxId, target: BoxId, r: &mut Reach) {
    let b = &tree[id];
    let (mut seen, mut extent) = (b.seen, b.extent);
    if let Some(matrix) = tree.transform(id) {
        (seen, extent) = (bounds(&matrix, seen), bounds(&matrix, extent));
    }
    let at = tree.position_in(id, target);
    let (rect, in_flow) = (seen.translate(at), !b.is_out_of_flow());
    // Moverla con `position: relative` no mueve el sitio que ocupa.
    let c = &tree[target];
    let content = c.content_box();
    let moved = b.offset + b.carried;
    let margin_box = margin_area(b, *c.style.direction() == Direction::Rtl, c.flow_end.is_some()).translate(at - moved);
    if tree.flows_in_columns(id, target) {
        tree.slice(target, rect).into_iter().for_each(|rect| r.add(c, rect));
        tree.slice(target, extent.translate(at)).into_iter().for_each(|rect| r.show(rect));
        return;
    }
    r.add(c, rect);
    r.show(extent.translate(at));
    // Los flotantes que hay entre el texto van con la línea, y no cuentan como contenido del bloque.
    // De los elementos de una rejilla solo cuentan sus pistas.
    let has_margins = !matches!(c.kind, BoxKind::Grid) && (b.float.is_none() || !tree.has_inline_content(target));
    if in_flow && b.splits_inline {
        // Está en una línea, y lo que mide es lo que mide la línea.
        r.add_in_flow(Rect::new(content.x, margin_box.y, content.width, margin_box.height));
    } else if in_flow && has_margins {
        r.add_in_flow(margin_box);
    }
    if b.splits_inline {
        // La caja en línea que ha partido llega a los dos lados.
        r.show(Rect::new(content.x, b.rect.y - moved.y, content.width, b.rect.height));
    }
}

/// Lo que ocupa una caja con sus márgenes en una que se desplaza hacia la derecha y hacia abajo, o hacia la izquierda si es `rtl`. Un margen
/// negativo solo cuenta en el lado hacia el que se desplaza. `in_blocks`, si está entre bloques: entonces su margen inferior puede haberse
/// juntado con otros, y se cuenta aparte.
fn margin_area(b: &LayoutBox, rtl: bool, in_blocks: bool) -> Rect<Lu> {
    let mut margin = b.margin.map(Lu::non_negative);
    let (start, end) = if rtl { (&mut margin.right, &mut margin.left) } else { (&mut margin.left, &mut margin.right) };
    let (own_start, own_end) = if rtl { (b.margin.right, b.margin.left) } else { (b.margin.left, b.margin.right) };
    *start = own_start.non_negative();
    *end = own_end.max(-b.rect.width);
    margin.bottom = if in_blocks && b.float.is_none() && !b.is_marker {
        -b.rect.height
    } else {
        b.margin.bottom.max(-b.rect.height)
    };
    b.border_box().outset(margin)
}

impl Reach {
    /// Añade algo que está dentro de `b`.
    fn add(&mut self, b: &LayoutBox, rect: Rect<Lu>) {
        let view = b.padding_box();
        let is_above = b.is_scroll_container() && rect.bottom() <= view.y;
        let is_before = b.is_scroll_container()
            && if *b.style.direction() == Direction::Rtl { rect.x >= view.right() } else { rect.right() <= view.x };
        if !(rect.is_empty() || is_above || is_before) {
            self.all = Some(self.all.map_or(rect, |all| cover(all, rect)));
        }
    }

    fn show(&mut self, rect: Rect<Lu>) {
        if !rect.is_empty() {
            self.extent = Some(self.extent.map_or(rect, |all| cover(all, rect)));
        }
    }

    fn add_in_flow(&mut self, rect: Rect<Lu>) {
        self.in_flow = Some(self.in_flow.map_or(rect, |all| cover(all, rect)));
    }
}

/// Rectángulo que envuelve a dos, tengan área o no.
fn cover(a: Rect<Lu>, b: Rect<Lu>) -> Rect<Lu> {
    Rect::from_edges(a.x.min(b.x), a.y.min(b.y), a.right().max(b.right()), a.bottom().max(b.bottom()))
}

/// Lo que asoma de una caja, quitando lo que ella misma recorta en cada eje.
fn clip(b: &LayoutBox, all: Rect<Lu>) -> Rect<Lu> {
    let own = b.border_box();
    let paint = b.style.contain().contains(Contain::PAINT);
    let clips = |o: Overflow| paint || o != Overflow::Visible;
    let (x, width) = if clips(b.overflow[0]) { (own.x, own.width) } else { (all.x, all.width) };
    let (y, height) = if clips(b.overflow[1]) { (own.y, own.height) } else { (all.y, all.height) };
    Rect::new(x, y, width, height)
}

/// El desbordamiento visto desde la esquina de la caja de relleno, sin las partes a las que no se puede llegar desplazando.
fn scrollable(b: &LayoutBox, reach: &Reach) -> Rect<Lu> {
    let padding_box = b.padding_box();
    let mut all = reach.all.unwrap_or(padding_box);
    if let Some(in_flow) = reach.in_flow.filter(|_| b.is_scroll_container() || b.field.is_some()) {
        // El relleno del final también se ve al llegar al fondo.
        let rtl = *b.style.direction() == Direction::Rtl;
        let (left, right) = if rtl { (b.padding.left, Lu::ZERO) } else { (Lu::ZERO, b.padding.right) };
        let padded = reachable(b, in_flow.outset(Sides::new(Lu::ZERO, right, b.padding.bottom, left)));
        if !padded.is_empty() {
            all = cover(all, padded);
        }
    }
    reachable(b, all).translate(-padding_box.origin())
}

/// La parte de un rectángulo a la que se puede llegar desplazando la caja en la que está, junto con lo que ya se ve sin desplazarla.
fn reachable(b: &LayoutBox, rect: Rect<Lu>) -> Rect<Lu> {
    let view = b.padding_box();
    let rtl = *b.style.direction() == Direction::Rtl;
    let left = if rtl { rect.x.min(view.x) } else { view.x };
    let right = if rtl { view.right() } else { rect.right().max(view.right()) };
    Rect::from_edges(left, view.y, right, rect.bottom().max(view.bottom()))
}

/// Rectángulo que envuelve a otro ya transformado.
fn bounds(matrix: &Matrix4, rect: Rect<Lu>) -> Rect<Lu> {
    let r = rect.to_f32();
    let corners = [(r.x, r.y), (r.right(), r.y), (r.x, r.bottom()), (r.right(), r.bottom())];
    // Las esquinas que la perspectiva deja detrás de quien mira no se proyectan en ningún sitio.
    let points = corners.into_iter().filter_map(|(x, y)| matrix.project(Point::new(x, y)));
    points
        .map(|p| Rect::new(Lu::from_f32(p.x), Lu::from_f32(p.y), Lu::ZERO, Lu::ZERO))
        .reduce(cover)
        .unwrap_or_default()
}

/// Por dónde puede moverse una caja pegajosa (CSS Positioned Layout 3 §3.4).
fn sticky(tree: &LayoutTree, id: BoxId) -> Option<Sticky> {
    let b = &tree[id];
    let (scroller, base) = (tree.scroller(id)?, tree.sticky_base(id)?);
    let view = tree[scroller].padding_box();
    // Lo que hay en una tabla se mueve por toda ella, y no solo por su fila. Las cajas anónimas no cuentan.
    let is_in_table = matches!(b.kind, BoxKind::TableCell(_) | BoxKind::TableRow | BoxKind::TableRowGroup);
    let mut container =
        if is_in_table { tree.ancestors(id).find(|a| matches!(tree[*a].kind, BoxKind::Table(_)))? } else { base };
    while tree[container].source == Source::Anonymous && container != scroller {
        container = tree.container(container)?;
    }
    let inset = |v: &AutoOr<LengthOrPercentage>, base: Lu| v.value().map(|v| sizing::length(v, Some(base)));
    let s = &*b.style;
    let c = &tree[container];
    // Si el contenedor es el que se desplaza, el sitio es todo lo que se puede recorrer y no solo lo que se ve.
    let room = if container == scroller {
        c.scrollable.translate(c.padding_box().origin()).inset(c.padding)
    } else if matches!(c.kind, BoxKind::Table(_)) && *c.style.border_collapse() == BorderCollapse::Collapse {
        // Los bordes que comparten las celdas no quitan sitio.
        c.border_box()
    } else {
        c.content_box()
    };
    let room = room.translate(-tree.position_in(base, container));
    Some(Sticky {
        insets: Sides::new(
            inset(s.top(), view.height),
            inset(s.right(), view.width),
            inset(s.bottom(), view.height),
            inset(s.left(), view.width),
        ),
        limits: room.inset(b.margin),
    })
}

impl LayoutTree {
    /// Mueve el punto por el que se ve una caja con barra para que un rectángulo suyo quede a la vista, moviéndose lo menos posible.
    /// `target` está en las coordenadas de su contenido sin desplazar; `now` es el desplazamiento actual.
    pub fn scroll_to_show(&self, scroller: BoxId, target: Rect<Lu>, now: Point<Lu>) -> Point<Lu> {
        let b = &self[scroller];
        let view = b.padding_box();
        let axis = |from: Lu, to: Lu, now: Lu, size: Lu| {
            // Si no cabe, se enseña el principio.
            if from < now || to - from > size { from } else { now.max(to - size) }
        };
        let (min, max) = self.scroll_range(scroller);
        let x = axis(target.x - view.x, target.right() - view.x, now.x, view.width);
        let y = axis(target.y - view.y, target.bottom() - view.y, now.y, view.height);
        Point::new(x.clamp(min.x, max.x), y.clamp(min.y, max.y))
    }
}
