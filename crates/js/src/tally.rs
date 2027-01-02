//! Cuándo toca recolectar.
//!
//! La memoria se cuenta por hilos (ver [`memory`](crate::memory)), pero en un hilo puede haber varios montículos: en una pestaña, uno por cada origen. El
//! límite es de todos; la decisión de recolectar es de cada uno, con lo que ha crecido **él** ([`Tally`]). Si no, lo que pide uno grande haría mirar una y
//! otra vez los pequeños, y limpiar uno pequeño aplazaría la limpieza del grande.
//!
//! Lo nuevo se mira cada pocos miles de objetos, en el primer control que llegue, también en mitad de un programa: son unos milisegundos. Lo demás puede
//! tardar bastante más, y quien sabe cuándo no se nota es el anfitrión. Si se ocupa él ([`Context::leave_sweeping_to_host`]), pregunta cada poco con
//! [`Context::sweep_due`] y elige el momento, con la pila vacía, y así se suelta además lo que solo recordaba. Si no, el motor lo mira todo cada vez que se
//! dobla.

use std::cell::Cell;
use std::time::Duration;

use crate::Context;
use crate::gc::{Heap, NodeKind, Scope};

/// Lo que hace falta que crezca un montículo para que compense buscar basura entre lo nuevo, en objetos y en memoria.
const NEW_OBJECTS: usize = 1 << 15;
const NEW_BYTES: usize = 8 << 20;
/// Si no crece porque lo de antes se va muriendo solo, los objetos nuevos a los que no se espera más: mirarlos de golpe se notaría.
const MAX_NEW: usize = 4 * NEW_OBJECTS;
/// Mirar un objeto cuesta diez veces más en una página que lleva un rato abierta, con todo desperdigado por la memoria, que al empezar. Así que se espera
/// a los que quepan en este tiempo, y en el doble si son de los que sustituyen a otros. Nunca a menos de [`FEWEST_NEW`].
const NEW_TIME: Duration = Duration::from_micros(2500);
const FEWEST_NEW: usize = 1 << 12;
/// Si faltan menos que estos no se afina más cuándo volver a contarlos.
const FEW: usize = 1 << 10;
/// Cuando quedan pocos, los saltos que se esperan para volver a contarlos. En los que hay entre dos controles corrientes se pueden crear muchos más.
const SOON: u32 = 512;
/// Los picosegundos por objeto con los que ya se nota que la memoria está desperdigada.
const SLOW: usize = 90_000;
/// Memoria en uso que hace falta para que compense buscarla en toda.
const MIN_FULL: usize = 32 << 20;
/// Con menos objetos recientes no compensa mirarlos.
const MIN_RECENT: usize = 20_000;
/// Lo que tiene que crecer un montículo para que toque mirar lo reciente aunque sean pocos objetos: uno solo puede tener una imagen entera.
const HEAVY: usize = 32 << 20;
/// Para que no se pueda esperar a un buen momento.
const TOO_HEAVY: usize = 128 << 20;
/// Y para que no se pueda esperar ni a la persona.
const FAR_TOO_HEAVY: usize = 3 * TOO_HEAVY;
/// Objetos recientes con los que compensa mirarlo todo si no molesta a nadie.
const MIN_LEISURE: usize = 5_000;

/// Lo que lleva contado un montículo.
#[derive(Default)]
pub(crate) struct Tally {
    /// Lo que ocupa, sin los árboles del código, que se van solos al poco de leerlo. Es lo que cambia la cuenta del hilo mientras él trabaja.
    weight: Cell<usize>,
    /// Lo que ocupaba después de recolectar por última vez, y los objetos que había.
    after_new: Cell<(usize, usize)>,
    /// Los que quedan de esos. Los demás son nuevos.
    pub(crate) settled: Cell<usize>,
    /// Lo que se tarda en mirar cada uno, en picosegundos.
    pace: Cell<usize>,
    /// Lo que ocupaba después de la última limpieza a fondo, y los objetos recientes que quedaron.
    after_sweep: Cell<(usize, usize)>,
    /// Lo de antes se dio por bueno sin mirarlo.
    is_unseen: Cell<bool>,
    /// Lo que dijo de lo viejo la última limpieza de lo reciente.
    hint: Cell<Hint>,
    /// Lo que ocupaba después de la última recolección completa.
    after_full: Cell<usize>,
    /// El anfitrión se ocupa de todo menos de lo nuevo.
    is_hosted: Cell<bool>,
    /// Se está creando algo que se va a quedar entero: ver [`Context::prepare`].
    is_preparing: Cell<bool>,
}

