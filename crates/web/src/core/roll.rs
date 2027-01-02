//! El rollo: lo que se ve de la página y lo de alrededor, escrito de una vez para que la ventana lo desplace sin volver a preguntar.
//!
//! Moverse no es cambiar. Si solo ha cambiado por dónde van las cajas con barra, el último rollo sigue valiendo mientras les quede de sobra hacia donde van.
//! Lo que se anima solo con transformaciones u opacidad tampoco lo cambia: ver [`shared`](super::shared).
//! Y lo que cambia por dentro de algo que no se ve, como un GIF, un lienzo o un vídeo, no obliga a escribir otro hasta que se ve.

use std::time::Duration;

use faro_base::hash::{HashMap, HashSet};
use faro_base::{Lu, Point, Rect, Sides, Size};
use faro_css::values::{Image as CssImage, NoneOr, Overflow};
use faro_dom::NodeId;
use faro_layout::{BoxId, BoxKind, LayoutBox, LayoutTree};
use faro_paint::{DisplayList, Roll, Scroller, unroll};

use super::{Core, Stop};

/// Dónde hay que preguntar a la página antes de mover nada con la rueda.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Asked {
    /// En cualquier sitio. Entonces no hacen falta zonas.
    pub everywhere: bool,
    /// Si no, encima de esto y de lo que cuelga de ello.
    pub nodes: HashSet<NodeId>,
}

/// Lo que hay que recordar del último rollo para saber si todavía vale.
pub(super) struct Rolled {
    roll: Roll,
    asked: Asked,
    /// Lo que se escribió de más por cada lado.
    margin: Size,
    /// Las cajas con barra que lleva, y por dónde iba cada una.
    boxes: Vec<(Scroller, Point<Lu>)>,
    /// Cuál es la de cada nodo. Ninguna si tiene varias, como la suya y la de su `::before`.
    places: HashMap<NodeId, Option<usize>>,
    /// Lo que ya no se ve como en él aunque todo siga en su sitio: lienzos en los que se ha dibujado, vídeos que han avanzado, y cajas con barra que se han
    /// movido y no lleva.
    outdated: HashSet<NodeId>,
    /// Le falta algo que ya no consta como cambio, porque se ha dibujado con [`Core::paint`].
    is_old: bool,
}

impl Rolled {
    /// Se ha dibujado la página sin él. `is_missing_something` si había algo nuevo que dibujar.
    pub fn note_paint(&mut self, is_missing_something: bool) {
        self.is_old |= is_missing_something;
    }
}

/// Lo cerca que está algo de lo que se ve.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Reach {
    Seen,
    /// No se ve, pero se puede llegar a ver sin volver a dibujar.
    Near,
    Far,
}

impl Core {
    /// Escribe lo que se ve y lo de alrededor: `margin` de más por arriba y por abajo, y a los lados como mucho media ventana.
    pub fn roll(&mut self, margin: f32, asked: Asked) -> Roll {
        let margin = self.margins(margin);
        self.catch_up_to_paint();
        self.update_layout();
        let scores = self.prepare_scores();
        let roll = self.write(|scene| unroll(scene, margin, &asked.nodes.iter().copied().collect::<Vec<_>>()));
        let roll = roll.unwrap_or_else(|| Roll::fixed(DisplayList::empty()));
        self.share(scores, &roll);
        let boxes = roll.scrollers().iter().map(|scroller| (scroller.clone(), self.place_of(scroller.node))).collect();
        let mut places = HashMap::default();
        for (i, scroller) in roll.scrollers().iter().enumerate() {
            places.entry(scroller.node).and_modify(|place| *place = None).or_insert(Some(i));
        }
        let (outdated, is_old) = (HashSet::default(), false);
        self.rolled = Some(Rolled { roll: roll.clone(), asked, margin, boxes, places, outdated, is_old });
        // El rollo de antes ya no sujeta las suyas.
        self.images.trim();
        roll
    }

