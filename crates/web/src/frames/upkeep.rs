//! Cuándo se suelta lo que las páginas ya no usan.
//!
//! El motor mira solo lo nuevo mientras trabaja, que son unos milisegundos. Lo demás espera a un buen momento, con la pila vacía, y lo elige la pestaña: que
//! no haya nada que hacer enseguida ni la persona esté haciendo nada. Una página que no para nunca no lo tiene, y pasado un rato se hace igual. Si nadie la
//! está mirando, cualquiera es bueno.
//!
//! Aun así la persona puede volver justo entonces, así que se pregunta cada poco si ha hecho algo y se deja a medias: buscar no cambia nada, y se vuelve a
//! intentar cuando pare. Solo se acaba de todas formas lo que ya no puede esperar.
//!
//! Lo que ha creado al cargar se da por bueno sin mirarlo: casi nada de eso va a morir, y abrirla no puede tardar más por buscarlo.

use std::cell::Cell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use faro_js::{Sweep, Urgency};

use super::{Agent, Living, Tree};

/// Para limpiar tiene que dar tiempo antes de lo siguiente que haya que hacer, y no se está seguro de cuánto se tardará: se pide el doble, y no menos de lo
/// primero. Con lo segundo basta siempre: si lo siguiente no llega enseguida, no es algo que se mueva.
const CALM: (Duration, Duration) = (Duration::from_millis(8), Duration::from_millis(50));
/// Lo que tiene que llevar quieta la persona.
const REST: Duration = Duration::from_millis(500);
/// Lo que se espera a que se den las dos cosas.
const PATIENCE: Duration = Duration::from_secs(5);
/// Mirarlo todo, o mucho, puede tardar un cuarto de segundo, y a media frase o deslizando se notaría: mientras la persona no pare se espera más.
const MANNERS: Duration = Duration::from_secs(30);
/// Lo que sigue preparándose una página después de haber cargado.
const SETTLING: Duration = Duration::from_secs(3);
/// Una que no termina de cargar nunca también ensucia.
const LONGEST_LOAD: Duration = Duration::from_secs(20);

/// Lo que lleva apuntado una pestaña para decidirlo.
#[derive(Default)]
pub(crate) struct Upkeep {
    /// Cuándo terminó de cargar.
    loaded: Cell<Option<Duration>>,
    /// Ya se ha dado por bueno lo que había.
    is_settled: Cell<bool>,
    /// La persona ha hecho algo desde la última vez que se miró, y cuándo fue.
    is_touched: Cell<bool>,
    touched: Cell<Option<Duration>>,
    /// Desde cuándo toca limpiar.
    since: Cell<Option<Duration>>,
    /// Cuándo hay que volver a mirar si es buen momento.
    next: Cell<Option<Duration>>,
    /// Se acaba de esconder.
    is_leaving: Cell<bool>,
}

impl Upkeep {
    /// La persona está haciendo algo.
    pub fn touch(&self) {
        self.is_touched.set(true);
    }

    /// Ha dejado de verse, o ha vuelto.
    pub fn hide(&self, is_hidden: bool) {
        self.is_leaving.set(is_hidden);
    }

    /// Cuándo hay que volver a llamar a [`Tree::keep_up`] aunque no pase nada.
    pub fn next(&self) -> Option<Duration> {
        self.next.get()
    }

    /// Cuándo habrá acabado de hacer cosas la persona, si no hace más.
    fn rest(&self, now: Duration) -> Duration {
        if self.is_touched.take() {
            self.touched.set(Some(now));
        }
        self.touched.get().map_or(Duration::ZERO, |at| at + REST)
    }
}

