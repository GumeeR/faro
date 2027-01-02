//! Cajas fuera del flujo: `position: absolute` y `fixed` (CSS Positioned Layout 3 §4).

use faro_base::{Lu, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{
    AlignKeyword, AlignSafety, Alignment, AreaSpan, AutoOr, BoxSize, Direction, LengthOrPercentage,
};

use crate::engine::{Edge, Engine, Space};
use crate::overflow;
use crate::sizing;
use crate::tree::{BoxId, BoxKind, LayoutTree};

/// Maqueta y coloca una caja fuera del flujo. `container` es su bloque contenedor, que ya tiene su tamaño definitivo.
pub(crate) fn layout(engine: &mut Engine<'_>, id: BoxId, container: BoxId) {
    place(engine, id, container, None);
}

/// Lo que le da su ancla a una caja, en las mismas coordenadas que su posición.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hold {
    /// Por dónde pasan los cuatro lados del ancla.
    pub anchor: Rect<Lu>,
    /// Las casillas de alrededor del ancla que le tocan, a lo ancho y a lo alto.
    pub area: Option<[AreaSpan; 2]>,
}

/// Cómo ha quedado una caja.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    /// Cabe en su sitio.
    pub fits: bool,
    /// A lo ancho y a lo alto, cuánto valen sus dos lados en los ejes en los que la coloca un ancla.
    pub insets: [Option<(Lu, Lu)>; 2],
}

/// Lo mismo que [`layout`], con una caja que puede tener ancla.
pub(crate) fn place(engine: &mut Engine<'_>, id: BoxId, container: BoxId, hold: Option<&Hold>) -> Place {
    let Setting { block, edges, mut x, mut y } = Setting::of(engine, id, container, hold);
    let percent = Size::new(Some(block.width), Some(block.height));
    let b = &engine.tree[id];
    let style = b.style.clone();

    // Con los dos lados puestos y sin medida propia, se estira entre ellos. Lo que tiene un tamaño natural no se estira.
    let stretches = !matches!(b.kind, BoxKind::Replaced(_) | BoxKind::Marker(_));
    let is_table = matches!(b.kind, BoxKind::Table(_));
    let fills_width = stretches && (!is_table || x.fills) && x.stretches(style.width());
    let fills_height = stretches && (!is_table || y.fills) && y.stretches(style.height());
    // Una tabla no aprovecha el sitio que gana con un lado negativo.
    let most = if is_table { block.width } else { Lu::MAX };
    let mut space = Space::new(x.available().min(most), percent);
    space.shrink = !fills_width;
    space.height = Some(y.available());
    let ratio = sizing::Ratio::of(&style);
    if fills_height && (ratio.is_none() || !fills_width) {
        let wanted = (y.available() - edges.margin.vertical()).non_negative();
        space = space.with_height(sizing::clamp_height(engine, id, &space, &edges, wanted), true);
    }

    let size = engine.layout(id, space).size;
    let at = Point::new(x.solve(size.width), y.solve(size.height));
    let fits = x.fits(at.x, size.width) && y.fits(at.y, size.height);
    let b = &mut engine.tree[id];
    b.margin = Sides::new(y.margins.0, x.margins.1, y.margins.1, x.margins.0);
    (b.rect.x, b.rect.y) = (at.x, at.y);
    let insets = [x, y].map(|axis| axis.insets.0.zip(axis.insets.1).filter(|_| axis.is_held));
    Place { fits, insets }
}

/// El sitio que tendría una caja con el estilo que tiene ahora.
pub(crate) fn room(engine: &Engine<'_>, id: BoxId, container: BoxId, hold: Option<&Hold>) -> Size<Lu> {
    let Setting { x, y, .. } = Setting::of(engine, id, container, hold);
    Size::new(x.available(), y.available())
}

/// El bloque contenedor de una caja, en las coordenadas de su posición. Si tiene ancla y está en una caja con barra, es todo lo que se puede recorrer de
/// ella, y no solo lo que se ve.
pub(crate) fn containing_block(tree: &LayoutTree, id: BoxId, container: BoxId, has_anchor: bool) -> Rect<Lu> {
    let origin = tree.container(id).unwrap_or(tree.root());
    if has_anchor && moves_inside(tree, id, container) {
        return overflow::flow_area(tree, container).translate(-tree.position_in(origin, container));
    }
    containing_rect(tree, container, origin, tree[id].resting.as_ref().and_then(|resting| resting.containing))
}

