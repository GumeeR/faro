//! Cajas ancladas a otra (CSS Anchor Positioning 1).
//!
//! Lo que está fuera del flujo no cambia lo que mide nada de fuera, así que estas cajas se colocan al final, cuando todo lo demás está en su sitio:
//! su ancla puede estar en cualquier rama. Van en el orden en el que se habrían colocado, porque unas pueden ser el ancla de otras.
//!
//! De cada una se prueban sus alternativas hasta dar con una en la que quepa. El estilo con el que se queda, ya con las medidas del ancla en píxeles,
//! es el que lleva la caja: los algoritmos no saben nada de anclas. El suyo de verdad se guarda en una lista que solo existe si hay alguna.
//!
//! Después de cualquier cambio se repasan todas: lo que mueve a un ancla puede no tener nada que ver con lo que se apunta al recolocar.

use std::cell::OnceCell;
use std::sync::Arc;

use faro_base::hash::{HashMap, HashSet};
use faro_base::{Lu, Point, Rect};
use faro_css::ComputedStyle;
use faro_css::properties::{Axes, Change, LonghandId};
use faro_css::values::{
    AlignKeyword, AnchorMeasure, AnchorPart, AnchorQuery, AnchorScope, AnchorSide, Contain, DashedIdent, NoneOr,
    Overflow, PositionAnchor, PositionTryOrder, TryFallback, TryFallbacks, Visibility,
};
use faro_dom::Document;

use crate::absolute::{self, Hold, Place};
use crate::engine::Engine;
use crate::input::{ContentSource, StyleSource};
use crate::overflow;
use crate::scroll::ScrollOffsets;
use crate::tree::{BoxId, LayoutTree, Source};

/// Lo que se recuerda de una caja anclada de un fotograma al siguiente.
#[derive(Clone, Debug)]
pub struct Recall {
    /// Cuánto se había desplazado todo: la caja no se vuelve a colocar por eso hasta el siguiente fotograma.
    pub scroll: Arc<ScrollOffsets>,
    /// Las alternativas que tenía y con cuál cabía, o ninguna si cabía tal como está escrita. Mientras siga cabiendo ahí, no cambia de sitio.
    pub choice: Option<(TryFallbacks, Option<u16>)>,
}

/// Una caja anclada y cómo ha quedado.
#[derive(Clone, Debug)]
pub struct Anchored {
    id: BoxId,
    berth: Berth,
    /// Su estilo tal como sale de las reglas.
    base: Arc<ComputedStyle>,
    /// El que lleva puesto.
    used: Arc<ComputedStyle>,
    anchor: Option<BoxId>,
    /// Las anclas por las que ha preguntado, si se ha contado con lo que las mueve, y dónde estaban.
    asked: Vec<(BoxId, bool, Rect<Lu>)>,
    choice: Option<u16>,
    place: Place,
    /// Su ancla está tapada por algo que no la tapa a ella.
    is_clipped: bool,
    /// En qué ejes va con su ancla cuando algo se desplaza.
    follows: [bool; 2],
}

impl Anchored {
    /// La caja.
    pub fn id(&self) -> BoxId {
        self.id
    }

    /// A lo ancho y a lo alto, cuánto valen sus dos lados en los ejes en los que la coloca su ancla.
    pub fn insets(&self) -> [Option<(Lu, Lu)>; 2] {
        self.place.insets
    }

    /// Cambia los números de todas las cajas de las que habla.
    pub(crate) fn renumber(&mut self, change: impl Fn(&mut BoxId)) {
        [&mut self.id, &mut self.berth.id, &mut self.berth.container].into_iter().for_each(&change);
        self.anchor.iter_mut().for_each(&change);
        self.asked.iter_mut().for_each(|(id, ..)| change(id));
    }

    /// Cómo ha quedado, en texto.
    pub(crate) fn describe(&self) -> String {
        let Anchored { id, anchor, asked, choice, place, is_clipped, follows, .. } = self;
        format!("{id:?} {anchor:?} {asked:?} {choice:?} {place:?} {is_clipped} {follows:?}")
    }

    /// Lo que hay que recordar de ella, si antes se recordaba `before`.
    pub fn recall(&self, scroll: &Arc<ScrollOffsets>, before: Option<&Recall>) -> Recall {
        let fallbacks = self.base.position_try_fallbacks();
        let choice = if self.place.fits {
            Some((fallbacks.clone(), self.choice))
        } else {
            before.and_then(|before| before.choice.clone()).filter(|(list, _)| list == fallbacks)
        };
        Recall { scroll: scroll.clone(), choice }
    }
}

