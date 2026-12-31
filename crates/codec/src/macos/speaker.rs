//! El altavoz: una cola de AudioToolbox a la que se le van dando trozos cortos, y la cuenta de qué momento está sonando.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::fmt;
use std::ptr::{NonNull, null, null_mut};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use faro_media::{SECOND, Time};

use super::audio::StreamDescription;
use super::device;
use crate::mixer::{Mixer, Span};
use crate::sound::{Pair, RATES, Resampler, to_frames, to_stereo};
use crate::{Error, Sound};

type Queue = *mut c_void;

/// Un búfer de la cola. Los dos primeros campos no se pueden cambiar.
#[repr(C)]
struct Buffer {
    capacity: u32,
    data: *mut c_void,
    size: u32,
    context: *mut c_void,
    packet_capacity: u32,
    packets: *mut c_void,
    packet_count: u32,
}

#[repr(C)]
#[derive(Default)]
struct TimeStamp {
    sample: f64,
    host: u64,
    rate_scalar: f64,
    word_clock: u64,
    smpte: [u32; 6],
    flags: u32,
    reserved: u32,
}

type OutputProc = unsafe extern "C" fn(*mut c_void, Queue, *mut Buffer);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(
        format: *const StreamDescription,
        callback: OutputProc,
        context: *mut c_void,
        run_loop: *const c_void,
        mode: *const c_void,
        flags: u32,
        out: *mut Queue,
    ) -> i32;
    fn AudioQueueDispose(queue: Queue, now: u8) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, size: u32, out: *mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(queue: Queue, buffer: *mut Buffer, count: u32, packets: *const c_void) -> i32;
    fn AudioQueueStart(queue: Queue, at: *const TimeStamp) -> i32;
    fn AudioQueueStop(queue: Queue, now: u8) -> i32;
    fn AudioQueuePause(queue: Queue) -> i32;
    fn AudioQueueSetParameter(queue: Queue, parameter: u32, value: f32) -> i32;
    fn AudioQueueGetCurrentTime(queue: Queue, timeline: *const c_void, out: *mut TimeStamp, jump: *mut u8) -> i32;
}

/// Búferes de la cola. Con cuatro de dos centésimas, un cambio de velocidad se oye enseguida y al sistema le da tiempo a despertarse.
const BUFFERS: usize = 4;

/// Golpes del mezclador en cada búfer.
const HOPS: usize = 2;

/// Lo que tiene que haber para volver a sonar después de quedarse sin nada. Con menos, se oiría a trompicones.
const COMFORT: Time = 100_000;

/// Búferes que se espera a que haya bastante. Si no llega más, es que se está acabando, y se hace sonar lo que haya.
const PATIENCE: u32 = 6;

/// Si el reloj del aparato no avanza en este tiempo, es que no está sonando. Unos auriculares inalámbricos pueden tardar un par de segundos en empezar.
const STALLED: Duration = Duration::from_secs(4);

/// Lo que comparten el altavoz y el hilo de la cola.
struct Feed {
    mixer: Mixer,
    /// Qué momento lleva cada golpe, y en qué muestra de la cola empieza.
    spans: VecDeque<(u64, Span)>,
    /// Muestras que se le han dado a la cola desde que empezó.
    written: u64,
    /// Falso mientras se para: lo que devuelva la cola no se vuelve a llenar.
    is_open: bool,
    /// Búferes que se están llenando y aún no se han dado a la cola.
    filling: u32,
    /// Se ha quedado sin sonido, y cuántos búferes lleva esperando a que haya bastante.
    starved: Option<u32>,
    speed: f32,
}

impl Feed {
    /// Llena un búfer entero.
    fn fill(&mut self, out: &mut [Pair]) {
        let ready = (self.mixer.queued() as f64 / f64::from(self.speed)) as Time;
        let is_waiting = self.starved.is_some_and(|waited| ready == 0 || (ready < COMFORT && waited < PATIENCE));
        self.starved = is_waiting.then(|| self.starved.map_or(0, |waited| waited + u32::from(ready > 0)));
        for out in out.chunks_exact_mut(self.mixer.hop()) {
            let span = if self.starved.is_some() {
                out.fill([0.0; 2]);
                Span { from: self.mixer.position(), to: self.mixer.position(), frames: 0 }
            } else {
                self.mixer.run(out)
            };
            if span.frames < out.len() {
                self.starved.get_or_insert(0);
            }
            self.spans.push_back((self.written, span));
            self.written += out.len() as u64;
        }
        while self.spans.len() > (BUFFERS + 100) * HOPS {
            self.spans.pop_front();
        }
    }

