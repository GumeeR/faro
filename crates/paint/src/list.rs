//! La lista de dibujo: qué hay que pintar, en orden y sin nada que dependa ya de la página.
//!
//! Los elementos no van anidados según lo que los recorta o los transforma. Cada uno dice en qué coordenadas está y qué lo recorta, porque en
//! CSS lo que se pinta seguido no siempre tiene los mismos recortes: un descendiente `position: fixed` se pinta con el resto de su contexto de
//! apilamiento, pero se escapa de las cajas con barra que hay por medio. Solo se anidan los grupos, que sí se pintan de una vez.

use faro_base::hash::HashMap;
use std::any::Any;
use std::fmt;
use std::sync::{Arc, OnceLock};

use faro_base::{Affine, Color, FillRule, Path, Point, Rect, Sides, Size};
use faro_font::{Font, GlyphId};
use faro_gfx::{BlendMode, BoxShadow, Canvas, Filter, Gradient, Layer, Sampling, Stroke, Surface};
use faro_layout::NaturalSize;

/// Radios de las esquinas de un rectángulo: arriba a la izquierda y sigue como las agujas del reloj, cada uno `(horizontal, vertical)`.
pub type Radii = [(f32, f32); 4];

/// Esquinas rectas.
pub(crate) const SQUARE: Radii = [(0.0, 0.0); 4];

/// Algo más grande que cualquier página, que todavía se puede sumar sin perder los píxeles.
pub(crate) const FAR: f32 = 4_000_000.0;

/// Unas coordenadas de la lista. Las primeras son las de la página.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct SpaceId(u32);

impl SpaceId {
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// Un recorte de la lista, con todos los que hay por fuera de él. El primero no recorta nada.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ClipId(u32);

/// Una figura.
#[derive(Clone, PartialEq, Debug)]
pub enum Shape {
    /// Rectángulo.
    Rect(Rect),
    /// Rectángulo de esquinas redondeadas.
    Rounded(Rect, Radii),
    /// Cualquier otra.
    Path(Arc<Path>, FillRule),
}

impl Shape {
    /// Un rectángulo con esas esquinas, que pueden ser todas rectas.
    pub fn rounded(rect: Rect, radii: Radii) -> Shape {
        if radii.iter().all(|r| r.0 <= 0.0 || r.1 <= 0.0) { Shape::Rect(rect) } else { Shape::Rounded(rect, radii) }
    }

    /// Lo que hay entre dos rectángulos redondeados, uno dentro del otro.
    pub fn ring(outer: Rect, outer_radii: Radii, inner: Rect, inner_radii: Radii) -> Shape {
        let mut path = Path::elliptical_rect(outer, outer_radii);
        if inner.width > 0.0 && inner.height > 0.0 {
            path.extend(&Path::elliptical_rect(inner, inner_radii));
        }
        Shape::Path(Arc::new(path), FillRule::EvenOdd)
    }

    fn bounds(&self) -> Option<Rect> {
        match self {
            Shape::Rect(r) | Shape::Rounded(r, _) => Some(*r),
            Shape::Path(path, _) => path.bounds(),
        }
    }

    /// La misma figura como trazado.
    pub fn to_path(&self) -> (Path, FillRule) {
        match self {
            Shape::Rect(r) => (Path::rect(*r), FillRule::NonZero),
            Shape::Rounded(r, radii) => (Path::elliptical_rect(*r, *radii), FillRule::NonZero),
            Shape::Path(path, rule) => ((**path).clone(), *rule),
        }
    }
}

/// Con qué se rellena una figura.
#[derive(Clone, Debug)]
pub enum Paint {
    /// Un color.
    Color(Color),
    /// Un degradado, en las coordenadas de la figura.
    Gradient(Arc<Gradient>),
    /// Un dibujo repetido.
    Tiles(Arc<Tiles>),
}

/// Un dibujo que se repite como los azulejos de una pared.
#[derive(Debug)]
pub struct Tiles {
    /// Lo que se repite.
    pub picture: Picture,
    /// Lo que mide cada copia.
    pub size: Size,
    /// Lo que hay del principio de una al de la siguiente.
    pub step: Size,
    /// La esquina de una cualquiera.
    pub origin: Point,
    /// Cómo se amplían y se reducen los píxeles.
    pub sampling: Sampling,
    /// Una copia ya dibujada, con la escala a la que se hizo.
    pub(crate) drawn: OnceLock<(Size, Option<Surface>)>,
}

/// Un contenido con medidas: una imagen, un degradado, un dibujo.
#[derive(Clone)]
pub enum Picture {
    /// Píxeles.
    Bitmap(Arc<Surface>),
    /// Un degradado que llena todo el sitio.
    Gradient(Arc<Gradient>),
    /// Un dibujo que se adapta al tamaño que se le pida.
    Drawing(Arc<dyn Drawing>),
    /// Un fotograma de un vídeo.
    Film(Arc<dyn Film>),
    /// Otra página ya dibujada.
    Page {
        /// Cómo se ve.
        image: Arc<Surface>,
        /// Los vídeos que ha dejado fuera, con el sitio de cada uno contando como si la página midiera 1 × 1. Van debajo de sus huecos.
        films: Arc<[(Arc<dyn Film>, Rect)]>,
    },
}

/// Un fotograma de un vídeo.
///
/// Sus píxeles pueden estar en la memoria del chip que lo ha descodificado. Si el sistema puede ponerlo él mismo en la ventana, no hace falta traerlos:
/// se deja un hueco en la página y se pone debajo. Ver [`DisplayList::float`].
pub trait Film: Send + Sync {
    /// Lo que mide, en píxeles.
    fn size(&self) -> (u32, u32);