    /// Dónde hay que preguntar, si lo que cuelga de `nodes` es para preguntar.
    pub fn ask_at(&self, nodes: impl Iterator<Item = NodeId>) -> Asked {
        let document = &self.document;
        let is_svg = |n: NodeId| document.element(n).is_some_and(|e| *e.namespace() == faro_dom::Namespace::Svg);
        let page = [Some(document.root()), document.document_element(document.root()), document.body(document.root())];
        let mut found = HashSet::default();
        for mut node in nodes {
            if page.contains(&Some(node)) {
                return Asked { everywhere: true, ..Asked::default() };
            }
            // Lo de dentro de un dibujo no tiene caja: vale la del `<svg>` entero.
            while is_svg(node)
                && let Some(parent) = document.flat_parent(node).filter(|parent| is_svg(*parent))
            {
                node = parent;
            }
            found.insert(node);
        }
        // Con un diálogo que tapa lo demás, lo que no toca nada le llega a él.
        let is_above =
            |modal| std::iter::successors(Some(modal), |n| document.flat_parent(*n)).any(|n| found.contains(&n));
        if self.modal().is_some_and(is_above) {
            return Asked { everywhere: true, ..Asked::default() };
        }
        Asked { everywhere: false, nodes: found }
    }

    /// El último rollo se escribió preguntando en otros sitios.
    pub fn is_asked_elsewhere(&self, asked: &Asked) -> bool {
        self.rolled.as_ref().is_some_and(|rolled| rolled.asked != *asked)
    }

    fn margins(&self, margin: f32) -> Size {
        let margin = margin.max(0.0);
        Size::new(margin.min(self.styles.device().viewport.width / 2.0), margin)
    }

    /// El último rollo ya no vale: ha cambiado algo que se ve, o a alguna caja le queda poco por delante.
    pub fn needs_roll(&self) -> bool {
        let Some(rolled) = &self.rolled else { return true };
        self.has_changed()
            || self.animations.is_outdated()
            || rolled.is_old
            || self.is_image_due()
            || rolled.outdated.iter().any(|node| self.is_seen(*node))
            || rolled.boxes.iter().any(|(scroller, was)| self.is_running_out(rolled.margin, scroller, *was))
            || !rolled.roll.is_exact(&self.offsets())
    }

    /// Una caja se ha movido tanto que ha gastado la cuarta parte de lo que se escribió de más, y todavía hay página hacia ahí. Si la página se queda
    /// ocupada, con lo que haya se tiene que apañar la ventana.
    fn is_running_out(&self, margin: Size, scroller: &Scroller, was: Point<Lu>) -> bool {
        let now = self.place_of(scroller.node);
        if now == was {
            return false;
        }
        if !scroller.is_free {
            return self.is_seen(scroller.node);
        }
        let is_short = |now: Lu, was: Lu, min: Lu, max: Lu, margin: f32| {
            let left = margin - (now - was).to_f32().abs();
            let ahead = if now > was { max - now } else { now - min };
            now != was && left < margin * 0.75 && ahead.to_f32() > left
        };
        is_short(now.x, was.x, scroller.min.x, scroller.max.x, margin.width)
            || is_short(now.y, was.y, scroller.min.y, scroller.max.y, margin.height)
    }

    /// Por dónde va cada caja con barra del último rollo, sin redondear: un panel táctil avanza menos de un píxel por vez.
    pub fn offsets(&self) -> Vec<Point<Lu>> {
        let boxes = self.rolled.as_ref().map_or(&[][..], |rolled| &rolled.boxes);
        boxes.iter().map(|(scroller, _)| self.place_of(scroller.node)).collect()
    }

    /// Por dónde va una caja con barra. Si ya no está, por donde iba.
    fn place_of(&self, node: NodeId) -> Point<Lu> {
        let place = self.view.as_ref().and_then(|view| {
            let tree = &view.tree;
            let id = if node == self.document.root() { tree.root() } else { tree.box_of(node)? };
            Some(tree.exact_offset(id, &self.scroll))
        });
        place.unwrap_or_else(|| self.scroll.exact(node))
    }

