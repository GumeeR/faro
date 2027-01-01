//! El hilo de un reproductor: descodifica un poco por delante, hace sonar el audio y enseña cada imagen cuando le toca.

use std::collections::VecDeque;
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use faro_codec::{AudioDecoder, Error, Frame, Speaker, VideoDecoder};
use faro_media::{SECOND, Sample, Time, Track};
use faro_paint::Film as _;

use super::{AUDIO, News, Shared, Shown, State, VIDEO};

/// Las imágenes que se tienen preparadas. En 4K cada una son 12 MB.
const MAX_FRAMES: usize = 4;

/// El sonido que se tiene preparado.
const SOUND_AHEAD: Time = SECOND * 2 / 5;

/// Cada cuánto se avisa de que el tiempo pasa (HTML §4.8.11.8: entre 15 y 250 ms).
const TICK: Duration = Duration::from_millis(250);

/// Cada cuánto se mira si el chip ya ha terminado una imagen que hace falta.
const POLL: Duration = Duration::from_millis(4);

/// Muestras seguidas que se pueden perder antes de darlo por roto.
const MAX_BAD: u32 = 60;

/// Con cuánto adelanto se enseña una imagen: lo que se tarda en pintarla.
const EARLY: Time = 4_000;

struct Images {
    decoder: VideoDecoder,
    version: u32,
    /// La última muestra que se le ha dado.
    fed: Option<Time>,
    ready: VecDeque<Frame>,
    is_flushed: bool,
}

struct Sounds {
    decoder: AudioDecoder,
    version: u32,
    fed: Option<Time>,
    /// Hasta cuándo hay sonido entregado.
    until: Time,
}

struct Engine<'a> {
    shared: &'a Arc<Shared>,
    has_sound: bool,
    images: Option<Images>,
    sounds: Option<Sounds>,
    speaker: Option<Speaker>,
    /// El aparato ha fallado: se sigue sin sonido.
    is_mute: bool,
    /// Dónde estaba el reloj del equipo y desde cuándo corre, para cuando no lo marca el sonido.
    base: Time,
    since: Option<Instant>,
    rate: f32,
    volume: f32,
    /// Se está yendo a ese momento.
    target: Option<Time>,
    /// Hay una imagen puesta desde el último salto.
    has_picture: bool,
    last_tick: Instant,
    bad: u32,
}

/// Lo que se ha leído del estado en una vuelta.
struct Turn {
    wants_to_run: bool,
    is_hidden: bool,
    /// Ya se sabe lo que lleva, y no hay nada que ver.
    is_only_sound: bool,
    changes: u64,
}

pub(super) fn run(shared: &Arc<Shared>, has_sound: bool) {
    let mut engine = Engine {
        shared,
        has_sound,
        images: None,
        sounds: None,
        speaker: None,
        is_mute: false,
        base: 0,
        since: None,
        rate: 1.0,
        volume: 1.0,
        target: Some(0),
        has_picture: false,
        last_tick: Instant::now(),
        bad: 0,
    };
    loop {
        let Some(turn) = engine.listen() else { return };
        let mut wait = engine.feed_images();
        engine.feed_sounds();
        wait = wait.min(engine.show(&turn));
        wait = wait.min(engine.settle(&turn));
        let state = shared.lock();
        if state.is_closed {
            return;
        }
        let wait = wait.min(if engine.since.is_some() { Duration::from_millis(100) } else { Duration::from_secs(60) });
        if state.changes == turn.changes && !wait.is_zero() {
            drop(shared.changed.wait_timeout(state, wait).unwrap_or_else(PoisonError::into_inner));
        }
    }
}