/// Le puede afectar un ancla, o tiene otros sitios a los que ir.
pub(crate) fn is_anchored(style: &ComputedStyle) -> bool {
    style.asks_anchors()
        || matches!(style.position_area(), NoneOr::Value(_))
        || !style.position_try_fallbacks().is_empty()
        || style.position_visibility().no_overflow
        // Con una por defecto, su bloque contenedor es todo lo que se recorre.
        || !matches!(style.position_anchor(), PositionAnchor::Normal | PositionAnchor::None)
}

/// Lo que hay que preguntar fuera para colocarlas.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub document: &'a Document,
    pub styles: &'a dyn StyleSource,
    pub content: &'a dyn ContentSource,
}

/// Una caja que falta por colocar.
struct Pending {
    id: BoxId,
    container: BoxId,
    /// El suyo, si está anclada. Las demás solo están dentro de una que lo está, y se colocan respecto a algo de fuera.
    base: Option<Arc<ComputedStyle>>,
}

/// Hay que colocar alguna caja anclada, o había alguna.
pub(crate) fn has_any(tree: &LayoutTree) -> bool {
    !tree.anchored.is_empty() || tree.adrift.iter().any(|(id, _)| is_anchored(&tree[*id].style))
}

/// Coloca todas las cajas ancladas. Lo demás ya está en su sitio.
pub(crate) fn place_all(engine: &mut Engine<'_>, around: Around<'_>) {
    let tree = &engine.tree;
    let mut pending: Vec<Pending> = Vec::new();
    for &(id, container) in &tree.adrift {
        let base = tree.base_style(id);
        if is_anchored(base) {
            pending.push(Pending { id, container, base: Some(base.clone()) });
        }
    }
    if pending.is_empty() {
        engine.tree.anchored.clear();
        return;
    }
    let moving: HashSet<BoxId> = pending.iter().map(|box_| box_.id).collect();
    for &(id, container) in &tree.adrift {
        let mut around = tree.ancestors(id).take_while(|at| *at != container);
        if !moving.contains(&id) && around.any(|at| moving.contains(&at)) {
            pending.push(Pending { id, container, base: None });
        }
    }
    pending.sort_by_cached_key(|box_| turn(tree, box_.id));
    let mut out = Vec::with_capacity(pending.len());
    let names = Names::of(tree);
    let targets: Vec<BoxId> = pending.iter().filter_map(|box_| overflow::target(tree, box_.id)).collect();
    engine.tree.stale.extend(targets);
    engine.tree.waiting = pending.iter().rev().map(|box_| box_.id).collect();
    engine.go_along();
    for box_ in &pending {
        let berth = Berth { id: box_.id, container: box_.container };
        if let Some(base) = &box_.base {
            out.push(Placing { around, names: &names, berth, base }.run(engine));
        } else {
            absolute::place(engine, box_.id, box_.container, None);
            engine.tree.stale.extend(overflow::target(&engine.tree, box_.id));
        }
        engine.tree.waiting.pop();
    }
    out.sort_by_key(|anchored| anchored.id);
    engine.tree.anchored = out;
}

/// El estilo que le toca llevar a una caja cuando pasa a tener otro sin recolocarse: si está anclada, colocado como el que lleva.
pub(crate) fn restyled(tree: &mut LayoutTree, id: BoxId, new: Arc<ComputedStyle>) -> Arc<ComputedStyle> {
    let worn = tree[id].style.clone();
    let Ok(at) = tree.anchored.binary_search_by_key(&id, |anchored| anchored.id) else { return new };
    let own = &mut tree.anchored[at];
    if Arc::ptr_eq(&own.used, &worn) && !Arc::ptr_eq(&own.base, &new) {
        own.used = Arc::new(new.placed_like(&worn));
        own.base = new;
    }
    own.used.clone()
}

/// Cuándo le toca a una caja: después de todo lo que hay en su bloque contenedor y de las de fuera del flujo que van antes que ella en él.
fn turn(tree: &LayoutTree, id: BoxId) -> Vec<(bool, BoxId)> {
    let chain = std::iter::successors(Some(id), |at| tree.containing_block(*at));
    let mut out: Vec<(bool, BoxId)> = chain.map(|at| (tree[at].is_out_of_flow(), at)).collect();
    out.reverse();
    out
}