    /// El momento de una muestra de la cola.
    fn time_at(&self, sample: u64) -> Time {
        let at = self.spans.partition_point(|(start, _)| *start <= sample);
        let Some((start, span)) = self.spans.get(at.saturating_sub(1)) else { return self.mixer.position() };
        let done = sample.saturating_sub(*start).min(span.frames as u64) as f64 / span.frames.max(1) as f64;
        span.from + ((span.to - span.from) as f64 * done) as Time
    }
}

type Shared = Mutex<Feed>;

fn lock(shared: &Shared) -> MutexGuard<'_, Feed> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lo que llama la cola, desde un hilo suyo, al acabar con un búfer.
unsafe extern "C" fn finished(context: *mut c_void, queue: Queue, buffer: *mut Buffer) {
    // SAFETY: `context` es el puntero del `Arc` que guarda `Speaker`, que no lo suelta hasta haber destruido la cola.
    let shared = unsafe { &*context.cast::<Shared>().cast_const() };
    // SAFETY: la cola acaba de devolver el búfer, que es de los que reservó `Speaker::new`: hasta que se le dé otra vez es solo nuestro.
    unsafe { refill(shared, queue, buffer) };
}

/// # Safety
///
/// `buffer` tiene que ser un búfer de esa cola, de los que reserva [`Speaker::new`], y no estar puesto en ella.
unsafe fn refill(shared: &Shared, queue: Queue, buffer: *mut Buffer) -> i32 {
    let mut feed = lock(shared);
    if !feed.is_open {
        return 0;
    }
    let len = feed.mixer.hop() * HOPS;
    // SAFETY: `data` apunta a la memoria del búfer, que mide `len` parejas y está alineada para cualquier cosa; quien llama garantiza que nadie más la usa. Los
    // números con decimales valen con cualquier contenido, y se escriben todos.
    unsafe {
        let out = std::slice::from_raw_parts_mut((*buffer).data.cast::<Pair>(), len);
        feed.fill(out);
        (*buffer).size = size_of_val(out) as u32;
        feed.filling += 1;
        // La cola tiene su propio candado, y al hilo que la llama no se le espera desde dentro: se suelta el nuestro antes.
        drop(feed);
        let status = AudioQueueEnqueueBuffer(queue, buffer, 0, null());
        lock(shared).filling -= 1;
        status
    }
}

/// Hace sonar lo que se le va dando, y dice qué momento está sonando.
///
/// Lo que se le da se guarda hasta que le toca. Se puede dar todo lo que se quiera por adelantado, hasta un minuto.
pub struct Speaker {
    queue: NonNull<c_void>,
    buffers: Vec<*mut Buffer>,
    shared: Arc<Shared>,
    rate: u32,
    resampler: Resampler,
    /// Se ha pedido que suene.
    is_playing: bool,
    /// La cola está en marcha, aunque esté en pausa.
    is_started: bool,
    /// El último momento que se ha dicho.
    last: Time,
    /// La última muestra que ha dado el reloj de la cola, y cuándo cambió.
    clock: (f64, Instant),
    /// Lo que tarda en oírse, y cuándo se preguntó.
    latency: (Time, Instant),
    has_failed: bool,
}

// SAFETY: las colas de AudioToolbox se pueden usar desde cualquier hilo. Los búferes solo se tocan cuando los devuelve la cola o cuando está parada.
unsafe impl Send for Speaker {}

impl fmt::Debug for Speaker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Speaker({} Hz, suena: {}, en {})", self.rate, self.is_playing, self.last)
    }
}

impl Speaker {
    /// Prepara la salida para un sonido de esa frecuencia y esos canales. Está en pausa hasta que se llama a [`play`](Self::play).
    ///
    /// Con más de dos canales se mezclan en dos.
    ///
    /// # Errors
    ///
    /// [`Error::NoOutput`] si el equipo no tiene por dónde sonar.
    pub fn new(rate: u32, channels: u32) -> Result<Speaker, Error> {
        if !RATES.contains(&rate) || !(1..=8).contains(&channels) {
            return Err(Error::Unsupported);
        }
        device::output().ok_or(Error::NoOutput)?;
        let mixer = Mixer::new(rate);
        let size = (mixer.hop() * HOPS * size_of::<Pair>()) as u32;
        let (spans, starved) = (VecDeque::new(), Some(0));
        let shared =
            Arc::new(Mutex::new(Feed { mixer, spans, written: 0, is_open: false, filling: 0, starved, speed: 1.0 }));
        let format = StreamDescription::floats(f64::from(rate), 2);
        let mut queue = null_mut();
        // SAFETY: la descripción está viva y se copia. El contexto vive lo que `shared`, que se queda `Speaker` y se suelta después de destruir la cola. Sin
        // bucle de sucesos, la cola avisa desde un hilo suyo.
        let status = unsafe {
            let context = Arc::as_ptr(&shared).cast_mut().cast();
            AudioQueueNewOutput(&raw const format, finished, context, null(), null(), 0, &raw mut queue)
        };
        let failed = |status| Error::System("abrir la salida de sonido", status);
        let queue = NonNull::new(queue).filter(|_| status == 0).ok_or(failed(status))?;
        let now = Instant::now();
        let mut speaker = Speaker {
            queue,
            buffers: Vec::with_capacity(BUFFERS),
            shared,
            rate,
            resampler: Resampler::default(),
            is_playing: false,
            is_started: false,
            last: 0,
            clock: (0.0, now),
            latency: (device::latency(), now),
            has_failed: false,
        };
        for _ in 0..BUFFERS {
            let mut buffer = null_mut();
            // SAFETY: la cola está viva. Los búferes son suyos, y se van con ella.
            let status = unsafe { AudioQueueAllocateBuffer(queue.as_ptr(), size, &raw mut buffer) };
            if status != 0 || buffer.is_null() {
                return Err(failed(status));
            }
            speaker.buffers.push(buffer);
        }
        Ok(speaker)
    }