/// Una caja se mueve con lo que lleva dentro su bloque contenedor, que es una caja con barra o la página.
fn moves_inside(tree: &LayoutTree, id: BoxId, container: BoxId) -> bool {
    (tree[container].is_scroll_container() || container == tree.root()) && !tree.is_fixed_to_viewport(id)
}

/// Las casillas que abarca una caja: la rejilla que forman los lados de su bloque contenedor y los de su ancla, que lo alarga si se sale de él.
pub(crate) fn area(block: Rect<Lu>, anchor: Rect<Lu>, [x, y]: [AreaSpan; 2]) -> Rect<Lu> {
    let side = |span: AreaSpan, block: (Lu, Lu), anchor: (Lu, Lu)| {
        let (start, end) = (block.0.min(anchor.0), block.1.max(anchor.1));
        match span {
            AreaSpan::Start => (start, anchor.0),
            AreaSpan::Center => anchor,
            AreaSpan::End => (anchor.1, end),
            AreaSpan::SpanStart => (start, anchor.1),
            AreaSpan::SpanEnd => (anchor.0, end),
            AreaSpan::All => (start, end),
        }
    };
    let (left, right) = side(x, (block.x, block.right()), (anchor.x, anchor.right()));
    let (top, bottom) = side(y, (block.y, block.bottom()), (anchor.y, anchor.bottom()));
    Rect::from_edges(left, top, right, bottom)
}

/// Todo lo que decide dónde va una caja antes de saber cuánto mide.
struct Setting {
    /// Lo que hace de bloque contenedor: él mismo o, con `position-area`, las casillas que le tocan.
    block: Rect<Lu>,
    edges: sizing::Edges,
    x: Axis,
    y: Axis,
}

impl Setting {
    fn of(engine: &Engine<'_>, id: BoxId, container: BoxId, hold: Option<&Hold>) -> Setting {
        let fixed = engine.static_position(id);
        let whole = containing_block(&engine.tree, id, container, hold.is_some());
        let spans = hold.and_then(|hold| hold.area);
        let block = hold.zip(spans).map_or(whole, |(hold, spans)| area(whole, hold.anchor, spans));

        let b = &engine.tree[id];
        let style = &*b.style;
        let edges = sizing::edges(b, Some(block.width));
        let inset = |v: &AutoOr<LengthOrPercentage>, base: Lu| v.value().map(|v| sizing::length(v, Some(base)));
        let auto = |v: &AutoOr<LengthOrPercentage>| matches!(v, AutoOr::Auto);
        let rtl = *engine.tree[container].style.direction() == Direction::Rtl;
        let (across, down) = own_edges(style, rtl);
        let mut x = Axis {
            block: (block.x, block.right()),
            limits: (whole.x, whole.right()),
            insets: (inset(style.left(), block.width), inset(style.right(), block.width)),
            margins: (edges.margin.left, edges.margin.right),
            auto_margins: (auto(style.margin_left()), auto(style.margin_right())),
            fixed: (fixed.area.x, fixed.area.right(), fixed.x),
            align: across,
            safety: style.justify_self().safety,
            center: None,
            fills: false,
            starts_at_end: rtl,
            balances: false,
            is_held: false,
        };
        let mut y = Axis {
            block: (block.y, block.bottom()),
            limits: (whole.y, whole.bottom()),
            insets: (inset(style.top(), block.height), inset(style.bottom(), block.height)),
            margins: (edges.margin.top, edges.margin.bottom),
            auto_margins: (auto(style.margin_top()), auto(style.margin_bottom())),
            fixed: (fixed.area.y, fixed.area.bottom(), fixed.y),
            align: down,
            safety: style.align_self().safety,
            center: None,
            fills: false,
            starts_at_end: false,
            balances: true,
            is_held: false,
        };
        if let Some(hold) = hold {
            let center = |from: Lu, size: Lu| from + size / 2;
            let across = center(hold.anchor.x, hold.anchor.width);
            x.hold(style.justify_self().keyword, spans.map(|spans| spans[0]), across);
            let down = center(hold.anchor.y, hold.anchor.height);
            y.hold(style.align_self().keyword, spans.map(|spans| spans[1]), down);
        }
        if hold.is_some() && moves_inside(&engine.tree, id, container) {
            // Hasta lo que se sale por el final se llega desplazándola.
            let endless = Lu::px(1 << 24);
            let end = if rtl { &mut x.limits.0 } else { &mut x.limits.1 };
            *end = if rtl { -endless } else { endless };
            y.limits.1 = endless;
        }
        Setting { block, edges, x, y }
    }
}