/// Las cajas que se pueden usar de ancla, por nombre y en el orden del árbol.
struct Names(HashMap<Arc<str>, Vec<BoxId>>);

impl Names {
    fn of(tree: &LayoutTree) -> Names {
        let mut out: HashMap<Arc<str>, Vec<BoxId>> = HashMap::default();
        for id in tree.ids() {
            let b = &tree[id];
            // Las partes de un elemento comparten su estilo, pero no son él.
            let is_own = match b.source {
                Source::Element(node) => tree.box_of(node) == Some(id),
                Source::Pseudo(..) => !b.continues.0,
                _ => false,
            };
            if is_own {
                for name in b.style.anchor_names().iter() {
                    out.entry(name.0.clone()).or_default().push(id);
                }
            }
        }
        Names(out)
    }
}

/// Dónde se coloca una caja: ella y su bloque contenedor.
#[derive(Clone, Copy, Debug)]
struct Berth {
    id: BoxId,
    container: BoxId,
}

impl Berth {
    /// Está colocada antes que esta y dentro del mismo bloque contenedor.
    fn accepts(self, tree: &LayoutTree, anchor: BoxId) -> bool {
        let mut at = anchor;
        loop {
            if at == self.id {
                return false;
            }
            let Some(container) = tree.containing_block(at) else { return false };
            if container == self.container {
                return !tree[at].is_out_of_flow() || at < self.id;
            }
            at = container;
        }
    }

    /// La caja desde la que se miden las coordenadas de su bloque contenedor: él mismo o, si es una caja en línea, quien contiene sus líneas.
    fn frame(self, tree: &LayoutTree) -> BoxId {
        let is_split = tree[self.container].is_fragmented();
        if is_split { tree.whole_container(self.container).unwrap_or(tree.root()) } else { self.container }
    }

    /// Lo que ocupa un ancla, en las mismas coordenadas que la posición de la caja.
    fn rect(self, tree: &LayoutTree, anchor: BoxId, scroll: &ScrollOffsets) -> Rect<Lu> {
        let (frame, origin) = (self.frame(tree), tree.container(self.id).unwrap_or(tree.root()));
        let page = self.page_shift(tree, anchor, scroll);
        tree.rect_inside(anchor, frame, scroll).translate(page - tree.position_in(origin, frame))
    }

    /// Lo que mueve al ancla el desplazamiento de la página y a la caja no, que está sujeta a la ventana.
    fn page_shift(self, tree: &LayoutTree, anchor: BoxId, scroll: &ScrollOffsets) -> Point<Lu> {
        // Al revés no: lo de la página se coloca junto a donde estaría lo sujeto a la ventana sin desplazar nada, y se va con ella.
        if self.is_left_behind(tree, anchor) { -tree.scroll_offset(tree.root(), scroll) } else { Point::default() }
    }

    /// Al desplazar la página se mueve el ancla y la caja no, que está sujeta a la ventana.
    fn is_left_behind(self, tree: &LayoutTree, anchor: BoxId) -> bool {
        self.container == tree.root() && tree.is_fixed_to_viewport(self.id) && !self.is_fixed(tree, anchor)
    }

    /// Un ancla no se mueve con la página: está sujeta a la ventana, ella o algo que la contiene.
    fn is_fixed(self, tree: &LayoutTree, anchor: BoxId) -> bool {
        self.chain(tree, anchor).any(|at| tree.is_fixed_to_viewport(at))
    }

