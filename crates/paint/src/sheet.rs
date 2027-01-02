//! Lo que se ha escrito de una página, antes de decidir por dónde va cada caja.
//!
//! Cada orden está en unas coordenadas que cuelgan de otras. Lo que lleva dentro una caja con barra va en las de su contenido: al desplazarla no cambia
//! ninguna orden, solo cómo se pasa de unas coordenadas a otras. [`Sheet::lay`] lo calcula con cada caja en una posición, y dice qué órdenes se ven y
//! hasta dónde llega cada una.

use std::ops::{Add, Sub};
use std::sync::Arc;

use faro_base::{Affine, Lu, Point, Rect, Sides, Size};
use faro_gfx::{Filter, Projection};
use faro_layout::{BoxId, Peg, on_pixel};

use crate::depth::Cut;
use crate::list::{ClipId, ClipNode, DisplayList, Draw, EVERYTHING, FAR, Group, Item, Lens, SpaceId, is_clear, reach};
use crate::moves::Moving;
use crate::roll::Scroller;

/// Unas coordenadas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Space {
    /// De cuáles cuelgan. Van siempre antes que ellas.
    pub parent: SpaceId,
    /// Cómo se pasa a esas.
    pub step: Step,
    /// Las de la lente más interior por la que se ven, que pueden ser ellas mismas. Las de la ventana si no hay ninguna.
    pub frame: SpaceId,
    /// Las más interiores de las que se mueven solas en las que están, que pueden ser ellas mismas. Las de la ventana si no hay ninguna.
    pub mover: SpaceId,
}

/// Lo que separa unas coordenadas de las de fuera.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    /// Siempre lo mismo.
    Still(Affine),
    /// Lo que se haya desplazado una caja con barra.
    Scroll(u32),
    /// Lo que se haya movido una caja `sticky`.
    Stick(u32),
    /// Lo que se haya movido el ancla de una caja anclada.
    Follow(u32),
    /// Lo que se haya movido algo que se mueve solo.
    Move(u32),
    /// Una lente. No hay matriz plana que las pase a las de fuera.
    Lens(u32),
}

/// Unas coordenadas que se ven inclinadas desde las de fuera.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tilt {
    pub projection: Projection,
    /// Lo que mide la caja que se inclina.
    pub size: Size,
    /// Lo que recorta desde fuera a todo lo que llevan.
    pub clip: ClipId,
}

/// Lo que hay que saber de una caja con barra para mover lo que lleva dentro.
#[derive(Clone, Debug)]
pub(crate) struct Track {
    /// Lo que se ha restado al sitio de todo lo que lleva dentro, en píxeles enteros de la pantalla. Así, por lejos que se haya llegado en una página
    /// larguísima, las coordenadas de lo que se ve son números pequeños.
    pub anchor: [f64; 2],
    /// Las coordenadas de lo que lleva dentro.
    pub content: SpaceId,
    /// Lo que la recorta a ella y lo que recorta ella. Puede verse en varios sitios si está repartida en columnas.
    pub ports: Vec<ClipId>,
}

/// Una caja `sticky`, o las cajas en línea en las que está alguna otra.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pegged {
    pub peg: Peg,
    /// La caja con barra que la mueve.
    pub scroller: u32,
    /// La `sticky` más cercana en la que está.
    pub around: Option<u32>,
    /// La más cercana en la que está la caja con barra, que no la mueve a ella.
    pub beyond: Option<u32>,
}

/// Unas coordenadas que se mueven con alguna caja `sticky`.
#[derive(Clone, Debug)]
pub(crate) struct Stick {
    /// Las que la mueven, de dentro afuera.
    pub pegs: Vec<u32>,
    /// Las que mueven a las de fuera, si son del contenido de la misma caja con barra.
    pub around: Option<u32>,
    /// Lo que ocupa donde se ha escrito.
    pub area: Rect<Lu>,
    /// Lo que se le ha sumado al sitio de lo que lleva: todo lo que la movían las cajas `sticky` al escribirla, menos los píxeles enteros.
    pub at: Point<Lu>,
}

/// Unas coordenadas que se mueven con algo que está en otra parte: las de una caja anclada.
#[derive(Clone, Debug)]
pub(crate) struct Follow {
    /// A lo ancho y a lo alto.
    pub axes: [bool; 2],
    /// Las cajas con barra que mueven a su ancla y no a ella.
    pub scrollers: Vec<u32>,
    /// Y las `sticky`.
    pub pegs: Vec<u32>,
    /// Lo que se ha dejado sumado al sitio de lo que lleva de lo que la mueven las `sticky`: ver [`Poses::rest`].
    pub rest: Point<Lu>,
}

/// Un trozo en el que hay que preguntar a la página: en unas coordenadas y con lo que lo recorta.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    pub space: SpaceId,
    pub clip: ClipId,
    pub rect: Rect,
}

/// Lo que se ha movido algo: lo que pone la maquetación, y los píxeles enteros de la pantalla que pone lo que se ha desplazado una caja con barra. Van por
/// separado porque, con una escala que no es entera, un píxel no se puede apuntar justo en las unidades de la maquetación.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Way {
    pub own: Point<Lu>,
    pub pixels: Point<i32>,
}

impl Way {
    pub fn sum(self, scale: f32) -> Point<Lu> {
        let [x, y] = [self.pixels.x, self.pixels.y].map(|v| from_pixel(f64::from(v), scale));
        self.own + Point::new(x, y)
    }
}

impl Add for Way {
    type Output = Way;

    fn add(self, other: Way) -> Way {
        Way { own: self.own + other.own, pixels: self.pixels + other.pixels }
    }
}

impl Sub for Way {
    type Output = Way;

    fn sub(self, other: Way) -> Way {
        Way { own: self.own - other.own, pixels: self.pixels - other.pixels }
    }
}

/// Lo que se ha movido una caja `sticky`.
#[derive(Clone, Copy, Default, Debug)]
struct Pose {
    /// Ella sola.
    own: Way,
    /// Con todas las que la contienen.
    whole: Way,
    /// Con las que hay entre ella y su caja con barra.
    inside: Way,
}

/// En qué píxel de la pantalla cae una posición.
pub(crate) fn pixel(v: Lu, scale: f32) -> f64 {
    (f64::from(v.raw()) / f64::from(Lu::SCALE) * f64::from(scale) + 0.5).floor()
}

/// La posición de un píxel de la pantalla.
pub(crate) fn from_pixel(pixel: f64, scale: f32) -> Lu {
    Lu::from_raw((pixel / f64::from(scale) * f64::from(Lu::SCALE)).round() as i32)
}

/// Lo menos que hay que mover algo para que todo lo que lleva se ajuste igual a los píxeles, de CSS y de la pantalla. `None` si con esa escala nunca
/// sale justo.
fn stride(scale: f32) -> Option<Lu> {
    let is_whole = |pixels: &i32| (f64::from(*pixels) * f64::from(scale)).fract() == 0.0;
    (1..=64).find(is_whole).map(|pixels| Lu::from_raw(pixels * Lu::SCALE))
}