    /// Sus píxeles. La primera vez puede tardar.
    fn bitmap(&self) -> Option<Arc<Surface>>;

    /// El sistema lo puede poner debajo de la página.
    fn can_float(&self) -> bool;

    /// Para que lo reconozca quien lo ha hecho.
    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync>;
}

impl fmt::Debug for dyn Film {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (width, height) = self.size();
        write!(f, "Film({width}×{height})")
    }
}

/// Un dibujo a escala: un SVG.
pub trait Drawing: Send + Sync {
    /// Se dibuja en un rectángulo de ese tamaño con la esquina en el origen.
    fn draw(&self, canvas: &mut Canvas<'_>, size: Size);

    /// Dos dibujos con la misma clave son el mismo: sirve para no repetirlo. Es la dirección de algo que el dibujo tiene cogido. `None` si no se sabe.
    fn key(&self) -> Option<usize> {
        None
    }

    /// Lo que mide por sí mismo.
    fn natural_size(&self) -> NaturalSize {
        NaturalSize::default()
    }
}

impl fmt::Debug for dyn Drawing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Drawing")
    }
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Picture::Bitmap(image) => write!(f, "Bitmap({}×{})", image.width(), image.height()),
            Picture::Gradient(gradient) => gradient.fmt(f),
            Picture::Drawing(drawing) => drawing.fmt(f),
            Picture::Film(film) => film.fmt(f),
            Picture::Page { image, films } => {
                write!(f, "Page({}×{}, {} vídeos)", image.width(), image.height(), films.len())
            }
        }
    }
}

/// Las letras de un trozo de texto, todas de la misma fuente.
#[derive(Clone)]
pub struct Text {
    /// La fuente.
    pub font: Arc<Font>,
    /// Cada letra con el punto donde se apoya el lápiz.
    pub glyphs: Arc<[(GlyphId, Point)]>,
    /// Su color.
    pub color: Color,
    /// Con el suavizado de macOS, que las engorda un poco.
    pub is_smooth: bool,
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Text({} de {} px, {:?})", self.glyphs.len(), self.font.size(), self.color)
    }
}

/// Lo que se pinta de una vez: se dibuja aparte y se combina con lo de debajo al terminar.
#[derive(Clone, Debug, Default)]
pub struct Group {
    /// Filtros, opacidad y mezcla, que se aplican en ese orden.
    pub layer: Layer,
    /// Lo que se ve del resultado, ya con los filtros.
    pub clip: Option<Shape>,
    /// `backdrop-filter`: los filtros que se aplican a lo que ya hay debajo, y en qué zona se ve.
    pub backdrop: Option<(Arc<[Filter]>, Shape)>,
    /// Es la máscara de lo que ya hay en el grupo de fuera: aunque no dibuje nada, lo borra.
    pub is_mask: bool,
    /// Dónde está su [`Draw::End`].
    pub(crate) end: usize,
}

