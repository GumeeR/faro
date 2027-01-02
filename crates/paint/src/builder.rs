//! Con esto se escribe un dibujo, orden a orden.

use faro_base::hash::HashMap;
use std::cell::Cell;
use std::ops::Range;
use std::sync::Arc;

use faro_base::{Affine, Lu, Point, Rect, Sides, Size};
use faro_gfx::{Filter, Projection};
use faro_layout::{BoxId, on_pixel};

use crate::depth::{Cut, Piece};
use crate::list::{
    ClipId, ClipNode, DisplayList, Draw, EVERYTHING, Group, Item, Lens, SQUARE, Shape, SpaceId, is_clear,
};
use crate::moves::Moving;
use crate::roll::{Roll, Scroller};
use crate::sheet::{
    Area, Follow, Pegged, Poses, Sheet, Space, Step, Stick, Tilt, Track, from_pixel, looked_at, pixel, seen_through,
    shared,
};

/// Cada cuánto se cambia lo que se resta a las coordenadas de lo que hay en una caja con barra, más o menos, en píxeles de CSS. Con números de este tamaño
/// un `f32` todavía distingue milésimas de píxel.
const STRIDE: i32 = 8192;

/// Cuántas cosas se pueden mover solas en un rollo. De cada una hay que sacar una postura en cada refresco: con más, que se encargue la página.
const MAX_MOVES: usize = 1024;

/// Construye una [`DisplayList`] o un [`Roll`].
#[derive(Debug)]
pub struct Builder {
    sheet: Sheet,
    clips: Vec<ClipNode>,
    poses: Poses,
    /// Lo que se puede desplazar cada caja con barra sin que falte nada.
    margin: Size,
    /// Ver [`stride`].
    stride: i32,
    /// Por cada una de las coordenadas, cómo están ahora mismo.
    now: Vec<Now>,
    /// Por cada recorte, lo que deja ver ahora mismo o puede llegar a dejar ver.
    seen: Vec<Rect>,
    /// Lo último que se ha preguntado de [`area`](Self::area): casi todo lo que hay seguido va en las mismas coordenadas y con el mismo recorte.
    last: Cell<Option<(SpaceId, ClipId, Option<Rect>)>>,
    /// Los recortes que ya hay, para no repetirlos: cada paso del pintado vuelve a pedir los mismos.
    known: HashMap<(ClipId, SpaceId, [u32; 12]), ClipId>,
    /// Los grupos abiertos.
    open: Vec<Open>,
    /// Cuántos de ellos llevan filtros.
    filtered: u32,
}

/// Un grupo sin cerrar.
#[derive(Clone, Copy, Debug)]
struct Open {
    /// Dónde empieza.
    start: usize,
    /// Las coordenadas de la lente por la que se ve lo que lleva dentro, o las de la ventana.
    frame: SpaceId,
    /// Es una lente que nadie ha pedido: se ha abierto al llegar a algo que se ve por ella, y se cierra al llegar a algo que no.
    is_own: bool,
}

/// Cómo están unas coordenadas al escribir.
#[derive(Clone, Copy, Debug)]
struct Now {
    to_page: Affine,
    /// Lo que se puede ver de ellas moviendo las cajas con barra, sumando todas las que hay por fuera.
    play: Sides,
    /// En qué parte de la ventana, y de lo que hay alrededor, tiene que estar algo para que se pueda llegar a ver. `None` si en ninguna.
    area: Option<Rect>,
    /// Las `sticky` más interiores que las mueven dentro de la caja con barra en la que están.
    stick: Option<u32>,
}

impl Default for Builder {
    fn default() -> Builder {
        Builder::new()
    }
}

/// Un momento de lo que se está escribiendo.
pub(crate) struct Mark {
    /// Cuántas órdenes había.
    start: usize,
    /// Cuántos grupos abiertos, y dónde empezaba el último.
    depth: usize,
    group: Option<usize>,
}

/// En qué coordenadas está algo suelto o un grupo.
fn chunk_space(item: &Item) -> SpaceId {
    match &item.draw {
        Draw::Begin(group) => group.lens.as_ref().map_or(item.space, |lens| lens.frame),
        _ => item.space,
    }
}

impl Builder {
    /// Una lista vacía, para enseñarla entera.
    pub fn new() -> Builder {
        Builder::for_view(None, Size::default(), 1.0)
    }