/// El bloque contenedor, en las coordenadas de `origin`, que es la caja desde la que se mide la posición.
fn containing_rect(tree: &LayoutTree, container: BoxId, origin: BoxId, area: Option<Rect<Lu>>) -> Rect<Lu> {
    if !tree[container].is_fragmented() {
        let rect = area.unwrap_or_else(|| tree[container].padding_box());
        return rect.translate(-tree.position_in(origin, container));
    }
    let (Some(lines), Some(rect)) = (tree.whole_container(container), tree.inline_area(container)) else {
        return Rect::default();
    };
    rect.translate(-tree.position_in(origin, lines))
}

/// Lo que hace falta para colocar la caja en uno de los dos ejes. En cada pareja, primero la izquierda o arriba.
struct Axis {
    block: (Lu, Lu),
    /// El bloque contenedor entero, que con `position-area` no es lo mismo.
    limits: (Lu, Lu),
    insets: (Option<Lu>, Option<Lu>),
    margins: (Lu, Lu),
    auto_margins: (bool, bool),
    /// Zona de la posición estática y cómo se coloca en ella.
    fixed: (Lu, Lu, Edge),
    /// Alineación entre los dos lados. `None` si es `normal`, que estira.
    align: Option<Edge>,
    /// Qué hacer si no cabe entre los dos lados, si se dijo.
    safety: Option<AlignSafety>,
    /// El centro del ancla, si la caja se centra en ella y no entre sus lados.
    center: Option<Lu>,
    /// Llena el hueco aunque esté alineada.
    fills: bool,
    /// En textos de derecha a izquierda, si sobran datos manda el lado derecho.
    starts_at_end: bool,
    /// Con los dos márgenes `auto`, lo que no cabe se sale por igual por los dos lados: así es a lo alto.
    balances: bool,
    /// La coloca un ancla.
    is_held: bool,
}

impl Axis {
    /// Se coloca respecto a un ancla: en unas casillas o centrada en ella. Entonces los lados y los márgenes `auto` valen cero.
    fn hold(&mut self, keyword: AlignKeyword, span: Option<AreaSpan>, center: Lu) {
        let is_centered = keyword == AlignKeyword::AnchorCenter;
        if span.is_none() && !is_centered {
            return;
        }
        self.is_held = true;
        let is_normal = matches!(keyword, AlignKeyword::Normal | AlignKeyword::Auto);
        if is_centered {
            self.center = Some(center);
        } else if let Some(span) = span.filter(|_| is_normal) {
            // Lo más cerca del ancla que se pueda, salvo que se diga a qué distancia está de un solo lado.
            self.align = Some(match (self.insets, span) {
                ((Some(_), None), _) => Edge::Start,
                ((None, Some(_)), _) => Edge::End,
                (_, AreaSpan::Start | AreaSpan::SpanStart) => Edge::End,
                (_, AreaSpan::End | AreaSpan::SpanEnd) => Edge::Start,
                (_, AreaSpan::Center | AreaSpan::All) => Edge::Center,
            });
            match self.insets {
                (Some(_), None) | (None, Some(_)) => self.safety = Some(AlignSafety::Unsafe),
                _ if span == AreaSpan::All => self.center = Some(center),
                _ => {}
            }
        } else if keyword == AlignKeyword::Stretch {
            self.fills = true;
            self.align = Some(if self.starts_at_end { Edge::End } else { Edge::Start });
        }
        self.insets = (self.insets.0.or(Some(Lu::ZERO)), self.insets.1.or(Some(Lu::ZERO)));
        self.auto_margins = (false, false);
    }

    /// Llena el hueco entre sus dos lados.
    fn stretches(&self, size: &BoxSize) -> bool {
        let is_between = self.insets.0.is_some() && self.insets.1.is_some();
        size.is_auto() && is_between && (self.align.is_none() || self.fills)
    }

    /// Una caja de ese tamaño colocada en `at` cabe con sus márgenes en el sitio que hay. Centrada en su ancla puede caber y estar fuera de él.
    fn fits(&self, at: Lu, size: Lu) -> bool {
        let outer = size + self.margins.0 + self.margins.1;
        let is_inside = || {
            let (Some(a), Some(b)) = self.insets else { return true };
            let from = at - self.margins.0;
            self.center.is_none() || from >= self.block.0 + a && from + outer <= self.block.1 - b
        };
        outer <= self.room() && is_inside()
    }