/// Por dónde va todo lo que se mueve. Se llena en orden: cada cosa solo depende de las de antes.
#[derive(Default, Debug)]
pub(crate) struct Poses {
    scale: f32,
    /// Ver [`stride`].
    stride: Option<Lu>,
    /// Lo desplazada que está cada caja con barra, ajustado a píxeles enteros de la pantalla, y cuántos son.
    offsets: Vec<(Point<Lu>, Point<i32>)>,
    /// Lo que hay de las coordenadas de cada una a las de su contenido.
    tracks: Vec<Point>,
    pegs: Vec<Pose>,
    /// De cada una, los píxeles que se ha movido desde donde se ha escrito, y los que quedan quitando lo que ya la mueven las de fuera.
    sticks: Vec<(Point<i32>, Point)>,
    /// Lo que se ha movido cada caja anclada desde donde se ha escrito.
    follows: Vec<Point>,
    /// De cada cosa que se mueve sola, lo que pasa sus coordenadas a las de fuera. `None` si ahora no se ve.
    moves: Vec<Option<Affine>>,
    /// Alguna ha quedado en un sitio en el que lo que lleva dentro se ajusta a los píxeles de otra manera.
    is_off: bool,
}

impl Poses {
    pub fn new(scale: f32) -> Poses {
        Poses { scale, stride: stride(scale), ..Poses::default() }
    }

    /// La siguiente caja con barra, con lo que se ha desplazado.
    pub fn add_track(&mut self, track: &Track, offset: Point<Lu>) {
        let scale = self.scale;
        // El mismo redondeo que hace la página al dibujar: lo que cuenta es dónde acaba quedando.
        let offset = on_pixel(offset, scale);
        let [x, y] = [offset.x, offset.y].map(|v| pixel(v, scale));
        self.offsets.push((offset, Point::new(x as i32, y as i32)));
        let step = |anchor: f64, at: f64| ((anchor - at) / f64::from(scale)) as f32;
        self.tracks.push(Point::new(step(track.anchor[0], x), step(track.anchor[1], y)));
    }

    /// La siguiente caja `sticky`.
    pub fn add_peg(&mut self, pegged: &Pegged) {
        let whole = |peg: Option<u32>| peg.map_or(Way::default(), |peg| self.pose(peg).whole);
        let around = whole(pegged.around);
        let carried = around - whole(pegged.beyond);
        let (scroll, pixels) = self.offsets.get(pegged.scroller as usize).copied().unwrap_or_default();
        let (by, follows) = pegged.peg.follow(scroll, carried.sum(self.scale));
        // Pegada a lo que se ve, acaba a una distancia fija de donde empieza: lo demás son píxeles enteros.
        let part = |by: Lu, follows: bool, scroll: (Lu, i32), carried: i32| {
            let own = by - scroll.0 + from_pixel(f64::from(carried), self.scale);
            if follows { (own, scroll.1 - carried) } else { (by, 0) }
        };
        let x = part(by.x, follows[0], (scroll.x, pixels.x), carried.pixels.x);
        let y = part(by.y, follows[1], (scroll.y, pixels.y), carried.pixels.y);
        let own = Way { own: Point::new(x.0, y.0), pixels: Point::new(x.1, y.1) };
        self.pegs.push(Pose { own, whole: around + own, inside: carried + own });
    }

    fn pose(&self, peg: u32) -> Pose {
        self.pegs.get(peg as usize).copied().unwrap_or_default()
    }

    /// Lo que mueven entre todas unas cajas `sticky` a lo que está en ellas, y lo que lo mueven además las de fuera.
    pub fn way(&self, pegs: &[u32]) -> (Way, Way) {
        let own = pegs.iter().fold(Way::default(), |sum, peg| sum + self.pose(*peg).own);
        (own, pegs.first().map_or(Way::default(), |peg| self.pose(*peg).inside))
    }

    /// Lo que mueven unas cajas `sticky` a lo que está en ellas, sin los píxeles enteros. Así sale lo mismo esté donde esté, recién pegada o sin pegar, y al
    /// volver a escribirla se ve que no ha cambiado nada.
    pub fn rest(&self, pegs: &[u32]) -> Point<Lu> {
        let own = self.way(pegs).0.own;
        let rest = |v: Lu| self.stride.map_or(v, |stride| Lu::from_raw(v.raw().rem_euclid(stride.raw())));
        Point::new(rest(own.x), rest(own.y))
    }

    /// Las siguientes coordenadas que se mueven con alguna.
    pub fn add_stick(&mut self, stick: &Stick) {
        let (own, inside) = self.way(&stick.pegs);
        let (own, scale) = (own.sum(self.scale), self.scale);
        let already =
            stick.around.and_then(|around| self.sticks.get(around as usize)).map_or(Point::default(), |s| s.0);
        // Todo lo que lleva dentro se mueve los mismos píxeles enteros. Si no son los que se mueve de verdad, el borde que se pega cae donde tiene que
        // caer: el del principio si se ha movido hacia abajo, o hacia la derecha.
        let (mut is_off, is_whole) = (false, |v: f64| (v - v.round()).abs() < 1e-4);
        let mut whole = |own: Lu, by: Lu, pixels: i32, start: Lu, end: Lu| {
            let edge = if own < Lu::ZERO { end } else { start };
            // Los bordes caen en píxeles de la pantalla, y las letras, en píxeles de CSS.
            let far = f64::from(by.raw()) / f64::from(Lu::SCALE);
            is_off |= !is_whole(far) || !is_whole(far * f64::from(scale));
            pixels + (pixel(edge + by, scale) - pixel(edge, scale)) as i32
        };
        let (area, by) = (&stick.area, inside.own - stick.at);
        let x = whole(own.x, by.x, inside.pixels.x, area.x, area.right());
        let y = whole(own.y, by.y, inside.pixels.y, area.y, area.bottom());
        let step = |pixels: i32| (f64::from(pixels) / f64::from(scale)) as f32;
        self.sticks.push((Point::new(x, y), Point::new(step(x - already.x), step(y - already.y))));
        self.is_off |= is_off;
    }

    /// La siguiente caja anclada. `tracks` son las cajas con barra, que ya están todas.
    pub fn add_follow(&mut self, follow: &Follow, tracks: &[Track]) {
        let (own, scale) = (self.way(&follow.pegs).0, f64::from(self.scale));
        let mut is_off = false;
        let mut step = |axis: usize, own: Lu, pixels: i32, rest: Lu, offset: &dyn Fn(usize) -> i32| {
            if !follow.axes[axis] {
                return 0.0;
            }
            let scrolled: f64 = follow
                .scrollers
                .iter()
                .map(|i| tracks[*i as usize].anchor[axis] - f64::from(offset(*i as usize)))
                .sum();
            let far = f64::from((own - rest).raw()) / f64::from(Lu::SCALE);
            is_off |= [far, far * scale].iter().any(|v| (v - v.round()).abs() >= 1e-4);
            ((scrolled + f64::from(pixels) + (far * scale).round()) / scale) as f32
        };
        let x = step(0, own.own.x, own.pixels.x, follow.rest.x, &|i| self.offsets[i].1.x);
        let y = step(1, own.own.y, own.pixels.y, follow.rest.y, &|i| self.offsets[i].1.y);
        self.follows.push(Point::new(x, y));
        self.is_off |= is_off;
    }

