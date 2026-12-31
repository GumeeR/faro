//! Lo que hay detrás de un `<video>` o de un `<audio>`.
//!
//! Cada uno tiene su hilo ([`engine`]), que descodifica, hace sonar y decide qué imagen toca. Lo que se descarga ([`load`]) entra por otro. Los dos se
//! encuentran en [`State`], y a la página solo le llegan [`News`] y la última imagen.

mod engine;
mod feed;
mod load;
mod shown;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

pub use self::shown::Screen;
use self::shown::Shown;
use faro_media::{Header, Kind, SECOND, Store, Time, Track, intersect};
use faro_paint::Film as _;

pub(crate) use feed::{Feed, Placing, Refusal};
pub(crate) use load::Download;

/// Las dos pistas que se pueden tener a la vez.
pub(crate) const VIDEO: usize = 0;
pub(crate) const AUDIO: usize = 1;

/// Con menos que esto por delante no se puede seguir, y para volver a empezar hace falta algo más: si no, iría a tirones.
const STALL: Time = SECOND / 20;
const RESUME: Time = SECOND / 6;

/// Con esto por delante se supone que ya no se va a parar.
const ENOUGH: Time = 3 * SECOND;

/// Lo que ha pasado y hay que contar a la página.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum News {
    /// Ya se sabe qué es: medidas y, si se sabe, lo que dura.
    Metadata,
    /// Ha cambiado lo que se puede hacer: es el `readyState` de HTML.
    Ready(u8),
    /// Hay otra imagen.
    Frame,
    /// Hay otra imagen, y no mide lo mismo que la anterior.
    Resized,
    /// Ha pasado un rato sonando.
    Tick,
    Seeked,
    Ended,
    /// Ha llegado algo más.
    Progress,
    /// Ya no hay más que descargar.
    Loaded,
    /// No se puede seguir: el código de `MediaError` y por qué.
    Failed(u8, String),
    /// Hay que seguir descargando desde esa posición.
    Want(u64),
}

/// Una pista y lo que se tiene de ella.
pub(crate) struct Lane {
    /// Las configuraciones que ha tenido. Cada muestra guardada lleva en [`Sample::track`](faro_media::Sample::track) la suya: al cambiar de calidad
    /// conviven un rato las dos.
    pub tracks: Vec<Track>,
    pub store: Store,
}

impl Lane {
    fn new(track: Track) -> Lane {
        Lane { tracks: vec![track], store: Store::new() }
    }

    /// El número de una configuración, que se apunta si es nueva.
    fn version_of(&mut self, track: &Track) -> u32 {
        let is_same = |own: &Track| (own.kind, own.codec, &own.config) == (track.kind, track.codec, &track.config);
        let known = self.tracks.iter().position(is_same);
        known.unwrap_or_else(|| {
            self.tracks.push(track.clone());
            self.tracks.len() - 1
        }) as u32
    }
}

/// Lo que comparten la página, el motor y la descarga.
#[derive(Default)]
pub(crate) struct State {
    pub lanes: [Option<Lane>; 2],
    pub duration: Option<Time>,
    /// No va a llegar nada más detrás de lo último que se tiene.
    pub is_complete: bool,
    /// Lo pide la página.
    pub is_playing: bool,
    /// Alguna vez se ha querido ver. Hasta entonces se descarga poco: una página puede tener muchos que nadie va a abrir.
    pub has_played: bool,
    pub rate: f32,
    pub volume: f32,
    /// Aún falta saber qué lleva: no se empieza.
    pub is_held: bool,
    /// Nadie ve la imagen: no hace falta prepararla.
    pub is_hidden: bool,
    /// La página pinta encima algo que se mueve con la imagen, como los controles, y tiene que enterarse de todas.
    pub is_followed: bool,
    pub seek: Option<Time>,
    /// Imágenes que se han enseñado y que se han saltado.
    pub shown_frames: u32,
    pub dropped_frames: u32,
    /// Lo cuenta el motor.
    pub ready: u8,
    pub is_ended: bool,
    /// Hay que esperar a tener un poco más para volver a empezar.
    is_stalled: bool,
    position: Time,
    /// Dónde lo ha parado la página, mientras el motor no se entere.
    stopped_at: Option<Time>,
    /// Desde cuándo corre la posición, si está corriendo.
    since: Option<Instant>,
    frame: Option<Arc<Shown>>,
    /// A quién se avisa de cada imagen, si la enseña sin pasar por la página.
    watcher: Option<Watcher>,
    news: VecDeque<News>,
    /// Cuántas cosas se han cambiado. El motor lo mira antes de dormirse, por si algo ha llegado mientras trabajaba.
    changes: u64,
    is_closed: bool,
}