    /// Añade sonido detrás del que hay.
    ///
    /// Un hueco de hasta diez segundos con el anterior se rellena con silencio. Si es mayor, o si el momento es anterior, suena seguido y
    /// [`position`](Self::position) salta al llegar. Si la frecuencia no es la de este altavoz, se cambia.
    ///
    /// # Errors
    ///
    /// - [`Error::Full`] si ya hay un minuto esperando. No se ha añadido.
    /// - [`Error::NoOutput`] si la salida ha dejado de funcionar. [`play`](Self::play) lo intenta de nuevo.
    pub fn push(&mut self, sound: &Sound) -> Result<(), Error> {
        if self.has_failed {
            return Err(Error::NoOutput);
        }
        if !RATES.contains(&sound.rate) {
            // Ningún descodificador da esto: no hay nada que oír.
            return Ok(());
        }
        if !lock(&self.shared).mixer.has_room() {
            return Err(Error::Full);
        }
        // El trabajo se hace sin el candado, para no hacer esperar a la cola.
        let pairs = to_stereo(&sound.samples, sound.channels as usize);
        let pairs = self.resampler.run(pairs, sound.rate, self.rate);
        lock(&self.shared).mixer.push(sound.at, &pairs);
        Ok(())
    }

    /// Empieza a sonar, o sigue donde se dejó. Si no hay nada que sonar, espera a que lo haya.
    ///
    /// Despertar al aparato puede tardar casi una décima de segundo, y esto no vuelve hasta entonces.
    ///
    /// # Errors
    ///
    /// Si la salida no arranca.
    pub fn play(&mut self) -> Result<(), Error> {
        if self.has_failed {
            self.stop();
            self.has_failed = false;
        }
        if !self.is_started {
            self.prime()?;
        }
        // SAFETY: la cola está viva. Sin momento de empezar, empieza ya.
        let status = unsafe { AudioQueueStart(self.queue.as_ptr(), null()) };
        if status != 0 {
            self.stop();
            return Err(if device::output().is_some() {
                Error::System("arrancar el sonido", status)
            } else {
                Error::NoOutput
            });
        }
        self.is_playing = true;
        self.clock.1 = Instant::now();
        Ok(())
    }

    /// Le da a la cola todos sus búferes, llenos.
    fn prime(&mut self) -> Result<(), Error> {
        let mut feed = lock(&self.shared);
        feed.spans.clear();
        (feed.written, feed.is_open, feed.starved) = (0, true, Some(0));
        // Lo que ya esté esperando suena desde el primer búfer.
        if feed.mixer.queued() > 0 {
            feed.starved = Some(PATIENCE);
        }
        drop(feed);
        self.is_started = true;
        for buffer in &self.buffers {
            // SAFETY: la cola está parada, así que los búferes que reservó `new` están libres.
            let status = unsafe { refill(&self.shared, self.queue.as_ptr(), *buffer) };
            if status != 0 {
                self.stop();
                return Err(Error::System("preparar el sonido", status));
            }
        }
        Ok(())
    }

    /// Para la cola y recupera sus búferes.
    fn stop(&mut self) {
        // El hilo de la cola puede estar a punto de devolverle un búfer. Se le deja acabar, o ese búfer seguiría puesto después de parar.
        for _ in 0..100 {
            let mut feed = lock(&self.shared);
            feed.is_open = false;
            if feed.filling == 0 {
                break;
            }
            drop(feed);
            sleep(Duration::from_millis(1));
        }
        // SAFETY: la cola está viva. Al parar «ya», cuando vuelve los búferes están libres y no hay avisos pendientes. No se tiene echado el candado que
        // necesitan esos avisos.
        unsafe { AudioQueueStop(self.queue.as_ptr(), 1) };
        self.is_started = false;
        self.clock = (0.0, Instant::now());
    }