/// Una orden de dibujo.
#[derive(Clone, Debug)]
pub enum Draw {
    /// Rellena una figura.
    Fill(Shape, Paint),
    /// Dibuja una línea.
    Stroke(Arc<Path>, Stroke, Paint),
    /// Dibuja la parte `source` de una imagen en `target`.
    Image {
        /// La imagen.
        image: Arc<Surface>,
        /// Qué parte, en sus píxeles.
        source: Rect,
        /// Dónde.
        target: Rect,
        /// Cómo se amplía y se reduce.
        sampling: Sampling,
    },
    /// Un dibujo a escala, en ese rectángulo.
    Drawing(Arc<dyn Drawing>, Rect),
    /// Un fotograma de un vídeo.
    Film {
        /// La imagen.
        film: Arc<dyn Film>,
        /// Dónde.
        target: Rect,
        /// Cómo se amplía y se reduce, si se dibuja aquí.
        sampling: Sampling,
        /// En vez de dibujarlo se deja un hueco: lo pone otro por debajo.
        is_floating: bool,
    },
    /// La sombra de una caja.
    Shadow(Rect, Radii, BoxShadow),
    /// Texto.
    Text(Text),
    /// Empieza un grupo. Termina en su [`End`](Self::End).
    Begin(Box<Group>),
    /// Termina el último grupo abierto.
    End,
}

impl Draw {
    /// Lo que puede manchar, en sus coordenadas. `None` si nada.
    fn bounds(&self) -> Option<Rect> {
        match self {
            Draw::Fill(shape, _) => shape.bounds(),
            Draw::Stroke(path, stroke, _) => {
                // Una esquina en punta llega más lejos que medio grosor.
                let reach = stroke.width * 0.5 * stroke.miter_limit.max(1.5);
                path.bounds().map(|r| r.outset(Sides::all(reach)))
            }
            Draw::Image { target, .. } | Draw::Drawing(_, target) | Draw::Film { target, .. } => Some(*target),
            Draw::Shadow(rect, _, shadow) if shadow.inset => Some(*rect),
            Draw::Shadow(rect, _, shadow) => {
                Some(rect.translate(shadow.offset).outset(Sides::all(shadow.spread + 3.0 * shadow.sigma + 1.0)))
            }
            Draw::Text(text) => {
                // Las letras pueden salirse de su avance: se deja sitio de sobra en vez de medir cada una.
                let reach = text.font.size() * 2.0;
                let points = text.glyphs.iter().map(|(_, p)| Rect::new(p.x, p.y, 0.0, 0.0));
                let all = points.reduce(|a, b| {
                    Rect::from_edges(a.x.min(b.x), a.y.min(b.y), a.right().max(b.right()), a.bottom().max(b.bottom()))
                });
                all.map(|r| r.outset(Sides::all(reach)))
            }
            Draw::Begin(_) | Draw::End => None,
        }
    }
}

/// Una orden, con dónde se dibuja y lo que la recorta.
#[derive(Clone, Debug)]
pub struct Item {
    /// En qué coordenadas está.
    pub space: SpaceId,
    /// Qué la recorta.
    pub clip: ClipId,
    /// Fuera de aquí no cambia nada, en las coordenadas de la página.
    pub bounds: Rect,
    /// Qué dibuja.
    pub draw: Draw,
}

#[derive(Clone, Debug)]
pub(crate) struct ClipNode {
    pub parent: ClipId,
    pub space: SpaceId,
    pub shape: Shape,
    /// Lo que dejan ver entre él y los de fuera, en las coordenadas de la página.
    pub bounds: Rect,
    /// Cuántos hay por fuera.
    pub depth: u32,
}

/// Todo lo que se pinta de una página, de atrás hacia delante.
#[derive(Clone, Debug)]
pub struct DisplayList {
    pub(crate) spaces: Vec<Affine>,
    pub(crate) clips: Vec<ClipNode>,
    pub(crate) items: Vec<Item>,
}

impl DisplayList {
    /// Una lista que no dibuja nada.
    pub fn empty() -> DisplayList {
        Builder::new().finish()
    }

    /// Las órdenes, de atrás hacia delante.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Lo que pasa unas coordenadas a las de la página.
    pub fn space(&self, id: SpaceId) -> Affine {
        self.spaces[id.0 as usize]
    }

    pub(crate) fn clip(&self, id: ClipId) -> &ClipNode {
        &self.clips[id.0 as usize]
    }

    /// Lo que recorta a un grupo sin contar su propia figura. Esa se le aplica al resultado: lo que lleva dentro no cuelga de ella, sino de este.
    pub(crate) fn around(&self, clip: ClipId, group: &Group) -> ClipId {
        if group.clip.is_some() { self.clip(clip).parent } else { clip }
    }

