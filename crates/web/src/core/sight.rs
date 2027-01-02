//! Qué se ve de cada cosa, para los `IntersectionObserver`.

use faro_base::{Point, Rect};
use faro_dom::NodeId;
use faro_layout::{BoxId, LayoutTree, Ride, Sight};

use super::Core;

impl Core {
    /// La caja de un nodo que ocupa `rect`, y si es la suya: las partes de un dibujo no tienen ninguna, pero están en la del dibujo.
    pub(super) fn holder(&self, tree: &LayoutTree, node: NodeId, rect: Rect) -> Option<(BoxId, bool)> {
        if let Some(own) = tree.box_of(node) {
            return Some((own, true));
        }
        let is_drawn = rect != Rect::default();
        let mut around = std::iter::successors(Some(node), |n| self.document.flat_parent(*n)).skip(1);
        is_drawn.then(|| around.find_map(|n| tree.box_of(n))).flatten().map(|id| (id, false))
    }

    /// La ventana de este documento, en sus coordenadas.
    pub fn window(&self) -> Rect {
        let size = self.styles.device().viewport;
        Rect::new(0.0, 0.0, size.width, size.height)
    }

    /// El hueco de la raíz de un observador: por donde se ve lo que lleva dentro, si recorta, y si no, toda ella.
    pub fn sight_port(&mut self, root: NodeId) -> Rect {
        let port = self.with_view(|core, view| {
            let id = view.tree.box_of(root).filter(|id| view.tree[*id].clips())?;
            let parts = view.tree.to_viewport(id, view.tree[id].padding_box(), &core.scroll);
            parts.into_iter().reduce(|a, b| a.union(&b))
        });
        port.flatten().unwrap_or_else(|| self.bounding_rect(root))
    }

    /// Lo que se ve, desde un elemento que lo contiene o desde la ventana de este documento, de algo de un nodo que está en `rect`. Con `is_inside` es algo
    /// que lleva dentro: lo de un marco. Falta mirarlo a través del hueco de la raíz.
    pub fn sight(&mut self, node: NodeId, rect: Rect, is_inside: bool, root: Option<NodeId>) -> Sight {
        let sight = self.with_view(|core, view| {
            let (id, is_own) = core.holder(&view.tree, node, rect)?;
            Some(view.tree.sight(id, rect, is_inside || !is_own, root, &core.scroll))
        });
        // Lo que no se dibuja no está en ningún sitio.
        sight.flatten().unwrap_or(Sight::Outside)
    }

    /// Dónde está un nodo y lo que se ve de él, como [`sight`](Core::sight), con lo que hace falta para saberlo otra vez cuando solo se haya desplazado algo.
    pub fn glimpse(&mut self, node: NodeId, root: Option<NodeId>) -> Glimpse {
        let (own, is_part) = (self.bounding_rect(node), self.is_part(node));
        let found = self.with_view(|core, view| {
            let (tree, scroll) = (&view.tree, &core.scroll);
            let (id, is_own) = core.holder(tree, node, own)?;
            // Las partes de un dibujo se mueven cuando él quiere.
            let ride = tree.ride(id).filter(|_| !is_part);
            let top = if let Some(Ride::On(top)) = ride { Some(top) } else { None };
            let (below, is_partial) = tree.sight_below(top, id, Sight::Seen(own), !is_own, root, scroll);
            let whole = match top.filter(|_| is_partial) {
                Some(top) => tree.sight_below(None, top, below, true, root, scroll).0,
                None => below,
            };
            let track = ride.map(|ride| {
                let origin = tree.ride_origin(ride, scroll);
                Track::new(Base { ride, is_partial }, origin, &own, below)
            });
            Some(Glimpse { own, sight: whole, track })
        });
        let nowhere = Glimpse { own, sight: Sight::Outside, track: (!is_part).then_some(Track::NEVER) };
        found.flatten().unwrap_or(nowhere)
    }

    /// Dónde está ahora lo que lleva a otras cosas, y por dónde se ven si además hay que mirarlas a través de `port`.
    pub fn stand(&mut self, base: Base, root: Option<NodeId>, port: Sight) -> Stand {
        let found = self.with_view(|core, view| {
            let (tree, scroll) = (&view.tree, &core.scroll);
            let origin = tree.ride_origin(base.ride, scroll);
            let sight = match base.ride {
                Ride::On(id) if base.is_partial => {
                    tree.sight_below(None, id, Sight::Seen(EVERYWHERE), true, root, scroll).0
                }
                _ => Sight::Seen(EVERYWHERE),
            };
            (origin, sight)
        });
        let (origin, sight) = found.unwrap_or((Point::default(), Sight::Hidden));
        let view = match (sight, port) {
            (Sight::Seen(_), Sight::Seen(port)) => sight.through(&port),
            _ => Sight::Hidden,
        };
        let view = if let Sight::Seen(view) = view { Some(sides(&view)) } else { None };
        // Por el lado que no recorta nadie llega lejísimos, y ahí da igual.
        let all = view.into_iter().flatten().filter(|side| side.abs() < 5e6).chain([origin.x, origin.y].map(f64::from));
        Stand { base, slack: slack(all), origin: [origin.x.into(), origin.y.into()], view }
    }
}