    /// Deja de sonar sin perder el sitio.
    pub fn pause(&mut self) {
        if self.is_started {
            // SAFETY: la cola está viva.
            unsafe { AudioQueuePause(self.queue.as_ptr()) };
        }
        // Tarda un poco en callarse: el sitio es donde se ha quedado, no donde estaba al pedirlo.
        self.position();
        self.is_playing = false;
    }

    /// Olvida todo lo que falte por sonar, para seguir en otro sitio. Si estaba sonando, seguirá en cuanto se le dé algo.
    ///
    /// Hasta entonces, [`position`](Self::position) se queda donde estaba. Tarda unas centésimas de segundo.
    pub fn clear(&mut self) {
        self.position();
        self.stop();
        let mut feed = lock(&self.shared);
        feed.mixer.clear();
        feed.mixer.set_position(self.last);
        feed.spans.clear();
        drop(feed);
        self.resampler = Resampler::default();
        if self.is_playing && self.play().is_err() {
            self.has_failed = true;
        }
    }

    /// De 0 (nada) a 1 (todo). Se nota al momento.
    pub fn set_volume(&mut self, volume: f32) {
        const VOLUME: u32 = 1;
        let volume = if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 0.0 };
        // SAFETY: la cola está viva y el valor está entre los que admite.
        unsafe { AudioQueueSetParameter(self.queue.as_ptr(), VOLUME, volume) };
    }

    /// Cuántas veces más deprisa, de 0,25 a 4. El tono no cambia. Tarda menos de una décima de segundo en notarse.
    pub fn set_rate(&mut self, rate: f32) {
        let rate = if rate.is_finite() { rate.clamp(0.25, 4.0) } else { 1.0 };
        let mut feed = lock(&self.shared);
        feed.speed = rate;
        feed.mixer.set_speed(rate);
    }

    /// La muestra de la cola que se está oyendo.
    fn heard(&mut self) -> Option<u64> {
        if !self.is_started {
            return None;
        }
        let mut now = TimeStamp::default();
        // SAFETY: la cola está viva y `now` es un `AudioTimeStamp` nuestro. Los otros dos pueden ser nulos.
        let status = unsafe { AudioQueueGetCurrentTime(self.queue.as_ptr(), null(), &raw mut now, null_mut()) };
        let sample = if status == 0 && now.sample.is_finite() { now.sample.max(0.0) } else { self.clock.0 };
        if sample != self.clock.0 {
            self.clock = (sample, Instant::now());
        } else if self.is_playing && self.clock.1.elapsed() > STALLED {
            self.has_failed = true;
        }
        if self.latency.1.elapsed() > Duration::from_secs(1) {
            self.latency = (device::latency(), Instant::now());
        }
        Some((sample as u64).saturating_sub(to_frames(self.latency.0, self.rate) as u64))
    }

    /// El momento que se está oyendo ahora mismo, contando lo que tarda el aparato. Es el reloj por el que se tiene que guiar el vídeo.
    ///
    /// Avanza a la velocidad de [`set_rate`](Self::set_rate). Se para en pausa y cuando falta sonido.
    pub fn position(&mut self) -> Time {
        if self.is_playing || !self.is_started {
            let heard = self.heard();
            let feed = lock(&self.shared);
            let now = heard.map_or_else(|| feed.mixer.position(), |sample| feed.time_at(sample));
            // El reloj del aparato puede retroceder un poco al ajustarse. El del vídeo, no.
            if !(self.last.saturating_sub(SECOND / 10)..self.last).contains(&now) {
                self.last = now;
            }
        }
        self.last
    }

    /// Cuánto falta por sonar, a velocidad normal.
    pub fn queued(&mut self) -> Time {
        let heard = self.heard();
        let feed = lock(&self.shared);
        let given = heard.map_or(0, |sample| {
            let ahead = feed.spans.iter().filter(|(start, span)| start + span.frames as u64 > sample);
            ahead.map(|(start, span)| span.to - if *start > sample { span.from } else { feed.time_at(sample) }).sum()
        });
        feed.mixer.queued() + given
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        lock(&self.shared).is_open = false;
        // SAFETY: está viva y no se vuelve a usar. Al destruirla «ya», cuando vuelve no queda nadie usando los búferes ni `shared`, que se suelta después.
        unsafe { AudioQueueDispose(self.queue.as_ptr(), 1) };
    }
}