    /// Deja huecos en vez de dibujar los vídeos que se pueden poner por debajo de todo lo demás. Los pone quien enseñe el dibujo: ver
    /// [`floating`](Self::floating).
    ///
    /// Se quedan los que van dentro de un grupo, que se mezclan con otras cosas; los que están girados, y los que se tapan unos a otros.
    pub fn float(&mut self) {
        let mut found: Vec<(usize, Rect)> = Vec::new();
        let mut at = 0;
        while let Some(item) = self.items.get(at) {
            match &item.draw {
                Draw::Begin(group) => at = group.end,
                Draw::Film { film, target, .. } if film.can_float() => {
                    let space = self.space(item.space);
                    if space.b == 0.0 && space.c == 0.0 && space.a > 0.0 && space.d > 0.0 {
                        found.push((at, space.apply_rect(target)));
                    }
                }
                _ => {}
            }
            at += 1;
        }
        for (index, rect) in &found {
            let is_alone = found.iter().all(|(other, r)| other == index || r.intersect(rect).is_none());
            if let Draw::Film { is_floating, .. } = &mut self.items[*index].draw {
                *is_floating = is_alone;
            }
        }
    }

    /// Los vídeos que se han dejado fuera, con el sitio de cada uno en las coordenadas de la página.
    pub fn floating(&self) -> impl Iterator<Item = (&Arc<dyn Film>, Rect)> {
        self.items.iter().filter_map(|item| match &item.draw {
            Draw::Film { film, target, is_floating: true, .. } => {
                Some((film, self.space(item.space).apply_rect(target)))
            }
            _ => None,
        })
    }

    /// Quita lo que no se va a ver si solo se enseña una parte de la página. Los vídeos se quedan: quien los pone tiene que saber dónde están.
    pub(crate) fn keep_only(&mut self, visible: Rect) {
        // Lo que asoma del borde al suavizarlo.
        let visible = visible.outset(Sides::all(1.0));
        let (mut kept, mut at) = (0, 0);
        while let Some(item) = self.items.get(at) {
            let end = if let Draw::Begin(group) = &item.draw { group.end + 1 } else { at + 1 };
            if matches!(item.draw, Draw::Film { .. }) || item.bounds.intersect(&visible).is_some() {
                for from in at..end {
                    if let Draw::Begin(group) = &mut self.items[from].draw {
                        group.end -= at - kept;
                    }
                    self.items.swap(kept + from - at, from);
                }
                kept += end - at;
            }
            at = end;
        }
        self.items.truncate(kept);
    }

    /// Lo último que tapa entera una zona, en píxeles, y no deja ver nada de lo que hay debajo. Con `stop`, de lo que va antes de ese elemento.
    pub(crate) fn cover(&self, area: Rect, scale: f32, stop: Option<usize>) -> Option<usize> {
        let (mut found, mut at) = (None, 0);
        while let Some(item) = self.items.get(at).filter(|_| stop.is_none_or(|stop| at < stop)) {
            match &item.draw {
                Draw::Begin(group) if stop.is_some_and(|stop| stop <= group.end) => break,
                Draw::Begin(group) => at = group.end,
                Draw::Fill(Shape::Rect(_), Paint::Color(color)) => {
                    // Con todo recto, los límites son justo lo que se rellena.
                    let bounds = Affine::scale(scale, scale).apply_rect(&item.bounds);
                    let is_whole = bounds.x <= area.x
                        && bounds.y <= area.y
                        && bounds.right() >= area.right()
                        && bounds.bottom() >= area.bottom();
                    if is_whole
                        && color.to_premultiplied8()[3] == 255
                        && self.is_straight(item.space)
                        && self.is_clip_straight(item.clip)
                    {
                        found = Some(at);
                    }
                }
                _ => {}
            }
            at += 1;
        }
        found
    }

    /// Verdadero si en esas coordenadas un rectángulo sigue siéndolo en la página.
    fn is_straight(&self, space: SpaceId) -> bool {
        let space = self.space(space);
        space.b == 0.0 && space.c == 0.0
    }

    /// Verdadero si un recorte, con todos los de fuera, es un rectángulo.
    fn is_clip_straight(&self, mut clip: ClipId) -> bool {
        loop {
            let node = self.clip(clip);
            if node.depth == 0 {
                return true;
            }
            if !matches!(node.shape, Shape::Rect(_)) || !self.is_straight(node.space) {
                return false;
            }
            clip = node.parent;
        }
    }

