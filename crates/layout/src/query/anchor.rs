//! Lo que se mira en una caja con barra: la caja que no se tiene que mover cuando cambia de alto lo que hay por encima (CSS Scroll Anchoring 1).
//!
//! Se elige como lo hace Chromium: la primera, en el orden del documento, que se ve entera o, si antes hay una que se ve en parte, ella o lo primero que
//! se vea dentro.

use faro_base::hash::HashMap;
use faro_base::{Lu, Point, Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::{AutoOr, LengthOrPercentage, Matrix4, OverflowAnchor, PositionScheme};
use faro_dom::NodeId;

use super::{Until, bounds, translation};
use crate::input::StyleSource;
use crate::scroll::ScrollOffsets;
use crate::tree::{BoxId, BoxKind, LayoutTree, Source};

/// Lo que se ve de una caja al buscar un ancla.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sight {
    /// No puede serlo, pero lo que lleva dentro sí.
    Open,
    /// Una parte.
    Part,
    Whole,
}

/// Dónde están las coordenadas de una caja en las de la caja con barra.
#[derive(Clone, Copy)]
struct Frame {
    at: Point<Lu>,
    /// Lo que se hace después de sumar `at`, si hay alguna transformación por encima.
    outer: Option<Matrix4>,
}

/// Una caja por la que ha entrado la búsqueda.
struct Level {
    id: BoxId,
    /// `None` si hay que hacer el camino entero con cada cosa: está en columnas, o girada en el espacio.
    frame: Option<Frame>,
    next: usize,
    /// Lo que cuelga de ella sin ser hijo suyo, cuando ya se han mirado los hijos.
    adrift: Option<Vec<BoxId>>,
}

/// La búsqueda de un ancla.
struct Search<'a> {
    tree: &'a LayoutTree,
    scroller: BoxId,
    /// Lo que se ve, en las coordenadas de la caja con barra.
    visible: Rect,
    scroll: &'a ScrollOffsets,
    styles: &'a dyn StyleSource,
    is_fresh: &'a dyn Fn(NodeId) -> bool,
    levels: Vec<Level>,
    /// Lo que está fuera del flujo en otra caja que no es su madre, según quién lo coloca.
    adrift: Option<HashMap<BoxId, Vec<BoxId>>>,
}

impl LayoutTree {
    /// Elige el ancla de una caja con barra. `margin` es lo que no cuenta como visible por cada lado (`scroll-padding`), y `styles`, los estilos de ahora, que
    /// pueden ser más nuevos que las cajas. `is_fresh` dice qué nodos se han quitado o puesto después de colocarlas: los suyos no valen.
    pub fn find_anchor(
        &self,
        scroller: BoxId,
        margin: Sides<Lu>,
        scroll: &ScrollOffsets,
        styles: &dyn StyleSource,
        is_fresh: &dyn Fn(NodeId) -> bool,
    ) -> Option<BoxId> {
        let visible = self[scroller].padding_box().inset(margin).to_f32();
        let (levels, adrift) = (Vec::new(), None);
        Search { tree: self, scroller, visible, scroll, styles, is_fresh, levels, adrift }.run()
    }

    /// Lo que ocupa un ancla en las coordenadas de la caja de borde de la caja con barra, con todo desplazado como está: su caja con lo que le sobresalga por
    /// abajo o, si es un texto, sus líneas.
    pub fn anchor_area(&self, id: BoxId, scroller: BoxId, scroll: &ScrollOffsets) -> Option<Rect> {
        let until = Until::Scroller(scroller, scroll);
        let parts = if self[id].is_fragmented() {
            let container = self.container(id)?;
            let shift = self.stuck_offset(id, scroll) - self.scroll_offset(container, scroll);
            let shown = self.fragment_lines(id).map(|(y, r)| r.translate(self.column_shift(container, y) + shift));
            self.raise(container, shown.collect(), until)
        } else {
            self.raise(id, vec![self.reach_down(id)], until)
        };
        parts.into_iter().reduce(|a, b| a.union(&b))
    }

    /// La caja de borde, alargada hasta donde llegue lo que le sobresale por abajo.
    fn reach_down(&self, id: BoxId) -> Rect<Lu> {
        let (b, mut area) = (&self[id], self[id].border_box());
        if !b.clips() {
            area.height = area.height.max(b.border.top + b.scrollable.bottom());
        }
        area
    }
}