    /// Lo siguiente que se mueve solo.
    pub fn add_move(&mut self, at: Option<Affine>) {
        self.moves.push(at);
    }

    /// Lo que va en esas coordenadas no se ve, mire quien mire.
    fn hides(&self, space: &Space) -> bool {
        matches!(space.step, Step::Move(i) if self.moves.get(i as usize).is_none_or(Option::is_none))
    }

    /// Lo que pasa unas coordenadas a las de fuera.
    pub fn step(&self, space: &Space) -> Affine {
        let shift = |by: Option<&Point>| by.map_or(Affine::IDENTITY, |by| Affine::translate(by.x, by.y));
        match space.step {
            Step::Still(own) => own,
            Step::Scroll(i) => shift(self.tracks.get(i as usize)),
            Step::Stick(i) => shift(self.sticks.get(i as usize).map(|(_, by)| by)),
            Step::Follow(i) => shift(self.follows.get(i as usize)),
            Step::Move(i) => self.moves.get(i as usize).copied().flatten().unwrap_or(Affine::scale(0.0, 0.0)),
            Step::Lens(_) => Affine::IDENTITY,
        }
    }
}

/// Todo lo escrito.
#[derive(Debug)]
pub(crate) struct Sheet {
    /// Las primeras son las de la ventana.
    pub spaces: Vec<Space>,
    pub clips: Arc<Vec<ClipNode>>,
    /// Los límites de cada una están en sus coordenadas.
    pub items: Vec<Item>,
    pub scrollers: Vec<Scroller>,
    /// Uno por cada caja con barra.
    pub tracks: Vec<Track>,
    pub pegs: Vec<Pegged>,
    pub sticks: Vec<Stick>,
    pub follows: Vec<Follow>,
    pub tilts: Vec<Tilt>,
    /// Lo que se mueve solo, y la hora a la que se ha escrito todo en el reloj de la página.
    pub moves: Vec<Moving>,
    pub hour: f64,
    /// Las cajas que se podrían mover solas si no fuera por lo que tienen alrededor.
    pub refused: Vec<BoxId>,
    pub asked: Vec<Area>,
    /// Píxeles de la pantalla por píxel de CSS.
    pub scale: f32,
    /// Lo que se enseña. `None` si todo.
    pub view: Option<Rect>,
}

/// Una orden que se ve.
struct Kept {
    /// Cuál es de las escritas.
    index: usize,
    clip: ClipId,
    bounds: Rect,
    /// Si abre un grupo, dónde está el final entre las que se ven.
    end: usize,
    /// Y si es una lente, lo que ocupa al otro lado lo que lleva.
    area: Rect,
}

/// Lo que se ve con cada caja en una posición.
pub(crate) struct Laid {
    spaces: Vec<Affine>,
    /// Las coordenadas de las que no se ve nada. Vacío si se ven todas.
    hidden: Vec<bool>,
    /// Lo opaco que es ahora cada cosa que se mueve sola.
    fades: Vec<f32>,
    /// Los recortes que se añaden a los escritos.
    more: Vec<ClipNode>,
    kept: Vec<Kept>,
}

impl Sheet {
    /// Por dónde va una caja con barra si se pide esa posición: dentro de lo que se puede, y donde estaba si no se pide nada o no se puede mover sola.
    fn offset(&self, index: usize, offsets: &[Point<Lu>]) -> Point<Lu> {
        let scroller = &self.scrollers[index];
        match offsets.get(index).filter(|_| scroller.is_free) {
            Some(at) => {
                Point::new(at.x.max(scroller.min.x).min(scroller.max.x), at.y.max(scroller.min.y).min(scroller.max.y))
            }
            None => scroller.offset,
        }
    }

    fn poses(&self, offsets: &[Point<Lu>], at: Option<f64>) -> Poses {
        let mut poses = Poses::new(self.scale);
        self.tracks.iter().enumerate().for_each(|(i, track)| poses.add_track(track, self.offset(i, offsets)));
        self.pegs.iter().for_each(|peg| poses.add_peg(peg));
        self.sticks.iter().for_each(|stick| poses.add_stick(stick));
        self.follows.iter().for_each(|follow| poses.add_follow(follow, &self.tracks));
        self.moves.iter().for_each(|moving| poses.add_move(moving.flat(self.hour_of(moving, at))));
        poses
    }

    /// A qué hora hay que mirar algo que se mueve solo.
    fn hour_of(&self, moving: &Moving, at: Option<f64>) -> f64 {
        at.filter(|_| !moving.is_held).unwrap_or(self.hour)
    }

    /// Ver [`Roll::is_exact`](crate::Roll::is_exact).
    pub fn is_exact(&self, offsets: &[Point<Lu>]) -> bool {
        self.sticks.is_empty() && self.follows.is_empty() || !self.poses(offsets, None).is_off
    }

    /// Lo que pasa cada una de las coordenadas a las de la ventana o, si se ven por una lente, a las del otro lado de ella.
    pub fn matrices(&self, offsets: &[Point<Lu>], at: Option<f64>) -> Vec<Affine> {
        self.matrices_in(&self.poses(offsets, at))
    }

    fn matrices_in(&self, poses: &Poses) -> Vec<Affine> {
        let mut out: Vec<Affine> = Vec::with_capacity(self.spaces.len());
        for space in &self.spaces {
            let own = poses.step(space);
            let parent = out.get(space.parent.index()).filter(|_| !matches!(space.step, Step::Lens(_)));
            out.push(parent.map_or(own, |parent| parent.then_inner(&own)));
        }
        out
    }

    /// La lente más interior por la que se ven unas coordenadas: las de su otro lado, las de fuera y cómo se pasa de unas a otras.
    fn tilt(&self, space: SpaceId, spaces: &[Affine]) -> Option<(SpaceId, Projection)> {
        let lens = &self.spaces[self.spaces[space.index()].frame.index()];
        let Step::Lens(tilt) = lens.step else { return None };
        let outer = Projection::from(&spaces[lens.parent.index()]);
        Some((lens.parent, outer.then_inner(&self.tilts[tilt as usize].projection)))
    }

    /// Dónde se ve en la ventana un punto de unas coordenadas. `None` si queda detrás de quien mira.
    pub fn raise(&self, space: SpaceId, at: Point, spaces: &[Affine]) -> Option<Point> {
        let (mut at, mut space) = (spaces[space.index()].apply(at), space);
        while let Some((outer, projection)) = self.tilt(space, spaces) {
            (at, space) = (projection.apply(at)?, outer);
        }
        Some(at)
    }