    /// Para enseñar una parte de la ventana, con `scale` píxeles de la pantalla por cada uno de CSS. Cada caja con barra se podrá desplazar `margin` sin
    /// que falte nada.
    pub fn for_view(view: Option<Rect>, margin: Size, scale: f32) -> Builder {
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let none = ClipNode {
            parent: ClipId::default(),
            space: SpaceId::default(),
            shape: Shape::Rect(EVERYTHING),
            area: EVERYTHING,
            depth: 0,
        };
        // Lo que asoma del borde al suavizarlo.
        let area = view.map_or(EVERYTHING, |view| view.outset(Sides::all(1.0)));
        let window = Now { to_page: Affine::IDENTITY, play: Sides::default(), area: Some(area), stick: None };
        let sheet = Sheet {
            spaces: vec![Space {
                parent: SpaceId::default(),
                step: Step::Still(Affine::IDENTITY),
                frame: SpaceId::default(),
                mover: SpaceId::default(),
            }],
            clips: Arc::default(),
            items: Vec::new(),
            scrollers: Vec::new(),
            tracks: Vec::new(),
            pegs: Vec::new(),
            sticks: Vec::new(),
            follows: Vec::new(),
            tilts: Vec::new(),
            moves: Vec::new(),
            refused: Vec::new(),
            hour: 0.0,
            asked: Vec::new(),
            scale,
            view,
        };
        Builder {
            sheet,
            clips: vec![none],
            poses: Poses::new(scale),
            margin,
            stride: stride(scale),
            now: vec![window],
            seen: vec![EVERYTHING],
            last: Cell::new(None),
            known: HashMap::default(),
            open: Vec::new(),
            filtered: 0,
        }
    }

    // ------------------------------------------------------------------------------------------ coordenadas

    /// Unas coordenadas nuevas. La matriz las pasa a las de la ventana.
    pub fn space(&mut self, to_page: Affine) -> SpaceId {
        self.space_in(SpaceId::default(), to_page)
    }

    /// Unas coordenadas que cuelgan de otras. La matriz las pasa a esas.
    pub fn space_in(&mut self, parent: SpaceId, own: Affine) -> SpaceId {
        let Now { play, area, .. } = self.now[parent.index()];
        self.add_space(parent, Step::Still(own), play, area)
    }

    /// Unas coordenadas que se ven inclinadas desde otras. Todo lo que se añada en ellas, o en las que cuelguen de ellas, se dibuja de frente y se inclina
    /// entero. `size` es lo que mide la caja que se inclina, y `clip`, lo que la recorta desde fuera.
    pub(crate) fn tilted(&mut self, parent: SpaceId, projection: Projection, size: Size, clip: ClipId) -> SpaceId {
        let to_frame = Projection::from(&self.to_page(parent)).then_inner(&projection);
        let area = self.area(parent, clip).map(|area| looked_at(&to_frame, &area)).filter(|area| !area.is_empty());
        self.sheet.tilts.push(Tilt { projection, size, clip });
        self.add_space(parent, Step::Lens(self.sheet.tilts.len() as u32 - 1), Sides::default(), area)
    }

    /// La hora a la que se escribe, en el reloj de la página.
    pub(crate) fn set_hour(&mut self, hour: f64) {
        self.sheet.hour = hour;
    }

    /// Apunta algo que se mueve solo y devuelve su puesto. `None` si ya hay demasiadas cosas así.
    pub(crate) fn add_move(&mut self, moving: Moving) -> Option<u32> {
        if self.sheet.moves.len() >= MAX_MOVES {
            return None;
        }
        // Lo que se ve se decide como si no se hubiera movido, para que salga lo mismo a cualquier hora.
        self.poses.add_move(Some(moving.rest()));
        self.sheet.moves.push(moving);
        Some(self.sheet.moves.len() as u32 - 1)
    }

    /// Las coordenadas de algo que se mueve solo, colgadas de otras.
    pub(crate) fn moved(&mut self, parent: SpaceId, index: u32) -> SpaceId {
        let Now { to_page, play, .. } = self.now[parent.index()];
        let moving = &self.sheet.moves[index as usize];
        let area = self.area(parent, moving.clip).map(|area| moving.sources(&to_page, &area));
        self.add_space(parent, Step::Move(index), play, area)
    }

    /// Apunta una caja que se podría mover sola y no puede por lo que tiene alrededor.
    pub(crate) fn refuse(&mut self, id: BoxId) {
        self.sheet.refused.push(id);
    }