    /// Un ancla y sus bloques contenedores, sin llegar al de la caja.
    fn chain<'t>(self, tree: &'t LayoutTree, anchor: BoxId) -> impl Iterator<Item = BoxId> + 't {
        let container = self.container;
        std::iter::successors(Some(anchor), |at| tree.containing_block(*at)).take_while(move |at| *at != container)
    }

    /// La caja con barra que mueve a un ancla y a esta caja no.
    fn mover(self, tree: &LayoutTree, anchor: BoxId) -> Option<BoxId> {
        let inner = self.chain(tree, anchor).skip(1).find(|at| tree[*at].is_scroll_container());
        inner.or_else(|| self.is_left_behind(tree, anchor).then_some(tree.root()))
    }

    /// Un ancla no se ve porque la tapa algo que está entre ella y el bloque contenedor de la caja. Que se salga de la ventana no cuenta.
    fn is_clipped(self, tree: &LayoutTree, anchor: BoxId, scroll: &ScrollOffsets) -> bool {
        let clips = |id: BoxId| {
            let paint = tree[id].style.contain().contains(Contain::PAINT);
            tree[id].overflow.map(|overflow| paint || overflow != Overflow::Visible)
        };
        let (mut at, mut rect) = (anchor, tree[anchor].border_box());
        if tree[anchor].is_fragmented() {
            at = tree.whole_container(anchor).unwrap_or(tree.root());
            let moved = tree.stuck_offset(anchor, scroll) - tree.scroll_offset(at, scroll);
            rect = tree.whole_inline(anchor).translate(moved);
        }
        let has_area = !rect.is_empty();
        for outer in self.chain(tree, anchor).skip(1).filter(|id| !tree[*id].is_fragmented()) {
            let axes = clips(outer);
            if axes == [false; 2] {
                continue;
            }
            if at != outer {
                rect = tree.rect_in_view(at, rect, outer, scroll);
            }
            at = outer;
            let view = tree[outer].padding_box();
            let (left, right) = if axes[0] { (view.x, view.right()) } else { (rect.x, rect.right()) };
            let (top, bottom) = if axes[1] { (view.y, view.bottom()) } else { (rect.y, rect.bottom()) };
            let (left, right) = (left.max(rect.x), right.min(rect.right()));
            let (top, bottom) = (top.max(rect.y), bottom.min(rect.bottom()));
            let is_gone = if has_area { left >= right || top >= bottom } else { left > right || top > bottom };
            if is_gone {
                return true;
            }
            rect = Rect::from_edges(left, top, right, bottom);
        }
        false
    }

    /// Lo que mueve a un ancla y a esta caja no.
    fn pull(self, tree: &LayoutTree, anchor: BoxId, axes: [bool; 2]) -> Pull {
        let mut pull = Pull { axes, scrollers: Vec::new(), pegs: Vec::new(), is_plain: true };
        for at in self.chain(tree, anchor) {
            pull.scrollers.extend((at != anchor && tree[at].is_scroll_container()).then_some(at));
            // Lo que se mueve dentro de algo girado o agrandado no se mueve lo mismo visto desde fuera.
            let is_moved = !(pull.scrollers.is_empty() && pull.pegs.is_empty());
            pull.is_plain &= !is_moved || tree.transform(at).is_none_or(|own| own.is_translation());
            pull.pegs.extend(tree.stuck_by(at));
            if let Some(around) = tree.anchored_box(at)
                && let Some(next) = around.anchor.filter(|_| around.follows != [false; 2])
            {
                let next = around.berth.pull(tree, next, around.follows);
                pull.is_plain &= next.is_plain && next.axes == axes;
                pull.scrollers.extend(next.scrollers);
                pull.pegs.extend(next.pegs);
            }
        }
        pull.scrollers.extend(self.is_left_behind(tree, anchor).then_some(tree.root()));
        pull
    }
}

/// Lo que mueve a una caja anclada al desplazar algo.
#[derive(Clone, Debug)]
pub struct Pull {
    /// En qué ejes la mueve.
    pub axes: [bool; 2],
    /// Las cajas con barra, y la página si es la que lo mueve.
    pub scrollers: Vec<BoxId>,
    /// Las cajas `sticky`.
    pub pegs: Vec<BoxId>,
    /// Cada una la mueve lo mismo que a lo que lleva dentro.
    pub is_plain: bool,
}

/// Una caja anclada mientras se busca su sitio.
struct Placing<'a> {
    around: Around<'a>,
    names: &'a Names,
    berth: Berth,
    base: &'a Arc<ComputedStyle>,
}

/// Lo que se averigua de un estilo antes de colocar la caja con él.
struct Dressed {
    style: ComputedStyle,
    asked: Vec<(BoxId, bool, Rect<Lu>)>,
    hold: Option<Hold>,
    anchor: Option<BoxId>,
    follows: [bool; 2],
}