/// Lo que se puede sospechar de lo viejo.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Hint {
    #[default]
    Nothing,
    /// Casi todo lo reciente vivía. Puede ser verdad, o que lo sujete algo viejo que ya no usa nadie.
    MayHold,
    /// Entre lo reciente había basura, y lo de antes se dio por bueno sin mirarlo: la habrá también, y hay que ir a por ella una vez.
    Unchecked,
}

/// Qué mira una limpieza de las que pide el anfitrión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sweep {
    /// Lo que se ha creado desde la última vez que se miró todo, o desde que se dio por bueno con [`Context::accept_survivors`].
    Recent,
    /// Todo.
    All,
}

/// Una limpieza que ya toca.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepDue {
    /// Qué hay que mirar.
    pub sweep: Sweep,
    /// A qué puede esperar.
    pub urgency: Urgency,
}

/// A qué puede esperar una limpieza. De menos a más prisa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urgency {
    /// A un buen momento.
    Calm,
    /// A que la persona no esté haciendo nada: la memoria está creciendo mucho.
    Soon,
    /// A nada: ha crecido demasiado.
    Now,
}

impl Heap {
    /// Apunta lo que ha cambiado la memoria desde la última vez, si desde entonces no ha trabajado otro.
    pub(crate) fn weigh(&self) -> usize {
        let change = self.meter.change_since(std::ptr::from_ref(self) as usize);
        let weight = self.tally.weight.get().saturating_add_signed(change);
        self.tally.weight.set(weight);
        weight
    }

    /// Qué toca recolectar en mitad de un programa.
    fn due(&self) -> Option<Scope> {
        let (weight, tally) = (self.weigh(), &self.tally);
        let is_doubled = || weight > (tally.after_full.get() * 2).max(MIN_FULL);
        let may_double = tally.is_hosted.get() || tally.is_preparing.get();
        if self.meter.is_short() || !may_double && is_doubled() {
            return Some(Scope::All);
        }
        if tally.is_preparing.get() {
            return None;
        }
        let is_due = self.room_for_new() == 0 || weight >= tally.after_new.get().0 + NEW_BYTES;
        is_due.then_some(Scope::New)
    }

    /// Los objetos nuevos que aún caben antes de que toque mirarlos.
    fn room_for_new(&self) -> usize {
        let (tally, live) = (&self.tally, self.live());
        let affordable = NEW_TIME.as_nanos() as usize * 1000 / tally.pace.get().max(1);
        let more = (tally.after_new.get().1 + affordable.clamp(FEWEST_NEW, NEW_OBJECTS)).saturating_sub(live);
        let new = live.saturating_sub(tally.settled.get());
        more.min((affordable * 2).clamp(FEWEST_NEW * 2, MAX_NEW).saturating_sub(new))
    }

    /// Después de recolectar.
    pub(crate) fn note_collection(&self, scope: Scope) {
        let (weight, tally) = (self.weigh(), &self.tally);
        tally.after_new.set((weight, self.live()));
        tally.settled.set(self.live());
        if scope != Scope::New {
            tally.after_sweep.set((weight, self.recent_objects()));
        }
        if scope.is_full() {
            tally.after_full.set(weight);
            tally.hint.take();
            tally.is_unseen.set(false);
        }
        self.set_alarm();
    }

    /// Después de mirar lo nuevo: cuántos nodos eran y cuánto se ha tardado. Una vez suelta puede haber coincidido con otra cosa, así que solo cuenta la mitad.
    pub(crate) fn note_pace(&self, nodes: usize, time: Duration) {
        if nodes >= FEWEST_NEW / 2 {
            let pace = time.as_nanos() as usize * 1000 / nodes;
            self.tally.pace.set(self.tally.pace.get().midpoint(pace));
        }
    }

    /// Después de mirar lo reciente: cuántos nodos eran y cuántos sobraban.
    pub(crate) fn note_yield(&self, nodes: usize, garbage: usize) {
        self.tally.hint.set(match garbage {
            _ if garbage < nodes / 8 => Hint::MayHold,
            _ if self.tally.is_unseen.get() => Hint::Unchecked,
            _ => Hint::Nothing,
        });
    }

