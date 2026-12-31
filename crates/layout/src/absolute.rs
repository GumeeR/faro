//! Cajas fuera del flujo: `position: absolute` y `fixed` (CSS Positioned Layout 3 §4).

use faro_base::{Lu, Point, Rect, Sides, Size};
use faro_css::values::{AlignKeyword, Alignment, AutoOr, BoxSize, Direction, LengthOrPercentage};

use crate::engine::{Edge, Engine, Space};
use crate::sizing;
use crate::tree::{BoxId, BoxKind, LayoutTree};

/// Maqueta y coloca una caja fuera del flujo. `container` es su bloque contenedor, que ya tiene su tamaño definitivo.
pub(crate) fn layout(engine: &mut Engine<'_>, id: BoxId, container: BoxId) {
    let origin = engine.tree.container(id).unwrap_or(engine.tree.root());
    let fixed = engine.static_position(id);
    let block = containing_rect(&engine.tree, container, origin, fixed.containing);
    let percent = Size::new(Some(block.width), Some(block.height));

    let b = &engine.tree[id];
    let style = b.style.clone();
    let edges = sizing::edges(b, percent.width);
    let inset = |v: &AutoOr<LengthOrPercentage>, base: Lu| v.value().map(|v| sizing::length(v, Some(base)));
    let auto = |v: &AutoOr<LengthOrPercentage>| matches!(v, AutoOr::Auto);
    let rtl = *engine.tree[container].style.direction() == Direction::Rtl;
    let mut x = Axis {
        block: (block.x, block.right()),
        insets: (inset(style.left(), block.width), inset(style.right(), block.width)),
        margins: (edges.margin.left, edges.margin.right),
        auto_margins: (auto(style.margin_left()), auto(style.margin_right())),
        fixed: (fixed.area.x, fixed.area.right(), fixed.x),
        align: resolve(style.justify_self(), rtl),
        starts_at_end: rtl,
    };
    let mut y = Axis {
        block: (block.y, block.bottom()),
        insets: (inset(style.top(), block.height), inset(style.bottom(), block.height)),
        margins: (edges.margin.top, edges.margin.bottom),
        auto_margins: (auto(style.margin_top()), auto(style.margin_bottom())),
        fixed: (fixed.area.y, fixed.area.bottom(), fixed.y),
        align: resolve(style.align_self(), false),
        starts_at_end: false,
    };

    // Con los dos lados puestos y sin medida propia, se estira entre ellos. Lo que tiene un tamaño natural no se estira.
    let stretches = !matches!(b.kind, BoxKind::Replaced(_) | BoxKind::Marker(_));
    let fills_width = stretches && !b.shrinks && x.stretches(style.width());
    let fills_height = stretches && !matches!(b.kind, BoxKind::Table(_)) && y.stretches(style.height());
    // Una tabla no aprovecha el sitio que gana con un lado negativo.
    let most = if matches!(b.kind, BoxKind::Table(_)) { block.width } else { Lu::MAX };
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
    let b = &mut engine.tree[id];
    b.margin = Sides::new(y.margins.0, x.margins.1, y.margins.1, x.margins.0);
    (b.rect.x, b.rect.y) = (at.x, at.y);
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
    insets: (Option<Lu>, Option<Lu>),
    margins: (Lu, Lu),
    auto_margins: (bool, bool),
    /// Zona de la posición estática y cómo se coloca en ella.
    fixed: (Lu, Lu, Edge),
    /// Alineación entre los dos lados. `None` si es `normal`, que estira.
    align: Option<Edge>,
    /// En textos de derecha a izquierda, si sobran datos manda el lado derecho.
    starts_at_end: bool,
}

impl Axis {
    /// Llena el hueco entre sus dos lados.
    fn stretches(&self, size: &BoxSize) -> bool {
        size.is_auto() && self.insets.0.is_some() && self.insets.1.is_some() && self.align.is_none()
    }

    /// Sitio para la caja de margen.
    fn available(&self) -> Lu {
        let (start, end) = self.block;
        let room = match self.insets {
            (None, None) => match self.fixed {
                (from, _, Edge::Start) => end - from,
                (_, to, Edge::End) => to - start,
                (from, to, Edge::Center) => {
                    let center = from + (to - from) / 2;
                    (center - start).min(end - center) * 2
                }
            },
            (a, b) => end - start - a.unwrap_or_default() - b.unwrap_or_default(),
        };
        room.non_negative()
    }

    /// Reparte lo que sobra y dice dónde empieza la caja de borde.
    fn solve(&mut self, size: Lu) -> Lu {
        let (start, end) = self.block;
        let outer = size + self.margins.0 + self.margins.1;
        let from = match self.insets {
            (None, None) => match self.fixed {
                (from, _, Edge::Start) => from,
                (_, to, Edge::End) => to - outer,
                (from, to, Edge::Center) => from + (to - from - outer) / 2,
            },
            (Some(a), None) => start + a,
            (None, Some(b)) => end - b - outer,
            (Some(a), Some(b)) => {
                let free = end - start - a - b - outer;
                match self.auto_margins {
                    (true, true) if free >= Lu::ZERO => {
                        self.margins = (free / 2, free - free / 2);
                    }
                    // Si no cabe, se sale por el final y no por los dos lados.
                    (true, true) if self.starts_at_end => self.margins.0 = free,
                    (true, true) => self.margins.1 = free,
                    (true, false) => self.margins.0 = free,
                    (false, true) => self.margins.1 = free,
                    (false, false) => {
                        let shift = match self.align {
                            Some(Edge::Center) => free / 2,
                            Some(Edge::End) => free,
                            Some(Edge::Start) => Lu::ZERO,
                            None if self.starts_at_end => free,
                            None => Lu::ZERO,
                        };
                        return start + a + shift + self.margins.0;
                    }
                }
                start + a
            }
        };
        from + self.margins.0
    }
}

/// `align-self` o `justify-self` de una caja posicionada. `None` si se comporta como siempre.
fn resolve(alignment: &Alignment, rtl: bool) -> Option<Edge> {
    let (start, end) = if rtl { (Edge::End, Edge::Start) } else { (Edge::Start, Edge::End) };
    Some(match alignment.keyword {
        AlignKeyword::Center | AlignKeyword::AnchorCenter => Edge::Center,
        AlignKeyword::Start | AlignKeyword::SelfStart | AlignKeyword::FlexStart | AlignKeyword::FlowStart => start,
        AlignKeyword::End | AlignKeyword::SelfEnd | AlignKeyword::FlexEnd | AlignKeyword::FlowEnd => end,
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
            insets: (insets.0.map(Lu::px), insets.1.map(Lu::px)),
            margins: (Lu::ZERO, Lu::ZERO),
            auto_margins,
            fixed: (Lu::px(30), Lu::px(30), Edge::Start),
            align: None,
            starts_at_end: false,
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
