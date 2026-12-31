//! La descarga de un archivo de vídeo o de audio: por dónde va, y desde dónde hay que seguir.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use faro_http::{Canceller, Event};
use faro_media::{Demuxer, Error, SECOND, Sample, Time};

use super::{AUDIO, News, Shared, State, VIDEO};
use crate::network::StreamSink;

/// Lo que se guarda por delante de lo que se está viendo. Al llegar aquí se deja de leer, y es el servidor el que para.
const MAX_AHEAD: usize = 48 << 20;

/// Y lo que se guarda de uno que nadie ha puesto en marcha.
const MAX_IDLE: usize = 2 << 20;

/// Lo que se conserva de lo ya visto, por si se vuelve atrás.
const KEPT_BEHIND: Time = 20 * SECOND;

/// Cuántas veces seguidas se vuelve a intentar sin que llegue nada nuevo.
const MAX_RETRIES: u32 = 4;

/// Un archivo que se está descargando.
pub(crate) struct Download {
    inner: Arc<Inner>,
    canceller: Option<Canceller>,
}

struct Inner {
    demuxer: Mutex<Demuxer>,
    /// Cuál es la petición buena: las anteriores ya no cuentan.
    turn: AtomicU32,
    /// Por qué momento va lo que se descarga.
    reached: AtomicU64,
    /// El servidor sabe mandar solo una parte.
    can_range: std::sync::atomic::AtomicBool,
    failures: AtomicU32,
}

impl Download {
    pub fn new() -> Download {
        let inner = Inner {
            demuxer: Mutex::default(),
            turn: AtomicU32::new(0),
            reached: AtomicU64::new(0),
            can_range: false.into(),
            failures: AtomicU32::new(0),
        };
        Download { inner: Arc::new(inner), canceller: None }
    }

    /// Prepara otra petición, que empieza en esa posición, y corta la que hubiera.
    pub fn restart(&mut self, shared: &Arc<Shared>, from: u64) -> StreamSink {
        self.stop();
        let turn = self.inner.turn.load(Ordering::SeqCst);
        self.inner.demuxer().jump(from);
        shared.change(|state| state.is_complete = false);
        let mut stream = Stream { inner: self.inner.clone(), shared: shared.clone(), turn, from, is_over: false };
        Box::new(move |event| stream.hear(event))
    }

    pub fn set_canceller(&mut self, canceller: Canceller) {
        self.canceller = Some(canceller);
    }

    /// Todo de una vez, para lo que no viene de la red.
    pub fn fill(&self, shared: &Arc<Shared>, bytes: &[u8]) {
        let turn = self.inner.turn.load(Ordering::SeqCst);
        let mut stream = Stream { inner: self.inner.clone(), shared: shared.clone(), turn, from: 0, is_over: false };
        stream.take(bytes, true);
        stream.finish();
    }

    /// Se quiere ver ese momento: si no se tiene ni va a llegar por donde se va descargando, se pide desde donde haga falta.
    pub fn follow(&self, shared: &Shared, at: Time) {
        let reached = self.inner.reached.load(Ordering::SeqCst) as Time;
        let state = shared.lock();
        let have = state.buffered().into_iter().find(|span| span.contains(&at));
        // Lo que se está descargando es la continuación de lo que se va a ver.
        let is_next = have.as_ref().is_some_and(|span| reached >= span.end - SECOND && reached <= span.end + SECOND);
        let is_whole = have.is_some() && state.is_complete && state.duration.is_none_or(|end| at < end) && is_next;
        drop(state);
        if is_next || is_whole {
            return;
        }
        let from = have.map_or(at, |span| span.end);
        let is_close = (reached - 2 * SECOND..reached + 10 * SECOND).contains(&from);
        let place = if self.inner.can_range.load(Ordering::SeqCst) { self.inner.demuxer().locate(from) } else { None };
        match place {
            Some(place) if !is_close => shared.tell(News::Want(place)),
            // Sin índice solo se puede ir hacia atrás empezando otra vez.
            None if from < reached - 2 * SECOND => shared.tell(News::Want(0)),
            _ => {}
        }
    }

