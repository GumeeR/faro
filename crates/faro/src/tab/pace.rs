//! El ritmo de la pantalla: un dibujo por refresco, y ni uno más.
//!
//! Cada mesa tiene un visto bueno para dibujar. El pintor que lo gasta lo apunta aquí, y con el refresco siguiente lo recupera. Mientras no lo gasta nadie
//! no hay nada que contar, así que con todo quieto tampoco se despierta nadie por esto.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use faro_window::{Pulse, Window};

use super::desk::Desk;

/// Refrescos seguidos sin que nadie dibuje tras los que se deja de escuchar. Volver a empezar cuesta más que esperar un par.
const IDLE: u32 = 3;
/// Lo que se espera a un refresco. El sistema puede dejar de darlos, como al apagarse la pantalla, y lo que haya que dibujar se dibuja igual.
const PATIENCE: Duration = Duration::from_millis(100);
/// Lo que se espera donde el sistema no avisa de los refrescos: lo que dura uno en casi todas las pantallas.
const BLIND: Duration = Duration::from_micros(16_667);

/// Lo que hay que saber de los refrescos para decidir cuándo se dibuja.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tempo {
    /// Cada cuánto llegan.
    pub every: Duration,
    /// Cuándo fue el último del que se ha avisado. `None` si no se sabe.
    pub last: Option<Instant>,
    /// Lo más que se espera al siguiente.
    pub patience: Duration,
}

impl Tempo {
    /// Cuándo se verá lo que se dibuje a esa hora: con el refresco siguiente.
    pub fn next(&self, now: Instant) -> Instant {
        let Some(last) = self.last else { return now + self.every };
        let gone = now.saturating_duration_since(last).as_nanos() / self.every.as_nanos().max(1);
        last + self.every * (gone as u32 + 1)
    }

    /// Para qué refresco es lo que se dibuje a esa hora: el último que ha pasado. La página pone a la misma hora lo que se mueve en sus fotogramas.
    pub fn hour(&self, now: Instant) -> Instant {
        if self.last.is_none() { now } else { self.next(now).checked_sub(self.every).unwrap_or(now) }
    }
}

/// Quien avisa de cada refresco mientras se le pide.
trait Beater: Send + Sync {
    fn run(&self, is_wanted: bool);
    /// Cada cuánto se refresca la pantalla y a qué hora fue la última vez, si ya lo ha contado alguna.
    fn last(&self) -> Option<(Duration, Instant)>;
}

impl Beater for Pulse {
    fn run(&self, is_wanted: bool) {
        Pulse::run(self, is_wanted);
    }
    fn last(&self) -> Option<(Duration, Instant)> {
        Pulse::last(self)
    }
}

/// El de la ventana. Lo comparten la interfaz y todas las pestañas.
#[derive(Default)]
pub(crate) struct Pace {
    beater: OnceLock<Box<dyn Beater>>,
    inside: Mutex<Inside>,
}

#[derive(Default)]
struct Inside {
    /// Las mesas que han gastado su visto bueno.
    spent: Vec<Weak<Desk>>,
    is_running: bool,
    /// Los refrescos que lleva sin gastarlo nadie.
    idle: u32,
}

impl Pace {
    /// Va con los refrescos de esta ventana, si el sistema los cuenta.
    pub fn follow(self: &Arc<Self>, window: &Window) {
        let pace = Arc::downgrade(self);
        let beat = move || {
            if let Some(pace) = pace.upgrade() {
                pace.beat();
            }
        };
        if let Some(pulse) = window.pulse(beat) {
            self.lead(pulse);
        }
    }

    fn lead(&self, beater: impl Beater + 'static) {
        // Solo hay una ventana.
        let _ = self.beater.set(Box::new(beater));
    }

    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn tempo(&self) -> Tempo {
        let Some(beater) = self.beater.get() else { return Tempo { every: BLIND, last: None, patience: BLIND } };
        let (every, last) = beater.last().unzip();
        Tempo { every: every.filter(|every| !every.is_zero()).unwrap_or(BLIND), last, patience: PATIENCE }
    }

    /// Cada cuánto se refresca la pantalla y cuándo fue la última vez, en un reloj que empezó a contar a esa hora. `None` si no se sabe.
    pub fn since(&self, start: Instant) -> Option<(Duration, Duration)> {
        let (every, last) = self.beater.get()?.last()?;
        if every.is_zero() {
            return None;
        }
        // Si fue antes de que el reloj empezara, vale el primero de los que hubo o habría habido después.
        let ago = start.saturating_duration_since(last).as_nanos();
        let missed = (ago.div_ceil(every.as_nanos()) * every.as_nanos()).saturating_sub(ago);
        Some((every, last.saturating_duration_since(start) + Duration::from_nanos(missed as u64)))
    }

