//! Lo que se ve en perspectiva: se dibuja de frente, en una lámina, y se pone inclinado.
//!
//! La lámina se prepara una vez y antes de repartir las franjas, porque cada una la mira por un sitio distinto. Si lo que lleva no cambia vale también
//! para el siguiente dibujo: una tarjeta que gira solo se vuelve a poner.

use std::sync::Arc;

use faro_base::{Affine, Path, Point, Rect, Sides, Size};
use faro_gfx::{Projected, Projection, Surface};

use crate::changes::same_inside;
use crate::list::{DisplayList, Draw, Item};

/// Píxeles que pueden ocupar las láminas que se guardan para el siguiente dibujo: 32 MB. Las de este se tienen todas aunque ocupen más.
const MAX_KEPT: u64 = 1 << 23;

/// Cuántas se guardan. Para saber si vale alguna hay que mirarlas.
const MAX_COUNT: usize = 64;

/// Lo que pueden ocupar las que hagan falta para un dibujo, en veces su superficie, o en píxeles si es pequeña.
const MAX_AREA: (u64, u64) = (6, 1 << 24);

/// Lo que puede ocupar una para que se haga entera, en veces la superficie en la que se ve. Las mayores se hacen solo de lo que asoma, y hay que
/// repetirlas al moverse. Y si no, en píxeles.
const MAX_WHOLE: (u64, u64) = (2, 1 << 22);

/// Lo que se puede ampliar lo que está muy cerca. De ahí en adelante se ve borroso.
const MAX_ZOOM: f32 = 4.0;

/// Lentes que se atraviesan unas dentro de otras.
pub(crate) const MAX_DEPTH: usize = 12;

/// Una lámina ya dibujada.
struct Kept {
    picture: Arc<Surface>,
    plate: Plate,
    /// Lo que lleva, para saber si otra es igual: una lista que empieza en su grupo.
    list: DisplayList,
    /// En qué dibujo se usó por última vez.
    turn: u64,
}

/// La parte de lo que hay al otro lado de una lente que se dibuja, y a qué escala.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Plate {
    /// Píxeles de la lámina por unidad.
    scale: f32,
    /// En esos píxeles.
    area: Rect<i32>,
}

impl Plate {
    pub fn size(&self) -> Size<i32> {
        self.area.size()
    }

    /// Lo que pasa lo que hay al otro lado de la lente a los píxeles de la lámina.
    pub fn to_pixels(self) -> Affine {
        let shift = Affine::translate(-self.area.x as f32, -self.area.y as f32);
        shift.then_inner(&Affine::scale(self.scale, self.scale))
    }

    fn pixels(&self) -> u64 {
        self.area.width as u64 * self.area.height as u64
    }

    /// Vale en vez de otra, aunque tenga más.
    fn serves(&self, other: &Plate) -> bool {
        self.scale == other.scale && self.area.contains_rect(&other.area)
    }
}

/// Cómo se pone una lámina en un dibujo.
pub(crate) struct Slide {
    pub picture: Arc<Surface>,
    /// La figura que forma, en píxeles.
    pub outline: Path,
    projection: Projection,
}

impl Slide {
    pub fn new(picture: Arc<Surface>, plate: &Plate, view: View) -> Slide {
        let k = 1.0 / f64::from(plate.scale);
        let [x, y] = [plate.area.x, plate.area.y].map(|v| f64::from(v) * k);
        let projection = view.projection.then_inner(&Projection::new([k, 0.0, x, 0.0, k, y, 0.0, 0.0, 1.0]));
        Slide { picture, outline: view.outline, projection }
    }

    pub fn paint(&self) -> Projected<'_> {
        Projected { image: &self.picture, transform: self.projection }
    }
}

/// Lo que se ve de una lente en un dibujo.
pub(crate) struct View {
    /// De su otro lado a los píxeles.
    projection: Projection,
    outline: Path,
    pub plate: Plate,
}

impl View {
    /// Mira por la lente que hay en `index`. `zoom` pasa las coordenadas en las que está su grupo a los píxeles de un dibujo que mide `whole`, y `left`
    /// son los píxeles que quedan para láminas. `None` si no se ve nada.
    pub fn new(list: &DisplayList, index: usize, zoom: &Affine, whole: Size<i32>, left: &mut u64) -> Option<View> {
        let (item, _, lens) = list.lens(index)?;
        let to_device = Projection::from(&zoom.then_inner(&list.space(item.space)));
        let projection = to_device.then_inner(&lens.projection);
        // Con sitio alrededor: por donde se corta no se tiene que ver el borde.
        let window = Rect::new(0.0, 0.0, whole.width as f32, whole.height as f32).outset(Sides::all(2.0));
        let around = with_edges(&lens.area, lens.size);
        let (seen, cut) = projection.look(&around, &window)?;
        // Mejor sin cortar por la ventana: el borde es la misma recta, pero no redondea igual según dónde empiece, y al desplazar la página se notaría.
        const FAR: f32 = 16384.0;
        let is_near = |path: &Path| {
            path.bounds().is_some_and(|b| b.x > -FAR && b.y > -FAR && b.right() < FAR && b.bottom() < FAR)
        };
        let outline = projection.apply_path(&Path::rect(around)).filter(is_near).unwrap_or(cut);
        let mut scale = scale_for(&projection, lens.size, zoom.mean_scale());
        let surface = whole.width as u64 * whole.height as u64;
        let pixels = |r: &Rect, scale: f32| Rect::new(r.x * scale, r.y * scale, r.width * scale, r.height * scale);
        let area = |r: &Rect, scale: f32| f64::from(r.width * scale) * f64::from(r.height * scale);
        // Con un poco de lo que no se ve, para el suavizado, y por trozos grandes: así al moverse un poco vale la misma.
        let part = |scale: f32| {
            const STEP: i32 = 128;
            let r = pixels(&seen, scale).outset(Sides::all(16.0)).round_out();
            let up = |v: i32| v.saturating_add(STEP - 1).div_euclid(STEP).saturating_mul(STEP);
            let down = |v: i32| v.div_euclid(STEP) * STEP;
            Rect::from_edges(down(r.x), down(r.y), up(r.right()), up(r.bottom()))
        };
        let most = (*left).min((MAX_WHOLE.0 * surface).max(MAX_WHOLE.1)) as f64;
        while area(&seen, scale) > most && scale > 1.0 / 64.0 {
            scale /= 2.0;
        }
        let whole_area = area(&around, scale);
        let own = pixels(&around, scale).round_out();
        let mut area = if whole_area <= most { own } else { part(scale).intersect(&own)? };
        // Para hacer la media entre dos píxeles hacen falta dos.
        (area.width, area.height) = (area.width.max(2), area.height.max(2));
        let plate = Plate { scale, area };
        *left = left.checked_sub(plate.pixels())?;
        Some(View { projection, outline, plate })
    }
}