impl Search<'_> {
    fn run(mut self) -> Option<BoxId> {
        self.enter(self.scroller, Some(Frame { at: Point::default(), outer: None }));
        let mut best = None;
        // Cuando algo se ve en parte ya no se sale de ello.
        let mut floor = 0;
        while self.levels.len() > floor {
            let Some(id) = self.next() else {
                self.levels.pop();
                continue;
            };
            let Some((sight, frame)) = self.look(id) else { continue };
            match sight {
                Sight::Whole => return Some(id),
                Sight::Part => (best, floor) = (Some(id), self.levels.len()),
                Sight::Open => {}
            }
            self.enter(id, frame);
        }
        best
    }

    /// Entra en una caja. Lo que lleva dentro se mueve con lo que ella se ha desplazado.
    fn enter(&mut self, id: BoxId, frame: Option<Frame>) {
        let frame = frame.filter(|_| self.tree[id].columns.is_none());
        let frame = frame.map(|frame| Frame { at: frame.at - self.tree.scroll_offset(id, self.scroll), ..frame });
        self.levels.push(Level { id, frame, next: 0, adrift: None });
    }

    /// Lo siguiente que hay que mirar en la última caja en la que se ha entrado: sus hijos y, detrás, lo que cuelga de ella desde más adentro. Su madre se
    /// puede haber saltado por no verse, y ello sí.
    fn next(&mut self) -> Option<BoxId> {
        let tree = self.tree;
        let level = self.levels.last_mut()?;
        let at = level.next;
        level.next += 1;
        let children = tree[level.id].children();
        if let Some(child) = children.get(at) {
            return Some(*child);
        }
        if level.adrift.is_none() {
            let all = self.adrift.get_or_insert_with(|| strays(tree));
            level.adrift = Some(all.get(&level.id).cloned().unwrap_or_default());
        }
        level.adrift.as_ref()?.get(at - children.len()).copied()
    }

    /// Lo que se ve de una caja, y dónde están sus coordenadas. `None` si no se ve o no se mueve con la caja con barra.
    fn look(&self, id: BoxId) -> Option<(Sight, Option<Frame>)> {
        let (tree, b) = (self.tree, &self.tree[id]);
        if b.position() == PositionScheme::Fixed {
            return None;
        }
        // Quien la coloca no siempre es su madre. Si es alguien de fuera de la caja con barra, no va con ella.
        let container = tree.step(id)?;
        let level = self.levels.iter().rev().find(|level| level.id == container)?;
        let frame = level.frame.and_then(|frame| self.frame_in(id, container, frame));
        // Lo anónimo no está en el documento: quien escribe la página no sabría qué se ha elegido.
        if matches!(b.kind, BoxKind::Inline) || matches!(b.source, Source::Anonymous) {
            return self.can_be(id).then_some((Sight::Open, frame));
        }
        let area = match frame {
            Some(Frame { at, outer }) => {
                let own = if b.is_fragmented() {
                    tree.fragments(id).into_iter().reduce(|a, b| a.union(&b))?
                } else {
                    tree.reach_down(id)
                };
                let own = own.translate(at).to_f32();
                outer.map_or(own, |outer| bounds(&outer, own))
            }
            None => tree.anchor_area(id, self.scroller, self.scroll)?,
        };
        // En las pruebas, el atajo tiene que dar lo mismo que el camino entero.
        #[cfg(debug_assertions)]
        {
            let long = tree.anchor_area(id, self.scroller, self.scroll).unwrap_or_default();
            let sides = |r: &Rect| [r.x, r.y, r.right(), r.bottom()];
            let is_same = sides(&area)
                .iter()
                .zip(sides(&long))
                .all(|(a, b)| !(a - b).is_finite() || (a - b).abs() <= 0.01 + b.abs() * 1e-4);
            assert!(is_same, "{id:?}: {area:?} no es {long:?}");
        }
        let (view, is_empty) = (&self.visible, area.width <= 0.0 || area.height <= 0.0);
        let is_apart =
            area.x >= view.right() || area.right() <= view.x || area.y >= view.bottom() || area.bottom() <= view.y;
        if is_empty || is_apart || !self.can_be(id) {
            return None;
        }
        let is_whole =
            area.x >= view.x && area.right() <= view.right() && area.y >= view.y && area.bottom() <= view.bottom();
        Some((if is_whole { Sight::Whole } else { Sight::Part }, frame))
    }

    /// Pasa de las coordenadas de quien coloca una caja a las de ella; las de un trozo de línea son las de su contenedor. `None` si no basta con eso.
    fn frame_in(&self, id: BoxId, container: BoxId, Frame { at, outer }: Frame) -> Option<Frame> {
        let tree = self.tree;
        let at = at + tree.position_in(id, container) + tree.stuck_offset(id, self.scroll);
        let Some(own) = tree.transform(id) else { return Some(Frame { at, outer }) };
        let outer = outer.map_or(translation(at), |outer| outer.then_inner(&translation(at))).then_inner(&own);
        outer.is_2d().then_some(Frame { at: Point::default(), outer: Some(outer) })
    }

    /// Puede ser el ancla o llevarla dentro, según los estilos de ahora.
    fn can_be(&self, id: BoxId) -> bool {
        let b = &self.tree[id];
        let style = match b.source {
            Source::Text(node) => return !(self.is_fresh)(node),
            Source::Generated(_) => return false,
            Source::Anonymous | Source::Viewport(_) => return true,
            Source::Element(node) if (self.is_fresh)(node) => return false,
            Source::Element(node) => self.styles.style(node),
            Source::Pseudo(node, which) => self.styles.pseudo(node, which),
        };
        // Si genera otra clase de caja, la que hay ya no es la suya.
        style.is_some_and(|new| {
            new.display() == b.style.display() && *new.overflow_anchor() != OverflowAnchor::None && !is_pinned(new)
        })
    }
}

/// Lo que está fuera del flujo en una caja que no es su madre, en orden, según quién lo coloca.
fn strays(tree: &LayoutTree) -> HashMap<BoxId, Vec<BoxId>> {
    let mut all: HashMap<BoxId, Vec<BoxId>> = HashMap::default();
    for (id, _) in &tree.adrift {
        if let Some(container) = tree.step(*id).filter(|container| tree[*id].parent() != Some(*container)) {
            all.entry(container).or_default().push(*id);
        }
    }
    all
}

/// Se queda a la vista aunque se desplace lo que hay alrededor.
fn is_pinned(style: &ComputedStyle) -> bool {
    let is_set = |side: &AutoOr<LengthOrPercentage>| side.value().is_some();
    match style.position() {
        PositionScheme::Fixed => true,
        PositionScheme::Sticky => [style.top(), style.right(), style.bottom(), style.left()].into_iter().any(is_set),
        _ => false,
    }
}