    fn add_space(&mut self, parent: SpaceId, step: Step, play: Sides, area: Option<Rect>) -> SpaceId {
        let around = &self.now[parent.index()];
        let id = SpaceId::of(self.sheet.spaces.len());
        let is_lens = matches!(step, Step::Lens(_));
        let space = Space {
            parent,
            step,
            frame: if is_lens { id } else { self.sheet.frame(parent) },
            mover: if matches!(step, Step::Move(_)) { id } else { self.sheet.mover(parent) },
        };
        let stick = match step {
            Step::Still(_) | Step::Lens(_) | Step::Follow(_) => around.stick,
            // Lo que se pega dentro de algo que se mueve solo cuenta desde ahí.
            Step::Scroll(_) => None,
            Step::Move(_) => around.stick,
            Step::Stick(stick) => Some(stick),
        };
        let own = self.poses.step(&space);
        let to_page = if is_lens { own } else { around.to_page.then_inner(&own) };
        self.now.push(Now { to_page, play, area, stick });
        self.sheet.spaces.push(space);
        id
    }

    /// Lo que pasa unas coordenadas a las de la ventana, tal como está ahora todo. Si se ven por una lente, a las del otro lado de ella.
    pub fn to_page(&self, space: SpaceId) -> Affine {
        self.now[space.index()].to_page
    }

    /// Añade una caja con barra, o la ventana, y devuelve su puesto. `port` es lo que la recorta a ella junto con lo que recorta ella, y `outer`, las
    /// coordenadas en las que está. Si no es libre, lo que lleva dentro se tiene que escribir donde ella lo deja.
    pub fn scroller(&mut self, scroller: Scroller, outer: SpaceId, port: ClipId) -> usize {
        let (stride, scale) = (self.stride, self.sheet.scale);
        // Hacia el cero: lo que apenas se ha movido, a un lado o al otro, tiene las mismas coordenadas.
        let anchor = |v: Lu| pixel(Lu::px((v.raw() / Lu::SCALE) / stride * stride), scale);
        let anchor = [anchor(scroller.offset.x), anchor(scroller.offset.y)];
        let track = Track { anchor, content: outer, ports: vec![port] };
        self.poses.add_track(&track, scroller.offset);
        self.sheet.tracks.push(track);
        self.sheet.scrollers.push(scroller);
        self.sheet.scrollers.len() - 1
    }

    /// Lo que hay que restar al sitio de lo que lleva dentro una caja con barra para pasarlo a las coordenadas de [`content`](Self::content).
    pub fn anchor(&self, scroller: usize) -> Point<Lu> {
        let [x, y] = self.sheet.tracks[scroller].anchor;
        Point::new(from_pixel(x, self.sheet.scale), from_pixel(y, self.sheet.scale))
    }

    /// Las coordenadas de lo que lleva dentro una caja con barra que está en las de `outer` y lo recorta con `port`.
    pub fn content(&mut self, scroller: usize, outer: SpaceId, port: ClipId) -> SpaceId {
        let Scroller { offset, min, max, is_free, .. } = self.sheet.scrollers[scroller];
        // Lo que queda por debajo se ve al bajar, y lo de encima, al subir.
        let left = |room: Lu, margin: f32| if is_free { room.to_f32().min(margin).max(0.0) } else { 0.0 };
        let own = Sides::new(
            left(offset.y - min.y, self.margin.height),
            left(max.x - offset.x, self.margin.width),
            left(max.y - offset.y, self.margin.height),
            left(offset.x - min.x, self.margin.width),
        );
        let around = self.now[outer.index()];
        let own = turned(own, &around.to_page);
        let area = self.area(outer, port).map(|area| area.outset(own));
        let space = self.add_space(outer, Step::Scroll(scroller as u32), around.play + own, area);
        self.sheet.tracks[scroller].content = space;
        space
    }

    pub(crate) fn ask(&mut self, area: Area) {
        self.sheet.asked.push(area);
    }

    /// Apunta otro sitio en el que se ve lo que lleva dentro una caja con barra.
    pub(crate) fn add_port(&mut self, scroller: usize, port: ClipId) {
        let ports = &mut self.sheet.tracks[scroller].ports;
        if !ports.contains(&port) {
            ports.push(port);
        }
    }

    /// Una caja con barra que ya no se puede mover sola: algo de lo que lleva dentro cambia de otra manera.
    pub(crate) fn hold(&mut self, scroller: usize) {
        self.sheet.scrollers[scroller].is_free = false;
    }

    pub(crate) fn is_free(&self, scroller: usize) -> bool {
        self.sheet.scrollers[scroller].is_free
    }