    /// Los recortes que hay entre `outer` y `inner`, de fuera adentro, sin contar el primero.
    pub(crate) fn clips_between(&self, outer: ClipId, inner: ClipId, out: &mut Vec<ClipId>) {
        out.clear();
        let depth = self.clip(outer).depth;
        let mut at = inner;
        while self.clip(at).depth > depth {
            out.push(at);
            at = self.clip(at).parent;
        }
        out.reverse();
    }
}

/// Hasta dónde llega el efecto de unos filtros, por cualquier lado.
pub(crate) fn reach(filters: &[Filter], space: &Affine) -> f32 {
    let scale = space.mean_scale().max(0.0);
    let one = |filter: &Filter| match filter {
        Filter::Blur { x, y } => 3.0 * x.max(*y) + 1.0,
        Filter::Shadow(shadow) => {
            shadow.offset.x.abs().max(shadow.offset.y.abs()) + shadow.spread.max(0.0) + 3.0 * shadow.sigma + 1.0
        }
        Filter::Spread { x, y } => x.max(*y).max(0.0) + 1.0,
        // Dentro de su zona puede mover las cosas de un lado a otro.
        Filter::Graph(graph) => graph.region.width.max(graph.region.height) + 1.0,
        _ => 0.0,
    };
    // Con una transformación que estira más un eje que otro la escala media se queda corta.
    let stretch = [space.a.hypot(space.b), space.c.hypot(space.d)].into_iter().fold(scale, f32::max);
    filters.iter().map(one).sum::<f32>() * stretch
}

/// Construye una [`DisplayList`].
#[derive(Debug)]
pub struct Builder {
    list: DisplayList,
    /// Los recortes que ya hay, para no repetirlos: cada paso del pintado vuelve a pedir los mismos.
    known: HashMap<(ClipId, SpaceId, [u32; 12]), ClipId>,
    /// Los grupos abiertos.
    open: Vec<(usize, ClipId)>,
}

impl Default for Builder {
    fn default() -> Builder {
        Builder::new()
    }
}

impl Builder {
    /// Una lista vacía.
    pub fn new() -> Builder {
        let everything = Rect::new(-FAR, -FAR, 2.0 * FAR, 2.0 * FAR);
        let none = ClipNode {
            parent: ClipId(0),
            space: SpaceId(0),
            shape: Shape::Rect(everything),
            bounds: everything,
            depth: 0,
        };
        Builder {
            list: DisplayList { spaces: vec![Affine::IDENTITY], clips: vec![none], items: Vec::new() },
            known: HashMap::default(),
            open: Vec::new(),
        }
    }

    /// Unas coordenadas nuevas. La matriz las pasa a las de la página.
    pub fn space(&mut self, to_page: Affine) -> SpaceId {
        self.list.spaces.push(to_page);
        SpaceId(self.list.spaces.len() as u32 - 1)
    }

    /// Lo que pasa unas coordenadas a las de la página.
    pub fn to_page(&self, space: SpaceId) -> Affine {
        self.list.space(space)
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
        let outer = self.list.clip(parent);
        let own = shape.bounds().map(|r| self.list.space(space).apply_rect(&r)).unwrap_or_default();
        let bounds = outer.bounds.intersect(&own).unwrap_or_default();
        let depth = outer.depth + 1;
        let id = ClipId(self.list.clips.len() as u32);
        let is_known = known.is_some();
        self.list.clips.push(ClipNode { parent, space, shape, bounds, depth });
        if is_known {
            self.known.insert((parent, space, key), id);
        }
        id
    }

    /// Verdadero si un recorte no deja ver nada.
    pub fn is_hidden(&self, clip: ClipId) -> bool {
        self.list.clip(clip).bounds.is_empty()
    }

    /// Añade una orden.
    pub fn add(&mut self, space: SpaceId, clip: ClipId, draw: Draw) {
        let Some(local) = draw.bounds() else { return };
        if !(local.width >= 0.0 && local.height >= 0.0) || self.is_hidden(clip) {
            return;
        }
        let bounds = self.list.space(space).apply_rect(&local);
        self.list.items.push(Item { space, clip, bounds, draw });
    }