/// Lo que se pone de una lámina. Donde acaba en el borde de la caja, el corte es ese borde, y sale nítido aunque se vea muy de cerca. Donde no, se deja
/// algo de sitio: lo que hay más allá puede no estar porque no se ve, y que esté o no no puede cambiar cómo se ve lo demás.
fn with_edges(area: &Rect, size: Size) -> Rect {
    let is_edge = |v: f32, edge: f32| (v - edge).abs() < 1.0 / 128.0;
    let out = |v: f32, edge: f32| if is_edge(v, edge) { 0.0 } else { 1.0 };
    area.outset(Sides {
        top: out(area.y, 0.0),
        right: out(area.right(), size.width),
        bottom: out(area.bottom(), size.height),
        left: out(area.x, 0.0),
    })
}

/// A qué escala se dibuja lo que se va a ver por una lente. `screen` son los píxeles que mide una unidad vista de frente.
///
/// Chromium la mira en la esquina de la caja y la redondea a un número entero, sin bajar de la de la pantalla. Aquí también, pero lo que se ve entero mucho
/// más pequeño se dibuja a la mitad, o a la cuarta parte: cuesta menos y no baila al moverse.
fn scale_for(projection: &Projection, size: Size, screen: f32) -> f32 {
    let screen = if screen.is_finite() && screen > 0.0 { screen } else { 1.0 };
    let at = |x: f32, y: f32| {
        let scale = projection.scale_at(Point::new(x * size.width, y * size.height));
        scale.map(|[across, down]| across.max(down) as f32)
    };
    let own = at(0.0, 0.0).or_else(|| at(0.5, 0.5)).unwrap_or(screen);
    // Lo que más crece está en una esquina. Si alguna queda detrás de quien mira, crece sin fin.
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let most = corners.into_iter().try_fold(0.0, |most: f32, (x, y)| Some(most.max(at(x, y)?)));
    let mut scale = own.round().max(screen).min(screen * MAX_ZOOM);
    while most.is_some_and(|most| most <= scale / 2.0) && scale > screen / 16.0 {
        scale /= 2.0;
    }
    scale
}

/// Las láminas que se guardan de un dibujo para el siguiente.
#[derive(Default)]
pub(crate) struct Plates {
    kept: Vec<Kept>,
    turn: u64,
}

impl Plates {
    /// Empieza otro dibujo.
    pub fn turn(&mut self) {
        self.turn += 1;
    }

    /// Una que valga para la lente que hay en `index`.
    pub fn find(&mut self, list: &DisplayList, index: usize, plate: &Plate) -> Option<(Arc<Surface>, Plate)> {
        let turn = self.turn;
        let found = |kept: &&mut Kept| kept.plate.serves(plate) && same_inside((&kept.list, 0), (list, index));
        self.kept.iter_mut().find(found).map(|kept| {
            kept.turn = turn;
            (kept.picture.clone(), kept.plate)
        })
    }

    /// Guarda una recién hecha.
    pub fn keep(&mut self, list: &DisplayList, index: usize, plate: Plate, picture: Arc<Surface>) {
        let Some((_, group, _)) = list.lens(index) else { return };
        let mut items: Vec<Item> = list.items[index..=group.end].to_vec();
        if let Draw::Begin(group) = &mut items[0].draw {
            group.end -= index;
        }
        let list = DisplayList {
            spaces: list.spaces.clone(),
            clips: list.clips.clone(),
            more: list.more.clone(),
            items,
            has_lenses: true,
        };
        self.kept.push(Kept { picture, plate, list, turn: self.turn });
    }

    /// Suelta las que hace más que no se usan si entre todas ocupan demasiado.
    pub fn trim(&mut self) {
        // De la última usada a la primera.
        self.kept.sort_by_key(|kept| std::cmp::Reverse(kept.turn));
        let mut sum = 0;
        let fits = |kept: &&Kept| {
            sum += kept.plate.pixels();
            sum <= MAX_KEPT
        };
        let count = self.kept.iter().take(MAX_COUNT).take_while(fits).count();
        self.kept.truncate(count);
    }

    pub fn clear(&mut self) {
        self.kept.clear();
    }
}

/// Los píxeles que pueden ocupar todas las láminas que hagan falta para un dibujo.
pub(crate) fn room(whole: Size<i32>) -> u64 {
    (MAX_AREA.0 * whole.width as u64 * whole.height as u64).max(MAX_AREA.1)
}
