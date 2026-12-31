//! Lo que mete la propia página por trozos: un `SourceBuffer` de Media Source Extensions.

use std::ops::Range;

use faro_media::{Demuxer, Error, Kind, SECOND, Sample, Time};

use super::{AUDIO, Lane, Shared, State, VIDEO};

/// Lo que puede guardar un documento por delante y por detrás. Es más o menos lo que deja Chromium: las webs cuentan con ello.
const MAX_BYTES: [usize; 2] = [120 << 20, 12 << 20];

/// Lo que no se tira de lo ya visto, si se puede evitar.
const KEPT_BEHIND: Time = 10 * SECOND;

/// Dónde deja la página lo que mete.
#[derive(Clone, Debug)]
pub(crate) struct Placing {
    /// Lo que se suma a las horas.
    pub offset: Time,
    /// Lo de fuera se tira.
    pub window: Range<Time>,
    /// Cada trozo va detrás del anterior, digan lo que digan sus horas.
    pub is_sequence: bool,
}

/// Cómo ha ido una tanda.
#[derive(Default, Debug)]
pub(crate) struct Appended {
    /// Ha llegado una cabecera.
    pub has_header: bool,
    pub duration: Option<Time>,
    /// Hasta cuándo llega lo que se tiene.
    pub end: Time,
    /// El desplazamiento, que en secuencia va cambiando.
    pub offset: Time,
}

/// Por dónde va una pista dentro de lo que se está metiendo.
struct Course {
    /// El número que tiene en el archivo.
    id: u32,
    index: usize,
    /// Cuál de las configuraciones de la pista está en vigor.
    version: u32,
    last_order: Option<Time>,
    highest_end: Time,
    /// Se ha perdido algo: hasta la siguiente clave no se puede guardar nada.
    needs_key: bool,
}

#[derive(Default)]
pub(crate) struct Feed {
    demuxer: Demuxer,
    headers: u32,
    courses: Vec<Course>,
    /// Hasta dónde llega lo metido, para el modo secuencia.
    group_end: Time,
    is_group_open: bool,
}

/// Por qué no se ha podido.
#[derive(Debug, PartialEq)]
pub(crate) enum Refusal {
    /// No cabe: la página tiene que quitar algo.
    Full,
    Broken(Error),
}

impl Feed {
    /// Otra clase de archivo: se olvida lo que hubiera a medias.
    pub fn change_type(&mut self) {
        self.demuxer = Demuxer::new();
        self.headers = 0;
    }

    /// Olvida el trozo que se haya quedado a medias.
    pub fn abort(&mut self) {
        self.demuxer.reset();
        self.is_group_open = false;
        for course in &mut self.courses {
            (course.last_order, course.needs_key) = (None, true);
        }
    }

    /// El siguiente trozo va donde diga la página, no detrás del anterior.
    pub fn open_group(&mut self) {
        self.is_group_open = false;
    }

    /// Las pistas que llena.
    pub fn lanes(&self) -> impl Iterator<Item = usize> {
        self.courses.iter().map(|course| course.index)
    }

    /// Mete otra tanda.
    pub fn append(&mut self, shared: &Shared, bytes: &[u8], placing: &Placing) -> Result<Appended, Refusal> {
        make_room(&mut shared.lock(), bytes.len())?;
        let done = self.demuxer.push(bytes);
        let samples: Vec<Sample> = std::iter::from_fn(|| self.demuxer.next_sample()).collect();
        let mut out = Appended { offset: placing.offset, ..Appended::default() };
        shared.change(|state| {
            if self.demuxer.header_count() != self.headers {
                self.headers = self.demuxer.header_count();
                self.set_tracks(state)?;
                out.has_header = true;
                out.duration = self.demuxer.header().and_then(|header| header.duration);
            }
            if placing.is_sequence
                && !self.is_group_open
                && let Some(first) = samples.iter().map(|sample| sample.at).min()
            {
                out.offset = self.group_end - first;
            }
            self.is_group_open |= !samples.is_empty();
            self.store(state, samples, out.offset, &placing.window);
            out.end = self.group_end;
            Ok(())
        })?;
        done.map_err(Refusal::Broken)?;
        Ok(out)
    }