    /// Abre un grupo. Todo lo que se añada hasta [`end`](Self::end) se pinta de una vez. `outer` es lo que recorta al elemento que lo pide.
    pub fn begin(&mut self, space: SpaceId, outer: ClipId, group: Group) {
        self.open.push((self.list.items.len(), outer));
        let draw = Draw::Begin(Box::new(group));
        self.list.items.push(Item { space, clip: ClipId(0), bounds: Rect::default(), draw });
    }

    /// Cierra el último grupo. Si no tiene nada dentro, desaparece.
    pub fn end(&mut self) {
        let Some((start, outer)) = self.open.pop() else { return };
        let end = self.list.items.len();
        let Draw::Begin(group) = &self.list.items[start].draw else { return };
        // Un `<filter>` puede pintar aunque no haya nada dentro.
        let drawn = group.layer.filters.iter().filter_map(|filter| match filter {
            Filter::Graph(graph) => Some(graph.region),
            _ => None,
        });
        let drawn = drawn.reduce(|a, b| a.union(&b));
        let is_empty = end == start + 1 && group.backdrop.is_none() && drawn.is_none();
        // Lo que es transparente del todo no deja rastro: muchas páginas tienen así lo que solo se ve al pasar el ratón.
        let is_clear = group.layer.opacity * 255.0 < 0.5 && group.layer.blend == BlendMode::SourceOver;
        if (is_empty || is_clear) && !group.is_mask {
            self.list.items.truncate(start);
            return;
        }
        // Al grupo entero lo recorta lo mismo que al elemento que lo pide, salvo lo que no recorte a algo de lo que lleva. Los recortes de dentro van
        // antes, cada uno por su lado: un desenfoque o una sombra se salen de ellos.
        let mut common = outer;
        let mut at = start + 1;
        while at < end {
            let item = &self.list.items[at];
            common = self.shared(common, item.clip);
            at = if let Draw::Begin(inner) = &item.draw { inner.end + 1 } else { at + 1 };
        }
        let space = self.list.items[start].space;
        let own_clip = group.clip.clone();
        let backdrop = group.backdrop.as_ref().and_then(|(_, shape)| shape.bounds());
        let page = self.list.space(space);
        // Los filtros de los grupos de dentro hacen que se salgan de lo que ocupan.
        let inside = self.list.items[start + 1..end].iter().map(|item| {
            let own = match &item.draw {
                Draw::Begin(group) => {
                    item.bounds.outset(Sides::all(reach(&group.layer.filters, &self.list.space(item.space))))
                }
                _ => item.bounds,
            };
            self.within(item.clip, common, own)
        });
        let bounds = inside
            .chain(backdrop.into_iter().chain(drawn).map(|r| page.apply_rect(&r)))
            .reduce(|a, b| a.union(&b))
            .unwrap_or_default();
        let mut clip = common;
        if let Some(shape) = own_clip {
            clip = self.clip(clip, space, shape);
        }
        let item = &mut self.list.items[start];
        item.clip = clip;
        item.bounds = bounds;
        if let Draw::Begin(group) = &mut item.draw {
            group.end = end;
        }
        self.list.items.push(Item { space, clip, bounds, draw: Draw::End });
    }

    /// Lo que dejan ver de un rectángulo de la página los recortes que hay de uno, incluido, hasta otro que lo contiene.
    fn within(&self, mut clip: ClipId, outer: ClipId, mut rect: Rect) -> Rect {
        while clip != outer && self.list.clip(clip).depth > 0 {
            let ClipNode { parent, space, shape, .. } = self.list.clip(clip);
            let seen = shape.bounds().and_then(|own| self.list.space(*space).apply_rect(&own).intersect(&rect));
            (clip, rect) = (*parent, seen.unwrap_or_default());
        }
        rect
    }

    /// El recorte más interior de los que tienen en común dos.
    fn shared(&self, mut a: ClipId, mut b: ClipId) -> ClipId {
        while a != b {
            let (one, other) = (self.list.clip(a), self.list.clip(b));
            if one.depth >= other.depth {
                a = one.parent;
            } else {
                b = other.parent;
            }
        }
        a
    }