impl Placing<'_> {
    fn run(&self, engine: &mut Engine<'_>) -> Anchored {
        let (id, source) = (self.berth.id, engine.tree[self.berth.id].source);
        let still = ScrollOffsets::default();
        let recall = self.around.content.recall(source);
        let scroll = recall.map(|recall| &*recall.scroll).or(self.around.content.scroll()).unwrap_or(&still);

        let fallbacks = self.base.position_try_fallbacks();
        let last = recall.and_then(|recall| recall.choice.as_ref()).filter(|(list, _)| list == fallbacks);
        let last = last.map(|(_, choice)| *choice);
        let mut choices: Vec<Option<u16>> =
            std::iter::once(None).chain((0..fallbacks.len() as u16).map(Some)).collect();
        let order = *self.base.position_try_order();
        if order != PositionTryOrder::Normal && choices.len() > 1 {
            self.sort(engine, &mut choices, order, scroll);
        }
        if let Some(last) = last {
            choices.retain(|choice| *choice != last);
            choices.insert(0, last);
        }

        let mut found = None;
        for &choice in &choices {
            let Some(style) = self.option(&engine.tree, choice) else { continue };
            let (dressed, place) = self.attempt(engine, &style, scroll);
            if place.fits {
                found = Some((dressed, choice, place));
                break;
            }
        }
        let (dressed, choice, place) = found.unwrap_or_else(|| {
            // Si no cabe en ninguno, se queda donde estaba.
            let wanted = last.flatten();
            let style = self.option(&engine.tree, wanted);
            let choice = wanted.filter(|_| style.is_some());
            let (dressed, place) = self.attempt(engine, style.as_ref().unwrap_or(self.base), scroll);
            (dressed, choice, place)
        });

        engine.tree.stale.extend(overflow::target(&engine.tree, id));
        let is_held = dressed.follows != [false; 2] && self.base.position_visibility().anchor_visible;
        let is_clipped =
            is_held && dressed.anchor.is_some_and(|anchor| self.berth.is_clipped(&engine.tree, anchor, scroll));
        let used = engine.tree[id].style.clone();
        let Dressed { asked, anchor, follows, .. } = dressed;
        let (berth, base) = (self.berth, self.base.clone());
        Anchored { id, berth, base, used, anchor, asked, choice, place, is_clipped, follows }
    }

    /// Su estilo con una de las alternativas, o el suyo. `None` si la alternativa no existe.
    fn option(&self, tree: &LayoutTree, choice: Option<u16>) -> Option<ComputedStyle> {
        let Some(choice) = choice else { return Some((**self.base).clone()) };
        let (content, source) = (self.around.content, tree[self.berth.id].source);
        let option = match &self.base.position_try_fallbacks()[usize::from(choice)] {
            TryFallback::Area(area) => self.base.with_position_area(*area),
            TryFallback::Turned(name, tactics) => {
                let container = tree[self.berth.container].style.axes();
                let base = match name {
                    Some(name) => content.placement(source, self.base, &name.0)?,
                    None => (**self.base).clone(),
                };
                tactics.iter().fold(base, |style, tactic| style.turned(*tactic, container))
            }
        };
        Some(content.insisting(source, self.base, option))
    }

    /// Ordena las alternativas por el sitio que dejan, de más a menos.
    fn sort(
        &self,
        engine: &mut Engine<'_>,
        choices: &mut [Option<u16>],
        order: PositionTryOrder,
        scroll: &ScrollOffsets,
    ) {
        let is_vertical = engine.tree[self.berth.container].style.axes().vertical;
        let by_width = match order {
            PositionTryOrder::MostWidth => true,
            PositionTryOrder::MostHeight => false,
            PositionTryOrder::MostInlineSize => !is_vertical,
            PositionTryOrder::MostBlockSize | PositionTryOrder::Normal => is_vertical,
        };
        let worn = engine.tree[self.berth.id].style.clone();
        choices.sort_by_cached_key(|choice| {
            let room = self.option(&engine.tree, *choice).map(|style| {
                let dressed = self.dress(&engine.tree, &style, scroll);
                engine.tree[self.berth.id].style = Arc::new(dressed.style);
                absolute::room(engine, self.berth.id, self.berth.container, dressed.hold.as_ref())
            });
            std::cmp::Reverse(room.map_or(-Lu::MAX, |room| if by_width { room.width } else { room.height }))
        });
        engine.tree[self.berth.id].style = worn;
    }

    /// Coloca la caja con un estilo, y dice si cabe.
    fn attempt(&self, engine: &mut Engine<'_>, style: &ComputedStyle, scroll: &ScrollOffsets) -> (Dressed, Place) {
        if !engine.tree.stale.is_empty() && self.can_scroll(&engine.tree) {
            // Hasta dónde se puede desplazar algo depende de lo que se acaba de colocar.
            overflow::finish_stale(&mut engine.tree);
            // Lo que se ha apuntado de las `sticky` era con lo de antes.
            engine.tree.renew();
        }
        let mut dressed = self.dress(&engine.tree, style, scroll);
        let change = engine.tree[self.berth.id].style.change_to(&dressed.style);
        if change > Change::None {
            if change > Change::Paint {
                engine.disown(self.berth.id);
            }
            engine.tree[self.berth.id].style =
                Arc::new(std::mem::replace(&mut dressed.style, ComputedStyle::initial().clone()));
        }
        let place = absolute::place(engine, self.berth.id, self.berth.container, dressed.hold.as_ref());
        (dressed, place)
    }

    /// Contesta a lo que un estilo pregunta de las anclas.
    fn dress(&self, tree: &LayoutTree, style: &ComputedStyle, scroll: &ScrollOffsets) -> Dressed {
        let anchor = self.default_anchor(tree, style);
        let (own, outer) = (style.axes(), tree[self.berth.container].style.axes());
        let whole = absolute::containing_block(tree, self.berth.id, self.berth.container, anchor.is_some());
        let held = anchor.map(|anchor| self.berth.rect(tree, anchor, scroll));
        let mut asked: Vec<(BoxId, bool, Rect<Lu>)> =
            anchor.zip(held).map(|(id, rect)| (id, true, rect)).into_iter().collect();
        let area = match style.position_area() {
            NoneOr::Value(area) => Some(area.physical(outer, own)),
            NoneOr::None => None,
        };
        let hold = held.map(|anchor| Hold { anchor, area });
        let block = hold.zip(area).map_or(whole, |(hold, spans)| absolute::area(whole, hold.anchor, spans));
        let mut follows = [hold.is_some() && area.is_some(); 2];
        if hold.is_some() {
            follows[0] |= style.justify_self().keyword == AlignKeyword::AnchorCenter;
            follows[1] |= style.align_self().keyword == AlignKeyword::AnchorCenter;
        }
        if !style.asks_anchors() {
            return Dressed { style: style.clone(), asked, hold, anchor, follows };
        }

        let still = ScrollOffsets::default();
        let style = style.answered(&mut |query| {
            let target = match query.name {
                Some(name) => self.find(tree, name)?,
                None => anchor?,
            };
            // Solo se mueve con lo que mueve a su ancla.
            let is_moved = anchor
                .is_some_and(|own| own == target || self.berth.mover(tree, own) == self.berth.mover(tree, target));
            let rect = self.berth.rect(tree, target, if is_moved { scroll } else { &still });
            if anchor != Some(target) {
                asked.push((target, is_moved, rect));
            }
            let answer = measure(query, rect, block, outer, own)?;
            if is_moved && !matches!(query.part, AnchorPart::Size(_)) {
                follows[usize::from(!is_across(query.property))] = true;
            }
            Some(answer.to_f32())
        });
        Dressed { style, asked, hold, anchor, follows }
    }

    /// El ancla de la que se habla cuando no se dice cuál.
    fn default_anchor(&self, tree: &LayoutTree, style: &ComputedStyle) -> Option<BoxId> {
        let is_implied = match style.position_anchor() {
            PositionAnchor::Name(name) => return self.find(tree, name),
            PositionAnchor::Auto => true,
            PositionAnchor::Normal => matches!(style.position_area(), NoneOr::Value(_)),
            PositionAnchor::None => false,
        };
        let node = match tree[self.berth.id].source {
            _ if !is_implied => None,
            Source::Pseudo(node, _) => Some(node),
            Source::Element(node) => self.around.content.implied_anchor(node),
            _ => None,
        };
        node.and_then(|node| tree.box_of(node)).filter(|anchor| self.berth.accepts(tree, *anchor))
    }

    /// La última caja con ese nombre que le vale.
    fn find(&self, tree: &LayoutTree, name: &DashedIdent) -> Option<BoxId> {
        let source = tree[self.berth.id].source;
        let scope = OnceCell::new();
        self.names.0.get(&name.0)?.iter().rev().copied().find(|anchor| {
            let other = tree[*anchor].source;
            self.berth.accepts(tree, *anchor)
                && self.shares_tree(source, other)
                && *scope.get_or_init(|| self.scope(source, name)) == self.scope(other, name)
        })
    }

    /// El antepasado más cercano que se queda con un nombre para lo que lleva dentro, o él mismo.
    fn scope(&self, source: Source, name: &DashedIdent) -> Option<Source> {
        let holds = |style: Option<&Arc<ComputedStyle>>| {
            style.is_some_and(|style| {
                !matches!(style.anchor_scope(), AnchorScope::None) && style.anchor_scope().holds(name)
            })
        };
        let Around { document, styles, .. } = self.around;
        let node = match source {
            Source::Pseudo(node, which) if holds(styles.pseudo(node, which)) => return Some(source),
            Source::Pseudo(node, _) | Source::Element(node) => node,
            _ => return None,
        };
        let chain = std::iter::successors(Some(node), |node| document.flat_parent(*node));
        chain.into_iter().find(|node| holds(styles.style(*node))).map(Source::Element)
    }

    /// Los dos nombres pueden ser de la misma hoja. Un nombre solo vale en el árbol de la hoja que lo pone, y en ella hay reglas para lo que hay en su
    /// sombra, para su anfitrión y para lo que enseñan sus ranuras.
    fn shares_tree(&self, a: Source, b: Source) -> bool {
        let document = self.around.document;
        let roots = |source: Source| {
            let node = match source {
                Source::Element(node) | Source::Pseudo(node, _) => Some(node),
                _ => None,
            };
            let slot = node.and_then(|node| document.assigned_slot(node));
            let own = node.map(|node| document.containing_shadow_root(node));
            let inner = node.and_then(|node| document.shadow_root(node)).map(Some);
            [own, inner, slot.map(|slot| document.containing_shadow_root(slot))]
        };
        let (a, b) = (roots(a), roots(b));
        a.iter().flatten().any(|root| b.iter().flatten().any(|other| other == root))
    }

    /// Algo de lo que la rodea se puede desplazar, aparte de la página.
    fn can_scroll(&self, tree: &LayoutTree) -> bool {
        let of_names = || self.names.0.values().flatten().any(|anchor| self.berth.mover(tree, *anchor).is_some());
        !tree.pegged.is_empty() || self.around.content.scroll().is_some_and(|scroll| !scroll.is_empty()) && of_names()
    }
}