    /// Añade una caja `sticky` y devuelve su puesto.
    pub(crate) fn peg(&mut self, pegged: Pegged) -> u32 {
        self.poses.add_peg(&pegged);
        self.sheet.pegs.push(pegged);
        self.sheet.pegs.len() as u32 - 1
    }

    /// La caja con barra que mueve a una `sticky`.
    pub(crate) fn scroller_of(&self, peg: u32) -> usize {
        self.sheet.pegs[peg as usize].scroller as usize
    }

    /// Lo que hay que sumar al sitio de lo que se mueve con unas cajas `sticky` para escribirlo donde está ahora, sin contar los píxeles enteros que pone
    /// [`stick`](Self::stick).
    pub(crate) fn stuck(&self, pegs: &[u32]) -> Point<Lu> {
        self.poses.rest(pegs)
    }

    /// Las coordenadas de lo que se mueve con unas cajas `sticky`, colgadas de otras. `area` es lo que ocupa después de sumarle [`stuck`](Self::stuck).
    pub(crate) fn stick(&mut self, parent: SpaceId, pegs: Vec<u32>, area: Rect<Lu>) -> SpaceId {
        let around = self.now[parent.index()];
        let already = around.stick.map_or(Point::default(), |around| self.sheet.sticks[around as usize].at);
        let stick = Stick { at: already + self.poses.rest(&pegs), pegs, around: around.stick, area };
        // Se mueve al revés que lo que tiene alrededor, y como mucho lo mismo: en la ventana no puede llegar más lejos que lo demás.
        let mut own = Sides::default();
        for peg in &stick.pegs {
            let content = self.sheet.tracks[self.scroller_of(*peg)].content;
            let outer = self.sheet.spaces[content.index()].parent;
            let (all, outer) = (self.now[content.index()].play, self.now[outer.index()].play);
            let own_side = |all: f32, outer: f32, so_far: f32| (all - outer).max(so_far);
            own = Sides::new(
                own_side(all.bottom, outer.bottom, own.top),
                own_side(all.left, outer.left, own.right),
                own_side(all.top, outer.top, own.bottom),
                own_side(all.right, outer.right, own.left),
            );
        }
        self.poses.add_stick(&stick);
        self.sheet.sticks.push(stick);
        self.add_space(parent, Step::Stick(self.sheet.sticks.len() as u32 - 1), around.play + own, around.area)
    }

    /// Lo que lleva una caja anclada, que está en `parent` y se mueve con su ancla: sus coordenadas, y lo que hay que sumar a su sitio para pasarlo a ellas.
    /// A su ancla la mueven esas cajas con barra y esas `sticky`, y a la caja no.
    pub(crate) fn follow(
        &mut self,
        parent: SpaceId,
        axes: [bool; 2],
        scrollers: Vec<u32>,
        pegs: Vec<u32>,
    ) -> (SpaceId, Point<Lu>) {
        let scale = self.sheet.scale;
        let rest = self.poses.rest(&pegs);
        let mut moved = self.poses.way(&pegs).0.sum(scale) - rest;
        let around = self.now[parent.index()];
        // Al desplazar, asoma lo mismo que de lo que rodea a su ancla. Con las `sticky`, al revés.
        let mut own = Sides::default();
        for (index, is_back) in
            scrollers.iter().map(|i| (*i as usize, false)).chain(pegs.iter().map(|peg| (self.scroller_of(*peg), true)))
        {
            let content = self.sheet.tracks[index].content;
            let outer = self.sheet.spaces[content.index()].parent;
            let (all, outer) = (self.now[content.index()].play, self.now[outer.index()].play);
            let [top, right, bottom, left] =
                [all.top - outer.top, all.right - outer.right, all.bottom - outer.bottom, all.left - outer.left]
                    .map(|side| side.max(0.0));
            let side = Sides::new(top, right, bottom, left);
            own = own + if is_back { Sides::new(bottom, left, top, right) } else { side };
            if !is_back {
                let offset = on_pixel(self.sheet.scrollers[index].offset, scale);
                moved = moved + self.anchor(index) - offset;
            }
        }
        let keep = |is_moved: bool, by: Lu| if is_moved { -by } else { Lu::ZERO };
        let by = Point::new(keep(axes[0], moved.x), keep(axes[1], moved.y));
        let follow = Follow { axes, scrollers, pegs, rest };
        self.poses.add_follow(&follow, &self.sheet.tracks);
        self.sheet.follows.push(follow);
        let area = around.area.map(|area| area.outset(own));
        let space = self.add_space(parent, Step::Follow(self.sheet.follows.len() as u32 - 1), around.play + own, area);
        (space, by)
    }