    /// La lista terminada.
    pub fn finish(mut self) -> DisplayList {
        while !self.open.is_empty() {
            self.end();
        }
        // Hasta ahora los límites no contaban los recortes: lo que recorta la vista puede entrar en ella al desenfocarlo.
        let mut groups: Vec<(f32, Rect)> = Vec::new();
        for i in 0..self.list.items.len() {
            let item = &self.list.items[i];
            let (outer, visible) = groups.last().copied().unwrap_or((0.0, Rect::new(-FAR, -FAR, 2.0 * FAR, 2.0 * FAR)));
            let own = self.list.clip(item.clip).bounds;
            let bounds = if let Draw::End = item.draw {
                groups.pop();
                item.bounds
            } else {
                let is_open = matches!(item.draw, Draw::Begin(_));
                let around = if let Draw::Begin(group) = &item.draw {
                    reach(&group.layer.filters, &self.list.space(item.space))
                } else {
                    0.0
                };
                let grown = item.bounds.outset(Sides::all(outer + around));
                let limit = if outer > 0.0 { visible } else { own.intersect(&visible).unwrap_or_default() };
                let mut bounds = grown.intersect(&limit).unwrap_or_default();
                if let Draw::Begin(group) = &item.draw
                    && group.is_mask
                {
                    // Lo que la máscara no tapa se borra: afecta a todo el grupo.
                    bounds = visible;
                }
                if is_open {
                    groups.push((outer + around, bounds));
                }
                bounds
            };
            self.list.items[i].bounds = bounds;
        }
        self.list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f32, y: f32, side: f32) -> Draw {
        Draw::Fill(Shape::Rect(Rect::new(x, y, side, side)), Paint::Color(Color::BLACK))
    }

    #[test]
    fn un_recorte_repetido_es_el_mismo() {
        let mut b = Builder::new();
        let shape = || Shape::Rect(Rect::new(0.0, 0.0, 10.0, 10.0));
        let one = b.clip(ClipId::default(), SpaceId::default(), shape());
        assert_eq!(b.clip(ClipId::default(), SpaceId::default(), shape()), one);
        assert_ne!(b.clip(one, SpaceId::default(), shape()), one, "por dentro de sí mismo es otro");
    }

    #[test]
    fn un_grupo_vacio_no_deja_nada() {
        let mut b = Builder::new();
        b.begin(SpaceId::default(), ClipId::default(), Group::default());
        b.begin(SpaceId::default(), ClipId::default(), Group::default());
        b.end();
        b.end();
        assert!(b.finish().items().is_empty());
    }

    #[test]
    fn a_un_grupo_lo_recorta_lo_mismo_que_a_quien_lo_pide_si_no_se_sale_nada() {
        let mut b = Builder::new();
        let space = SpaceId::default();
        let page = b.clip(ClipId::default(), space, Shape::Rect(Rect::new(0.0, 0.0, 100.0, 100.0)));
        let left = b.clip(page, space, Shape::Rect(Rect::new(0.0, 0.0, 50.0, 100.0)));
        let right = b.clip(page, space, Shape::Rect(Rect::new(50.0, 0.0, 50.0, 100.0)));
        // Uno de los dos no está dentro de lo que recorta al grupo.
        b.begin(space, left, Group::default());
        b.add(space, left, square(40.0, 0.0, 20.0));
        b.add(space, right, square(40.0, 0.0, 20.0));
        b.end();
        // Los recortes de dentro son cosa de lo que recortan, pero dicen lo que ocupa.
        b.begin(space, page, Group::default());
        b.add(space, left, square(40.0, 0.0, 20.0));
        b.end();
        let list = b.finish();
        assert_eq!(list.items()[0].clip, page);
        assert_eq!(list.items()[1].bounds, Rect::new(40.0, 0.0, 10.0, 20.0));
        assert_eq!(list.items()[2].bounds, Rect::new(50.0, 0.0, 10.0, 20.0));
        assert_eq!((list.items()[4].clip, list.items()[4].bounds), (page, Rect::new(40.0, 0.0, 10.0, 20.0)));
    }

    #[test]
    fn un_grupo_ocupa_lo_que_se_salen_los_de_dentro() {
        let mut b = Builder::new();
        let space = SpaceId::default();
        let layer = Layer { filters: vec![Filter::Blur { x: 3.0, y: 3.0 }], ..Layer::default() };
        b.begin(space, ClipId::default(), Group::default());
        b.begin(space, ClipId::default(), Group { layer, ..Group::default() });
        b.add(space, ClipId::default(), square(50.0, 50.0, 10.0));
        b.end();
        b.end();
        let list = b.finish();
        assert_eq!(list.items()[0].bounds, Rect::new(40.0, 40.0, 30.0, 30.0));
        assert_eq!(list.items()[1].bounds, list.items()[0].bounds);
    }