    /// La ventana haría con estas cajas lo mismo que la página: están todas en el último rollo, y de cada una dice lo mismo.
    pub fn is_rolled(&self, stops: &[Stop]) -> bool {
        let Some(rolled) = &self.rolled else { return true };
        let is_same = |(i, stop): (usize, &Stop)| {
            let Some(place) = rolled.places.get(&stop.node).copied().flatten() else { return false };
            let Scroller { min, max, is_for_person, keeps_rest, .. } = &rolled.boxes[place].0;
            let can_move = |[x, y]: [bool; 2]| [x && min.x != max.x, y && min.y != max.y];
            // Detrás de la última no hay a quién darle lo que le sobre.
            let is_last = i + 1 == stops.len();
            can_move(*is_for_person) == can_move(stop.is_for_person) && (is_last || *keeps_rest == stop.keeps_rest)
        };
        stops.iter().enumerate().all(is_same)
    }

    /// Una caja con barra se ha movido.
    pub(super) fn note_shift(&mut self, node: NodeId) {
        (self.is_shifted, self.is_passing) = (true, true);
        if let Some(rolled) = self.rolled.as_mut().filter(|rolled| !rolled.places.contains_key(&node)) {
            rolled.outdated.insert(node);
        }
    }

    /// Ha cambiado lo que se ve dentro de un elemento, y nada más.
    pub(super) fn note_inside(&mut self, node: NodeId) {
        self.is_shifted = true;
        if let Some(rolled) = &mut self.rolled {
            rolled.outdated.insert(node);
        }
    }

    // ------------------------------------------------------------------ lo que se ve

    /// Se ve algo de un nodo, según la última vez que se colocó la página.
    pub fn is_seen(&self, node: NodeId) -> bool {
        self.is_within(node, Size::default())
    }

    /// Lo cerca que está el marco de un nodo, si se escribe `margin` de más.
    pub fn frame_reach(&self, node: NodeId, margin: f32) -> Reach {
        if self.is_seen(node) {
            Reach::Seen
        } else if self.is_within(node, self.reach_for_frames(self.margins(margin))) {
            Reach::Near
        } else {
            Reach::Far
        }
    }

    /// Un marco que no está en el último rollo puede llegar a hacer falta pronto.
    pub fn is_frame_close(&self, node: NodeId) -> bool {
        let Some(rolled) = &self.rolled else { return self.is_seen(node) };
        let reach = self.reach_for_frames(rolled.margin);
        self.is_within(node, Size::new(reach.width / 2.0, reach.height / 2.0))
    }

    /// Hasta dónde se dibujan los marcos. Cada uno es una imagen y ocupa memoria: a más de una ventana de lo que se ve no merece la pena.
    fn reach_for_frames(&self, margin: Size) -> Size {
        let window = self.styles.device().viewport;
        Size::new(margin.width.min(window.width), margin.height.min(window.height))
    }

    /// Se ve algo de un nodo, o se vería si cada caja con barra se desplazara como mucho `reach`.
    fn is_within(&self, node: NodeId, reach: Size) -> bool {
        let Some(tree) = self.view.as_ref().map(|view| &view.tree) else { return false };
        node == self.document.root() || tree.box_of(node).is_some_and(|id| self.is_box_within(tree, id, reach))
    }

    fn is_box_within(&self, tree: &LayoutTree, id: BoxId, reach: Size) -> bool {
        if self.is_carried_around(tree, id) {
            return true;
        }
        let around = Sides::new(reach.height, reach.width, reach.height, reach.width);
        let viewport = self.styles.device().viewport;
        let window = Rect::new(0.0, 0.0, viewport.width, viewport.height).outset(around);
        let parts = tree.to_viewport(id, tree[id].border_box(), &self.scroll);
        parts.into_iter().any(|part| {
            let mut ports = self.ports(tree, id);
            let seen = ports.try_fold(part, |part, (port, can_scroll)| {
                if !can_scroll || reach == Size::default() {
                    return part.intersect(&port);
                }
                // Al moverla puede asomar por cualquier sitio de ella.
                part.intersect(&port.outset(around)).map(|_| port)
            });
            seen.is_some_and(|part| part.intersect(&window).is_some())
        })
    }

