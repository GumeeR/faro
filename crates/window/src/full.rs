//! Entrar en la pantalla completa y salir de ella. El sistema tarda casi un segundo en cada cosa, y mientras tanto no hace caso a nada más.

use std::time::{Duration, Instant};

/// A partir de aquí se da por perdido un cambio del que el sistema no ha dicho nada.
const LOST: Duration = Duration::from_secs(3);

/// Cómo está la ventana y cómo se quiere.
#[derive(Debug, Default)]
pub(crate) struct Turning {
    pub is_full: bool,
    wanted: Option<bool>,
    /// Desde cuándo está cambiando.
    since: Option<Instant>,
}

impl Turning {
    /// Se quiere así. Devuelve si hay que pedirle ya al sistema que la cambie.
    pub fn ask(&mut self, is_full: bool, now: Instant) -> bool {
        self.wanted = Some(is_full);
        self.go_on(now)
    }

    /// El sistema empieza a cambiarla, lo haya pedido quien lo haya pedido.
    pub fn begin(&mut self, now: Instant) {
        self.since = Some(now);
    }

    /// Ha terminado. Devuelve si hay que pedirle que la deje como estaba, porque entretanto se ha querido otra cosa.
    pub fn end(&mut self, is_full: bool, now: Instant) -> bool {
        (self.is_full, self.since) = (is_full, None);
        self.go_on(now)
    }

    /// No ha podido. No se insiste.
    pub fn fail(&mut self, is_full: bool) {
        *self = Turning { is_full, ..Turning::default() };
    }

    /// Está cambiando.
    pub fn is_busy(&self) -> bool {
        self.since.is_some()
    }

    fn go_on(&mut self, now: Instant) -> bool {
        if self.since.is_some_and(|since| now.saturating_duration_since(since) < LOST) {
            return false;
        }
        self.since = self.wanted.take_if(|wanted| *wanted != self.is_full).map(|_| now);
        self.wanted = None;
        self.since.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mientras_cambia_se_recuerda_lo_ultimo_que_se_ha_pedido() {
        let (mut turning, start) = (Turning::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!turning.ask(false, at(0)), "ya está así");
        assert!(turning.ask(true, at(0)));
        // Se cambia de idea antes de que termine: ni se pide otra vez ni se olvida.
        assert!(!turning.ask(false, at(1)) && !turning.is_full);
        assert!(turning.end(true, at(1)) && turning.is_full, "hay que volver");
        assert!(!turning.ask(true, at(2)) && !turning.ask(false, at(2)));
        assert!(!turning.end(false, at(2)) && !turning.is_full);
        // Lo hace la persona con el botón verde.
        turning.begin(at(3));
        assert!(!turning.ask(true, at(3)) && !turning.end(true, at(4)) && turning.is_full);
    }

    #[test]
    fn si_el_sistema_no_quiere_no_se_insiste_ni_se_espera_siempre() {
        let (mut turning, start) = (Turning::default(), Instant::now());
        assert!(turning.ask(true, start));
        turning.fail(false);
        assert!(!turning.is_full && !turning.end(false, start));
        assert!(turning.ask(true, start));
        assert!(!turning.ask(true, start + LOST / 2) && turning.ask(true, start + LOST), "no ha contestado");
    }
}
