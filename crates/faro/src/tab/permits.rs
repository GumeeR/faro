//! Lo que una página puede hacer por su cuenta, y lo que necesita que la persona haya hecho algo.

use std::time::{Duration, Instant};

/// Veces que una página puede llevar la pestaña a otro sitio sin que nadie la toque, en cada [`SPELL`].
const MAX_TRIPS: u32 = 50;
const SPELL: Duration = Duration::from_secs(10);

/// Lleva la cuenta en una pestaña.
#[derive(Default)]
pub(super) struct Permits {
    /// Los clics y las teclas de la persona.
    gestures: u32,
    /// El último que se ha gastado en abrir otra pestaña, y en guardar algo.
    popup: u32,
    download: u32,
    /// Ya se ha guardado algo sin que nadie lo pidiera.
    has_downloaded: bool,
    /// Lo que ha contestado la persona cuando la página quería guardar más cosas.
    may_download: Option<bool>,
    /// El gesto con el que se avisó de que se ha impedido abrir otra pestaña.
    warned: Option<u32>,
    trips: u32,
    since: Option<Instant>,
}

/// Si se puede guardar algo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Verdict {
    Yes,
    No,
    /// Hay que preguntarlo, y contarlo con [`Permits::answer`].
    Ask,
}

impl Permits {
    /// La persona ha pulsado algo.
    pub fn touch(&mut self) {
        self.gestures = self.gestures.wrapping_add(1);
    }

    /// La persona se va a otro sitio: lo que se le permitió a este ya no cuenta.
    pub fn leave(&mut self) {
        (self.has_downloaded, self.may_download, self.warned) = (false, None, None);
    }

    /// Cada clic da para una pestaña.
    pub fn may_open(&mut self, is_by_person: bool) -> bool {
        is_by_person && std::mem::replace(&mut self.popup, self.gestures) != self.gestures
    }

    /// Verdadero la primera vez que se impide abrir otra pestaña desde que la persona tocó algo.
    pub fn should_warn(&mut self) -> bool {
        self.warned.replace(self.gestures) != Some(self.gestures)
    }

    /// Cada clic da para una descarga, y la página puede hacer una más por su cuenta: hay muchas que empiezan solas.
    pub fn may_download(&mut self, is_by_person: bool) -> Verdict {
        if is_by_person && std::mem::replace(&mut self.download, self.gestures) != self.gestures {
            return Verdict::Yes;
        }
        if !std::mem::replace(&mut self.has_downloaded, true) {
            return Verdict::Yes;
        }
        match self.may_download {
            None => Verdict::Ask,
            Some(true) => Verdict::Yes,
            Some(false) => Verdict::No,
        }
    }

    pub fn answer(&mut self, may_download: bool) {
        self.may_download = Some(may_download);
    }

    /// Una página que cambia de dirección sin parar no puede acabar con los hilos ni con las conexiones.
    pub fn may_travel(&mut self, is_by_person: bool, now: Instant) -> bool {
        if self.since.is_none_or(|since| now.saturating_duration_since(since) > SPELL) {
            (self.since, self.trips) = (Some(now), 0);
        }
        self.trips += u32::from(!is_by_person);
        is_by_person || self.trips <= MAX_TRIPS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_clic_da_para_una_cosa() {
        let mut permits = Permits::default();
        assert!(!permits.may_open(false));
        permits.touch();
        assert_eq!([true, true].map(|by| permits.may_open(by)), [true, false]);
        assert_eq!([permits.should_warn(), permits.should_warn()], [true, false]);
        assert_eq!([(); 3].map(|()| permits.may_download(true)), [Verdict::Yes, Verdict::Yes, Verdict::Ask]);
        permits.answer(false);
        assert_eq!(permits.may_download(false), Verdict::No);
        permits.touch();
        assert_eq!([permits.may_download(true), permits.may_download(true)], [Verdict::Yes, Verdict::No]);
        assert!(permits.may_open(true) && permits.should_warn());
        permits.leave();
        assert_eq!(permits.may_download(false), Verdict::Yes);
    }

    #[test]
    fn no_se_viaja_sin_parar() {
        let (mut permits, now) = (Permits::default(), Instant::now());
        let done = (0..200).filter(|_| permits.may_travel(false, now)).count();
        assert_eq!(done, MAX_TRIPS as usize);
        assert!(permits.may_travel(true, now), "la persona siempre puede");
        assert!(permits.may_travel(false, now + SPELL * 2));
    }
}