    // ------------------------------------------------------------------------------------------ lo que se ve

    /// En qué parte de la ventana, y de lo que hay alrededor, tiene que estar ahora algo que va en unas coordenadas y lleva un recorte para que se pueda
    /// llegar a ver. `None` si en ninguna.
    pub(crate) fn area(&self, space: SpaceId, clip: ClipId) -> Option<Rect> {
        if let Some((.., area)) = self.last.get().filter(|(s, c, _)| (*s, *c) == (space, clip)) {
            return area;
        }
        let limit = self.loose(clip, space);
        let area = self.now[space.index()].area.and_then(|area| area.intersect(&limit));
        self.last.set(Some((space, clip, area)));
        area
    }

    /// Lo que deja ver un recorte de lo que va en otras coordenadas, que se pueden mover respecto a él.
    fn loose(&self, clip: ClipId, space: SpaceId) -> Rect {
        let (seen, outer) = (self.seen[clip.index()], self.clips[clip.index()].space);
        if outer == space || seen.is_empty() {
            return seen;
        }
        if self.sheet.frame(outer) != self.sheet.frame(space) || self.sheet.mover(outer) != self.sheet.mover(space) {
            // Está fuera de la lente por la que se ven esas, o de algo que se mueve solo: ya se ha contado con él para saber qué se ve de ellas.
            return EVERYTHING;
        }
        let (all, outer) = (self.now[space.index()].play, self.now[outer.index()].play);
        let own = |all: f32, outer: f32| (all - outer).max(0.0);
        seen.outset(Sides::new(
            own(all.top, outer.top),
            own(all.right, outer.right),
            own(all.bottom, outer.bottom),
            own(all.left, outer.left),
        ))
    }

    /// Un recorte más, por dentro de otro.
    pub fn clip(&mut self, parent: ClipId, space: SpaceId, shape: Shape) -> ClipId {
        let mut key = [0; 12];
        let known = match &shape {
            Shape::Rect(r) => Some((r, &SQUARE)),
            Shape::Rounded(r, radii) => Some((r, radii)),
            Shape::Path(..) => None,
        };
        if let Some((r, radii)) = known {
            let values = [r.x, r.y, r.width, r.height].into_iter().chain(radii.iter().flat_map(|r| [r.0, r.1]));
            key.iter_mut().zip(values).for_each(|(slot, v)| *slot = v.to_bits());
            if let Some(found) = self.known.get(&(parent, space, key)) {
                return *found;
            }
        }
        let area = shape.bounds().unwrap_or_default();
        let own = self.to_page(space).apply_rect(&area);
        self.seen.push(self.loose(parent, space).intersect(&own).unwrap_or_default());
        let depth = self.clips[parent.index()].depth + 1;
        let id = ClipId::of(self.clips.len());
        if known.is_some() {
            self.known.insert((parent, space, key), id);
        }
        self.clips.push(ClipNode { parent, space, shape, area, depth });
        id
    }

    /// Verdadero si un recorte no deja ver nada, y tampoco lo va a dejar ver al mover algo.
    pub fn is_hidden(&self, clip: ClipId) -> bool {
        self.seen[clip.index()].is_empty()
    }

    // ------------------------------------------------------------------------------------------ órdenes

    /// Añade una orden.
    pub fn add(&mut self, space: SpaceId, clip: ClipId, draw: Draw) {
        let Some(bounds) = draw.bounds() else { return };
        // Un filtro puede sacar lo que hay dentro de un recorte que no se ve.
        let is_hidden = self.filtered == 0 && self.is_hidden(clip);
        if bounds.width >= 0.0 && bounds.height >= 0.0 && !is_hidden {
            self.look_from(self.sheet.frame(space));
            self.sheet.items.push(Item { space, clip, bounds, draw });
        }
    }

    /// Abre un grupo. Todo lo que se añada hasta [`end`](Self::end) se pinta de una vez. `outer` es lo que recorta al elemento que lo pide.
    pub fn begin(&mut self, space: SpaceId, outer: ClipId, group: Group) {
        let frame = self.sheet.frame(space);
        self.look_from(frame);
        self.open(space, outer, group, frame, false);
    }

    /// Verdadero si unas coordenadas se ven por alguna lente.
    pub(crate) fn is_behind_glass(&self, space: SpaceId) -> bool {
        self.sheet.frame(space) != SpaceId::default()
    }