/// Una propiedad va a lo ancho.
fn is_across(property: LonghandId) -> bool {
    use LonghandId as Id;
    matches!(
        property,
        Id::Left | Id::Right | Id::Width | Id::MinWidth | Id::MaxWidth | Id::MarginLeft | Id::MarginRight
    )
}

/// Contesta a una pregunta sobre un ancla que ocupa `rect`. `None` si en esa propiedad no tiene sentido. `outer` son los ejes del bloque contenedor y `own`,
/// los de la caja.
fn measure(query: &AnchorQuery<'_>, rect: Rect<Lu>, block: Rect<Lu>, outer: Axes, own: Axes) -> Option<Lu> {
    let across = is_across(query.property);
    let (low, high) = if across { (rect.x, rect.right()) } else { (rect.y, rect.bottom()) };
    // El principio de este eje es el lado de la derecha o el de abajo.
    let is_flipped = |axes: Axes| if across == axes.vertical { axes.block_flipped } else { axes.inline_flipped };
    let is_low_side = matches!(query.property, LonghandId::Left | LonghandId::Top);
    let at = match query.part {
        AnchorPart::Size(measure) => {
            let is_width = match measure {
                None => across,
                Some(AnchorMeasure::Width) => true,
                Some(AnchorMeasure::Height) => false,
                Some(AnchorMeasure::Inline) => !outer.vertical,
                Some(AnchorMeasure::Block) => outer.vertical,
                Some(AnchorMeasure::SelfInline) => !own.vertical,
                Some(AnchorMeasure::SelfBlock) => own.vertical,
            };
            return Some(if is_width { rect.width } else { rect.height });
        }
        AnchorPart::Fraction(at) => {
            let (start, end) = if is_flipped(outer) { (high, low) } else { (low, high) };
            start + Lu::from_f32((end - start).to_f32() * at)
        }
        AnchorPart::Side(side) => {
            let is_low = match side {
                AnchorSide::Center => return Some(distance(low + (high - low) / 2, query.property, block)),
                AnchorSide::Left | AnchorSide::Right if !across => return None,
                AnchorSide::Top | AnchorSide::Bottom if across => return None,
                AnchorSide::Left | AnchorSide::Top => true,
                AnchorSide::Right | AnchorSide::Bottom => false,
                AnchorSide::Inside => is_low_side,
                AnchorSide::Outside => !is_low_side,
                AnchorSide::Start => !is_flipped(outer),
                AnchorSide::End => is_flipped(outer),
                AnchorSide::SelfStart => !is_flipped(own),
                AnchorSide::SelfEnd => is_flipped(own),
            };
            if is_low { low } else { high }
        }
    };
    Some(distance(at, query.property, block))
}

