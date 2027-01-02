//! Las imágenes de una página.
//!
//! Se piden la primera vez que alguien las quiere. De cada una se guarda lo que llegó y lo que se sabe sin leerla: con eso basta para sus sucesos y para
//! colocarla. Sus píxeles, que ocupan muchísimo más, son una caché: se leen cuando se va a dibujar, y de los que no está usando nadie solo se conservan unos pocos.
//!
//! Si quien enseña la página lo pide, se leen en otro hilo ([`reading`](crate::reading)): lo que falta no sale en ese dibujo, y al llegar se hace otro. Entonces hay
//! que cuidar que nada parpadee. Lo que aparece de golpe donde antes podía haber otra cosa se lee en el momento, como si no hubiera otro hilo. Lo que llega
//! desplazándose, o no se veía todavía porque no había llegado, puede esperar.

use faro_base::hash::{HashMap, HashSet};
use std::cell::{Cell, Ref, RefCell};
use std::sync::Arc;
use std::time::Duration;

use faro_base::Size;
use faro_dom::NodeId;
use faro_font::FontContext;
use faro_gfx::Surface;
use faro_layout::NaturalSize;
use faro_paint::Picture;

use crate::network::{Answer, Outcome};
use crate::reading::{Counter, Errand};
use crate::vector::{self, Vector};

/// Lo que se conserva, en octetos, de los píxeles que no está usando nadie: los últimos usados.
const MAX_IDLE: usize = 64 << 20;
/// Lo que dura el uso que hace un guion de unos píxeles. Un juego dibuja las suyas sesenta veces por segundo, y no se ve que las tenga nadie.
const INKED: Duration = Duration::from_secs(5);
/// Lo que se conserva, en octetos de lo que llegó, de las que ya no nombra nadie: un menú que cambia de icono al pasar por encima no tiene que volver a pedirlo.
const MAX_UNNAMED: usize = 16 << 20;
/// Lo que tiene que haber llegado para que compense mirar cuáles siguen nombradas.
const MIN_ARRIVED: usize = 8 << 20;
/// Las veces que un SVG leído ocupa lo que su texto, más o menos.
const SVG_GROWTH: usize = 10;
/// Las que tienen menos píxeles cuestan menos de leer que de encargar.
const SMALL: f32 = 128.0 * 128.0;
/// Los píxeles que se leen como mucho en el momento en un mismo dibujo, aunque lo demás pueda parpadear: una décima de segundo.
const MAX_AT_ONCE: f32 = 12e6;

/// Una imagen que ha llegado y se entiende.
pub(crate) enum Loaded {
    /// Píxeles.
    Bitmap(Bitmap),
    /// Un SVG. Su lectura necesita las fuentes de la página, y suele ser pequeño: se lee al llegar y se queda.
    Vector(Vector),
}

impl Loaded {
    /// Mira qué ha llegado. `depth` cuenta los SVG que hay por fuera.
    pub fn open(answer: Answer, fonts: &FontContext, depth: u32) -> Option<Loaded> {
        let start = &answer.body[..answer.body.len().min(1024)];
        // Lo que hace la propia página dice de qué tipo es, y si no lo dice no es un dibujo.
        let may_guess = answer.url.scheme() != "blob";
        let is_svg = answer.mime.as_deref() == Some("image/svg+xml")
            || may_guess && start.trim_ascii_start().starts_with(b"<") && start.windows(4).any(|w| w == b"<svg");
        if is_svg {
            return vector::load(&String::from_utf8_lossy(&answer.body), fonts, depth).map(Loaded::Vector);
        }
        Bitmap::open(answer.body).map(Loaded::Bitmap)
    }

    /// Las medidas naturales si cada píxel de CSS lleva `density` píxeles de imagen.
    pub fn natural(&self, density: f32) -> NaturalSize {
        match self {
            Loaded::Bitmap(Bitmap { size, .. }) => {
                NaturalSize::new(Size::new(size.width / density, size.height / density))
            }
            Loaded::Vector(image) => image.natural.scaled(1.0 / density),
        }
    }

    /// Lo que se ve en un SVG que la lleva dentro: el primer fotograma.
    pub fn still(&mut self) -> Option<faro_svg::Picture> {
        Some(match self {
            Loaded::Bitmap(image) => faro_svg::Picture::Bitmap(image.read()?.frames.first()?.0.clone()),
            Loaded::Vector(image) => faro_svg::Picture::Drawing(image.drawing.clone()),
        })
    }
}

/// Una imagen de píxeles, quizá sin leer.
pub(crate) struct Bitmap {
    /// El archivo.
    body: Arc<Vec<u8>>,
    /// Medidas en píxeles de imagen.
    size: Size,
    pixels: Pixels,
}