    fn stop(&mut self) {
        self.inner.turn.fetch_add(1, Ordering::SeqCst);
        if let Some(canceller) = self.canceller.take() {
            canceller.cancel();
        }
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Inner {
    fn demuxer(&self) -> std::sync::MutexGuard<'_, Demuxer> {
        self.demuxer.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Una respuesta que va llegando, en el hilo de la conexión.
struct Stream {
    inner: Arc<Inner>,
    shared: Arc<Shared>,
    turn: u32,
    from: u64,
    is_over: bool,
}

impl Stream {
    fn is_old(&self) -> bool {
        self.is_over || self.inner.turn.load(Ordering::SeqCst) != self.turn
    }

    fn hear(&mut self, event: Event) {
        if self.is_old() {
            return;
        }
        match event {
            Event::Response(head) => {
                let is_part = head.status == 206;
                if !is_part && head.status != 200 {
                    self.fail(4, format!("el servidor contesta con un {}", head.status));
                    return;
                }
                let accepts = head.headers.iter().any(|(name, value)| {
                    name.eq_ignore_ascii_case("accept-ranges") && value.trim().eq_ignore_ascii_case("bytes")
                });
                self.inner.can_range.store(is_part || accepts, Ordering::SeqCst);
                if !is_part && self.from > 0 {
                    // Lo manda entero aunque se le haya pedido una parte.
                    self.inner.demuxer().jump(0);
                }
            }
            Event::Data(bytes) => {
                self.take(&bytes, false);
                self.wait_for_room();
            }
            Event::End => self.finish(),
            Event::Failed(error) => {
                let place = self.inner.demuxer().position();
                let failures = self.inner.failures.fetch_add(1, Ordering::SeqCst);
                // Una conexión que se corta a la mitad es corriente: se sigue por donde iba.
                if place > 0 && failures < MAX_RETRIES && self.inner.can_range.load(Ordering::SeqCst) {
                    self.is_over = true;
                    self.shared.tell(News::Want(place));
                } else {
                    self.fail(if self.shared.lock().ready == 0 { 4 } else { 2 }, error.to_string());
                }
            }
        }
    }

    fn fail(&mut self, code: u8, why: String) {
        self.is_over = true;
        self.shared.tell(News::Failed(code, why));
    }

    /// Lee otro trozo y guarda las muestras que traiga.
    fn take(&mut self, bytes: &[u8], is_whole: bool) {
        self.inner.failures.store(0, Ordering::SeqCst);
        let mut demuxer = self.inner.demuxer();
        let had_header = demuxer.header().is_some();
        let done = demuxer.push(bytes);
        let samples: Vec<_> = std::iter::from_fn(|| demuxer.next_sample()).collect();
        let header = demuxer.header().filter(|_| !had_header).cloned();
        let wants = demuxer.wants().filter(|_| !is_whole && self.inner.can_range.load(Ordering::SeqCst));
        drop(demuxer);
        if let Some(header) = header {
            let is_fine = self.shared.change(|state| {
                state.duration = header.duration;
                state.set_tracks(&header)
            });
            if !is_fine {
                self.fail(4, "no se sabe descodificar ninguna de sus pistas".to_owned());
                return;
            }
            self.shared.tell(News::Metadata);
        }
        if !samples.is_empty() {
            let reached = samples.iter().map(|sample| sample.at + sample.duration).max().unwrap_or(0);
            self.inner.reached.store(reached.max(0) as u64, Ordering::SeqCst);
            self.shared.change(|state| {
                for sample in samples {
                    let mut lanes = state.lanes.iter_mut().flatten();
                    if let Some(lane) = lanes.find(|lane| lane.tracks[0].id == sample.track) {
                        lane.store.insert(Sample { track: 0, ..sample });
                    }
                }
            });
            self.shared.tell(News::Progress);
        }
        if let Err(error) = done {
            let code = if error == Error::Unknown || error == Error::Encrypted { 4 } else { 3 };
            self.fail(code, error.to_string());
        } else if let Some(place) = wants {
            self.is_over = true;
            self.shared.tell(News::Want(place));
        }
    }

    /// Si ya hay mucho guardado, espera a que se vea. Mientras tanto la conexión no lee.
    fn wait_for_room(&self) {
        let mut state = self.shared.lock();
        let is_full = |state: &State| bytes(state) > if state.has_played { MAX_AHEAD } else { MAX_IDLE };
        while !self.is_old() && !state.is_closed && is_full(&state) {
            let keep = state.now() - KEPT_BEHIND;
            state.lanes.iter_mut().flatten().for_each(|lane| lane.store.forget_before(keep));
            if !is_full(&state) {
                break;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, Duration::from_millis(250))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn finish(&mut self) {
        if self.is_old() {
            return;
        }
        if self.inner.demuxer().header().is_none() {
            self.fail(4, "el archivo se acaba antes de decir qué es".to_owned());
            return;
        }
        self.is_over = true;
        self.shared.change(|state| {
            state.is_complete = true;
            // Lo que dura de verdad, si el archivo no lo dice.
            let end =
                [VIDEO, AUDIO].iter().filter_map(|i| state.lanes[*i].as_ref()?.store.ranges().last()).map(|s| s.end);
            state.duration = state.duration.or(end.max());
        });
        self.shared.tell(News::Loaded);
    }
}

fn bytes(state: &State) -> usize {
    state.lanes.iter().flatten().map(|lane| lane.store.bytes()).sum()
}