/// Lo que tiene que valer un lado para que la caja llegue hasta ahí.
fn distance(at: Lu, property: LonghandId, block: Rect<Lu>) -> Lu {
    match property {
        LonghandId::Left => at - block.x,
        LonghandId::Right => block.right() - at,
        LonghandId::Top => at - block.y,
        _ => block.bottom() - at,
    }
}

impl LayoutTree {
    /// Las cajas ancladas, en orden.
    pub fn anchored(&self) -> &[Anchored] {
        &self.anchored
    }

    /// Una de ellas.
    pub fn anchored_box(&self, id: BoxId) -> Option<&Anchored> {
        let at = self.anchored.binary_search_by_key(&id, |anchored| anchored.id).ok()?;
        Some(&self.anchored[at])
    }

    /// El estilo de una caja tal como sale de las reglas, y no el que lleva puesto si está anclada.
    pub(crate) fn base_style(&self, id: BoxId) -> &Arc<ComputedStyle> {
        let worn = &self[id].style;
        self.anchored_box(id).filter(|own| Arc::ptr_eq(&own.used, worn)).map_or(worn, |own| &own.base)
    }

    /// Alguna ancla ya no está donde estaba al colocar lo que va con ella: se ha desplazado algo, o se ha transformado.
    pub fn has_adrift_anchors(&self, scroll: &ScrollOffsets) -> bool {
        let still = ScrollOffsets::default();
        self.anchored().iter().any(|own| {
            let now =
                |anchor: BoxId, is_moved: bool| own.berth.rect(self, anchor, if is_moved { scroll } else { &still });
            own.asked.iter().any(|(anchor, is_moved, rect)| now(*anchor, *is_moved) != *rect)
        })
    }