enum Pixels {
    Unread,
    Read(Animation),
    /// No se han podido leer, y no hay que volver a intentarlo.
    Lost,
}

impl Bitmap {
    fn open(mut body: Vec<u8>) -> Option<Bitmap> {
        let (size, pixels) = if let Some((width, height)) = faro_image::foresee(&body) {
            (Size::new(width as f32, height as f32), Pixels::Unread)
        } else {
            // Solo leyéndola se sabe si vale.
            let image = Animation::decode(&body)?;
            (image.size(), Pixels::Read(image))
        };
        // Puede haber llegado a trozos, y se va a quedar.
        body.shrink_to_fit();
        Some(Bitmap { body: Arc::new(body), size, pixels })
    }

    /// Los fotogramas, leyéndolos ahora si hace falta.
    fn read(&mut self) -> Option<&Animation> {
        if let Pixels::Unread = self.pixels {
            self.pixels = Animation::decode(&self.body).map_or(Pixels::Lost, Pixels::Read);
        }
        self.animation()
    }

    fn animation(&self) -> Option<&Animation> {
        if let Pixels::Read(image) = &self.pixels { Some(image) } else { None }
    }
}

/// Los fotogramas de una imagen de píxeles.
pub(crate) struct Animation {
    frames: Vec<(Arc<Surface>, Duration)>,
    /// Cuántas veces se repite. `None` es sin parar.
    plays: Option<u32>,
    /// Lo que dura una vuelta.
    round: Duration,
}

impl Animation {
    pub fn decode(data: &[u8]) -> Option<Animation> {
        let image = faro_image::decode(data).ok()?;
        let frames: Vec<_> =
            image.frames.iter().map(|f| (Arc::new(Surface::from_image(&f.image)), f.duration)).collect();
        let round = frames.iter().map(|(_, duration)| *duration).sum();
        Some(Animation { frames, plays: image.plays, round })
    }

    /// Medidas en píxeles de imagen.
    pub fn size(&self) -> Size {
        self.frames.first().map_or(Size::default(), |(s, _)| Size::new(s.width() as f32, s.height() as f32))
    }

    /// Los octetos que ocupa.
    fn bytes(&self) -> usize {
        self.frames.iter().map(|(surface, _)| surface.width() as usize * surface.height() as usize * 4).sum()
    }

    /// Está en algún dibujo.
    fn is_held(&self) -> bool {
        self.frames.iter().any(|(surface, _)| Arc::strong_count(surface) > 1)
    }

    /// El fotograma que toca, y cuánto falta para el siguiente si se mueve.
    fn frame_at(&self, elapsed: Duration) -> Option<(&Arc<Surface>, Option<Duration>)> {
        let (first, _) = self.frames.first()?;
        if self.frames.len() < 2 || self.round.is_zero() {
            return Some((first, None));
        }
        let rounds = elapsed.as_nanos() / self.round.as_nanos();
        if self.plays.is_some_and(|plays| rounds >= u128::from(plays)) {
            return self.frames.last().map(|(last, _)| (last, None));
        }
        let mut rest = Duration::from_nanos((elapsed.as_nanos() % self.round.as_nanos()) as u64);
        for (surface, duration) in &self.frames {
            if rest < *duration {
                return Some((surface, Some(*duration - rest)));
            }
            rest -= *duration;
        }
        Some((first, None))
    }
}

/// Cómo va una imagen.
enum State {
    /// Alguien la quiere y todavía no se ha pedido.
    Wanted,
    Loading,
    Failed,
    /// No se ha dejado pedir.
    Stopped,
    Ready {
        image: Loaded,
        since: Duration,
    },
}

/// Lo que se guarda de una dirección.
struct Entry {
    state: State,
    /// Los octetos de la dirección y de lo que llegó. De un SVG, que se queda leído, lo que ocupa así.
    weight: usize,
    /// Cuándo se ha usado por última vez, en usos de cualquiera.
    used: u64,
    /// El último dibujo en el que hacía falta.
    drawn: u64,
    /// Cuándo la ha dibujado un guion por última vez.
    inked: Option<Duration>,
    /// La ha pedido la maquetación por estar en los estilos, como en `content` o en `list-style-image`.
    is_in_styles: bool,
    /// Alguien la nombra. Solo cuenta durante un repaso.
    is_named: bool,
}

/// Quién llevaba una imagen que no ha salido en un dibujo por no estar.
#[derive(Clone, Default)]
pub(crate) struct Gap {
    pub nodes: Vec<NodeId>,
    /// Estaba en los estilos, de los que no se sabe quién los lleva.
    pub is_styled: bool,
    is_seen: bool,
    /// Por qué orden se ha echado en falta.
    turn: usize,
}