    /// Verdadero si los nodos están desperdigados por la memoria.
    pub(crate) fn is_slow(&self) -> bool {
        self.tally.pace.get() > SLOW
    }

    /// Cuánto puede crecer la memoria antes de que haya que volver a mirar. También cuenta los objetos: una sola llamada a algo del anfitrión puede crear
    /// miles, y entre un control y el siguiente hay muchas.
    fn set_alarm(&self) {
        if self.tally.is_preparing.get() {
            return self.meter.set_alarm(self.meter.ceiling());
        }
        let room = (self.tally.after_new.get().0 + NEW_BYTES).saturating_sub(self.tally.weight.get());
        let objects = self.room_for_new();
        self.meter.set_alarm(room.min(objects.max(FEW) * NodeKind::Object.bytes()));
        if objects < FEWEST_NEW * 2 {
            self.meter.hurry(SOON);
        }
    }

    /// Empieza o deja de crear lo que se va a quedar.
    fn set_preparing(&self, is_preparing: bool) {
        self.tally.is_preparing.set(is_preparing);
        self.set_alarm();
    }

    fn sweep_due(&self) -> Option<SweepDue> {
        let (weight, tally) = (self.weigh(), &self.tally);
        let ((left, recent_left), recent) = (tally.after_sweep.get(), self.recent_objects());
        let grown = weight.saturating_sub(left);
        let urgency = match grown {
            FAR_TOO_HEAVY.. => Urgency::Now,
            TOO_HEAVY.. => Urgency::Soon,
            _ => Urgency::Calm,
        };
        // Cerca del límite no se puede esperar a que se doble.
        let full = tally.after_full.get();
        let is_doubled = weight > (full * 2).min(full.midpoint(self.meter.ceiling())).max(HEAVY * 2);
        let has_many = recent >= MIN_RECENT && recent >= recent_left + recent_left / 2;
        // Mirar la mitad cuesta casi lo mismo que mirarlo todo. Y si entre lo reciente no aparece nada, no hace falta que llegue a tanto.
        let is_enough = match tally.hint.get() {
            Hint::Nothing => recent * 2 >= self.live(),
            Hint::MayHold => recent * 5 >= self.live(),
            Hint::Unchecked => true,
        };
        let sweep = if is_doubled || has_many && is_enough { Sweep::All } else { Sweep::Recent };
        let is_due = is_doubled || has_many || urgency > Urgency::Calm || grown > HEAVY && grown > left / 2;
        is_due.then_some(SweepDue { sweep, urgency })
    }
}

impl Context {
    /// Recolecta si se ha usado bastante memoria desde la última vez.
    pub(crate) fn collect_if_due(&mut self) {
        match self.heap().due() {
            Some(Scope::All) if self.meter.is_short() => {
                self.collect_everything();
            }
            Some(scope) => {
                self.collect(scope);
            }
            None => self.heap().set_alarm(),
        }
    }

    /// Dice si de limpiar se ocupa el anfitrión. Entonces, en mitad de un programa solo se mira lo nuevo, salvo que se acabe la memoria, y lo demás espera a que
    /// él lo pida: ver [`sweep_due`](Context::sweep_due).
    pub fn leave_sweeping_to_host(&mut self, is_hosted: bool) {
        self.heap().tally.is_hosted.set(is_hosted);
    }

    /// Hace algo que solo crea lo que se va a quedar, como llenar un mundo. Mientras tanto no se busca basura, salvo que se acabe la memoria, y al terminar lo
    /// creado se da por visto, como si hubiera sobrevivido a una recolección. Lo que ya había sigue pendiente de mirar.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// ctx.collect_garbage();
    /// let kept = ctx.prepare(|ctx| ctx.eval("Array.from({ length: 50_000 }, () => { const o = {}; o.me = o; return o; })"));
    /// assert_eq!(ctx.collect_new_garbage(), 0);
    /// drop(kept);
    /// assert_eq!(ctx.collect_new_garbage(), 0);
    /// assert!(ctx.collect_garbage() >= 50_000);
    /// ```
    pub fn prepare<T>(&mut self, work: impl FnOnce(&mut Context) -> T) -> T {
        let heap = self.heap().clone();
        let tally = &heap.tally;
        if tally.is_preparing.get() {
            return work(self);
        }
        let (weight, before, start) = (heap.weigh(), tally.after_new.get(), heap.listed());
        heap.set_preparing(true);
        let result = work(self);
        let grown = heap.weigh().saturating_sub(weight);
        // Si se ha quedado sin memoria, ya se ha recolectado y las cuentas son otras.
        if tally.after_new.get() == before {
            let count = heap.welcome_since(start);
            tally.after_new.set((before.0 + grown, before.1 + count));
            tally.settled.set(tally.settled.get() + count);
        }
        heap.set_preparing(false);
        result
    }

