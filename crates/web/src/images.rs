//! Las imágenes de una página: se piden la primera vez que alguien las quiere dibujar, y se guardan ya decodificadas.

use faro_base::hash::{HashMap, HashSet};
use std::cell::{Ref, RefCell};
use std::sync::Arc;
use std::time::Duration;

use faro_base::Size;
use faro_dom::NodeId;
use faro_font::FontContext;
use faro_gfx::Surface;
use faro_layout::NaturalSize;
use faro_paint::Picture;

use crate::network::Answer;
use crate::vector::{self, Vector};

/// Una imagen lista para dibujar.
#[derive(Clone)]
pub(crate) enum Loaded {
    /// Píxeles.
    Bitmap(Animation),
    /// Un SVG.
    Vector(Vector),
}

impl Loaded {
    /// Lee una imagen. `depth` cuenta los SVG que hay por fuera.
    pub fn decode(answer: &Answer, fonts: &FontContext, depth: u32) -> Option<Loaded> {
        let start = &answer.body[..answer.body.len().min(1024)];
        let is_svg = answer.mime.as_deref() == Some("image/svg+xml")
            || start.trim_ascii_start().starts_with(b"<") && start.windows(4).any(|w| w == b"<svg");
        if is_svg {
            return vector::load(&String::from_utf8_lossy(&answer.body), fonts, depth).map(Loaded::Vector);
        }
        Animation::decode(&answer.body).map(Loaded::Bitmap)
    }

    /// Las medidas naturales si cada píxel de CSS lleva `density` píxeles de imagen.
    pub fn natural(&self, density: f32) -> NaturalSize {
        match self {
            Loaded::Bitmap(image) => image.natural(density),
            Loaded::Vector(image) => image.natural.scaled(1.0 / density),
        }
    }

    /// Lo que se ve en un SVG que la lleva dentro: el primer fotograma.
    pub fn still(&self) -> Option<faro_svg::Picture> {
        Some(match self {
            Loaded::Bitmap(image) => faro_svg::Picture::Bitmap(image.frames.first()?.0.clone()),
            Loaded::Vector(image) => faro_svg::Picture::Drawing(image.drawing.clone()),
        })
    }
}

/// Una imagen de píxeles, quizá con varios fotogramas.
#[derive(Clone)]
pub(crate) struct Animation {
    frames: Vec<(Arc<Surface>, Duration)>,
    /// Cuántas veces se repite. `None` es sin parar.
    plays: Option<u32>,
    /// Lo que dura una vuelta.
    round: Duration,
}