type Watcher = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl State {
    /// Dónde está la reproducción en este instante.
    pub fn now(&self) -> Time {
        let moved = self.since.map_or(0.0, |since| since.elapsed().as_secs_f64() * f64::from(self.rate));
        // El motor la corrige varias veces por segundo. Si no lo hace es que se ha quedado atascado.
        self.position + ((moved * SECOND as f64) as Time).min(SECOND / 4)
    }

    /// Se está oyendo, o se oirá en cuanto llegue lo que falta.
    pub fn is_sounding(&self) -> bool {
        self.is_playing && !self.is_ended && self.volume > 0.0 && (self.is_held || self.lanes[AUDIO].is_some())
    }

    /// Lo pone en marcha o lo para. El tiempo deja de correr ya, aunque el motor tarde un poco en enterarse.
    pub fn set_playing(&mut self, is_playing: bool) {
        self.has_played |= is_playing;
        if is_playing {
            self.stopped_at = None;
        } else if self.is_playing {
            let now = self.now();
            (self.position, self.since, self.stopped_at) = (now, None, Some(now));
        }
        self.is_playing = is_playing;
    }

    /// Los intervalos que se pueden ver.
    pub fn buffered(&self) -> Vec<Range<Time>> {
        let ends = self.lanes.iter().flatten().filter_map(|lane| Some(lane.store.ranges().last()?.end));
        // Cuando ya no va a llegar nada más, la pista que acaba antes no recorta a la otra (MSE §3.2, «buffered»).
        let end = ends.max().filter(|_| self.is_complete);
        let spans = |lane: &Lane| {
            let mut spans = lane.store.ranges().to_vec();
            if let (Some(last), Some(end)) = (spans.last_mut(), end) {
                last.end = end;
            }
            spans
        };
        let mut lanes = self.lanes.iter().flatten().map(spans);
        let Some(first) = lanes.next() else { return Vec::new() };
        let all = lanes.fold(first, |all, own| intersect(&all, &own));
        all.into_iter().map(|span| span.start.max(0)..span.end).collect()
    }

    /// Cuánto se puede ver seguido desde un momento. Una pista que ya ha terminado no cuenta.
    fn ahead(&self, at: Time) -> Option<Time> {
        let ahead = |lane: &Lane| match lane.store.end_from(at) {
            Some(end) => {
                let is_last = self.is_complete && lane.store.ranges().last().is_some_and(|last| last.end == end);
                Some(if is_last { Time::MAX } else { end - at })
            }
            None if self.is_complete && lane.store.ranges().last().is_none_or(|last| last.end <= at) => Some(Time::MAX),
            None => None,
        };
        self.lanes.iter().flatten().map(ahead).try_fold(Time::MAX, |least, one| Some(least.min(one?)))
    }

    /// El `readyState` que corresponde a lo que se tiene.
    fn readiness(&mut self, has_picture: bool) -> u8 {
        if self.lanes.iter().all(Option::is_none) {
            return 0;
        }
        let ahead = self.ahead(self.position).filter(|_| has_picture);
        let needed = if self.is_stalled { RESUME } else { STALL };
        self.is_stalled = ahead.is_none_or(|ahead| ahead < needed);
        match ahead {
            None => 1,
            Some(_) if self.is_stalled => 2,
            Some(ahead) if ahead < ENOUGH => 3,
            Some(_) => 4,
        }
    }

    /// Pone las pistas de una cabecera. Si alguna no se puede ver, se queda fuera; si ninguna, no hay nada que hacer.
    pub fn set_tracks(&mut self, header: &Header) -> bool {
        for track in &header.tracks {
            let index = if matches!(track.kind, Kind::Video { .. }) { VIDEO } else { AUDIO };
            if !faro_codec::can_decode(track.codec) {
                continue;
            }
            // Si hay varias de la misma clase, la primera.
            self.lanes[index].get_or_insert_with(|| Lane::new(track.clone()));
        }
        self.lanes.iter().any(Option::is_some)
    }

    /// Las medidas de la imagen, según el archivo.
    pub fn size(&self) -> Option<(u32, u32)> {
        match self.lanes[VIDEO].as_ref()?.tracks.last()?.kind {
            Kind::Video { width, height } => Some((width, height)),
            Kind::Audio { .. } => None,
        }
    }
}