impl Engine<'_> {
    /// Recoge lo que pide la página. `None` si hay que terminar.
    fn listen(&mut self) -> Option<Turn> {
        let mut state = self.shared.lock();
        if state.is_closed {
            return None;
        }
        let seek = state.seek.take();
        let (rate, volume) = (state.rate, state.volume);
        let turn = Turn {
            wants_to_run: state.is_playing && !state.is_ended && !state.is_held,
            is_hidden: state.is_hidden,
            changes: state.changes,
            is_only_sound: state.lanes[VIDEO].is_none() && state.lanes[AUDIO].is_some(),
        };
        drop(state);
        if let Some(at) = seek {
            self.jump(at);
        }
        if rate != self.rate {
            self.base = self.now();
            self.since = self.since.map(|_| Instant::now());
            self.rate = rate;
            if let Some(speaker) = &mut self.speaker {
                speaker.set_rate(rate);
            }
        }
        if volume != self.volume {
            self.volume = volume;
            if let Some(speaker) = &mut self.speaker {
                speaker.set_volume(volume);
            }
        }
        Some(turn)
    }

    /// Deja puesto el descodificador de imagen que necesita una muestra. Falso si no se puede.
    fn set_images(&mut self, version: u32) -> bool {
        if self.images.as_ref().is_some_and(|own| own.version == version) {
            return true;
        }
        let Some(track) = self.track(VIDEO, version) else { return false };
        match VideoDecoder::new(&track) {
            Ok(decoder) => {
                // Al cambiar de calidad se acaba de enseñar lo que ya estaba hecho con la anterior.
                let ready = self.images.take().map(|mut old| {
                    old.decoder.flush();
                    while let Some(frame) = old.decoder.next_frame() {
                        old.ready.push_back(frame);
                    }
                    old.ready
                });
                let ready = ready.unwrap_or_default();
                self.images = Some(Images { decoder, version, fed: None, ready, is_flushed: false });
                true
            }
            Err(error) => {
                self.give_up(VIDEO, &error);
                false
            }
        }
    }

    fn set_sounds(&mut self, version: u32) -> bool {
        if self.sounds.as_ref().is_some_and(|own| own.version == version) {
            return true;
        }
        let Some(track) = self.track(AUDIO, version) else { return false };
        match AudioDecoder::new(&track) {
            Ok(decoder) => {
                let old = self.sounds.take();
                let format = |decoder: &AudioDecoder| (decoder.rate(), decoder.channels());
                if old.as_ref().is_some_and(|old| format(&old.decoder) != format(&decoder)) {
                    self.base = self.now();
                    self.speaker = None;
                }
                let until = old.map_or(Time::MIN, |old| old.until);
                self.sounds = Some(Sounds { decoder, version, fed: None, until });
                true
            }
            Err(error) => {
                self.give_up(AUDIO, &error);
                false
            }
        }
    }

    fn track(&self, index: usize, version: u32) -> Option<Track> {
        self.shared.lock().lanes[index].as_ref()?.tracks.get(version as usize).cloned()
    }

    /// Una pista no se puede descodificar: se sigue con la otra, si la hay.
    fn give_up(&mut self, index: usize, error: &Error) {
        let is_alone = self.shared.change(|state| {
            state.lanes[index] = None;
            state.lanes.iter().all(Option::is_none)
        });
        match index {
            VIDEO => self.images = None,
            _ => self.sounds = None,
        }
        if is_alone {
            self.shared.tell(News::Failed(3, error.to_string()));
        }
    }

    fn jump(&mut self, at: Time) {
        if let Some(images) = &mut self.images {
            images.decoder.reset();
            images.ready.clear();
            (images.fed, images.is_flushed) = (None, false);
        }
        if let Some(sounds) = &mut self.sounds {
            sounds.decoder.reset();
            (sounds.fed, sounds.until) = (None, Time::MIN);
        }
        if let Some(speaker) = &mut self.speaker {
            speaker.pause();
            speaker.clear();
        }
        (self.base, self.since, self.target, self.has_picture) = (at, None, Some(at), false);
    }

    /// El momento que se está viendo.
    fn now(&mut self) -> Time {
        let Some(since) = self.since else { return self.base };
        if let (Some(speaker), Some(sounds)) = (&mut self.speaker, &self.sounds)
            && sounds.fed.is_some()
        {
            let heard = speaker.position();
            // Cuando se acaba el sonido, el reloj del aparato se para, pero a la imagen le puede quedar un poco.
            if heard + SECOND / 20 < sounds.until {
                if heard > self.base {
                    (self.base, self.since) = (heard, Some(Instant::now()));
                }
                return self.base;
            }
        }
        self.base + (since.elapsed().as_secs_f64() * f64::from(self.rate) * SECOND as f64) as Time
    }

    /// La muestra que toca dar a un descodificador, y si ya no hay más. `version` es la configuración de la última que se le dio.
    fn next_sample(&self, index: usize, fed: Option<Time>, version: u32, from: Time) -> (Option<Sample>, bool) {
        let state = self.shared.lock();
        let Some(lane) = &state.lanes[index] else { return (None, true) };
        let start = |at: Time| lane.store.start_for(at).and_then(|order| lane.store.get(order));
        let sample = match fed {
            None => start(from),
            Some(fed) => match lane.store.next(Some(fed)) {
                // Con otra configuración hay que empezar por una clave, aunque sea volver un poco atrás.
                Some(next) if next.track != version && !next.is_key => start(next.at),
                next => next,
            },
        };
        let is_last = state.is_complete && fed.is_some() && fed >= lane.store.last();
        (sample.cloned(), sample.is_none() && (is_last || (state.is_complete && lane.store.is_empty())))
    }

    /// Mantiene unas cuantas imágenes preparadas. Devuelve cuánto se puede esperar.
    fn feed_images(&mut self) -> Duration {
        loop {
            if self.take_frames() >= MAX_FRAMES {
                return Duration::MAX;
            }
            let from = self.target.unwrap_or(self.base);
            let (fed, version) = self.images.as_ref().map_or((None, 0), |own| (own.fed, own.version));
            let (sample, is_over) = self.next_sample(VIDEO, fed, version, from);
            let Some(sample) = sample else {
                let Some(images) = &mut self.images else { return Duration::MAX };
                if is_over && !images.is_flushed {
                    images.is_flushed = true;
                    images.decoder.flush();
                    continue;
                }
                return if images.is_flushed || images.fed.is_none() { Duration::MAX } else { POLL };
            };
            if !self.set_images(sample.track) {
                return Duration::MAX;
            }
            let Some(images) = &mut self.images else { return Duration::MAX };
            match images.decoder.decode(&sample) {
                Ok(()) => self.bad = 0,
                Err(Error::Full) => return POLL,
                Err(error) => {
                    self.bad += 1;
                    if self.bad > MAX_BAD || matches!(error, Error::Unsupported | Error::TooLarge) {
                        self.give_up(VIDEO, &error);
                        return Duration::ZERO;
                    }
                }
            }
            (images.fed, images.is_flushed) = (Some(sample.order), false);
        }
    }

    /// Recoge las imágenes que estén hechas y dice cuántas hay preparadas.
    fn take_frames(&mut self) -> usize {
        let Some(images) = &mut self.images else { return 0 };
        // Lo de antes del momento al que se va hace falta para descodificar, no para verse. La última se guarda por si no hay ninguna más.
        let target = self.target.filter(|_| !self.has_picture);
        let is_early = |frame: &Frame| target.is_some_and(|target| frame.at + frame.duration.max(1) <= target);
        while images.ready.len() < MAX_FRAMES || images.ready.front().is_some_and(is_early) {
            let Some(frame) = images.decoder.next_frame() else { break };
            images.ready.push_back(frame);
            while images.ready.len() > 1 && is_early(&images.ready[0]) {
                images.ready.pop_front();
            }
        }
        if images.ready.len() == 1 && is_early(&images.ready[0]) { 0 } else { images.ready.len() }
    }

    /// Mantiene algo de sonido preparado.
    fn feed_sounds(&mut self) {
        if !self.has_sound || self.is_mute || (self.since.is_none() && self.speaker.is_none() && self.target.is_some())
        {
            return;
        }
        let from = self.base;
        while self.speaker.as_mut().map_or(0, Speaker::queued) < SOUND_AHEAD {
            let (fed, version, until) =
                self.sounds.as_ref().map_or((None, 0, Time::MIN), |own| (own.fed, own.version, own.until));
            let from = from.max(until);
            let Some(sample) = self.next_sample(AUDIO, fed, version, from).0 else { break };
            if !self.set_sounds(sample.track) {
                break;
            }
            let Some(sounds) = &mut self.sounds else { break };
            sounds.fed = Some(sample.order);
            let Ok(sound) = sounds.decoder.decode(&sample) else { continue };
            // Al cambiar de calidad se vuelve a empezar un poco antes: eso ya ha sonado.
            if sound.frames() == 0 || sound.at + sound.duration() <= from {
                continue;
            }
            if self.speaker.is_none() {
                match Speaker::new(sounds.decoder.rate(), sounds.decoder.channels()) {
                    Ok(mut speaker) => {
                        speaker.set_volume(self.volume);
                        speaker.set_rate(self.rate);
                        if self.since.is_some() && speaker.play().is_err() {
                            self.is_mute = true;
                            break;
                        }
                        self.speaker = Some(speaker);
                    }
                    Err(_) => {
                        self.is_mute = true;
                        break;
                    }
                }
            }
            sounds.until = sound.at + sound.duration();
            if self.speaker.as_mut().is_some_and(|speaker| speaker.push(&sound).is_err()) {
                break;
            }
        }
        if self.is_mute {
            self.speaker = None;
        }
    }

    /// Enseña la imagen que toca. Devuelve cuánto falta para la siguiente.
    fn show(&mut self, turn: &Turn) -> Duration {
        let now = self.target.unwrap_or_else(|| self.now());
        let Some(images) = &mut self.images else {
            self.has_picture = turn.is_only_sound;
            return Duration::MAX;
        };
        let (mut found, mut passed) = (None, 0);
        if self.has_picture {
            while images.ready.front().is_some_and(|frame| frame.at <= now + EARLY) {
                found = images.ready.pop_front();
                passed += 1;
            }
        } else {
            // La primera después de un salto se enseña aunque empiece un poco después.
            let covers = |frame: &Frame| frame.at + frame.duration.max(1) > now;
            let is_over = images.is_flushed && images.decoder_is_empty();
            if images.ready.front().is_some_and(|frame| covers(frame) || is_over) {
                found = images.ready.pop_front();
            } else if is_over && images.ready.is_empty() {
                // No ha salido bien ninguna y no quedan más: se sigue sin ella, que esperarla sería para siempre.
                self.has_picture = true;
                return Duration::ZERO;
            }
        }
        if let Some(frame) = found {
            if !turn.is_hidden || !self.has_picture {
                let picture = Arc::new(Shown::new(frame, self.shared));
                let mut state = self.shared.lock();
                let is_same_size = state.frame.as_ref().is_some_and(|old| old.size() == picture.size());
                (state.frame, state.shown_frames) = (Some(picture), state.shown_frames + 1);
                state.dropped_frames += passed.max(1) - 1;
                let (watcher, is_followed) = (state.watcher.clone(), state.is_followed);
                drop(state);
                if watcher.is_none() || is_followed || !is_same_size {
                    self.shared.tell(News::Frame);
                }
                if let Some(watcher) = watcher {
                    watcher();
                }
            }
            self.has_picture = true;
            return Duration::ZERO;
        }
        match images.ready.front() {
            Some(next) if self.since.is_some() => {
                let left = (next.at - EARLY - now).max(0) as f64 / f64::from(self.rate.max(0.05));
                Duration::from_micros(left as u64).max(Duration::from_millis(1))
            }
            _ => Duration::MAX,
        }
    }

    /// Pone en marcha o para, y cuenta cómo está todo.
    fn settle(&mut self, turn: &Turn) -> Duration {
        let now = self.now();
        let is_done = turn.wants_to_run && self.target.is_none() && self.is_over(now);
        let mut state = self.shared.lock();
        if state.seek.is_some() {
            return Duration::ZERO;
        }
        let now = state.stopped_at.unwrap_or(now);
        if !turn.wants_to_run {
            state.stopped_at = None;
        }
        state.position = now;
        let old = state.ready;
        let ready = state.readiness(self.has_picture);
        state.ready = ready;
        let is_there = self.target.is_some() && self.has_picture && ready >= 2;
        let should_run = turn.wants_to_run && ready >= 3 && !is_done;
        drop(state);
        if old != ready {
            self.shared.tell(News::Ready(ready));
        }
        if is_there {
            self.target = None;
            self.shared.tell(News::Seeked);
        }
        if should_run != self.since.is_some() {
            self.set_running(should_run, now);
        }
        let mut state = self.shared.lock();
        state.since = self.since.filter(|_| state.stopped_at.is_none()).map(|_| Instant::now());
        drop(state);
        if is_done {
            self.finish();
        } else if should_run && self.last_tick.elapsed() >= TICK {
            self.last_tick = Instant::now();
            self.shared.tell(News::Tick);
        }
        if should_run && self.target.is_none() && old != ready { Duration::ZERO } else { Duration::MAX }
    }

    fn set_running(&mut self, is_running: bool, now: Time) {
        self.base = now;
        self.since = is_running.then(Instant::now);
        if let Some(speaker) = &mut self.speaker {
            if !is_running {
                speaker.pause();
            } else if speaker.play().is_err() {
                (self.speaker, self.is_mute) = (None, true);
            }
        }
    }

    /// Ya no queda nada que enseñar ni que oír.
    fn is_over(&mut self, now: Time) -> bool {
        let state: &State = &self.shared.lock();
        if !state.is_complete || state.lanes.iter().all(Option::is_none) {
            return false;
        }
        let end = |lane: &super::Lane| lane.store.ranges().last().map_or(0, |span| span.end);
        state.lanes.iter().flatten().all(|lane| end(lane) <= now + SECOND / 100)
    }

    fn finish(&mut self) {
        let end = self.shared.change(|state| {
            let end = state.duration.unwrap_or(state.position);
            (state.is_ended, state.position, state.since) = (true, end, None);
            end
        });
        self.set_running(false, end);
        self.shared.tell(News::Ended);
    }
}

impl Images {
    /// El descodificador ha dado todo lo que tenía.
    fn decoder_is_empty(&mut self) -> bool {
        match self.decoder.next_frame() {
            Some(frame) => {
                self.ready.push_back(frame);
                false
            }
            None => true,
        }
    }
}