    /// Por dónde se ve lo que hay en una caja, de dentro afuera y sin la ventana, y si por ahí se puede desplazar.
    pub(super) fn ports<'a>(&'a self, tree: &'a LayoutTree, id: BoxId) -> impl Iterator<Item = (Rect, bool)> + 'a {
        let around = std::iter::successors(tree.containing_block(id), |id| tree.containing_block(*id));
        let cuts = |id: &BoxId| *id != tree.root() && tree[*id].overflow.iter().all(|o| *o != Overflow::Visible);
        around.filter(cuts).filter_map(|id| {
            let parts = tree.to_viewport(id, tree[id].padding_box(), &self.scroll);
            Some((parts.into_iter().reduce(|a, b| a.union(&b))?, tree[id].is_scroll_container()))
        })
    }

    // ------------------------------------------------------------------ imágenes que se mueven

    /// Alguna de las imágenes que se ven tiene que cambiar ya de fotograma.
    pub fn is_image_due(&self) -> bool {
        self.next_change().is_some_and(|at| at <= self.images.now)
    }

    /// Cuándo hay que volver a dibujar porque cambie de fotograma alguna de las imágenes que se ven. Las que solo están cerca no cuentan: nadie las mira.
    pub fn next_change(&self) -> Option<Duration> {
        let (own, styled) = (self.images.movers(), self.images.styled_movers());
        let own = own.iter().filter(|(node, _)| self.is_seen(*node)).map(|(_, at)| *at);
        let styled = styled.iter().filter(|(url, _)| self.is_image_seen(url)).map(|(_, at)| *at);
        own.chain(styled).min()
    }

    /// Se ve alguna de las cajas que tienen esa imagen por sus estilos. Ante la duda, sí.
    pub(super) fn is_image_seen(&self, url: &str) -> bool {
        let Some(view) = &self.view else { return true };
        let (tree, document) = (&view.tree, &self.document);
        let page = [document.document_element(document.root()), document.body(document.root())];
        let mut boxes = view.illustrated().iter().copied().filter(|id| shows(&tree[*id], url)).peekable();
        boxes.peek().is_none()
            || boxes.any(|id| {
                // El fondo de `<html>` o el de `<body>` llenan la ventana. Y los trozos de una línea no tienen un sitio propio.
                let is_page = page.contains(&Some(tree.node_of(id)));
                let has_place = !tree[id].is_fragmented() && !tree[id].border_box().is_empty();
                is_page || !has_place || self.is_box_within(tree, id, Size::default())
            })
    }
}

/// Lleva alguna imagen por sus estilos.
pub(super) fn is_illustrated(b: &LayoutBox) -> bool {
    images(b).any(|image| !matches!(image, CssImage::Gradient(_) | CssImage::Solid(_)))
}

fn images(b: &LayoutBox) -> impl Iterator<Item = &CssImage> {
    let style = &*b.style;
    let layers = style.background_image().iter().chain(style.mask_image().iter());
    let layers = layers.chain(std::iter::once(style.border_image_source()));
    let own = if let BoxKind::Replaced(replaced) = &b.kind { replaced.image.as_deref() } else { None };
    layers.filter_map(|image| if let NoneOr::Value(image) = image { Some(image) } else { None }).chain(own)
}

/// Una caja lleva esa imagen por sus estilos.
pub(super) fn shows(b: &LayoutBox, url: &str) -> bool {
    fn has(image: &CssImage, url: &str) -> bool {
        match image {
            CssImage::Url(own) => own.as_str() == url,
            CssImage::CrossFade(from, to, _) => has(from, url) || has(to, url),
            CssImage::Set(options) => options.iter().any(|option| has(&option.image, url)),
            CssImage::Gradient(_) | CssImage::Solid(_) => false,
        }
    }
    images(b).any(|image| has(image, url))
}