    /// Lo que ocupa en la ventana un rectángulo de unas coordenadas.
    fn raise_rect(&self, space: SpaceId, rect: &Rect, spaces: &[Affine]) -> Rect {
        let (mut rect, mut space) = (spaces[space.index()].apply_rect(rect), space);
        while let Some((outer, projection)) = self.tilt(space, spaces) {
            (rect, space) = (seen_through(&projection, &rect), outer);
        }
        rect
    }

    /// El sitio de unas coordenadas que se ve en un punto de la ventana. `None` si por ahí no se ven.
    fn lower(&self, space: SpaceId, at: Point, spaces: &[Affine]) -> Option<Point> {
        let mut lenses = Vec::new();
        let mut outer = space;
        while let Some((next, projection)) = self.tilt(outer, spaces) {
            lenses.push(projection);
            outer = next;
        }
        let at = lenses.iter().rev().try_fold(at, |at, lens| lens.invert()?.apply(at))?;
        Some(spaces[space.index()].invert()?.apply(at))
    }

    /// Las coordenadas de las que no se ve nada: algo que se mueve solo está de canto, o encogido hasta desaparecer.
    fn hidden(&self, poses: &Poses, spaces: &[Affine]) -> Vec<bool> {
        if self.moves.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<bool> = Vec::with_capacity(self.spaces.len());
        for (space, to_page) in self.spaces.iter().zip(spaces) {
            let is_around = out.get(space.parent.index()).copied().unwrap_or(false);
            // Lo mismo que mira quien escribe lo que está quieto.
            let is_flat = || space.mover != SpaceId::default() && to_page.determinant().abs().max(0.0) <= 1e-9;
            out.push(is_around || poses.hides(space) || is_flat());
        }
        out
    }

    /// Cuándo hay que volver a dibujar porque se mueva solo algo que está a la vista con cada caja en esa posición: a esa hora, si no para.
    pub fn next_move(&self, offsets: &[Point<Lu>], at: f64) -> Option<f64> {
        let mut spaces: Option<Vec<Affine>> = None;
        let mut soonest: Option<f64> = None;
        for moving in self.moves.iter().filter(|moving| !moving.is_held) {
            let Some(next) = moving.motion.next(at).filter(|next| soonest.is_none_or(|soonest| *next < soonest)) else {
                continue;
            };
            let spaces = spaces.get_or_insert_with(|| self.matrices(offsets, Some(at)));
            let limit = self.limit(moving.clip, spaces);
            let is_seen = |(space, rect): &(SpaceId, Rect)| {
                self.raise_rect(*space, rect, spaces).outset(Sides::all(1.0)).intersect(&limit).is_some()
            };
            if !limit.is_empty() && moving.reach.iter().any(is_seen) {
                soonest = Some(next);
            }
        }
        soonest
    }

    /// Termina de averiguar lo que hace falta de cada cosa que se mueve sola, cuando ya está todo escrito.
    pub fn settle_moves(&mut self) {
        if !self.moves.is_empty() {
            self.hold_moves();
            self.find_reach();
        }
    }

    /// Deja quieto lo que tiene un filtro, un cristal o una lente por medio, por fuera o por dentro.
    fn hold_moves(&mut self) {
        let is_odd =
            |group: &Group| !group.layer.filters.is_empty() || group.backdrop.is_some() || group.lens.is_some();
        let (mut open, mut odd): (Vec<(Option<u32>, bool)>, usize) = (Vec::new(), 0);
        for item in &self.items {
            match &item.draw {
                Draw::Begin(group) => {
                    open.push((group.fade, is_odd(group)));
                    odd += usize::from(is_odd(group));
                }
                Draw::End => {
                    odd -= usize::from(open.pop().is_some_and(|(_, is_odd)| is_odd));
                    continue;
                }
                _ => {}
            }
            if odd == 0 {
                continue;
            }
            let mut at = self.spaces[item.space.index()].mover;
            while let Step::Move(i) = self.spaces[at.index()].step {
                self.moves[i as usize].is_held = true;
                at = self.spaces[self.spaces[at.index()].parent.index()].mover;
            }
            open.iter().filter_map(|(fade, _)| *fade).for_each(|i| self.moves[i as usize].is_held = true);
        }
    }

    /// Averigua hasta dónde llega en todo su recorrido cada cosa que se mueve sola.
    fn find_reach(&mut self) {
        let mut moves = std::mem::take(&mut self.moves);
        for moving in &mut moves {
            // Lo que la recorta desde fuera y no se mueve con nada.
            while self.mover(self.clips[moving.clip.index()].space) != SpaceId::default() {
                moving.clip = self.clips[moving.clip.index()].parent;
            }
        }
        let mut fading: Vec<Option<u32>> = Vec::new();
        for item in &self.items {
            match &item.draw {
                Draw::Begin(group) => fading.push(group.fade),
                Draw::End => drop(fading.pop()),
                _ => {
                    let mover = self.mover(item.space);
                    if mover == SpaceId::default() && fading.iter().all(Option::is_none) {
                        continue;
                    }
                    let (space, rect) = self.climb(&moves, item.space, item.bounds);
                    let mut at = mover;
                    while let Step::Move(i) = self.spaces[at.index()].step {
                        moves[i as usize].note_reach(space, rect);
                        at = self.mover(self.spaces[at.index()].parent);
                    }
                    fading.iter().flatten().for_each(|i| moves[*i as usize].note_reach(space, rect));
                }
            }
        }
        self.moves = moves;
    }

    /// Por dónde pasa un rectángulo de unas coordenadas, visto desde unas de fuera que no se mueven solas.
    fn climb(&self, moves: &[Moving], mut space: SpaceId, mut rect: Rect) -> (SpaceId, Rect) {
        loop {
            let mover = self.mover(space);
            if mover == SpaceId::default() {
                return (space, rect);
            }
            while space != mover {
                let Space { parent, step, .. } = self.spaces[space.index()];
                rect = match step {
                    Step::Still(own) => own.apply_rect(&rect),
                    // Lo de dentro puede estar en cualquier parte de lo que enseña.
                    Step::Scroll(i) => self.port_in(&self.tracks[i as usize], parent),
                    Step::Stick(_) | Step::Follow(_) | Step::Lens(_) | Step::Move(_) => EVERYTHING,
                };
                space = parent;
            }
            if let Step::Move(i) = self.spaces[mover.index()].step {
                rect = moves[i as usize].sweep(&rect);
            }
            space = self.spaces[mover.index()].parent;
        }
    }

    /// Por dónde se ve lo que lleva una caja con barra, en las coordenadas en las que está ella.
    fn port_in(&self, track: &Track, space: SpaceId) -> Rect {
        let ports = track.ports.iter().map(|port| &self.clips[port.index()]);
        let own = ports.map(|port| if port.space == space { port.area } else { EVERYTHING });
        own.reduce(|a, b| a.union(&b)).unwrap_or(EVERYTHING)
    }

    /// Las coordenadas más interiores de las que se mueven solas en las que están otras.
    pub fn mover(&self, space: SpaceId) -> SpaceId {
        self.spaces[space.index()].mover
    }