impl Tree {
    /// Limpia si toca y es buen momento. Se llama después de dibujar y sin nada en marcha. `is_awaited` dice si la persona está esperando algo.
    pub fn keep_up(&self, now: Duration, is_awaited: &dyn Fn() -> bool) {
        let upkeep = &self.upkeep;
        let rest = upkeep.rest(now);
        if self.is_hidden.get() {
            // Lo que se ve las repasa al dibujar.
            self.all().iter().for_each(|frame| {
                frame.living.borrow().iter().for_each(|living| living.world.core.borrow_mut().trim_images())
            });
        }
        if self.is_opening(now) {
            return;
        }
        let is_leaving = upkeep.is_leaving.take();
        let (mut due, mut urgency, mut time) = (Vec::new(), Urgency::Calm, Duration::ZERO);
        for agent in self.living_agents() {
            let Ok(ctx) = agent.ctx.try_borrow() else { continue };
            let found = ctx.sweep_due();
            urgency = found.map_or(urgency, |found| urgency.max(found.urgency));
            let sweep = match found {
                _ if is_leaving && ctx.is_worth_sweeping() => Some(Sweep::All),
                Some(found) => Some(found.sweep),
                None => self.living_in(&agent).iter().any(|living| living.world.hoards()).then_some(Sweep::Recent),
            };
            time += sweep.map_or(Duration::ZERO, |sweep| ctx.sweep_time(sweep));
            drop(ctx);
            due.extend(sweep.map(|sweep| (agent, sweep)));
        }
        if due.is_empty() {
            upkeep.since.set(None);
            return upkeep.next.set(None);
        }
        let since = upkeep.since.get().unwrap_or(now);
        let is_long = time > CALM.1 || due.iter().any(|(_, sweep)| *sweep == Sweep::All);
        // Lo que se espera como mucho si la persona no para. Si solo es la página la que no para, no hace falta esperar tanto para empezar.
        let limit = since + if is_long { MANNERS } else { PATIENCE };
        let last = if now < rest { limit } else { since + PATIENCE };
        // Un `Worker` no lo ve nadie nunca.
        let is_unseen = is_leaving || self.is_hidden.get() || self.inside.is_some();
        let calm = (time * 2).clamp(CALM.0, CALM.1);
        let is_quiet = || urgency > Urgency::Calm || self.next_wakeup().is_none_or(|next| next >= now + calm);
        let is_late = now >= last || urgency == Urgency::Now;
        if !is_late && !is_unseen && !(now >= rest && is_quiet()) {
            upkeep.since.set(Some(since));
            // Lo siguiente que haya que hacer ya despertará a la pestaña.
            return upkeep.next.set(Some(if now < rest { rest.min(last) } else { last }));
        }
        let can_wait = urgency < Urgency::Now && now < limit;
        let is_unwanted = || can_wait && is_awaited();
        if !due.iter().all(|(agent, sweep)| self.sweep(agent, *sweep, &is_unwanted)) {
            // Lo que espera se atiende enseguida, y después se vuelve a mirar si es buen momento.
            upkeep.is_leaving.set(is_leaving);
            upkeep.since.set(Some(since));
            return upkeep.next.set(Some(now));
        }
        upkeep.since.set(None);
        upkeep.next.set(None);
    }

    /// Todavía se está preparando. Cuando deja de estarlo, da por bueno lo que haya.
    fn is_opening(&self, now: Duration) -> bool {
        let upkeep = &self.upkeep;
        if upkeep.is_settled.get() {
            return false;
        }
        if upkeep.loaded.get().is_none() && !self.is_loading(&self.top()) {
            upkeep.loaded.set(Some(now));
        }
        let settled = upkeep.loaded.get().map_or(LONGEST_LOAD, |loaded| loaded + SETTLING);
        let is_opening = now < settled;
        // Lo que cree después la persona ya no es de la carga, así que hay que estar despierto entonces aunque no pase nada.
        upkeep.next.set(upkeep.loaded.get().filter(|_| is_opening).map(|_| settled));
        if !is_opening {
            upkeep.is_settled.set(true);
            for agent in self.living_agents() {
                if let Ok(mut ctx) = agent.ctx.try_borrow_mut() {
                    ctx.accept_survivors();
                }
                self.living_in(&agent).iter().for_each(|living| living.world.note_swept());
            }
        }
        is_opening
    }

    fn living_agents(&self) -> Vec<Rc<Agent>> {
        self.agents.borrow().iter().filter_map(Weak::upgrade).collect()
    }

    /// Los documentos que hay en un montón.
    fn living_in(&self, agent: &Rc<Agent>) -> Vec<Rc<Living>> {
        let living = self.all().into_iter().filter_map(|frame| frame.living.borrow().clone());
        living.filter(|living| Rc::ptr_eq(&living.agent, agent)).collect()
    }

    /// Suelta lo que ya no puede usar nadie, cueste lo que cueste.
    pub fn clean(&self, sweep: Sweep) {
        for agent in self.living_agents() {
            self.sweep(&agent, sweep, &|| false);
        }
    }

    /// Limpia un montón. Devuelve si ha acabado: con `is_unwanted` se deja, salvo que ya haya empezado a soltar.
    fn sweep(&self, agent: &Rc<Agent>, sweep: Sweep, is_unwanted: &dyn Fn() -> bool) -> bool {
        let all = self.living_in(agent);
        let free = |living: &Rc<Living>| {
            self.enter(living, |_, world| {
                world.core.borrow_mut().update_layout();
                world.free_nodes();
            });
        };
        // Lo que nadie tiene no hay que mirarlo después, y lo que suelta el recolector deja nodos sin nadie.
        for living in &all {
            if is_unwanted() {
                return false;
            }
            free(living);
        }
        if let Ok(mut ctx) = agent.ctx.try_borrow_mut()
            && ctx.try_collect_deeply(sweep, is_unwanted).is_none()
        {
            return false;
        }
        // Lo principal ya está. Los nodos que no dé tiempo a soltar ahora se van solos, en el repaso de cada segundo.
        for living in all.iter().take_while(|_| !is_unwanted()) {
            free(living);
            living.world.note_swept();
        }
        true
    }
}