    #[test]
    fn lo_transparente_del_todo_no_se_pinta() {
        let with = |opacity: f32, is_mask: bool| {
            let mut b = Builder::new();
            b.begin(
                SpaceId::default(),
                ClipId::default(),
                Group { layer: Layer::with_opacity(opacity), is_mask, ..Group::default() },
            );
            b.add(SpaceId::default(), ClipId::default(), square(0.0, 0.0, 10.0));
            b.end();
            b.finish().items().len()
        };
        assert_eq!([with(0.0, false), with(0.001, false), with(0.002, false), with(1.0, false)], [0, 0, 3, 3]);
        assert_eq!(with(0.0, true), 3, "una máscara transparente lo borra todo");
    }

    #[test]
    fn solo_queda_lo_que_se_puede_ver() {
        let mut b = Builder::new();
        let (space, clip) = (SpaceId::default(), ClipId::default());
        b.add(space, clip, square(0.0, -50.0, 10.0));
        b.begin(space, ClipId::default(), Group::default());
        b.add(space, clip, square(0.0, -30.0, 10.0));
        b.end();
        b.begin(space, ClipId::default(), Group::default());
        b.begin(space, ClipId::default(), Group::default());
        b.add(space, clip, square(0.0, 30.0, 10.0));
        b.end();
        b.add(space, clip, square(0.0, -80.0, 10.0));
        b.end();
        b.add(space, clip, square(0.0, 200.0, 10.0));
        b.add(space, clip, square(5.0, 5.0, 10.0));
        let mut list = b.finish();
        list.keep_only(Rect::new(0.0, 0.0, 100.0, 100.0));
        let ends: Vec<Option<usize>> = list
            .items()
            .iter()
            .map(|item| if let Draw::Begin(group) = &item.draw { Some(group.end) } else { None })
            .collect();
        assert_eq!(ends, [Some(5), Some(3), None, None, None, None, None]);
        assert!(matches!(list.items()[5].draw, Draw::End) && matches!(list.items()[6].draw, Draw::Fill(..)));
    }

    #[test]
    fn lo_opaco_tapa_lo_de_debajo() {
        let mut b = Builder::new();
        let space = SpaceId::default();
        let page = b.clip(ClipId::default(), space, Shape::Rect(Rect::new(0.0, 0.0, 50.0, 100.0)));
        let turned = b.space(Affine::rotate(0.3));
        let clear = |side: f32| {
            let paint = Paint::Color(Color::rgba(0.0, 0.0, 0.0, 0.5));
            Draw::Fill(Shape::Rect(Rect::new(0.0, 0.0, side, side)), paint)
        };
        b.add(space, ClipId::default(), square(0.0, 0.0, 100.0));
        b.add(space, page, square(0.0, 0.0, 100.0));
        b.add(space, ClipId::default(), clear(100.0));
        b.add(turned, ClipId::default(), square(-500.0, -500.0, 1000.0));
        b.begin(space, ClipId::default(), Group::default());
        b.add(space, ClipId::default(), square(0.0, 0.0, 100.0));
        b.end();
        let list = b.finish();
        let cover = |x: f32, y: f32, side: f32| list.cover(Rect::new(x, y, side, side), 2.0, None);
        assert_eq!(cover(0.0, 0.0, 100.0), Some(1), "la segunda, que el recorte deja a la mitad");
        assert_eq!(cover(0.0, 0.0, 101.0), Some(0));
        assert_eq!(cover(0.0, 101.0, 100.0), None, "se sale por abajo");
        assert_eq!(list.cover(Rect::new(0.0, 0.0, 10.0, 10.0), 2.0, Some(1)), Some(0));
    }

    #[test]
    fn lo_que_queda_fuera_cuenta_si_se_desenfoca() {
        let mut b = Builder::new();
        let space = SpaceId::default();
        let view = b.clip(ClipId::default(), space, Shape::Rect(Rect::new(0.0, 0.0, 100.0, 100.0)));
        let layer = Layer { filters: vec![Filter::Blur { x: 5.0, y: 5.0 }], ..Layer::default() };
        b.begin(space, ClipId::default(), Group { layer, ..Group::default() });
        b.add(space, view, square(-20.0, 10.0, 15.0));
        b.end();
        let list = b.finish();
        assert!(!list.items()[0].bounds.is_empty(), "el borrón entra por la izquierda");
        assert!(!list.items()[1].bounds.is_empty());
    }
}