    /// Ver [`Roll::asks`](crate::Roll::asks).
    pub fn asks(&self, offsets: &[Point<Lu>], hour: Option<f64>, at: Point) -> bool {
        if self.asked.is_empty() {
            return false;
        }
        let spaces = self.matrices(offsets, hour);
        // La página mira el píxel entero en el que cae el punto, y algo girado o encogido puede asomar solo por una esquina de él.
        let pixel = Rect::new(at.x.floor(), at.y.floor(), 1.0, 1.0);
        let corners = [at, pixel.origin(), Point::new(pixel.right(), pixel.y), Point::new(pixel.x, pixel.bottom())];
        let touches = |area: &Area| {
            if self.tilt(area.space, &spaces).is_some() {
                // Algo inclinado puede verse muy pequeño: basta con que el píxel toque el rectángulo en el que cabe.
                return self.raise_rect(area.space, &area.rect, &spaces).intersect(&pixel).is_some();
            }
            let back = spaces[area.space.index()].invert();
            back.is_some_and(|back| back.apply_rect(&pixel).intersect(&area.rect).is_some())
        };
        self.asked.iter().any(|area| touches(area) && corners.iter().any(|at| self.may_see(area.clip, *at, &spaces)))
    }

    /// Las coordenadas de la lente más interior por la que se ven otras.
    pub fn frame(&self, space: SpaceId) -> SpaceId {
        self.spaces[space.index()].frame
    }

    /// Lo que se ve con cada caja en esa posición, a esa hora.
    pub fn lay(&self, offsets: &[Point<Lu>], at: Option<f64>) -> Laid {
        let poses = self.poses(offsets, at);
        let spaces = self.matrices_in(&poses);
        let hidden = self.hidden(&poses, &spaces);
        let fade = |moving: &Moving| {
            if moving.motion.fades() { moving.motion.pose(self.hour_of(moving, at)).opacity } else { 1.0 }
        };
        let fades = self.moves.iter().map(fade).collect();
        let mut limits: Vec<Rect> = Vec::with_capacity(self.clips.len() + 8);
        for clip in self.clips.iter() {
            let own = spaces[clip.space.index()].apply_rect(&clip.area);
            limits.push(match limits.get(clip.parent.index()) {
                // Los de fuera de una lente no se pueden juntar con los de dentro. Si no dejan ver nada, tampoco lo de dentro.
                Some(outer) if self.frame(self.clips[clip.parent.index()].space) != self.frame(clip.space) => {
                    if outer.is_empty() { *outer } else { own }
                }
                Some(outer) => outer.intersect(&own).unwrap_or_default(),
                None => own,
            });
        }
        let mut laying = Laying {
            sheet: self,
            // Lo que asoma del borde al suavizarlo.
            view: self.view.map(|view| view.outset(Sides::all(1.0))),
            limits,
            open: Vec::new(),
            skipped: Vec::new(),
            lenses: Vec::new(),
            out: Laid { spaces, hidden, fades, more: Vec::new(), kept: Vec::with_capacity(self.items.len().min(1024)) },
        };
        for (index, item) in self.items.iter().enumerate() {
            match &item.draw {
                Draw::Begin(group) => match laying.skip(group) {
                    None => laying.begin(index, item, group),
                    Some(skip) => laying.skipped.push(skip),
                },
                Draw::End if laying.skipped.last() != Some(&Skip::No) => drop(laying.skipped.pop()),
                Draw::End => {
                    laying.skipped.pop();
                    laying.end(index);
                }
                _ if laying.skipped.contains(&Skip::Whole) => {}
                _ => laying.add(index, item),
            }
        }
        laying.join(0, true);
        laying.out
    }

    /// Lo que se ve con cada caja en esa posición, a esa hora, como lista de dibujo.
    pub fn through(&self, offsets: &[Point<Lu>], at: Option<f64>) -> DisplayList {
        let Laid { spaces, more, kept, fades, .. } = self.lay(offsets, at);
        let copy = |kept: &Kept| {
            let item = &self.items[kept.index];
            kept.item(item.space, item.draw.clone(), &fades)
        };
        let has_lenses = !self.tilts.is_empty();
        DisplayList { spaces, clips: self.clips.clone(), more, items: kept.iter().map(copy).collect(), has_lenses }
    }

    /// Lo mismo con cada una donde estaba, aprovechando lo escrito.
    pub fn into_list(mut self) -> DisplayList {
        let Laid { spaces, more, kept, fades, .. } = self.lay(&[], None);
        for (at, kept) in kept.iter().enumerate() {
            // Van en orden: la que se quita de en medio ya no hace falta.
            self.items.swap(at, kept.index);
            let item = &mut self.items[at];
            (item.clip, item.bounds) = (kept.clip, kept.bounds);
            if let Draw::Begin(group) = &mut item.draw {
                kept.settle(group, &fades);
            }
        }
        self.items.truncate(kept.len());
        DisplayList { spaces, clips: self.clips, more, items: self.items, has_lenses: !self.tilts.is_empty() }
    }

    /// Lo que deja ver un recorte con todos los de fuera, en la ventana.
    pub fn limit(&self, mut clip: ClipId, spaces: &[Affine]) -> Rect {
        let mut seen = self.view.unwrap_or(EVERYTHING);
        loop {
            let node = &self.clips[clip.index()];
            seen = self.raise_rect(node.space, &node.area, spaces).intersect(&seen).unwrap_or_default();
            if node.depth == 0 || seen.is_empty() {
                return seen;
            }
            clip = node.parent;
        }
    }

    /// Verdadero si un punto de la ventana cae en lo que deja ver un recorte.
    pub fn lets_see(&self, clip: ClipId, at: Point, spaces: &[Affine]) -> bool {
        self.passes(clip, at, spaces, false)
    }

    /// Como [`lets_see`](Self::lets_see) sin los cortes de columna, que la página no aplica a todo al buscar bajo el ratón. Para preguntar puede sobrar.
    fn may_see(&self, clip: ClipId, at: Point, spaces: &[Affine]) -> bool {
        self.passes(clip, at, spaces, true)
    }

    fn passes(&self, mut clip: ClipId, at: Point, spaces: &[Affine], is_loose: bool) -> bool {
        if self.view.is_some_and(|view| !view.contains(at)) {
            return false;
        }
        loop {
            let node = &self.clips[clip.index()];
            let Some(local) = self.lower(node.space, at, spaces) else { return false };
            // Los de columna no tienen lados.
            let is_skipped = is_loose && node.area.width >= 2.0 * FAR;
            if !is_skipped && !node.area.contains(local) {
                return false;
            }
            if node.depth == 0 {
                return true;
            }
            clip = node.parent;
        }
    }
}

impl Kept {
    fn item(&self, space: SpaceId, mut draw: Draw, fades: &[f32]) -> Item {
        if let Draw::Begin(group) = &mut draw {
            self.settle(group, fades);
        }
        Item { space, clip: self.clip, bounds: self.bounds, draw }
    }