impl Gap {
    fn note(&mut self, node: Option<NodeId>, is_seen: bool) {
        self.nodes.extend(node);
        self.is_styled |= node.is_none();
        self.is_seen |= is_seen;
    }
}

/// Las imágenes de una página, por su dirección absoluta.
#[derive(Default)]
pub(crate) struct Images {
    entries: RefCell<HashMap<Arc<str>, Entry>>,
    requests: HashMap<u64, Arc<str>>,
    has_stopped: bool,
    /// La hora de la página, desde que se abrió.
    pub now: Duration,
    /// Cuándo cambian de fotograma las que se han dibujado: las de cada elemento y las que salen de los estilos, de las que no se sabe quién las lleva.
    movers: RefCell<Vec<(NodeId, Duration)>>,
    styled_movers: RefCell<HashMap<String, Duration>>,
    /// Por dónde se encargan los píxeles. Sin él se leen en el momento.
    counter: Option<Counter>,
    /// Cuántas veces se ha usado alguna.
    uses: Cell<u64>,
    /// Por qué dibujo va.
    frame: u64,
    /// En este dibujo, lo nuevo puede esperar: se ha llegado a él desplazándose, o es el primero.
    is_passing: bool,
    /// Los píxeles que aún se pueden leer en el momento en este dibujo.
    allowance: Cell<f32>,
    /// Lo que ha faltado en este dibujo, y lo que faltó en el anterior.
    missing: RefCell<HashMap<Arc<str>, Gap>>,
    before: HashMap<Arc<str>, Gap>,
    /// Lo que se está leyendo para el último dibujo.
    ordered: HashSet<Arc<str>>,
    /// Lo que le faltó al último dibujo y ya está.
    fresh: HashMap<Arc<str>, Gap>,
    /// Los octetos de todos los píxeles leídos.
    read: Cell<usize>,
    /// La pestaña está escondida.
    is_unseen: bool,
    /// Los octetos que han llegado desde el último repaso, y los que quedaron en él.
    arrived: usize,
    kept: usize,
}

impl Images {
    /// Desde ahora se leen en otro hilo, que llama a `wake` cuando hay que recogerlas.
    pub fn read_apart(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.counter = Some(Counter::new(wake));
    }

    /// Lo que se sabe de una dirección. Si es la primera vez que se pide, queda apuntada para ir a buscarla.
    fn with<R>(&self, url: &str, read: impl FnOnce(&mut Entry) -> R) -> R {
        let mut entries = self.entries.borrow_mut();
        if !entries.contains_key(url) {
            let (used, weight) = (0, url.len());
            let entry = Entry {
                state: State::Wanted,
                weight,
                used,
                drawn: 0,
                inked: None,
                is_in_styles: false,
                is_named: false,
            };
            entries.insert(url.into(), entry);
        }
        let entry = entries.get_mut(url).expect("se acaba de poner");
        self.uses.set(self.uses.get() + 1);
        entry.used = self.uses.get();
        read(entry)
    }