    /// Dónde empieza la caja de margen cuando va alineada entre sus dos lados, que son `from` y `to` (CSS Align 3 §4.4, CSS Positioned Layout 3 §4.3).
    fn settle(&self, from: Lu, to: Lu, outer: Lu, edge: Edge) -> Lu {
        // Si los lados se cruzan, manda el del principio.
        let (from, to) = if self.starts_at_end { (from.min(to), to) } else { (from, to.max(from)) };
        let wanted = match (edge, self.center) {
            (_, Some(center)) => center - outer / 2,
            (Edge::Start, None) => from,
            (Edge::Center, None) => from + (to - from - outer) / 2,
            (Edge::End, None) => to - outer,
        };
        // Lo más cerca posible de donde se pide sin salirse de ahí. Si es más grande, se sale por el final.
        let within = |(from, to): (Lu, Lu)| {
            if self.starts_at_end { wanted.max(from).min(to - outer) } else { wanted.min(to - outer).max(from) }
        };
        match self.safety {
            Some(AlignSafety::Unsafe) => wanted,
            Some(AlignSafety::Safe) if self.starts_at_end => wanted.min(to - outer),
            Some(AlignSafety::Safe) => wanted.max(from),
            None if outer <= to - from => within((from, to)),
            None => within((self.limits.0.min(from), self.limits.1.max(to))),
        }
    }

    /// Sitio para la caja de margen.
    fn available(&self) -> Lu {
        self.room().non_negative()
    }

    /// Lo mismo, negativo si los lados se cruzan: ahí no cabe ni lo que no mide nada.
    fn room(&self) -> Lu {
        let (start, end) = self.block;
        match self.insets {
            (None, None) => match self.fixed {
                (from, _, Edge::Start) => end - from,
                (_, to, Edge::End) => to - start,
                (from, to, Edge::Center) => {
                    let center = from + (to - from) / 2;
                    (center - start).min(end - center) * 2
                }
            },
            (a, b) => end - start - a.unwrap_or_default() - b.unwrap_or_default(),
        }
    }

    /// Reparte lo que sobra y dice dónde empieza la caja de borde.
    fn solve(&mut self, size: Lu) -> Lu {
        let (start, end) = self.block;
        let outer = size + self.margins.0 + self.margins.1;
        let from = match self.insets {
            (None, None) => {
                let (from, to, edge) = self.fixed;
                let wanted = match edge {
                    Edge::Start => from,
                    Edge::End => to - outer,
                    Edge::Center => from + (to - from - outer) / 2,
                };
                // Centrada, tiene el mismo sitio a los dos lados.
                let middle = from + (to - from) / 2;
                let half = (middle - start).min(end - middle).non_negative();
                let limits = if edge == Edge::Center { (middle - half, middle + half) } else { (start, end) };
                match self.safety.filter(|_| self.align.is_some()) {
                    Some(AlignSafety::Safe) if self.starts_at_end => wanted.min(limits.1 - outer),
                    Some(AlignSafety::Safe) => wanted.max(limits.0),
                    _ => wanted,
                }
            }
            (Some(a), None) => start + a,
            (None, Some(b)) => end - b - outer,
            (Some(a), Some(b)) => {
                let free = end - start - a - b - outer;
                match self.auto_margins {
                    (true, true) if free >= Lu::ZERO => {
                        self.margins = (free / 2, free - free / 2);
                    }
                    (true, true) if self.balances => {
                        let free = self.available() - outer;
                        self.margins = (free / 2, free - free / 2);
                    }
                    // Si no cabe, se sale por el final y no por los dos lados.
                    (true, true) if self.starts_at_end => self.margins.0 = free,
                    (true, true) => self.margins.1 = free,
                    (true, false) => self.margins.0 = free,
                    (false, true) => self.margins.1 = free,
                    (false, false) => {
                        let from = start + a;
                        return self.margins.0
                            + match self.align.or(self.center.map(|_| Edge::Center)) {
                                Some(edge) => self.settle(from, end - b, outer, edge),
                                None if self.starts_at_end => from + free,
                                None => from,
                            };
                    }
                }
                start + a
            }
        };
        from + self.margins.0
    }
}