    /// Le pone a un grupo lo que se ha averiguado de él.
    fn settle(&self, group: &mut Group, fades: &[f32]) {
        group.end = self.end;
        if let Some(opacity) = group.fade.and_then(|i| fades.get(i as usize)) {
            group.layer.opacity = *opacity;
        }
        // Con esto puesto, es un grupo como cualquier otro.
        (group.fade, group.is_thin) = (None, false);
        if let Some(lens) = &mut group.lens {
            lens.area = self.area;
        }
    }
}

/// Qué se hace con un grupo que puede cambiar de opacidad.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Skip {
    /// Se escribe.
    No,
    /// Ahora no hace nada: lo que lleva se escribe suelto, como si no estuviera.
    Edges,
    /// No se ve nada de lo que lleva.
    Whole,
}

/// Un grupo a medias.
struct Open {
    /// Dónde empieza, entre las que se ven.
    start: usize,
    /// El más interior de los grupos con filtros, o de las lentes, en los que se está, contando con él.
    filtered: Option<Filtered>,
}

/// Un grupo con filtros, o una lente. Lo de dentro se recorta antes de pasar por ellos, y lo de fuera, después.
#[derive(Clone, Copy)]
struct Filtered {
    /// Lo que recorta al grupo.
    base: ClipId,
    /// En qué parte de la ventana, o del otro lado de la lente, tiene que caer algo de dentro para que se acabe viendo.
    window: Rect,
    /// La última de las lentes por las que se ve, en [`Laying::lenses`], y hasta dónde llegan los filtros que hay entre medias.
    lens: Option<(usize, f32)>,
}

/// Una lente en la que se está. Por una ventana se ve de su otro lado una figura, y no el rectángulo en el que cabe: hay que volver a mirar cada cosa.
struct Glass {
    through: Projection,
    /// En qué parte de este lado tiene que caer.
    seen: Rect,
    /// Lo mismo que en [`Filtered`].
    around: Option<(usize, f32)>,
}

/// Va decidiendo qué se ve.
///
/// Lo que decide de una orden depende solo de ella y de los grupos en los que está, y nunca de las que no se ven. Así salen las mismas de dos hojas
/// escritas con la página en sitios distintos, que llevan cosas distintas de lo que hay alrededor.
struct Laying<'a> {
    sheet: &'a Sheet,
    view: Option<Rect>,
    /// Lo que deja ver cada recorte con todos los de fuera, en la ventana.
    limits: Vec<Rect>,
    open: Vec<Open>,
    /// De cada grupo abierto, si se ha escrito.
    skipped: Vec<Skip>,
    lenses: Vec<Glass>,
    out: Laid,
}

impl<'a> Laying<'a> {
    fn is_seen(&self, bounds: &Rect) -> bool {
        self.view.is_none_or(|view| view.intersect(bounds).is_some())
    }

    fn clip(&self, id: ClipId) -> &ClipNode {
        let written = &self.sheet.clips;
        written.get(id.index()).unwrap_or_else(|| &self.out.more[id.index() - written.len()])
    }

    /// Verdadero si algo que ocupa `area` y lleva ese recorte se acaba viendo desde los grupos en los que se está.
    fn shows(&self, area: &Rect, space: SpaceId, clip: ClipId) -> bool {
        match self.open.last().and_then(|open| open.filtered) {
            Some(Filtered { base, window, mut lens }) => {
                let Some(mut seen) = self.within(space, clip, base, *area).intersect(&window) else { return false };
                while let Some((index, reach)) = lens {
                    let glass = &self.lenses[index];
                    let Some(next) =
                        seen_through(&glass.through, &seen.outset(Sides::all(reach))).intersect(&glass.seen)
                    else {
                        return false;
                    };
                    (seen, lens) = (next, glass.around);
                }
                true
            }
            None => {
                let limit = &self.limits[clip.index()];
                !limit.is_empty()
                    && (self.view.is_none() || area.intersect(limit).is_some_and(|seen| self.is_seen(&seen)))
            }
        }
    }

    /// Si un grupo que empieza no hay que escribirlo, qué se hace con él. Es lo mismo que haría la página al escribirlo con lo opaco que es ahora.
    fn skip(&mut self, group: &Group) -> Option<Skip> {
        let opacity = group.fade.and_then(|i| self.out.fades.get(i as usize)).copied().unwrap_or(group.layer.opacity);
        if self.skipped.contains(&Skip::Whole) || group.fade.is_some() && is_clear(opacity, group) {
            Some(Skip::Whole)
        } else if group.is_thin && opacity >= 1.0 {
            Some(Skip::Edges)
        } else {
            self.skipped.push(Skip::No);
            None
        }
    }

    fn add(&mut self, index: usize, item: &Item) {
        if self.out.hidden.get(item.space.index()) == Some(&true) {
            return;
        }
        let area = self.out.spaces[item.space.index()].apply_rect(&item.bounds);
        let limit = &self.limits[item.clip.index()];
        // Los vídeos sueltos se quedan aunque no se vean: quien los pone tiene que saber dónde están.
        let is_alone = self.open.is_empty();
        let is_film = is_alone && matches!(item.draw, Draw::Film { .. }) && !limit.is_empty();
        if is_film || self.shows(&area, item.space, item.clip) {
            let bounds = if is_alone { area.intersect(limit).unwrap_or_default() } else { area };
            self.out.kept.push(Kept { index, clip: item.clip, bounds, end: 0, area: bounds });
        }
    }

    fn begin(&mut self, index: usize, item: &Item, group: &Group) {
        let mut filtered = self.open.last().and_then(|open| open.filtered);
        if !group.layer.filters.is_empty() || group.lens.is_some() {
            let seen = match filtered {
                Some(outer) => self.within(item.space, item.clip, outer.base, outer.window),
                None => self.view.unwrap_or(EVERYTHING).intersect(&self.limits[item.clip.index()]).unwrap_or_default(),
            };
            let (reach, around) = (self.reach(item, group), filtered.and_then(|outer| outer.lens));
            let (seen, lens) = match &group.lens {
                Some(lens) => {
                    let through = self.through(item, lens);
                    let looked = looked_at(&through, &seen);
                    self.lenses.push(Glass { through, seen, around });
                    (looked, Some((self.lenses.len() - 1, reach)))
                }
                None => (seen, around.map(|(lens, so_far)| (lens, so_far + reach))),
            };
            // Si no se ve nada del grupo, tampoco de lo que lleva.
            let window = if seen.is_empty() { seen } else { seen.outset(Sides::all(reach)) };
            filtered = Some(Filtered { base: item.clip, window, lens });
        }
        self.open.push(Open { start: self.out.kept.len(), filtered });
        self.out.kept.push(Kept { index, clip: item.clip, bounds: Rect::default(), end: 0, area: Rect::default() });
    }

