//! Traer algo a la vista: cuánto hay que mover cada caja con barra que lo contiene, de dentro afuera.

use faro_base::{Point, Rect};
use faro_dom::NodeId;

use super::Core;
use super::anchor::scroll_padding;

/// Dónde tiene que quedar en cada eje.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Spot {
    Start,
    Center,
    End,
    /// Lo justo para que se vea entero.
    Nearest,
    /// Lo justo si asoma, y en el centro si no se ve nada.
    Needed,
}

impl Spot {
    pub fn from_name(name: &str) -> Option<Spot> {
        Some(match name {
            "start" => Spot::Start,
            "center" => Spot::Center,
            "end" => Spot::End,
            "nearest" => Spot::Nearest,
            "needed" => Spot::Needed,
            _ => return None,
        })
    }

    /// Cuánto hay que mover un hueco que va de `near` a `far` para que algo que va de `from` a `to` quede en su sitio.
    fn shift(self, (from, to): (f32, f32), (near, far): (f32, f32)) -> f32 {
        let (start, end) = (from - near, to - far);
        match self {
            Spot::Start => start,
            Spot::End => end,
            Spot::Center => (start + end) / 2.0,
            Spot::Needed if to <= near || from >= far => Spot::Center.shift((from, to), (near, far)),
            // Ya se ve entero, o lo llena todo.
            Spot::Nearest | Spot::Needed if (start >= 0.0) == (end <= 0.0) => 0.0,
            Spot::Nearest | Spot::Needed => {
                if (start < 0.0) == (to - from <= far - near) {
                    start
                } else {
                    end
                }
            }
        }
    }
}

/// Lo que hay que mover en un documento.
pub(crate) struct Journey {
    /// Cada caja con barra y hasta dónde, de dentro afuera.
    pub moves: Vec<(NodeId, Point)>,
    /// Dónde queda al final, en la ventana de su documento.
    pub rect: Rect,
}

impl Core {
    /// Lo que hay que mover para que se vea un elemento, o `inside`, que es un sitio de la ventana de dentro de un marco. Con `only_nearest` solo cuenta la
    /// caja más cercana. `None` si no se dibuja.
    pub fn journey(
        &mut self,
        node: NodeId,
        inside: Option<Rect>,
        [inline, block]: [Spot; 2],
        only_nearest: bool,
    ) -> Option<Journey> {
        let mut rect = self.bounding_rect(node);
        let html = self.document.document_element(self.document.root());
        self.with_view(|core, view| {
            let tree = &view.tree;
            let (start, _) = core.holder(tree, node, rect)?;
            if let Some(inside) = inside {
                let corner = tree.to_viewport(start, tree[start].content_box(), &core.scroll).first()?.origin();
                rect = Rect::new(inside.x + corner.x, inside.y + corner.y, inside.width, inside.height);
            } else if let Some(style) = core.styles.style(node) {
                let [top, right, bottom, left] = [
                    style.scroll_margin_top(),
                    style.scroll_margin_right(),
                    style.scroll_margin_bottom(),
                    style.scroll_margin_left(),
                ]
                .map(|side| side.0);
                rect = Rect::new(rect.x - left, rect.y - top, rect.width + left + right, rect.height + top + bottom);
            }
            let mut moves = Vec::new();
            let mut at = Some(start);
            while let Some(id) = at {
                // Lo que está fijo en la ventana no se mueve con la página, salvo que esté anclado a algo de ella.
                let is_still = tree.is_fixed_to_viewport(id)
                    && !tree.pull(id).is_some_and(|pull| pull.scrollers.contains(&tree.root()));
                let next = tree.containing_block(id).filter(|_| !is_still);
                at = next;
                let Some(scroller) = next.filter(|id| !tree[*id].is_fragmented() && tree[*id].is_scroll_container())
                else {
                    continue;
                };
                let is_root = scroller == tree.root();
                let style =
                    if is_root { html.and_then(|html| core.styles.style(html)) } else { Some(&tree[scroller].style) };
                let port = if is_root {
                    let size = core.styles.device().viewport;
                    Rect::new(0.0, 0.0, size.width, size.height)
                } else {
                    *tree.to_viewport(scroller, tree[scroller].padding_box(), &core.scroll).first()?
                };
                let hidden = style.map(|style| scroll_padding(style, tree, scroller)).unwrap_or_default();
                // Las de dentro ya se han movido, y con ellas lo que se busca; las de fuera siguen donde estaban.
                let x = inline.shift(
                    (rect.x, rect.right()),
                    (port.x + hidden.left.to_f32(), port.right() - hidden.right.to_f32()),
                );
                let y = block.shift(
                    (rect.y, rect.bottom()),
                    (port.y + hidden.top.to_f32(), port.bottom() - hidden.bottom.to_f32()),
                );
                let now = tree.scroll_offset(scroller, &core.scroll).to_f32();
                let (min, max) = tree[scroller].scroll_range();
                let (min, max) = (min.to_f32(), max.to_f32());
                let to = Point::new((now.x + x).clamp(min.x, max.x), (now.y + y).clamp(min.y, max.y));
                rect = Rect::new(rect.x + now.x - to.x, rect.y + now.y - to.y, rect.width, rect.height);
                if to != now {
                    moves.push((if is_root { core.document.root() } else { tree.node_of(scroller) }, to));
                }
                if only_nearest {
                    break;
                }
            }
            Some(Journey { moves, rect })
        })?
    }
}