    /// Verdadero si unas coordenadas son las del otro lado de una lente, y no otras que cuelgan de ellas.
    pub(crate) fn is_tilted(&self, space: SpaceId) -> bool {
        space.index() > 0 && self.sheet.frame(space) == space
    }

    /// Abre el grupo de un elemento que se ve inclinado, con todo lo que lleva. El grupo y la lente son la misma cosa: los filtros se le aplican de frente,
    /// y lo demás, que depende de lo que hay debajo, ya inclinado.
    pub(crate) fn begin_tilted(&mut self, space: SpaceId, outer: ClipId, mut group: Group) {
        let frame = self.sheet.frame(space);
        let Step::Lens(tilt) = self.sheet.spaces[frame.index()].step else { return self.begin(space, outer, group) };
        self.look_from(self.sheet.frame(self.sheet.spaces[frame.index()].parent));
        let Tilt { projection, size, clip } = self.sheet.tilts[tilt as usize];
        let inner = self.to_page(space);
        let through = projection.then_inner(&Projection::from(&inner));
        let tilted = |shape: &Shape| {
            let (path, rule) = shape.to_path();
            let path = through.apply_path(&path).or_else(|| {
                // Algo de la figura no se puede proyectar: vale el rectángulo en el que está, sin lo que queda detrás.
                Some(through.look(&path.bounds()?, &EVERYTHING)?.1)
            });
            Shape::Path(Arc::new(path.unwrap_or_default()), rule)
        };
        group.clip = group.clip.as_ref().map(tilted);
        group.backdrop = group.backdrop.map(|(filters, shape)| (filters, tilted(&shape)));
        group.lens = Some(Lens { projection, size, frame, inner, area: Rect::default(), is_own: false });
        self.open(self.sheet.spaces[frame.index()].parent, clip, group, frame, false);
    }

    fn open(&mut self, space: SpaceId, clip: ClipId, group: Group, frame: SpaceId, is_own: bool) {
        self.open.push(Open { start: self.sheet.items.len(), frame, is_own });
        self.filtered += u32::from(!group.layer.filters.is_empty());
        let draw = Draw::Begin(Box::new(group));
        self.sheet.items.push(Item { space, clip, bounds: Rect::default(), draw });
    }

    /// Las coordenadas de la lente por la que se ve lo que se añada ahora.
    fn frame(&self) -> SpaceId {
        self.open.last().map_or(SpaceId::default(), |open| open.frame)
    }

    /// Se pone al otro lado de una lente, dentro del grupo que haya abierto: cierra las que sobran y abre las que faltan.
    fn look_from(&mut self, frame: SpaceId) {
        if self.frame() == frame {
            return;
        }
        let way = self.way_to(frame);
        while self.open.last().is_some_and(|open| open.is_own && !way.contains(&open.frame)) {
            self.close();
        }
        let known = self.frame();
        let Some(missing) = way.iter().position(|frame| *frame == known) else { return self.look_across(&way) };
        for frame in way[..missing].iter().rev() {
            let Step::Lens(tilt) = self.sheet.spaces[frame.index()].step else { continue };
            let Tilt { projection, size, clip } = self.sheet.tilts[tilt as usize];
            self.open_lens(self.sheet.spaces[frame.index()].parent, clip, (projection, size), *frame);
        }
    }

    /// Las lentes que hay que atravesar para llegar a una, contando con ella, de dentro afuera y acabando en la ventana.
    fn way_to(&self, frame: SpaceId) -> Vec<SpaceId> {
        let outer =
            |frame: &SpaceId| (frame.index() > 0).then(|| self.sheet.frame(self.sheet.spaces[frame.index()].parent));
        std::iter::successors(Some(frame), outer).collect()
    }

    /// Lo mismo cuando hay abierto un grupo al otro lado de una lente y lo siguiente no se ve por ella, aunque sea parte de él: algo colocado respecto a
    /// una caja de más afuera. Se dibuja como se ve desde ahí.
    fn look_across(&mut self, way: &[SpaceId]) {
        let (known, frame) = (self.frame(), way[0]);
        let around = self.way_to(known);
        let common = way.iter().copied().find(|frame| around.contains(frame)).unwrap_or_default();
        let from = |way: &[SpaceId]| {
            let steps = way.iter().take_while(|frame| **frame != common).filter_map(|frame| {
                let Space { parent, step: Step::Lens(tilt), .. } = self.sheet.spaces[frame.index()] else {
                    return None;
                };
                let outer = Projection::from(&self.to_page(parent));
                Some(outer.then_inner(&self.sheet.tilts[tilt as usize].projection))
            });
            steps.fold(Projection::from(&Affine::IDENTITY), |inner, step| step.then_inner(&inner))
        };
        if let Some(back) = from(&around).invert() {
            let projection = back.then_inner(&from(way));
            let size = match self.sheet.spaces[frame.index()].step {
                Step::Lens(tilt) => self.sheet.tilts[tilt as usize].size,
                _ => Size::default(),
            };
            self.open_lens(known, ClipId::default(), (projection, size), frame);
        }
    }