    /// Lo que pasa lo que hay al otro lado de una lente a las coordenadas en las que están los límites de su grupo.
    fn through(&self, item: &Item, lens: &Lens) -> Projection {
        Projection::from(&self.out.spaces[item.space.index()]).then_inner(&lens.projection)
    }

    /// Hasta dónde llegan los filtros de un grupo. Los de una lente, al otro lado de ella.
    fn reach(&self, item: &Item, group: &Group) -> f32 {
        let filters = &group.layer.filters;
        if filters.is_empty() {
            return 0.0;
        }
        reach(filters, group.lens.as_ref().map_or(&self.out.spaces[item.space.index()], |lens| &lens.inner))
    }

    /// Lo que deja ver un recorte, con todos los de fuera, de lo que va en unas coordenadas.
    fn limit(&self, clip: ClipId, space: SpaceId) -> Rect {
        let limit = self.limits[clip.index()];
        let is_outside = self.sheet.frame(self.clip(clip).space) != self.sheet.frame(space);
        // El de fuera de una lente se le aplica a lo que se ve por ella.
        if is_outside && !limit.is_empty() { EVERYTHING } else { limit }
    }

    fn end(&mut self, index: usize) {
        let Some(Open { start, .. }) = self.open.pop() else { return };
        self.join(start + 1, false);
        let item = &self.sheet.items[self.out.kept[start].index];
        let Draw::Begin(group) = &item.draw else { return };
        // Un `<filter>` puede pintar aunque no haya nada dentro, y un cristal enseña lo que tiene detrás.
        let drawn = group.layer.filters.iter().filter_map(|filter| match filter {
            Filter::Graph(graph) => Some(graph.region),
            _ => None,
        });
        let backdrop = group.backdrop.as_ref().and_then(|(_, shape)| shape.bounds());
        let space = self.out.spaces[item.space.index()];
        if let Some(lens) = &group.lens {
            let drawn = drawn.map(|r| lens.inner.apply_rect(&r)).reduce(|a, b| a.union(&b));
            let backdrop = backdrop.map(|r| space.apply_rect(&r));
            return self.end_lens(index, start, (item, group, lens), drawn, backdrop);
        }
        let own = drawn.chain(backdrop).map(|r| space.apply_rect(&r)).reduce(|a, b| a.union(&b));

        // Al grupo entero lo recorta lo mismo que al elemento que lo pide, salvo lo que no recorte a algo de lo que lleva. Los recortes de dentro van
        // antes, cada uno por su lado: un desenfoque o una sombra se salen de ellos. Con filtros importa cuáles son unos y cuáles otros, y no puede
        // depender de lo que se vea: lo ha mirado quien lo ha escrito.
        let (mut common, mut is_empty) = (item.clip, true);
        let has_filters = !group.layer.filters.is_empty();
        let mut at = start + 1;
        while let Some(kept) = self.out.kept.get(at) {
            is_empty &= self.is_mask(kept);
            if !has_filters {
                common = self.shared(common, kept.clip);
            }
            at = kept.end.max(at) + 1;
        }
        if is_empty && !group.is_mask {
            let around = Sides::all(self.reach(item, group));
            let is_seen = own.is_some_and(|own| self.shows(&own.outset(around), item.space, item.clip));
            if !is_seen {
                self.out.kept.truncate(start);
                return;
            }
        }
        let mut bounds = own.unwrap_or_default();
        let mut at = start + 1;
        while let Some(kept) = self.out.kept.get(at) {
            if !self.is_mask(kept) {
                // Los filtros de los grupos de dentro hacen que se salgan de lo que ocupan.
                let inner = &self.sheet.items[kept.index];
                let grown = match &inner.draw {
                    Draw::Begin(group) if group.lens.is_none() => self.reach(inner, group),
                    _ => 0.0,
                };
                bounds =
                    bounds.union(&self.within(inner.space, kept.clip, common, kept.bounds.outset(Sides::all(grown))));
            }
            at = kept.end.max(at) + 1;
        }
        self.close(index, start, (item, group), common, bounds);
    }

    /// Cierra una lente. Por ella se ve todo lo que lleva dentro, recortado antes por lo que haya al otro lado, y después por lo que recorta al grupo.
    /// `drawn` es lo que pintan sus filtros, al otro lado, y `backdrop`, lo que ocupa su cristal, a este.
    fn end_lens(
        &mut self,
        index: usize,
        start: usize,
        (item, group, lens): (&'a Item, &'a Group, &Lens),
        drawn: Option<Rect>,
        backdrop: Option<Rect>,
    ) {
        let (mut area, mut is_empty) = (drawn, true);
        let mut at = start + 1;
        while let Some(kept) = self.out.kept.get(at) {
            if !self.is_mask(kept) {
                is_empty = false;
                let inner = &self.sheet.items[kept.index];
                // Lo que sale de otra lente ya cuenta con sus filtros.
                let grown = match &inner.draw {
                    Draw::Begin(group) if group.lens.is_none() => self.reach(inner, group),
                    _ => 0.0,
                };
                let own = self.within(inner.space, kept.clip, item.clip, kept.bounds.outset(Sides::all(grown)));
                if !own.is_empty() {
                    area = Some(area.map_or(own, |area| area.union(&own)));
                }
            }
            at = kept.end.max(at) + 1;
        }
        let area = area.map(|area| area.outset(Sides::all(self.reach(item, group)))).unwrap_or_default();
        let seen = seen_through(&self.through(item, lens), &area);
        let bounds = [Some(seen), backdrop].into_iter().flatten().filter(|r| !r.is_empty()).reduce(|a, b| a.union(&b));
        // Lo de dentro solo está si se ve. Sin nada, lo que cuenta es si se ve lo que ocupa.
        let bounds = bounds.filter(|bounds| !is_empty || self.shows(bounds, item.space, item.clip));
        let Some(bounds) = bounds else {
            self.out.kept.truncate(start);
            return;
        };
        self.out.kept[start].area = area;
        self.close(index, start, (item, group), item.clip, bounds);
    }