    /// Apunta lo que ha crecido la memoria. Con varios contextos en un hilo, hay que llamarla antes y después de trabajar con cada uno: así no se le cuenta
    /// a uno lo que gasta otro.
    pub fn note_memory(&mut self) {
        self.heap().weigh();
        self.heap().set_alarm();
    }

    /// La limpieza que toca, si toca alguna. Se hace con [`collect_deeply`](Context::collect_deeply). Preguntarlo no cuesta nada.
    ///
    /// ```
    /// use faro_js::{Context, Sweep, Urgency};
    ///
    /// let mut ctx = Context::new();
    /// ctx.leave_sweeping_to_host(true);
    /// ctx.accept_survivors();
    /// assert_eq!(ctx.sweep_due(), None);
    /// ctx.eval("let all = []; for (let i = 0; i < 100_000; i++) { const o = {}; o.me = o; all.push(o); } all = null").unwrap();
    /// let due = ctx.sweep_due().unwrap();
    /// assert!(due.urgency == Urgency::Calm && ctx.live_objects() > 60_000);
    /// ctx.collect_deeply(due.sweep);
    /// assert!(ctx.live_objects() < 10_000 && ctx.sweep_due().is_none());
    /// ```
    pub fn sweep_due(&self) -> Option<SweepDue> {
        self.heap().sweep_due()
    }

    /// Lo que se calcula que tardaría una limpieza.
    pub fn sweep_time(&self, sweep: Sweep) -> Duration {
        let objects = match sweep {
            Sweep::Recent => self.heap().recent_objects(),
            Sweep::All => self.live_objects(),
        };
        Duration::from_nanos((objects * self.heap().tally.pace.get().max(SLOW) / 1000) as u64)
    }

    /// Verdadero si ha crecido lo bastante como para mirarlo todo cuando no molesta a nadie, aunque no haga falta todavía.
    pub fn is_worth_sweeping(&self) -> bool {
        let recent = self.heap().recent_objects();
        recent >= MIN_LEISURE && recent * 8 >= self.live_objects()
    }

