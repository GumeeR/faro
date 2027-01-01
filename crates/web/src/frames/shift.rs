//! Cuánto trabaja la página de una vez.
//!
//! Una web que prepara algo grande lo parte en tareas cortas, para que entre una y otra se pueda dibujar y atender a la persona. Hacerlas todas seguidas es
//! quedarse parada como si fueran una sola. Pero dibujar también cuesta, y la que cambia entera en cada tarea no acabaría nunca: por cada rato que se va en
//! dibujar se trabajan [`SHARE`].

use std::cell::Cell;
use std::time::{Duration, Instant};

/// Cuántas veces lo que cuesta dibujar se trabaja, como poco, entre un dibujo y el siguiente.
const SHARE: u32 = 4;

/// El turno de trabajo de una pestaña.
#[derive(Default)]
pub(crate) struct Shift {
    /// Cuándo ha empezado, si va con un reloj de verdad.
    start: Cell<Option<Instant>>,
    /// Cuándo hay que dejarlo. Sin hora, se hace todo lo que haya.
    until: Cell<Option<Instant>>,
    /// Se ha dejado trabajo para luego.
    is_cut: Cell<bool>,
    /// Cuándo se dejó. Desde ahí hasta que se sigue, todo es dibujar.
    left: Cell<Option<Instant>>,
    /// Lo que costó dibujar las dos últimas veces que se dejó algo.
    costs: Cell<[Duration; 2]>,
    /// El marco por el que hay que seguir.
    next: Cell<u32>,
}

impl Shift {
    /// Empieza un turno que va con un reloj de verdad. `wait` es lo que falta para que toque dibujar; si nadie lo espera, no hay prisa.
    pub fn begin(&self, wait: Option<Duration>) {
        let now = Instant::now();
        let costs = self.left.take().map_or_else(Default::default, |left| [now - left, self.costs.get()[0]]);
        self.costs.set(costs);
        // Un dibujo suelto que cuesta mucho, como el primero de una página, no dice lo que costarán los demás.
        let cost = costs[0].min(costs[1]);
        self.start.set(Some(now));
        self.until.set(wait.map(|wait| now + wait.max(cost * SHARE)));
    }

    /// Se acaba. Lo que se haga fuera de un turno no tiene prisa.
    pub fn end(&self) {
        self.start.set(None);
        self.until.set(None);
        self.is_cut.set(false);
    }

    /// Cuánto hace que empezó. Nada si no va con un reloj de verdad.
    pub fn elapsed(&self) -> Duration {
        self.start.get().map_or(Duration::ZERO, |start| start.elapsed())
    }

    /// Se ha acabado el tiempo y queda algo por hacer. Se pregunta después de cada cosa.
    pub fn is_over(&self, has_more: impl FnOnce() -> bool) -> bool {
        let is_over = self.until.get().is_some_and(|until| Instant::now() >= until) && has_more();
        self.is_cut.set(self.is_cut.get() || is_over);
        is_over
    }

    /// En este turno se ha dejado algo para luego.
    pub fn is_cut(&self) -> bool {
        self.is_cut.get()
    }

    /// Ya no se trabaja más. La próxima vez se sigue por ese marco.
    pub fn leave(&self, next: u32) {
        self.left.set(Some(Instant::now()));
        self.next.set(next);
    }

    /// El marco por el que se sigue. Si la última vez no se dejó nada, el de fuera.
    pub fn take_next(&self) -> u32 {
        self.next.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn sin_prisa_no_se_deja_nada() {
        let shift = Shift::default();
        assert!(!shift.is_over(|| true) && shift.elapsed() == Duration::ZERO, "nadie ha empezado nada");
        shift.begin(None);
        assert!(!shift.is_over(|| true) && !shift.is_cut());
        shift.begin(Some(Duration::ZERO));
        assert!(shift.is_over(|| true));
        shift.end();
        assert!(!shift.is_over(|| true) && !shift.is_cut(), "fuera de un turno, tampoco");
    }

    #[test]
    fn se_deja_cuando_toca_dibujar_y_queda_algo() {
        let shift = Shift::default();
        shift.begin(Some(Duration::ZERO));
        assert!(!shift.is_over(|| false) && !shift.is_cut(), "no queda nada");
        assert!(shift.is_over(|| true) && shift.is_cut());
        assert!(!shift.is_over(|| false) && shift.is_cut(), "lo que se ha dejado antes sigue ahí");
        shift.end();
        shift.begin(Some(Duration::from_secs(60)));
        assert!(!shift.is_over(|| true) && !shift.is_cut());
    }

    #[test]
    fn si_dibujar_cuesta_mucho_se_trabaja_mas() {
        let shift = Shift::default();
        let length = |shift: &Shift| shift.until.get().expect("hay prisa") - shift.start.get().expect("ha empezado");
        let draw = |ms: u32| {
            shift.leave(0);
            shift.left.set(shift.left.get().map(|left| left - MS * ms));
            shift.begin(Some(MS));
            length(&shift)
        };
        shift.begin(Some(MS));
        assert_eq!(length(&shift), MS);
        assert_eq!(draw(50), MS, "una vez no dice nada");
        assert!(draw(40) >= MS * 40 * SHARE && draw(10) < MS * 40 * SHARE);
        // Se puso al día: lo de antes ya no cuenta.
        shift.begin(Some(MS));
        assert_eq!((length(&shift), draw(50)), (MS, MS));
    }

    #[test]
    fn se_sigue_por_donde_se_dejo() {
        let shift = Shift::default();
        assert_eq!(shift.take_next(), 0);
        shift.leave(7);
        assert_eq!((shift.take_next(), shift.take_next()), (7, 0));
    }
}