    /// Lo que se ha movido el ancla de una caja desde que se colocó, en los ejes en los que va con ella.
    pub fn anchor_drift(&self, id: BoxId, scroll: &ScrollOffsets) -> Point<Lu> {
        let Some(own) = self.anchored_box(id) else { return Point::default() };
        let Some(anchor) = own.anchor.filter(|_| own.follows != [false; 2]) else { return Point::default() };
        let before = own.asked.iter().find(|(id, ..)| *id == anchor).map_or(Point::default(), |(.., r)| r.origin());
        let around = own.berth.chain(self, anchor).map(|at| self.anchor_drift(at, scroll));
        let moved = around.fold(own.berth.rect(self, anchor, scroll).origin() - before, |sum, by| sum + by);
        let keep = |follows: bool, by: Lu| if follows { by } else { Lu::ZERO };
        Point::new(keep(own.follows[0], moved.x), keep(own.follows[1], moved.y))
    }

    /// Qué mueve a una caja anclada, aparte de lo que la contiene. `None` si nada.
    pub fn pull(&self, id: BoxId) -> Option<Pull> {
        let own = self.anchored_box(id)?;
        let mut pull = own.berth.pull(self, own.anchor?, own.follows);
        // Lo que se pega dentro de ella según lo que se desplace por fuera no se mueve con ella.
        pull.is_plain &= !self.pegged.iter().any(|sticky| {
            let around = |at: &BoxId| self.containing_block(*at).filter(|_| Some(*at) != self.scroller(*sticky));
            std::iter::successors(Some(*sticky), around).any(|at| at == id)
        });
        (own.follows != [false; 2] && !(pull.scrollers.is_empty() && pull.pegs.is_empty())).then_some(pull)
    }

    /// Una caja anclada no se enseña, ni nada de lo que lleva dentro, porque no se ve su ancla o porque no cabe (`position-visibility`).
    pub fn is_withheld(&self, id: BoxId) -> bool {
        let Some(own) = self.anchored_box(id) else { return false };
        let wanted = self[id].style.position_visibility();
        if wanted.no_overflow && !own.place.fits {
            return true;
        }
        let Some(anchor) = own.anchor.filter(|_| wanted.anchor_visible && own.follows != [false; 2]) else {
            return false;
        };
        own.is_clipped
            || *self[anchor].style.visibility() != Visibility::Visible
            || std::iter::once(anchor).chain(self.ancestors(anchor)).any(|at| self.is_withheld(at))
    }
}