    /// Da por bueno todo lo que hay ahora, sin mirarlo: hasta la próxima limpieza completa no se vuelve a buscar basura ahí. Es para cuando acaba de cargar un
    /// programa, que casi nada de lo que ha creado va a morir y buscarlo sería tirar el tiempo.
    pub fn accept_survivors(&mut self) {
        let heap = self.heap();
        heap.age_all();
        heap.note_collection(Scope::All);
        heap.tally.is_unseen.set(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Reservation;

    fn fresh() -> Context {
        let mut ctx = Context::new();
        ctx.leave_sweeping_to_host(true);
        ctx.collect_garbage();
        ctx
    }

    #[test]
    fn al_crecer_se_adelanta_el_control() {
        // En un equipo cargado mirar lo nuevo cuesta más, y entonces se mira antes. Aquí, como si no costara.
        let collect = |ctx: &mut Context| {
            ctx.collect_if_due();
            ctx.heap().tally.pace.set(1);
            ctx.heap().set_alarm();
        };
        let mut ctx = fresh();
        collect(&mut ctx);
        let meter = ctx.meter.clone();
        meter.refuel();
        assert!(!meter.burn());
        let held = Reservation::new(NEW_BYTES + 1);
        assert!(meter.burn() && ctx.heap().due() == Some(Scope::New));
        collect(&mut ctx);
        meter.refuel();
        assert!(ctx.heap().due().is_none() && !meter.burn());
        // Lo mismo con muchos objetos pequeños.
        let many = |ctx: &mut Context, count| (0..count).map(|_| ctx.new_object()).collect::<Vec<_>>();
        collect(&mut ctx);
        let few = many(&mut ctx, NEW_OBJECTS / 2);
        assert!(!meter.burn());
        let old = many(&mut ctx, NEW_OBJECTS * 4);
        assert!(meter.burn() && ctx.heap().due() == Some(Scope::New));
        collect(&mut ctx);
        // Si los de antes se van, no hace falta mirar los que los sustituyen, hasta que son muchos.
        drop(old);
        let new = many(&mut ctx, NEW_OBJECTS * 3);
        assert!(ctx.heap().due().is_none());
        let more = many(&mut ctx, NEW_OBJECTS);
        assert!(ctx.heap().due() == Some(Scope::New));
        drop((held, few, new, more));
    }

    #[test]
    fn si_mirar_lo_nuevo_cuesta_se_espera_a_menos() {
        let mut ctx = fresh();
        let many: Vec<_> = (0..NEW_OBJECTS / 2).map(|_| ctx.new_object()).collect();
        assert!(ctx.heap().due().is_none());
        // Una vez no basta para llegar al mínimo.
        ctx.heap().note_pace(10_000, Duration::from_millis(3));
        assert!(ctx.heap().due().is_none());
        (0..9).for_each(|_| ctx.heap().note_pace(10_000, Duration::from_millis(3)));
        assert!(ctx.heap().due() == Some(Scope::New));
        // Cuatro objetos no dicen nada, y cuando vuelve a ser barato se vuelve a esperar.
        (0..20).for_each(|_| ctx.heap().note_pace(4, Duration::ZERO));
        assert!(ctx.heap().due() == Some(Scope::New));
        (0..20).for_each(|_| ctx.heap().note_pace(10_000, Duration::from_micros(300)));
        assert!(ctx.heap().due().is_none());
        drop(many);
    }

    #[test]
    fn sin_anfitrion_se_mira_todo_cada_vez_que_se_dobla() {
        let mut ctx = fresh();
        let held = Reservation::new(MIN_FULL + 1);
        assert_eq!(ctx.heap().due(), Some(Scope::New), "de eso se ocupa él");
        ctx.leave_sweeping_to_host(false);
        assert_eq!(ctx.heap().due(), Some(Scope::All));
        ctx.collect_if_due();
        let more = Reservation::new(MIN_FULL / 2);
        assert_eq!(ctx.heap().due(), Some(Scope::New));
        drop((held, more));
    }

    #[test]
    fn los_arboles_del_codigo_no_hacen_recolectar() {
        let mut ctx = fresh();
        ctx.note_memory();
        let tree = crate::memory::TreeReservation::new(MIN_FULL * 4);
        assert_eq!((ctx.heap().due(), ctx.sweep_due()), (None, None));
        // Ni soltarlos esconde lo demás.
        let held = Reservation::new(NEW_BYTES);
        drop(tree);
        assert_eq!(ctx.heap().due(), Some(Scope::New));
        drop(held);
    }

    #[test]
    fn cada_monticulo_lleva_su_cuenta() {
        let (mut big, mut small) = (fresh(), fresh());
        small.note_memory();
        big.note_memory();
        let held = Reservation::new(HEAVY + 1);
        big.note_memory();
        small.note_memory();
        assert_eq!((small.heap().due(), small.sweep_due()), (None, None));
        assert!(big.heap().due().is_some());
        assert_eq!(big.sweep_due(), Some(SweepDue { sweep: Sweep::Recent, urgency: Urgency::Calm }));
        big.note_memory();
        let more = Reservation::new(TOO_HEAVY);
        assert_eq!(big.sweep_due().map(|due| due.urgency), Some(Urgency::Soon));
        let most = Reservation::new(FAR_TOO_HEAVY - TOO_HEAVY);
        assert_eq!(big.sweep_due().map(|due| due.urgency), Some(Urgency::Now));
        drop((held, more, most));
    }

    #[test]
    fn al_preparar_no_se_recolecta_y_lo_de_antes_sigue_pendiente() {
        let mut ctx = fresh();
        ctx.checkpoint().unwrap();
        let looped = |ctx: &mut Context| {
            let object = ctx.new_object();
            object.set(ctx, "me", object.clone()).unwrap();
            object
        };
        drop(looped(&mut ctx));
        // Un hueco de antes, que puede aprovechar lo que se cree después.
        let weak = ctx.new_object().downgrade();
        let many = |ctx: &mut Context, count| (0..count).map(|_| looped(ctx)).collect::<Vec<_>>();
        let (lost, kept) = ctx.prepare(|ctx| {
            let all = many(ctx, NEW_OBJECTS * 2);
            assert!(ctx.heap().due().is_none() && !ctx.meter.burn());
            drop(looped(ctx));
            let held = Reservation::new(NEW_BYTES * 8);
            ctx.leave_sweeping_to_host(false);
            assert!(ctx.heap().due().is_none());
            ctx.leave_sweeping_to_host(true);
            drop(held);
            ctx.prepare(|ctx| ctx.checkpoint()).unwrap();
            (all, ctx.new_object())
        });
        assert!(weak.upgrade().is_none() && ctx.heap().due().is_none());
        drop(lost);
        // De lo nuevo solo quedan el ciclo de antes y el que ha aprovechado el hueco: lo otro ya se ha dado por visto.
        assert_eq!(ctx.collect_new_garbage(), 2);
        assert_eq!(ctx.collect_deeply(Sweep::Recent), NEW_OBJECTS * 2);
        // Y se vuelve a recolectar como siempre.
        let more = many(&mut ctx, NEW_OBJECTS + 1);
        assert_eq!(ctx.heap().due(), Some(Scope::New));
        drop((more, kept));
    }

    #[test]
    fn al_preparar_tambien_se_acaba_la_memoria() {
        let mut ctx = fresh();
        ctx.set_memory_limit(40 << 20);
        let error = ctx.prepare(|ctx| ctx.eval("const all = []; for (;;) all.push([all.length, {}]);")).unwrap_err();
        assert!(ctx.was_stopped() && error.as_string().is_some());
        ctx.eval("1").unwrap();
        ctx.set_memory_limit(1 << 30);
        assert!(!ctx.heap().tally.is_preparing.get());
    }

    #[test]
    fn segun_lo_que_haya_de_reciente() {
        let mut ctx = fresh();
        let old: Vec<_> = (0..MIN_RECENT * 4).map(|_| ctx.new_object()).collect();
        ctx.accept_survivors();
        let mut recent: Vec<_> = (0..MIN_RECENT).map(|_| ctx.new_object()).collect();
        assert_eq!(ctx.sweep_due(), None, "todavía son nuevos");
        ctx.collect_new_garbage();
        assert_eq!(ctx.sweep_due().map(|due| due.sweep), Some(Sweep::Recent));
        assert!(ctx.is_worth_sweeping());
        assert_eq!(ctx.collect_deeply(Sweep::Recent), 0);
        assert_eq!(ctx.sweep_due(), None, "ya se sabe que viven");
        recent.extend((0..MIN_RECENT).map(|_| ctx.new_object()));
        ctx.collect_new_garbage();
        assert_eq!(
            ctx.sweep_due().map(|due| due.sweep),
            Some(Sweep::All),
            "puede sujetarlos algo viejo que ya no usa nadie"
        );
        ctx.heap().note_yield(MIN_RECENT, MIN_RECENT / 2);
        assert_eq!(ctx.sweep_due().map(|due| due.sweep), Some(Sweep::All), "lo de antes no lo ha mirado nadie");
        assert!(ctx.sweep_time(Sweep::Recent) * 2 < ctx.sweep_time(Sweep::All));
        recent.extend((0..MIN_RECENT * 3).map(|_| ctx.new_object()));
        ctx.collect_new_garbage();
        assert_eq!(ctx.sweep_due().map(|due| due.sweep), Some(Sweep::All), "ya es la mitad de todo");
        ctx.collect_deeply(Sweep::All);
        assert_eq!(ctx.sweep_due(), None);
        recent.extend((0..MIN_RECENT).map(|_| ctx.new_object()));
        ctx.collect_new_garbage();
        ctx.heap().note_yield(MIN_RECENT, MIN_RECENT / 2);
        assert_eq!(ctx.sweep_due().map(|due| due.sweep), Some(Sweep::Recent), "ahora sí");
        drop((old, recent));
    }
}