impl Shared {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cambia algo que le interesa a los demás.
    pub fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        state.changes += 1;
        let out = change(&mut state);
        drop(state);
        self.changed.notify_all();
        out
    }

    /// Cuenta algo a la página.
    pub fn tell(&self, news: News) {
        let mut state = self.lock();
        // De lo que se repite basta con decirlo una vez.
        let is_known = matches!(news, News::Frame | News::Tick | News::Progress) && state.news.contains(&news);
        if state.is_closed || is_known {
            return;
        }
        state.news.push_back(news);
        drop(state);
        (self.wake)();
    }
}

/// Un reproductor, visto desde la página. Al soltarlo se para.
pub(crate) struct Player {
    shared: Arc<Shared>,
    /// Lo que mide la imagen, según lo último que ha sabido la página.
    pub size: Option<(u32, u32)>,
    pub download: Option<Download>,
    /// Los `SourceBuffer`, si es la página quien trae los datos.
    pub feeds: Vec<Feed>,
}

impl Player {
    /// Uno sin nada. Sin `has_sound` no se oye nunca, y el tiempo lo marca el reloj del equipo.
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>, has_sound: bool) -> Player {
        let state = State { rate: 1.0, volume: 1.0, ..State::default() };
        let shared = Arc::new(Shared { state: Mutex::new(state), changed: Condvar::new(), wake });
        let own = shared.clone();
        let started = std::thread::Builder::new().name("vídeo".to_owned()).spawn(move || engine::run(&own, has_sound));
        if started.is_err() {
            shared.tell(News::Failed(3, "no se ha podido crear el hilo".to_owned()));
        }
        Player { shared, size: None, download: None, feeds: Vec::new() }
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Lo siguiente que haya pasado. Si es una imagen nueva, ya se sabe lo que mide.
    pub fn next(&mut self) -> Option<News> {
        let mut state = self.shared.lock();
        let news = state.news.pop_front()?;
        if news == News::Frame {
            self.size = state.frame.as_ref().map(|shown| shown.size());
        }
        Some(news)
    }

    /// La última imagen, aunque a la página no se le haya contado. Antes de la primera noticia no hay ninguna.
    pub fn picture(&self) -> Option<Arc<Shown>> {
        self.size?;
        self.shared.lock().frame.clone()
    }

    pub fn has_news(&self) -> bool {
        !self.shared.lock().news.is_empty()
    }

    /// Va a ese momento. La posición cambia ya; cuando se vea, se avisa.
    pub fn seek(&self, at: Time) {
        self.shared.change(|state| {
            (state.position, state.since, state.seek, state.is_ended) = (at, None, Some(at), false);
            state.stopped_at = None;
            // Lo que haya allí hay que volver a contarlo.
            state.ready = state.ready.min(1);
        });
        if let Some(download) = &self.download {
            download.follow(&self.shared, at);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.change(|state| {
            state.is_closed = true;
            state.lanes = [None, None];
            state.news.clear();
        });
    }
}