    fn open_lens(&mut self, space: SpaceId, clip: ClipId, (projection, size): (Projection, Size), frame: SpaceId) {
        let lens = Lens { projection, size, frame, inner: Affine::IDENTITY, area: Rect::default(), is_own: true };
        self.open(space, clip, Group { lens: Some(lens), ..Group::default() }, frame, true);
    }

    /// Empieza algo que luego se va a [`ordenar`](Self::arrange), y que parte de unas coordenadas.
    pub(crate) fn mark(&mut self, base: SpaceId) -> Mark {
        self.look_from(self.sheet.frame(base));
        Mark { start: self.sheet.items.len(), depth: self.open.len(), group: self.open.last().map(|open| open.start) }
    }

    /// Las coordenadas de cada cosa que se ha añadido desde una marca, sin contar lo que va dentro de un grupo. De lo que se ve inclinado, las de su lente.
    pub(crate) fn since(&mut self, mark: &Mark) -> Vec<SpaceId> {
        while self.open.len() > mark.depth && self.open.last().is_some_and(|open| open.is_own) {
            self.close();
        }
        self.chunks(mark).iter().map(|chunk| chunk_space(&self.sheet.items[chunk.start])).collect()
    }

    /// Lo que hay desde una marca: cada orden suelta y cada grupo entero. Nada si se ha cerrado algo de lo que había abierto al ponerla.
    fn chunks(&self, mark: &Mark) -> Vec<Range<usize>> {
        let is_whole = self.open.len() == mark.depth && self.open.last().map(|open| open.start) == mark.group;
        let (mut out, mut depth, mut start) = (Vec::new(), 0, mark.start);
        for (at, item) in self.sheet.items.iter().enumerate().skip(mark.start).filter(|_| is_whole) {
            match item.draw {
                Draw::Begin(_) => depth += 1,
                Draw::End => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                out.push(start..at + 1);
                start = at + 1;
            }
        }
        out
    }

    /// Ordena lo que se ha añadido desde una marca. `owners` dice de qué plano es cada cosa de las que da [`since`](Self::since), y `pieces`, cómo van los
    /// planos. Lo que no esté en ninguno no se ve.
    pub(crate) fn arrange(&mut self, mark: &Mark, base: SpaceId, pieces: &[Piece], owners: &[usize]) {
        let chunks = self.chunks(mark);
        let old = self.sheet.items.split_off(mark.start);
        let count = owners.iter().max().map_or(0, |most| most + 1);
        let mut flats: Vec<Vec<usize>> = vec![Vec::new(); count];
        for (at, owner) in owners.iter().enumerate() {
            flats[*owner].push(at);
        }
        let chunk = |at: usize| &old[chunks[at].start - mark.start..chunks[at].end - mark.start];
        let items = &mut self.sheet.items;
        for level in pieces.chunk_by(|a, b| a.level == b.level) {
            // Lo de un mismo plano, aunque sea de varias cajas, va por el orden del documento.
            let inside = level
                .iter()
                .flat_map(|piece| flats.get(piece.flat).into_iter().flatten().map(move |at| (*at, &piece.cuts)));
            let mut inside: Vec<(usize, &Option<Arc<[Cut]>>)> = inside.collect();
            inside.sort_by_key(|(at, _)| *at);
            for (at, cuts) in inside {
                let start = items.len();
                let Some(cuts) = cuts else {
                    items.extend_from_slice(chunk(at));
                    continue;
                };
                // Lo que se ve por una lente se corta al ponerlo, si la recta está en sus coordenadas. Lo demás necesita un grupo.
                if let [Item { draw: Draw::Begin(group), space, .. }, ..] = chunk(at)
                    && *space == base
                    && group.lens.is_some()
                    && group.cuts.is_none()
                {
                    items.extend_from_slice(chunk(at));
                    if let Draw::Begin(group) = &mut items[start].draw {
                        group.cuts = Some(cuts.clone());
                    }
                    continue;
                }
                let edge = |draw: Draw| Item { space: base, clip: ClipId::default(), bounds: Rect::default(), draw };
                items.push(edge(Draw::Begin(Box::new(Group { cuts: Some(cuts.clone()), ..Group::default() }))));
                items.extend_from_slice(chunk(at));
                items.push(edge(Draw::End));
            }
        }
    }