    /// Esta mesa ha gastado su visto bueno: hay que devolvérselo. Quien llama no puede tener echado el cerrojo de la mesa.
    pub(super) fn spend(&self, desk: &Arc<Desk>) {
        let Some(beater) = self.beater.get() else { return };
        let mut inside = self.lock();
        inside.idle = 0;
        // Sin refrescos se dibuja a ratos, y la misma se apuntaría muchas veces.
        if !inside.spent.iter().any(|other| std::ptr::eq(other.as_ptr(), Arc::as_ptr(desk))) {
            inside.spent.push(Arc::downgrade(desk));
        }
        // Se arranca y se para con el cerrojo echado: si no, se podría parar justo lo que se acaba de pedir.
        if !std::mem::replace(&mut inside.is_running, true) {
            beater.run(true);
        }
    }

    /// La pantalla se ha refrescado.
    fn beat(&self) {
        let mut inside = self.lock();
        let spent = std::mem::take(&mut inside.spent);
        inside.idle = if spent.is_empty() { inside.idle + 1 } else { 0 };
        if inside.idle >= IDLE
            && std::mem::take(&mut inside.is_running)
            && let Some(beater) = self.beater.get()
        {
            beater.run(false);
        }
        drop(inside);
        spent.iter().filter_map(Weak::upgrade).for_each(|desk| desk.open());
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use super::*;

    /// Una pantalla de mentira: se refresca cuando lo dice la prueba.
    #[derive(Clone, Default)]
    pub struct Screen {
        is_wanted: Arc<AtomicBool>,
        /// Las veces que se la ha puesto en marcha.
        starts: Arc<AtomicU32>,
        last: Arc<Mutex<Option<(Duration, Instant)>>>,
    }

    impl Beater for Screen {
        fn run(&self, is_wanted: bool) {
            assert_ne!(self.is_wanted.swap(is_wanted, Ordering::SeqCst), is_wanted, "ya estaba así");
            self.starts.fetch_add(u32::from(is_wanted), Ordering::SeqCst);
        }
        fn last(&self) -> Option<(Duration, Instant)> {
            *self.last.lock().expect("nadie falla con él")
        }
    }

    impl Screen {
        pub fn new() -> (Screen, Arc<Pace>) {
            let (screen, pace) = (Screen::default(), Arc::new(Pace::default()));
            pace.lead(screen.clone());
            (screen, pace)
        }

        /// Un refresco, si alguien los quiere.
        pub fn refresh(&self, pace: &Pace) {
            if self.is_wanted() {
                pace.beat();
            }
        }

        pub fn is_wanted(&self) -> bool {
            self.is_wanted.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn la_pagina_sabe_a_que_hora_se_refresca_la_pantalla() {
        let ((screen, pace), start, ms) =
            (Screen::new(), Instant::now() + Duration::from_secs(9), Duration::from_millis);
        assert_eq!(Pace::default().since(start), None, "no hay quien lo cuente");
        assert_eq!(pace.since(start), None, "aún no ha habido ninguno");
        let since = |every, last| {
            *screen.last.lock().expect("nadie falla con él") = Some((ms(every), last));
            pace.since(start)
        };
        assert_eq!(since(8, start + ms(21)), Some((ms(8), ms(21))));
        // Antes de abrir la página: el primero que cae después.
        assert_eq!(since(16, start - ms(20)), Some((ms(16), ms(12))));
        assert_eq!(since(16, start - ms(32)), Some((ms(16), ms(0))));
        assert_eq!(since(0, start), None);
    }

    #[test]
    fn solo_se_escucha_mientras_alguien_dibuja() {
        let (screen, pace) = Screen::new();
        let [page, interface] = [(); 2].map(|()| Arc::new(Desk::new(true, pace.clone())));
        assert!(!screen.is_wanted(), "nadie ha dibujado nada");
        for _ in 0..5 {
            pace.spend(&page);
            pace.spend(&page);
            pace.spend(&interface);
            assert_eq!(pace.lock().spent.len(), 2, "cada una, una vez");
            screen.refresh(&pace);
            screen.refresh(&pace);
        }
        assert_eq!(screen.starts.load(Ordering::SeqCst), 1, "un refresco sin dibujar no lo para");
        screen.refresh(&pace);
        assert!(screen.is_wanted());
        screen.refresh(&pace);
        assert!(!screen.is_wanted());
        // La que se cierra no se queda apuntada.
        pace.spend(&page);
        drop(page);
        screen.refresh(&pace);
        assert!(screen.is_wanted() && pace.lock().spent.is_empty());
    }
}