impl Animation {
    fn decode(data: &[u8]) -> Option<Animation> {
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

    /// Las medidas naturales si cada píxel de CSS lleva `density` píxeles de imagen.
    pub fn natural(&self, density: f32) -> NaturalSize {
        let size = self.size();
        NaturalSize::new(Size::new(size.width / density, size.height / density))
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
    Ready {
        image: Loaded,
        since: Duration,
    },
}

/// Las imágenes de una página, por su dirección absoluta.
#[derive(Default)]
pub(crate) struct Images {
    states: RefCell<HashMap<String, State>>,
    /// Las que ha pedido la maquetación por estar en los estilos, como en `content` o en `list-style-image`.
    in_styles: RefCell<HashSet<String>>,
    requests: HashMap<u64, String>,
    /// La hora de la página, desde que se abrió.
    pub now: Duration,
    /// Cuándo cambian de fotograma las que se han dibujado: las de cada elemento y las que salen de los estilos, de las que no se sabe quién las lleva.
    movers: RefCell<Vec<(NodeId, Duration)>>,
    styled_movers: RefCell<HashMap<String, Duration>>,
}

impl Images {
    /// Una imagen, si ya está. Si es la primera vez que se pide, queda apuntada para ir a buscarla.
    fn with<R>(&self, url: &str, read: impl FnOnce(&Loaded, Duration) -> R) -> Option<R> {
        let mut states = self.states.borrow_mut();
        if let Some(State::Ready { image, since }) = states.get(url) {
            return Some(read(image, self.now.saturating_sub(*since)));
        }
        if !states.contains_key(url) {
            states.insert(url.to_owned(), State::Wanted);
        }
        None
    }

    /// Las medidas naturales de una imagen, si ya ha llegado.
    pub fn natural(&self, url: &str, density: f32) -> NaturalSize {
        self.with(url, |image, _| image.natural(density)).unwrap_or_default()
    }

    /// Lo que se ve de una imagen ahora mismo, y cuándo cambia.
    pub fn picture_now(&self, url: &str) -> Option<(Picture, Option<Duration>)> {
        self.with(url, |image, elapsed| {
            let image = match image {
                Loaded::Bitmap(image) => image,
                Loaded::Vector(image) => return Some((Picture::Drawing(Arc::new(image.clone())), None)),
            };
            let (surface, rest) = image.frame_at(elapsed)?;
            Some((Picture::Bitmap(surface.clone()), rest.map(|rest| self.now + rest)))
        })?
    }

    /// Lo que hay que dibujar de una imagen que sale de los estilos.
    pub fn picture(&self, url: &str) -> Option<Picture> {
        let (picture, next) = self.picture_now(url)?;
        if let Some(next) = next {
            self.styled_movers.borrow_mut().insert(url.to_owned(), next);
        }
        Some(picture)
    }

    /// Lo que hay que dibujar de la imagen de un elemento.
    pub fn picture_of(&self, node: NodeId, url: &str) -> Option<Picture> {
        let (picture, next) = self.picture_now(url)?;
        self.movers.borrow_mut().extend(next.map(|next| (node, next)));
        Some(picture)
    }

    /// Lo que se ve de una imagen dentro de un SVG.
    pub fn still(&self, url: &str) -> Option<faro_svg::Picture> {
        self.with(url, |image, _| image.still())?
    }

    /// Como [`natural`](Self::natural), para una imagen que está en los estilos. La maquetación no puede decir después qué cajas la usan.
    pub fn natural_in_styles(&self, url: &str, density: f32) -> NaturalSize {
        if !self.in_styles.borrow().contains(url) {
            self.in_styles.borrow_mut().insert(url.to_owned());
        }
        self.natural(url, density)
    }

    /// La maquetación ha preguntado por ella por culpa de algún estilo.
    pub fn is_in_styles(&self, url: &str) -> bool {
        self.in_styles.borrow().contains(url)
    }

    /// Ya ha llegado y se entiende.
    pub fn is_loaded(&self, url: &str) -> bool {
        self.natural(url, 1.0) != NaturalSize::default() || self.still(url).is_some()
    }

    /// No se ha podido cargar.
    pub fn is_broken(&self, url: &str) -> bool {
        matches!(self.states.borrow().get(url), Some(State::Failed))
    }

    /// Las que alguien ha pedido desde la última vez. Hay que ir a buscarlas y decir con [`started`](Self::started) con qué número.
    pub fn take_wanted(&mut self) -> Vec<String> {
        let mut wanted = Vec::new();
        for (url, state) in self.states.get_mut() {
            if matches!(state, State::Wanted) {
                *state = State::Loading;
                wanted.push(url.clone());
            }
        }
        wanted.sort();
        wanted
    }

    /// Su dirección no se entiende.
    pub fn fail(&mut self, url: String) {
        self.states.get_mut().insert(url, State::Failed);
    }

    pub fn started(&mut self, id: u64, url: String) {
        self.requests.insert(id, url);
    }

    /// Entrega una imagen que ha llegado, o `None` si no ha podido ser. Devuelve su dirección, si el número era de una de estas.
    pub fn receive(&mut self, id: u64, answer: Option<&Answer>, fonts: &FontContext) -> Option<String> {
        let url = self.requests.remove(&id)?;
        // Una página de error con una imagen dentro también se dibuja, como en todos los navegadores.
        let state = match answer.and_then(|a| Loaded::decode(a, fonts, 0)) {
            Some(image) => State::Ready { image, since: self.now },
            None => State::Failed,
        };
        self.states.get_mut().insert(url.clone(), state);
        Some(url)
    }

    /// Empieza a dibujar otra vez: olvida cuándo tocaba cambiar de fotograma.
    pub fn begin_frame(&mut self) {
        self.movers.get_mut().clear();
        self.styled_movers.get_mut().clear();
    }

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
        assert!(images.picture("a").is_none());
        assert!(images.picture("a").is_none());
        assert_eq!(images.take_wanted(), ["a"]);
        assert!(images.picture("a").is_none());
        assert!(images.take_wanted().is_empty());
        images.started(1, "a".to_owned());
        assert_eq!(images.receive(1, None, &FontContext::empty()).as_deref(), Some("a"));
        assert!(images.is_broken("a"));
    }
}