/// A qué lado de donde habría quedado en el flujo pide ir una caja, a lo ancho y a lo alto. `rtl`, si quien la contiene va de derecha a izquierda.
pub(crate) fn own_edges(style: &ComputedStyle, rtl: bool) -> (Option<Edge>, Option<Edge>) {
    let own = *style.direction() == Direction::Rtl;
    (resolve(style.justify_self(), rtl, own), resolve(style.align_self(), false, false))
}

/// `align-self` o `justify-self` de una caja posicionada. `None` si se comporta como siempre. `rtl` y `own`, si van de derecha a izquierda su contenedor y
/// ella.
fn resolve(alignment: &Alignment, rtl: bool, own: bool) -> Option<Edge> {
    let sides = |rtl: bool| if rtl { (Edge::End, Edge::Start) } else { (Edge::Start, Edge::End) };
    let ((start, end), (own_start, own_end)) = (sides(rtl), sides(own));
    Some(match alignment.keyword {
        AlignKeyword::Center | AlignKeyword::AnchorCenter => Edge::Center,
        AlignKeyword::Start | AlignKeyword::FlexStart | AlignKeyword::FlowStart => start,
        AlignKeyword::SelfStart => own_start,
        AlignKeyword::SelfEnd => own_end,
        AlignKeyword::End | AlignKeyword::FlexEnd | AlignKeyword::FlowEnd => end,
        AlignKeyword::Baseline => start,
        AlignKeyword::LastBaseline => end,
        AlignKeyword::Left => Edge::Start,
        AlignKeyword::Right => Edge::End,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(insets: (Option<i32>, Option<i32>), auto_margins: (bool, bool)) -> Axis {
        Axis {
            block: (Lu::px(10), Lu::px(110)),
            limits: (Lu::px(10), Lu::px(110)),
            insets: (insets.0.map(Lu::px), insets.1.map(Lu::px)),
            margins: (Lu::ZERO, Lu::ZERO),
            auto_margins,
            fixed: (Lu::px(30), Lu::px(30), Edge::Start),
            align: None,
            safety: None,
            center: None,
            fills: false,
            starts_at_end: false,
            balances: false,
            is_held: false,
        }
    }

    #[test]
    fn se_coloca_por_el_lado_que_se_diga_y_si_no_donde_estaria() {
        let solve = |a: Option<i32>, b: Option<i32>| axis((a, b), (false, false)).solve(Lu::px(20)).floor();
        assert_eq!(solve(None, None), 30);
        assert_eq!(solve(Some(5), None), 15);
        assert_eq!(solve(None, Some(5)), 85);
        assert_eq!(solve(Some(5), Some(5)), 15, "sobran datos: manda el primero");
    }

    #[test]
    fn los_margenes_automaticos_centran_si_cabe() {
        let mut both = axis((Some(0), Some(0)), (true, true));
        assert_eq!(both.solve(Lu::px(20)), Lu::px(50));
        assert_eq!(both.margins, (Lu::px(40), Lu::px(40)));
        assert_eq!(
            axis((Some(0), Some(0)), (true, true)).solve(Lu::px(200)),
            Lu::px(10),
            "si no cabe se sale por el final"
        );
        assert_eq!(axis((Some(0), Some(0)), (true, false)).solve(Lu::px(20)), Lu::px(90));
        assert_eq!(
            axis((Some(0), None), (true, true)).solve(Lu::px(20)),
            Lu::px(10),
            "sin los dos lados no hay nada que repartir"
        );
    }

    #[test]
    fn el_sitio_que_hay_sin_lados_llega_hasta_el_borde_del_contenedor() {
        assert_eq!(axis((None, None), (false, false)).available(), Lu::px(80));
        assert_eq!(axis((Some(10), Some(20)), (false, false)).available(), Lu::px(70));
        assert_eq!(axis((Some(200), None), (false, false)).available(), Lu::ZERO);
        let centered = Axis { fixed: (Lu::px(20), Lu::px(60), Edge::Center), ..axis((None, None), (false, false)) };
        assert_eq!(centered.available(), Lu::px(60), "el doble de la distancia al borde más cercano");
    }

    #[test]
    fn de_derecha_a_izquierda_manda_el_lado_derecho() {
        let mut rtl = Axis { starts_at_end: true, ..axis((Some(5), Some(5)), (false, false)) };
        assert_eq!(rtl.solve(Lu::px(20)), Lu::px(85));
    }
}