    /// Junta los trozos que se ven seguidos por la misma lente. Se escriben sueltos cuando hay algo en medio, pero puede que eso no se vea, y que otra hoja
    /// no lo lleve. Son los que hay en un grupo desde `from`, sin contar los que estén dentro de otros. `is_settled` si ya se les han contado los recortes.
    fn join(&mut self, from: usize, is_settled: bool) {
        if self.sheet.tilts.is_empty() {
            return;
        }
        let own_lens = |kept: &Kept| {
            let item = &self.sheet.items[kept.index];
            let Draw::Begin(group) = &item.draw else { return None };
            group.lens.as_ref().filter(|lens| lens.is_own).map(|lens| (item, lens, &group.cuts))
        };
        // Los dos que se quitan en cada unión: el final de uno y el principio del siguiente.
        let mut seams: Vec<usize> = Vec::new();
        let (mut at, mut last): (usize, Option<usize>) = (from, None);
        while let Some(kept) = self.out.kept.get(at) {
            let end = kept.end.max(at);
            let before = last.and_then(|last| Some((last, own_lens(&self.out.kept[last])?)));
            let is_next = |(_, (item, lens, cuts)): &(usize, (&Item, &Lens, &Option<Arc<[Cut]>>))| {
                own_lens(kept).is_some_and(|(other, next, other_cuts)| {
                    (lens.frame, lens.projection, item.space, item.clip, *cuts)
                        == (next.frame, next.projection, other.space, other.clip, other_cuts)
                })
            };
            if let Some((first, (item, lens, _))) = before.filter(is_next) {
                let area = self.out.kept[first].area.union(&kept.area);
                let mut bounds = seen_through(&self.through(item, lens), &area);
                if is_settled {
                    bounds = bounds.intersect(&self.limit(item.clip, item.space)).unwrap_or_default();
                }
                seams.push(at - 1);
                let whole = &mut self.out.kept[first];
                (whole.area, whole.bounds, whole.end) = (area, bounds, end);
                self.out.kept[end].bounds = bounds;
            } else {
                last = Some(at);
            }
            at = end + 1;
        }
        if seams.is_empty() {
            return;
        }
        let (mut index, mut next) = (0, 0);
        self.out.kept.retain_mut(|kept| {
            let at = index;
            index += 1;
            if seams.get(next).is_some_and(|seam| *seam + 1 < at) {
                next += 1;
            }
            // Lo que se ha quitado antes de donde acaba.
            if kept.end > 0 {
                kept.end -= 2 * seams.partition_point(|seam| *seam < kept.end);
            }
            !seams.get(next).is_some_and(|seam| at == *seam || at == *seam + 1)
        });
    }

    /// Apunta el final de un grupo, con lo que lo recorta desde fuera y lo que ocupa.
    fn close(
        &mut self,
        index: usize,
        start: usize,
        (item, group): (&'a Item, &'a Group),
        common: ClipId,
        bounds: Rect,
    ) {
        let mut clip = common;
        if let Some(shape) = &group.clip {
            let (node, area) = (self.clip(common), shape.bounds().unwrap_or_default());
            let node =
                ClipNode { parent: common, space: item.space, shape: shape.clone(), area, depth: node.depth + 1 };
            let own = self.out.spaces[item.space.index()].apply_rect(&area);
            let limit = self.limit(common, item.space).intersect(&own).unwrap_or_default();
            clip = ClipId::of(self.limits.len());
            self.limits.push(limit);
            self.out.more.push(node);
        }
        let end = self.out.kept.len();
        let begin = &mut self.out.kept[start];
        (begin.clip, begin.bounds, begin.end) = (clip, bounds, end);
        self.out.kept.push(Kept { index, clip, bounds, end: 0, area: Rect::default() });
        if self.open.is_empty() {
            self.settle(start);
            if !self.is_seen(&self.out.kept[start].bounds) {
                self.out.kept.truncate(start);
            }
        }
    }

    fn is_mask(&self, kept: &Kept) -> bool {
        matches!(&self.sheet.items[kept.index].draw, Draw::Begin(group) if group.is_mask)
    }

    /// Los límites de un grupo suelto y de todo lo que lleva dentro, contando ya los recortes. Lo que recorta la vista puede entrar en ella al
    /// desenfocarlo.
    fn settle(&mut self, start: usize) {
        // De cada uno abierto: hasta dónde llegan los filtros por los que pasa lo de dentro, en qué parte se ve y lo que ocupa él.
        let mut groups: Vec<(f32, Rect, Rect)> = Vec::new();
        for at in start..self.out.kept.len() {
            let kept = &self.out.kept[at];
            let item = &self.sheet.items[kept.index];
            if let Draw::End = item.draw {
                let own = groups.pop().map_or(Rect::default(), |(.., bounds)| bounds);
                self.out.kept[at].bounds = own;
                continue;
            }
            let (outer, visible, _) = groups.last().copied().unwrap_or((0.0, EVERYTHING, EVERYTHING));
            let group = if let Draw::Begin(group) = &item.draw { Some(group) } else { None };
            let reach = group.map_or(0.0, |group| self.reach(item, group));
            let has_lens = group.is_some_and(|group| group.lens.is_some());
            // Lo que ocupa una lente ya cuenta con sus filtros, que están al otro lado.
            let around = if has_lens { 0.0 } else { reach };
            let grown = kept.bounds.outset(Sides::all(outer + around));
            let own = self.limit(kept.clip, item.space);
            let limit = if outer > 0.0 { visible } else { own.intersect(&visible).unwrap_or_default() };
            let mut bounds = grown.intersect(&limit).unwrap_or_default();
            if let Some(group) = group {
                if group.is_mask {
                    // Lo que la máscara no tapa se borra: afecta a todo el grupo.
                    bounds = visible;
                }
                groups.push(if has_lens { (reach, EVERYTHING, bounds) } else { (outer + around, bounds, bounds) });
            }
            self.out.kept[at].bounds = bounds;
        }
    }

    /// Lo que dejan ver de un rectángulo de la ventana los recortes que hay de uno, incluido, hasta otro que lo contiene. Es de algo que va en las
    /// coordenadas de `space`: si están detrás de una lente, los de fuera de ella no cuentan.
    fn within(&self, space: SpaceId, mut clip: ClipId, outer: ClipId, mut rect: Rect) -> Rect {
        let frame = self.sheet.frame(space);
        while clip != outer {
            let node = self.clip(clip);
            if node.depth == 0 || self.sheet.frame(node.space) != frame {
                break;
            }
            rect = self.out.spaces[node.space.index()].apply_rect(&node.area).intersect(&rect).unwrap_or_default();
            clip = node.parent;
        }
        rect
    }

    /// El recorte más interior de los que tienen en común dos.
    fn shared(&self, a: ClipId, b: ClipId) -> ClipId {
        shared(a, b, |id| self.clip(id))
    }
}

/// Lo que ocupa un rectángulo visto por una lente. Vacío si queda todo detrás de quien mira.
pub(crate) fn seen_through(projection: &Projection, rect: &Rect) -> Rect {
    projection.look(rect, &EVERYTHING).and_then(|(_, path)| path.bounds()).unwrap_or_default()
}

/// Lo que hay que mirar al otro lado de una lente para ver un rectángulo de este, con sitio para el suavizado. Vacío si por ahí no se ve nada.
pub(crate) fn looked_at(projection: &Projection, rect: &Rect) -> Rect {
    if rect.is_empty() {
        return Rect::default();
    }
    let seen = projection.look(&EVERYTHING, &rect.outset(Sides::all(1.0)));
    seen.map_or(Rect::default(), |(local, _)| local.outset(Sides::all(2.0)))
}

/// El recorte más interior de los que tienen en común dos.
pub(crate) fn shared<'c>(mut a: ClipId, mut b: ClipId, clip: impl Fn(ClipId) -> &'c ClipNode) -> ClipId {
    while a != b {
        let (one, other) = (clip(a), clip(b));
        if one.depth >= other.depth {
            a = one.parent;
        } else {
            b = other.parent;
        }
    }
    a
}