/// Lo que cabe en cualquier ventana.
const EVERYWHERE: Rect = Rect { x: -1e9, y: -1e9, width: 2e9, height: 2e9 };

/// Un nodo visto desde la raíz de un observador.
pub struct Glimpse {
    /// Lo que ocupa en la ventana.
    pub own: Rect,
    /// Lo que dejan ver de él las cajas en las que está.
    pub sight: Sight,
    /// Cómo seguirlo. Ninguno si hay que mirarlo otra vez entero.
    pub track: Option<Track>,
}

/// Lo que lleva a algo al desplazar, y si falta mirarlo a través de ella.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Base {
    ride: Ride,
    is_partial: bool,
}

/// Dónde estaba algo que se mueve entero con una caja con barra. Mientras no se recoloque nada basta con saber dónde está ella ([`Stand`]): es lo que deja
/// vigilar cientos de cosas en cada paso de la rueda.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    pub base: Base,
    /// Sus cuatro lados, desde el origen de lo que lo lleva. Solo lo que dejan ver las cajas que hay entre medias, y nada si no dejan ver nada.
    part: Option<[f64; 4]>,
    /// Lo que mide entero.
    size: [f64; 2],
    slack: f64,
}

/// Dónde está ahora lo que lleva a otras cosas, y por dónde se ven.
pub struct Stand {
    pub base: Base,
    origin: [f64; 2],
    view: Option<[f64; 4]>,
    slack: f64,
}

impl Track {
    /// Lo que no se ve, se desplace lo que se desplace.
    const NEVER: Track =
        Track { base: Base { ride: Ride::Pinned, is_partial: false }, part: None, size: [0.0; 2], slack: 0.0 };

    fn new(base: Base, origin: Point, own: &Rect, below: Sight) -> Track {
        let Sight::Seen(part) = below else { return Track::NEVER };
        let (seen, [x, y]) = (sides(&part), [origin.x, origin.y].map(f64::from));
        let slack = slack(seen.into_iter().chain(sides(own)).chain([x, y]));
        let part = [seen[0] - x, seen[1] - y, seen[2] - x, seen[3] - y];
        Track { base, part: Some(part), size: [own.width.into(), own.height.into()], slack }
    }

    /// Qué parte se ve ahora de lo que mide entero, de 0 a 1; `None` si no se ve. Un error si está tan cerca de empezar o de dejar de verse que hay que
    /// medirlo bien. Lo acompaña cuánto puede fallar.
    pub fn share(&self, stand: &Stand) -> Result<Option<(f64, f64)>, Unsure> {
        let (Some(part), Some(view)) = (self.part, stand.view) else { return Ok(None) };
        let (slack, [x, y]) = (self.slack + stand.slack, stand.origin);
        let width = (part[2] + x).min(view[2]) - (part[0] + x).max(view[0]);
        let height = (part[3] + y).min(view[3]) - (part[1] + y).max(view[1]);
        if width.abs() < slack || height.abs() < slack {
            return Err(Unsure);
        }
        if width < 0.0 || height < 0.0 {
            return Ok(None);
        }
        let [w, h] = self.size;
        let error = if slack == 0.0 || w * h == 0.0 { 0.0 } else { slack * 2.0 * (w + h + slack) / (w * h) };
        Ok(Some((share(width * height, w * h), error)))
    }
}

/// Hay que medirlo bien.
#[derive(Debug)]
pub struct Unsure;

/// La parte que es un área de otra. De lo que no ocupa nada se ve todo.
pub fn share(seen: f64, all: f64) -> f64 {
    if all == 0.0 { 1.0 } else { seen / all }
}

pub fn area(rect: &Rect) -> f64 {
    f64::from(rect.width) * f64::from(rect.height)
}

fn sides(rect: &Rect) -> [f64; 4] {
    let [x, y, width, height] = [rect.x, rect.y, rect.width, rect.height].map(f64::from);
    [x, y, x + width, y + height]
}

/// Cuánto pueden fallar las cuentas con unos números. Nada si son medidas de las de colocar, que van de 1/64 en 1/64, y no están tan lejos que ya no se
/// puedan escribir enteras.
fn slack(all: impl Iterator<Item = f64>) -> f64 {
    let (mut most, mut is_exact) = (0.0_f64, true);
    for n in all {
        most = most.max(n.abs());
        is_exact &= (n * 64.0).fract() == 0.0;
    }
    if is_exact && most < 131_072.0 { 0.0 } else { 1e-3 + most * 2.5e-7 }
}