    /// Lee los píxeles de una ahora, si no lo estaban.
    fn read<'a>(&self, bitmap: &'a mut Bitmap) -> Option<&'a Animation> {
        let was_read = bitmap.animation().is_some();
        let image = bitmap.read()?;
        if !was_read {
            self.read.set(self.read.get() + image.bytes());
        }
        Some(image)
    }

    /// Las medidas naturales de una imagen, si ya ha llegado.
    pub fn natural(&self, url: &str, density: f32) -> NaturalSize {
        self.with(url, |entry| match &entry.state {
            State::Ready { image, .. } => image.natural(density),
            _ => NaturalSize::default(),
        })
    }

    /// Lo que se ve de una que está lista, y cuándo cambia.
    fn picture_at(&self, image: &mut Loaded, since: Duration) -> Option<(Picture, Option<Duration>)> {
        let bitmap = match image {
            Loaded::Bitmap(bitmap) => bitmap,
            Loaded::Vector(image) => return Some((Picture::Drawing(Arc::new(image.clone())), None)),
        };
        let (surface, rest) = self.read(bitmap)?.frame_at(self.now.saturating_sub(since))?;
        Some((Picture::Bitmap(surface.clone()), rest.map(|rest| self.now + rest)))
    }

    /// Lo que se ve de una imagen ahora mismo, para un guion: no puede esperar.
    pub fn picture_now(&self, url: &str) -> Option<Picture> {
        self.with(url, |entry| {
            let State::Ready { image, since } = &mut entry.state else { return None };
            entry.inked = Some(self.now);
            self.picture_at(image, *since).map(|(picture, _)| picture)
        })
    }

    /// Lo que hay que dibujar de una imagen que lleva un elemento o, sin él, que sale de los estilos. Si falta, queda apuntado. `is_seen` dice si está a la vista.
    fn drawn(
        &self,
        url: &str,
        node: Option<NodeId>,
        is_seen: impl FnOnce() -> bool,
    ) -> Option<(Picture, Option<Duration>)> {
        let found = self.with(url, |entry| {
            entry.drawn = self.frame;
            let State::Ready { image, since } = &mut entry.state else { return Err(false) };
            if let Loaded::Bitmap(bitmap) = &*image
                && let (Pixels::Unread, Some(_)) = (&bitmap.pixels, &self.counter)
            {
                let is_seen = is_seen();
                if !self.is_urgent(url, bitmap.size, is_seen) {
                    return Err(is_seen);
                }
            }
            Ok(self.picture_at(image, *since))
        });
        found.unwrap_or_else(|is_seen| {
            let mut missing = self.missing.borrow_mut();
            if let Some(gap) = missing.get_mut(url) {
                gap.note(node, is_seen);
            } else if let Some((url, _)) = self.entries.borrow().get_key_value(url) {
                let mut gap = Gap { turn: missing.len(), ..Gap::default() };
                gap.note(node, is_seen);
                missing.insert(url.clone(), gap);
            }
            None
        })
    }

    /// Hay que leerla en el momento aunque haya otro hilo que lo haga.
    fn is_urgent(&self, url: &str, size: Size, is_seen: bool) -> bool {
        let pixels = size.width * size.height;
        // Si ya faltaba en el dibujo anterior, ahí no había nada que pueda parpadear.
        let is_sudden = is_seen && !self.is_passing && !self.before.contains_key(url);
        let is_urgent = (is_sudden || pixels <= SMALL) && self.allowance.get() >= pixels;
        if is_urgent {
            self.allowance.set(self.allowance.get() - pixels);
        }
        is_urgent
    }

    /// Lo que hay que dibujar de una imagen que sale de los estilos.
    pub fn picture(&self, url: &str, is_seen: impl FnOnce() -> bool) -> Option<Picture> {
        let (picture, next) = self.drawn(url, None, is_seen)?;
        if let Some(next) = next {
            self.styled_movers.borrow_mut().insert(url.to_owned(), next);
        }
        Some(picture)
    }

    /// Lo que hay que dibujar de la imagen de un elemento.
    pub fn picture_of(&self, node: NodeId, url: &str, is_seen: impl FnOnce() -> bool) -> Option<Picture> {
        let (picture, next) = self.drawn(url, Some(node), is_seen)?;
        self.movers.borrow_mut().extend(next.map(|next| (node, next)));
        Some(picture)
    }

    /// Lo que se ve de una imagen dentro de un SVG de la página. Se lee en el momento: el dibujo se hace una vez y la guarda.
    pub fn still(&self, url: &str) -> Option<faro_svg::Picture> {
        self.with(url, |entry| {
            let State::Ready { image, .. } = &mut entry.state else { return None };
            if let Loaded::Bitmap(bitmap) = image {
                self.read(bitmap);
            }
            image.still()
        })
    }

    /// Como [`natural`](Self::natural), para una imagen que está en los estilos. La maquetación no puede decir después qué cajas la usan.
    pub fn natural_in_styles(&self, url: &str, density: f32) -> NaturalSize {
        self.with(url, |entry| entry.is_in_styles = true);
        self.natural(url, density)
    }

    /// La maquetación ha preguntado por ella por culpa de algún estilo.
    pub fn is_in_styles(&self, url: &str) -> bool {
        self.entries.borrow().get(url).is_some_and(|entry| entry.is_in_styles)
    }

    /// Ya ha llegado y se entiende. Si nadie la había pedido, queda apuntada.
    pub fn is_loaded(&self, url: &str) -> bool {
        self.with(url, |entry| matches!(entry.state, State::Ready { .. }))
    }

    /// No se ha podido cargar.
    pub fn is_broken(&self, url: &str) -> bool {
        self.entries.borrow().get(url).is_some_and(|entry| matches!(entry.state, State::Failed | State::Stopped))
    }

    /// Alguna no se ha dejado pedir. En la mayoría de las páginas no hay ninguna, y no hace falta mirar de una en una.
    pub fn has_stopped(&self) -> bool {
        self.has_stopped
    }

    /// No se ha dejado pedir: no es que falte, es que no se quiere.
    pub fn is_stopped(&self, url: &str) -> bool {
        self.has_stopped && self.entries.borrow().get(url).is_some_and(|entry| matches!(entry.state, State::Stopped))
    }

    /// Alguien la ha pedido ya.
    pub fn is_known(&self, url: &str) -> bool {
        self.entries.borrow().contains_key(url)
    }

    /// Las que alguien ha pedido desde la última vez. Hay que ir a buscarlas y decir con [`started`](Self::started) con qué número.
    pub fn take_wanted(&mut self) -> Vec<Arc<str>> {
        let mut wanted = Vec::new();
        for (url, entry) in self.entries.get_mut() {
            if let State::Wanted = entry.state {
                entry.state = State::Loading;
                wanted.push(url.clone());
            }
        }
        wanted.sort();
        wanted
    }

    /// Su dirección no se entiende.
    pub fn fail(&mut self, url: &str) {
        self.with(url, |entry| entry.state = State::Failed);
    }

    pub fn started(&mut self, id: u64, url: Arc<str>) {
        self.requests.insert(id, url);
    }

    /// Ese número es el de una de estas.
    pub fn expects(&self, id: u64) -> bool {
        self.requests.contains_key(&id)
    }

    /// Entrega una imagen que ha llegado, o por qué no ha podido ser. Devuelve su dirección, si el número era de una de estas.
    pub fn receive(&mut self, id: u64, outcome: Outcome, fonts: &FontContext) -> Option<Arc<str>> {
        let url = self.requests.remove(&id)?;
        let arrived = outcome.as_ref().map_or(0, |answer| answer.body.len());
        // Una página de error con una imagen dentro también se dibuja, como en todos los navegadores.
        let state = match outcome.map(|answer| Loaded::open(answer, fonts, 0)) {
            Ok(Some(image)) => State::Ready { image, since: self.now },
            Err(why) if why.is_stopped => State::Stopped,
            _ => State::Failed,
        };
        self.has_stopped |= matches!(state, State::Stopped);
        if let State::Ready { image: Loaded::Bitmap(bitmap), .. } = &state
            && let Some(image) = bitmap.animation()
        {
            self.read.set(self.read.get() + image.bytes());
        }
        let is_drawing = matches!(&state, State::Ready { image: Loaded::Vector(_), .. });
        let weight = url.len() + if is_drawing { arrived * SVG_GROWTH } else { arrived };
        self.arrived += weight;
        self.with(&url, |entry| (entry.state, entry.weight) = (state, weight));
        Some(url)
    }

    // ------------------------------------------------------------------ los píxeles

    /// Empieza a dibujar otra vez. Con `is_passing` se acaba de desplazar algo, y lo nuevo es de lo que está entrando.
    pub fn begin_frame(&mut self, is_passing: bool) {
        // Cuándo tocaba cambiar de fotograma era cosa del de antes.
        self.movers.get_mut().clear();
        self.styled_movers.get_mut().clear();
        self.fresh.clear();
        self.is_passing = is_passing || self.frame == 0;
        self.frame += 1;
        self.allowance.set(MAX_AT_ONCE);
    }

    /// Ya se ha dibujado: encarga lo que ha faltado, y antes lo que está a la vista. Devuelve si ya se puede hacer otro dibujo con más cosas.
    pub fn end_frame(&mut self) -> bool {
        self.before = std::mem::take(self.missing.get_mut());
        self.ordered.clear();
        let Some(counter) = &self.counter else { return false };
        let (entries, mut errands) = (self.entries.get_mut(), Vec::new());
        for (url, gap) in &self.before {
            let Some(State::Ready { image: Loaded::Bitmap(bitmap), .. }) = entries.get(url).map(|entry| &entry.state)
            else {
                continue;
            };
            if let Pixels::Unread = bitmap.pixels {
                errands.push((!gap.is_seen, gap.turn, Errand { url: url.clone(), body: bitmap.body.clone() }));
            } else {
                // Ha salido en un sitio sí y en otro no: allí la han leído después de pasar por aquí.
                self.fresh.insert(url.clone(), gap.clone());
            }
        }
        errands.sort_by_key(|(is_unseen, turn, _)| (*is_unseen, *turn));
        self.ordered.extend(errands.iter().map(|(.., errand)| errand.url.clone()));
        if !counter.ask(errands.into_iter().map(|(.., errand)| errand).collect()) {
            // No hay quien las lea aparte.
            self.counter = None;
            self.ordered.clear();
            return true;
        }
        !self.fresh.is_empty() && self.ordered.is_empty()
    }

    /// Recoge los píxeles que ya estén. Devuelve si había alguno.
    pub fn collect(&mut self) -> bool {
        let Some(counter) = self.counter.as_ref().filter(|_| !self.ordered.is_empty()) else { return false };
        let findings = counter.collect();
        let has_some = !findings.is_empty();
        for finding in findings {
            let url = finding.errand.url;
            self.ordered.remove(&url);
            let Some(entry) = self.entries.get_mut().get_mut(&url) else { continue };
            let State::Ready { image: Loaded::Bitmap(bitmap), .. } = &mut entry.state else { continue };
            // Entretanto la puede haber leído otro, o puede ser otra con la misma dirección.
            if !Arc::ptr_eq(&bitmap.body, &finding.errand.body) || !matches!(bitmap.pixels, Pixels::Unread) {
                continue;
            }
            let Some(image) = finding.image else {
                bitmap.pixels = Pixels::Lost;
                continue;
            };
            self.read.set(self.read.get() + image.bytes());
            bitmap.pixels = Pixels::Read(image);
            if let Some(gap) = self.before.get(&url) {
                self.fresh.insert(url, gap.clone());
            }
        }
        has_some
    }

    /// Lo que le faltó al último dibujo y ya está, y quién lo llevaba.
    pub fn fresh(&self) -> &HashMap<Arc<str>, Gap> {
        &self.fresh
    }

    /// Queda algo por leer para el último dibujo.
    pub fn is_reading(&self) -> bool {
        !self.ordered.is_empty()
    }

    /// La pestaña ha dejado de verse o ha vuelto a verse. Mientras no se ve, solo se queda con los píxeles que hacen falta para volver tal como estaba.
    pub fn set_unseen(&mut self, is_unseen: bool) {
        self.is_unseen = is_unseen;
        self.trim();
    }

    /// Suelta los píxeles que no usa nadie y pasan del tope, empezando por los que hace más que no se usan.
    pub fn trim(&mut self) {
        let most = if self.is_unseen { 0 } else { MAX_IDLE };
        // Si no llega ni con los que se usan, no hace falta mirarlos.
        if self.read.get() <= most {
            return;
        }
        let (now, frame) = (self.now, self.frame);
        let mut idle: Vec<(u64, usize, &mut Bitmap)> = Vec::new();
        for entry in self.entries.get_mut().values_mut() {
            let is_inked = entry.inked.is_some_and(|at| now.saturating_sub(at) < INKED);
            // Lo del último dibujo puede no tenerlo nadie, si ya se ha dado la imagen hecha.
            if is_inked || frame > 0 && entry.drawn == frame {
                continue;
            }
            if let State::Ready { image: Loaded::Bitmap(bitmap), .. } = &mut entry.state
                && let Some(bytes) = bitmap.animation().filter(|image| !image.is_held()).map(Animation::bytes)
            {
                idle.push((entry.used, bytes, bitmap));
            }
        }
        idle.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
        let mut kept = 0;
        for (_, bytes, bitmap) in idle {
            kept += bytes;
            if kept > most {
                bitmap.pixels = Pixels::Unread;
                self.read.set(self.read.get() - bytes);
            }
        }
    }

    // ------------------------------------------------------------------ las que ya no nombra nadie

    /// Ha llegado bastante desde el último repaso. Hay que decir con [`name`](Self::name) cuáles siguen nombradas, y luego [`sweep`](Self::sweep).
    pub fn is_sweep_due(&self) -> bool {
        self.arrived > MIN_ARRIVED && self.arrived > self.kept / 2
    }

    /// Alguien nombra esta dirección.
    pub fn name(&self, url: &str) {
        if let Some(entry) = self.entries.borrow_mut().get_mut(url) {
            entry.is_named = true;
        }
    }

    /// Olvida las que no ha nombrado nadie, salvo las últimas usadas.
    pub fn sweep(&mut self) {
        let entries = self.entries.get_mut();
        let mut unnamed = Vec::new();
        for (url, entry) in &mut *entries {
            let is_coming = matches!(entry.state, State::Wanted | State::Loading);
            if !std::mem::take(&mut entry.is_named) && !is_coming {
                unnamed.push((entry.used, entry.weight, url.clone()));
            }
        }
        unnamed.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
        let mut kept = 0;
        for (_, weight, url) in unnamed {
            kept += weight;
            if kept <= MAX_UNNAMED {
                continue;
            }
            let gone = entries.remove(&url).map(|entry| entry.state);
            if let Some(State::Ready { image: Loaded::Bitmap(bitmap), .. }) = gone {
                self.read.set(self.read.get() - bitmap.animation().map_or(0, Animation::bytes));
            }
        }
        (self.arrived, self.kept) = (0, entries.values().map(|entry| entry.weight).sum());
    }

    // ------------------------------------------------------------------ las que se mueven

    /// Alguna de las que se han dibujado cambia de fotograma.
    pub fn is_moving(&self) -> bool {
        !self.movers.borrow().is_empty() || !self.styled_movers.borrow().is_empty()
    }

    /// Los elementos que se han dibujado con una imagen que se mueve, y cuándo cambia.
    pub fn movers(&self) -> Ref<'_, Vec<(NodeId, Duration)>> {
        self.movers.borrow()
    }

    /// Las imágenes de los estilos que se mueven, y cuándo cambian.
    pub fn styled_movers(&self) -> Ref<'_, HashMap<String, Duration>> {
        self.styled_movers.borrow()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn animation(plays: Option<u32>) -> Animation {
        let frame = |ms| (Arc::new(Surface::new(1, 1)), Duration::from_millis(ms));
        Animation { frames: vec![frame(100), frame(50)], plays, round: Duration::from_millis(150) }
    }

    fn at(image: &Animation, ms: u64) -> (usize, Option<u64>) {
        let (surface, rest) = image.frame_at(Duration::from_millis(ms)).expect("tiene fotogramas");
        let index = image.frames.iter().position(|(s, _)| Arc::ptr_eq(s, surface)).expect("es suyo");
        (index, rest.map(|r| r.as_millis() as u64))
    }

    #[test]
    fn fotogramas_segun_la_hora() {
        let endless = animation(None);
        assert_eq!(at(&endless, 0), (0, Some(100)));
        assert_eq!(at(&endless, 120), (1, Some(30)));
        assert_eq!(at(&endless, 150), (0, Some(100)));
        let twice = animation(Some(2));
        assert_eq!(at(&twice, 299), (1, Some(1)));
        assert_eq!(at(&twice, 300), (1, None), "al terminar se queda en el último");
    }

    #[test]
    fn se_piden_una_sola_vez() {
        let mut images = Images::default();
        assert!(images.picture("a", || true).is_none());
        assert!(images.picture("a", || true).is_none());
        assert_eq!(images.take_wanted(), ["a".into()]);
        assert!(images.picture("a", || true).is_none());
        assert!(images.take_wanted().is_empty());
        images.started(1, "a".into());
        assert_eq!(images.receive(1, Err("x".into()), &FontContext::empty()).as_deref(), Some("a"));
        assert!(images.is_broken("a"));
    }

    /// Hace llegar un PNG liso de esas medidas.
    fn arrive(images: &mut Images, url: &str, width: u32, height: u32) {
        let body = faro_image::png::encode(&faro_base::Image::new(width, height));
        arrive_as(images, url, body);
    }

    fn arrive_as(images: &mut Images, url: &str, body: Vec<u8>) {
        images.is_loaded(url);
        images.take_wanted();
        images.started(7, url.into());
        let answer = Answer::local(faro_url::Url::parse("https://a.test/").expect("es una dirección"), None, body);
        images.receive(7, Ok(answer), &FontContext::empty());
    }

    fn has_pixels(images: &Images, url: &str) -> bool {
        let entries = images.entries.borrow();
        let State::Ready { image: Loaded::Bitmap(bitmap), .. } = &entries[url].state else { panic!("{url} no está") };
        bitmap.animation().is_some()
    }

    /// Hace un dibujo con esas imágenes y devuelve lo que ha salido.
    fn draw(images: &mut Images, is_passing: bool, urls: &[&str]) -> Vec<Option<Picture>> {
        images.begin_frame(is_passing);
        let drawn = urls.iter().map(|url| images.picture(url, || true)).collect();
        images.end_frame();
        drawn
    }

    #[test]
    fn solo_se_quedan_unos_pocos_pixeles() {
        let mut images = Images::default();
        // Dieciséis megas cada una: caben cuatro.
        let names: Vec<String> = (0..8).map(|i| i.to_string()).collect();
        for name in &names {
            arrive(&mut images, name, 2048, 2048);
            assert!(!has_pixels(&images, name), "nadie la ha dibujado");
        }
        let held = draw(&mut images, false, &["0"]);
        for name in &names[1..] {
            draw(&mut images, false, &[name]);
            images.trim();
        }
        // La que tiene alguien y la del último dibujo no cuentan.
        let read: Vec<&str> = names.iter().map(String::as_str).filter(|name| has_pixels(&images, name)).collect();
        assert_eq!(read, ["0", "3", "4", "5", "6", "7"]);
        assert_eq!(images.read.get(), read.len() * (16 << 20));
        drop(held);
        draw(&mut images, false, &[]);
        images.trim();
        assert!(!has_pixels(&images, "0"));
        assert_eq!(images.read.get(), 64 << 20);
        // Lo que se sabe de ella sigue ahí, y al volver a hacer falta se vuelve a leer.
        assert_eq!(images.natural("0", 2.0), NaturalSize::new(Size::new(1024.0, 1024.0)));
        assert!(draw(&mut images, false, &["0"])[0].is_some());
    }

    #[test]
    fn escondida_solo_conserva_lo_que_se_veia() {
        let mut images = Images::default();
        for name in ["a", "b", "c", "d"] {
            arrive(&mut images, name, 300, 300);
        }
        let held = draw(&mut images, false, &["a"]);
        draw(&mut images, false, &["b"]);
        draw(&mut images, false, &["c"]);
        assert!(["a", "b", "c"].iter().all(|name| has_pixels(&images, name)));
        images.set_unseen(true);
        // «a» aún la tiene alguien, y «c» es la del último dibujo.
        assert!(has_pixels(&images, "a") && !has_pixels(&images, "b") && has_pixels(&images, "c"));
        // Lo que dibuja un guion sin que se vea tampoco se acumula.
        assert!(images.picture_now("d").is_some());
        images.now = INKED;
        images.trim();
        assert!(!has_pixels(&images, "d"));
        images.set_unseen(false);
        drop(held);
        assert!(draw(&mut images, false, &["b"])[0].is_some());
        images.trim();
        assert!(["a", "b", "c"].iter().all(|name| has_pixels(&images, name)));
    }

    #[test]
    fn los_pixeles_de_un_guion_duran_un_rato() {
        let mut images = Images::default();
        for name in ["a", "b", "c", "d", "e", "f"] {
            arrive(&mut images, name, 2048, 2048);
            assert!(images.picture_now(name).is_some());
        }
        images.trim();
        assert!(has_pixels(&images, "a"));
        images.now = INKED;
        images.trim();
        assert!(!has_pixels(&images, "a") && has_pixels(&images, "f"));
    }

    #[test]
    fn con_otro_hilo_solo_espera_lo_que_no_puede_parpadear() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let mut images = Images::default();
        images.read_apart(Arc::new(move || sender.lock().expect("nadie falla").send(()).expect("alguien escucha")));
        for name in ["a", "b", "c"] {
            arrive(&mut images, name, 300, 300);
        }
        arrive(&mut images, "icono", 16, 16);
        // En el primer dibujo no hay nada que pueda parpadear. Lo pequeño se lee en el momento.
        let drawn = draw(&mut images, false, &["a", "icono"]);
        assert!(drawn[0].is_none() && drawn[1].is_some());
        assert!(images.is_reading());
        receiver.recv_timeout(Duration::from_secs(20)).expect("avisa");
        assert!(images.collect());
        assert_eq!(images.fresh().keys().map(|url| &**url).collect::<Vec<_>>(), ["a"]);
        // Otra que aparece donde ya se veía algo no puede faltar. La que llega desplazándose, sí.
        assert!(draw(&mut images, false, &["a", "b"]).iter().all(Option::is_some));
        assert!(draw(&mut images, true, &["c"])[0].is_none());
        // La que ya faltaba sigue pudiendo esperar.
        assert!(draw(&mut images, false, &["c"])[0].is_none());
        // Y si ya no la quiere nadie, no llega.
        draw(&mut images, false, &[]);
        assert!(!images.is_reading() && !images.collect());
    }

    #[test]
    fn se_olvidan_las_que_no_nombra_nadie() {
        let mut images = Images::default();
        // No hace falta que se entiendan: también pesa lo que ha llegado mal.
        for i in 0..10 {
            arrive_as(&mut images, &i.to_string(), vec![0; 4 << 20]);
        }
        images.is_loaded("en camino");
        assert!(images.is_sweep_due());
        images.name("1");
        images.name("de otra página");
        images.sweep();
        let known: Vec<String> = (0..10).map(|i| i.to_string()).filter(|name| images.is_known(name)).collect();
        // La nombrada y las tres últimas: la cuarta ya no cabe con lo que ocupan las direcciones.
        assert_eq!(known, ["1", "7", "8", "9"]);
        assert!(images.is_known("en camino"));
        assert!(!images.is_sweep_due());
        // Con dieciséis megas guardados, no compensa volver a mirar hasta que lleguen otros ocho.
        arrive_as(&mut images, "más", vec![0; 7 << 20]);
        assert!(!images.is_sweep_due());
        arrive_as(&mut images, "otra más", vec![0; 2 << 20]);
        assert!(images.is_sweep_due());
    }
}