    fn set_tracks(&mut self, state: &mut State) -> Result<(), Refusal> {
        let Some(header) = self.demuxer.header() else { return Ok(()) };
        let mut found = Vec::new();
        for track in &header.tracks {
            let index = if matches!(track.kind, Kind::Video { .. }) { VIDEO } else { AUDIO };
            let is_taken = found.iter().any(|course: &Course| course.index == index);
            if is_taken || !faro_codec::can_decode(track.codec) {
                continue;
            }
            let lane = state.lanes[index].get_or_insert_with(|| Lane::new(track.clone()));
            let version = lane.version_of(track);
            let old = self.courses.iter().find(|course| course.index == index);
            found.push(Course {
                id: track.id,
                index,
                version,
                last_order: old.and_then(|old| old.last_order),
                highest_end: old.map_or(Time::MIN, |old| old.highest_end),
                needs_key: true,
            });
        }
        self.courses = found;
        if self.courses.is_empty() { Err(Refusal::Broken(Error::Unknown)) } else { Ok(()) }
    }

    fn store(&mut self, state: &mut State, samples: Vec<Sample>, offset: Time, window: &Range<Time>) {
        for course in &mut self.courses {
            let Some(lane) = &mut state.lanes[course.index] else { continue };
            let mut run: Vec<Sample> = Vec::new();
            let id = course.id;
            for sample in samples.iter().filter(|sample| sample.track == id) {
                let (at, order) = (sample.at + offset, sample.order + offset);
                let sample = Sample { track: course.version, at, order, ..sample.clone() };
                // Un salto en las horas empieza un grupo nuevo (MSE §3.5.8, «coded frame processing»).
                let is_next = course
                    .last_order
                    .is_some_and(|last| order >= last && order - last <= 2 * sample.duration.max(SECOND / 10));
                if !is_next {
                    lane.replace(course, std::mem::take(&mut run));
                    (course.highest_end, course.needs_key) = (Time::MIN, true);
                }
                course.last_order = Some(order);
                if at < window.start || at + sample.duration > window.end {
                    course.needs_key = true;
                    continue;
                }
                if course.needs_key && !sample.is_key {
                    continue;
                }
                course.needs_key = false;
                self.group_end = self.group_end.max(at + sample.duration);
                run.push(sample);
            }
            lane.replace(course, run);
        }
    }
}

impl Lane {
    /// Guarda unas muestras seguidas en lugar de lo que hubiera a esas horas.
    fn replace(&mut self, course: &mut Course, run: Vec<Sample>) {
        let start = run.iter().map(|sample| sample.at).min();
        let end = run.iter().map(|sample| sample.at + sample.duration).max();
        let (Some(start), Some(end)) = (start, end) else { return };
        // Lo de este mismo grupo que ya está puesto se queda, aunque se enseñe después de lo primero de ahora.
        let from = start.max(course.highest_end);
        if from < end {
            self.store.remove(from..end);
        }
        course.highest_end = course.highest_end.max(end);
        run.into_iter().for_each(|sample| self.store.insert(sample));
    }
}

/// Deja sitio para otra tanda, quitando primero lo que ya se ha visto.
fn make_room(state: &mut State, more: usize) -> Result<(), Refusal> {
    let now = state.now();
    for (lane, most) in state.lanes.iter_mut().zip(MAX_BYTES) {
        let Some(lane) = lane else { continue };
        if lane.store.bytes() + more > most {
            lane.store.forget_before(now - KEPT_BEHIND);
        }
        // Una tanda enorme entra si no hay casi nada: si no, no entraría nunca.
        if lane.store.bytes() + more > most && lane.store.bytes() > most / 2 {
            return Err(Refusal::Full);
        }
    }
    Ok(())
}