    /// Lo que ocupa un rectángulo de unas coordenadas en otras en las que están. `None` si no lo están, o si en las otras no cabe nada.
    pub(crate) fn lifted(&self, mut from: SpaceId, to: SpaceId, rect: &Rect) -> Option<Rect> {
        if from == to {
            return Some(*rect);
        }
        let frame = self.sheet.frame(to);
        let mut rect = self.to_page(from).apply_rect(rect);
        while self.sheet.frame(from) != frame {
            let lens = &self.sheet.spaces[self.sheet.frame(from).index()];
            let Step::Lens(tilt) = lens.step else { return None };
            let outer = Projection::from(&self.to_page(lens.parent));
            rect = seen_through(&outer.then_inner(&self.sheet.tilts[tilt as usize].projection), &rect);
            from = lens.parent;
        }
        Some(self.to_page(to).invert()?.apply_rect(&rect))
    }

    /// Cierra el último grupo. Si no tiene nada dentro, desaparece.
    pub fn end(&mut self) {
        while self.open.last().is_some_and(|open| open.is_own) {
            self.close();
        }
        self.close();
    }

    fn close(&mut self) {
        let Some(Open { start, .. }) = self.open.pop() else { return };
        let items = &mut self.sheet.items;
        let Draw::Begin(group) = &items[start].draw else { return };
        let has_filters = !group.layer.filters.is_empty();
        self.filtered -= u32::from(has_filters);
        // Un `<filter>` puede pintar aunque no haya nada dentro.
        let paints = group.layer.filters.iter().any(|filter| matches!(filter, Filter::Graph(_)));
        let is_empty = items.len() == start + 1 && group.backdrop.is_none() && !paints;
        // Lo que cambia solo puede dejar de serlo.
        let is_clear = group.fade.is_none() && is_clear(group.layer.opacity, group);
        if (is_empty || is_clear) && !group.is_mask {
            items.truncate(start);
            return;
        }
        let space = items[start].space;
        if has_filters && group.lens.is_none() {
            // Lo que recorta a todo lo que lleva: ver `Laying::end`.
            let inside = items[start + 1..].iter().filter(|item| !matches!(item.draw, Draw::End));
            let clips = &self.clips;
            items[start].clip = inside.fold(items[start].clip, |a, item| shared(a, item.clip, |id| &clips[id.index()]));
        }
        let clip = items[start].clip;
        items.push(Item { space, clip, bounds: Rect::default(), draw: Draw::End });
    }

    /// Lo escrito.
    pub(crate) fn sheet(mut self) -> Sheet {
        while !self.open.is_empty() {
            self.close();
        }
        self.sheet.clips = Arc::new(self.clips);
        self.sheet.settle_moves();
        self.sheet
    }

    /// La lista terminada, con todo donde está ahora.
    pub fn finish(self) -> DisplayList {
        self.sheet().into_list()
    }

    /// El rollo terminado.
    pub fn roll(self) -> Roll {
        Roll::written(self.sheet())
    }
}

/// Lo más parecido a [`STRIDE`] que es un número entero de píxeles de la pantalla: los bordes tienen que caer en los mismos se reste lo que se reste.
fn stride(scale: f32) -> i32 {
    let error = |stride: i32| {
        let pixels = f64::from(stride) * f64::from(scale);
        (pixels - pixels.round()).abs()
    };
    let mut best = STRIDE;
    for stride in (STRIDE - 400..STRIDE).rev() {
        if error(best) < 1e-3 {
            break;
        }
        if error(stride) < error(best) {
            best = stride;
        }
    }
    best
}

/// Lo que se puede mover algo por cada lado, visto desde fuera de unas coordenadas.
fn turned(sides: Sides, to_page: &Affine) -> Sides {
    if to_page.b == 0.0 && to_page.c == 0.0 && to_page.a == 1.0 && to_page.d == 1.0 {
        return sides;
    }
    let linear = Affine { e: 0.0, f: 0.0, ..*to_page };
    let r = linear.apply_rect(&Rect::from_edges(-sides.left, -sides.top, sides.right, sides.bottom));
    Sides::new(-r.y, r.right(), r.bottom(), -r.x)
}
