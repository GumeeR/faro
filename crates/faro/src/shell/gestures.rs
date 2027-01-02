//! La rueda y los dedos: qué se mueve con cada gesto.
//!
//! La caja se elige al empezar y no se cambia hasta que el gesto acaba, inercia incluida: al llegar al final de una no se empieza a mover la de fuera. Si no
//! hace falta la página, la mueve la ventana en el momento, y la página se entera después. Si alguien escucha la rueda y se la puede quedar, primero se le
//! pregunta, y en cuanto dice que no, el resto del gesto es ya de la ventana.

use std::time::{Duration, Instant};

use faro_base::Point;
use faro_web::{Modifiers, Wheel};
use faro_window::Swipe;

use super::{Browser, INTERFACE, Part};
use crate::tab::{Command, Handle, Line, Mover, Pushed, Reaction};

/// Una rueda de muescas no dice cuándo empieza ni cuándo acaba: otro gesto es el que llega tras esta pausa.
const PAUSE: Duration = Duration::from_millis(500);
/// Lo que puede tardar en empezar la inercia después de levantar los dedos.
const COAST: Duration = Duration::from_millis(100);
/// O con el ratón a más de estos puntos de donde empezó el anterior.
const SLOP: f32 = 10.0;

/// Un paso de la rueda, en puntos de la ventana.
#[derive(Clone, Copy)]
pub(crate) struct Step {
    pub at: Point,
    pub delta: Point,
    /// Las muescas que son.
    pub notches: Point,
    /// Lo que mueva tiene que llegar poco a poco.
    pub is_smooth: bool,
    pub modifiers: Modifiers,
    pub swipe: Swipe,
    pub time: Instant,
}

impl Browser {
    /// La rueda es de quien la tenía al empezar el gesto, aunque el ratón ya esté en otra parte.
    pub(super) fn turn_wheel(&mut self, step: &Step) {
        let over = if self.over == Part::Interface { INTERFACE } else { self.active };
        let (active, is_modal, top) = (self.active, self.is_modal, self.top() as f32);
        let find = |id: u64| {
            let mut sides = self.interface.iter().chain(&self.tabs);
            let side = sides.find(|side| side.id == id && (id == INTERFACE || id == active && !is_modal))?;
            Some((&side.line, if id == INTERFACE { Point::default() } else { Point::new(0.0, top) }))
        };
        self.gestures.step(over, step, find);
    }
}

#[derive(Default)]
pub(crate) struct Gestures {
    /// Los que ha habido. El número de cada uno va en lo que se le pregunta a la página, que puede contestar cuando ya hay otro.
    count: u64,
    now: Option<Gesture>,
}

/// Lo que se está haciendo.
struct Gesture {
    number: u64,
    /// La pestaña, o la interfaz, en la que empezó: es suyo aunque el ratón ya esté en otra parte.
    side: u64,
    /// Cómo empezó.
    first: Step,
    /// Cuándo llegó el último paso.
    last: Instant,
    rails: Rails,
    hold: Hold,
    /// La página ya ha dicho en este gesto que no se queda con la rueda.
    is_asked: bool,
    /// Ya se ha pedido mover algo.
    has_turned: bool,
}

/// Quién lleva un gesto.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hold {
    /// Nadie todavía: aún no ha habido nada que mover.
    Loose,
    /// La ventana, esta caja.
    Box(Handle),
    /// Se le pregunta a la página en cada paso. Si ya se ha quedado con alguno, los quiere enteros.
    Asked { is_taken: bool },
    /// La página, y no hace falta que diga nada.
    Page,
    /// Lo que se movía ya no está. Lo que quede de inercia no empuja a otra cosa.
    Lost,
}

impl Gestures {
    /// Da un paso. `over` es la pestaña, o la interfaz, que está bajo el ratón, y `find` da el hilo de una y dónde empieza en la ventana, si se la puede
    /// mover ahora.
    pub fn step<'a>(&mut self, over: u64, step: &Step, find: impl Fn(u64) -> Option<(&'a Line, Point)>) {
        let is_there = self.now.as_ref().is_some_and(|gesture| find(gesture.side).is_some());
        if self.is_new(step, is_there) {
            self.tell_over(Duration::ZERO, &find);
            self.count += 1;
            self.now = Some(Gesture::new(self.count, over, step));
        }
        // Puede ser la inercia de uno que empezó en otra parte.
        let Some(gesture) = &mut self.now else { return };
        gesture.last = step.time;
        match find(gesture.side) {
            Some((line, corner)) if step.delta != Point::default() => {
                gesture.has_turned = true;
                gesture.advance(line, step.at - corner, step);
            }
            Some(_) => {}
            None => self.now = None,
        }
        match step.swipe {
            Swipe::End => self.tell_over(COAST, &find),
            Swipe::Rest => {
                self.tell_over(Duration::ZERO, &find);
                self.now = None;
            }
            _ => {}
        }
    }

    /// Le dice a la página que lo que se estaba moviendo se ha acabado, salvo que antes de eso llegue otro paso.
    fn tell_over<'a>(&self, after: Duration, find: impl Fn(u64) -> Option<(&'a Line, Point)>) {
        let turned = self.now.as_ref().filter(|gesture| gesture.has_turned);
        if let Some((line, _)) = turned.and_then(|gesture| find(gesture.side)) {
            line.tell(Command::Lift(after));
        }
    }

    /// Si empieza otro gesto. `is_there`: el de ahora se puede seguir haciendo donde empezó.
    fn is_new(&self, step: &Step, is_there: bool) -> bool {
        let now = self.now.as_ref().filter(|_| is_there);
        match step.swipe {
            Swipe::Begin => true,
            Swipe::Move => now.is_none_or(|now| now.first.swipe == Swipe::Notch),
            Swipe::Notch => now.is_none_or(|now| {
                let (first, away) = (&now.first, step.at - now.first.at);
                (first.swipe, first.modifiers) != (Swipe::Notch, step.modifiers)
                    || away.length() > SLOP
                    || step.time >= now.last + PAUSE
            }),
            // Lo que pasa al levantar los dedos es siempre de lo que se estaba haciendo.
            Swipe::End | Swipe::Coast | Swipe::Rest => false,
        }
    }

    /// Lo que ha hecho la página con un paso por el que se le preguntaba.
    pub fn hear(&mut self, number: u64, reaction: Reaction) {
        let gesture = self.now.as_mut().filter(|gesture| gesture.number == number);
        let Some(gesture) = gesture.filter(|gesture| matches!(gesture.hold, Hold::Asked { .. })) else { return };
        gesture.is_asked = reaction != Reaction::Taken;
        gesture.hold = match reaction {
            Reaction::Taken => Hold::Asked { is_taken: true },
            Reaction::Moved(handle) => Hold::Box(handle),
            Reaction::Elsewhere => Hold::Page,
            Reaction::Nothing => Hold::Loose,
        };
    }
}

impl Gesture {
    fn new(number: u64, side: u64, first: &Step) -> Gesture {
        let hold = if side == INTERFACE { Hold::Page } else { Hold::Loose };
        let (rails, last) = (Rails::default(), first.time);
        Gesture { number, side, first: *first, last, rails, hold, is_asked: false, has_turned: false }
    }

    /// Mueve lo que toque, con el ratón en ese punto de la pestaña.
    fn advance(&mut self, line: &Line, at: Point, step: &Step) {
        let kept = self.rails.keep(step.delta);
        let Step { delta, notches, is_smooth, modifiers, swipe, .. } = *step;
        // Unos dedos dicen cuándo acaban, y una rueda de muescas no.
        let pause = (swipe == Swipe::Notch).then_some(PAUSE);
        let whole = Wheel { gesture: self.number, at, delta, notches, is_smooth, pause, modifiers };
        let straight = |own: f32, kept: f32| if kept == 0.0 { 0.0 } else { own };
        let notches = Point::new(straight(notches.x, kept.x), straight(notches.y, kept.y));
        let part = Wheel { delta: kept, notches, ..whole };
        if self.hold == Hold::Loose && kept != Point::default() {
            self.hold = match line.mover(at, kept, self.is_asked) {
                Mover::Window(handle) => Hold::Box(handle),
                Mover::Asked => Hold::Asked { is_taken: false },
                Mover::Page => Hold::Loose,
            };
        }
        match self.hold {
            Hold::Box(handle) => match line.slide(handle, &whole, kept) {
                Pushed::By(..) => {}
                Pushed::Stiff => line.tell(Command::Wheel(part)),
                Pushed::Gone => self.hold = if step.swipe == Swipe::Coast { Hold::Lost } else { Hold::Loose },
            },
            Hold::Asked { is_taken: true } => line.tell(Command::Ask(whole)),
            _ if kept == Point::default() => {}
            Hold::Asked { is_taken: false } => line.tell(Command::Ask(part)),
            // Aunque desde aquí no se vea nada que mover: la página puede saber más, y alguien puede estar escuchando.
            Hold::Loose | Hold::Page => line.tell(Command::Wheel(part)),
            Hold::Lost => {}
        }
    }
}

/// Los dedos nunca van rectos del todo. Mientras vayan sobre todo hacia un lado, lo que se tuercen no cuenta: si no, al bajar por una página se movería, y
/// se quedaría con el gesto, cualquier fila que se deslice a lo ancho. Es lo mismo que hace Chromium en el Mac.
#[derive(Default)]
struct Rails {
    /// Lo que se ha movido hace poco en cada eje.
    lately: Point,
}

impl Rails {
    /// Cuánto pesa lo anterior en cada paso.
    const MEMORY: f32 = 0.8;

    /// La parte de un paso que cuenta.
    fn keep(&mut self, delta: Point) -> Point {
        let mix = |old: f32, new: f32| old * Rails::MEMORY + new.abs();
        self.lately = Point::new(mix(self.lately.x, delta.x), mix(self.lately.y, delta.y));
        let Point { x, y } = self.lately;
        match () {
            () if y >= 2.0 * x => Point::new(0.0, delta.y),
            () if x >= 2.0 * y => Point::new(delta.x, 0.0),
            () => delta,
        }
    }
}

#[cfg(test)]
mod tests {
    use faro_web::Glide;

    use super::*;
    use crate::tab::Still;

    /// La pestaña que se ve en las pruebas, y dónde empieza en la ventana.
    const TAB: u64 = 7;
    const CORNER: Point = Point::new(0.0, 84.0);
    const HERE: Point = Point::new(50.0, 50.0);

    /// Una pestaña y quien la mueve, con su propio reloj.
    struct Hand {
        tab: Still,
        gestures: Gestures,
        now: Instant,
        at: Point,
        is_smooth: bool,
    }

    impl Hand {
        fn new() -> Hand {
            let tab = Still::new();
            tab.say(HERE, false);
            Hand { tab, gestures: Gestures::default(), now: Instant::now(), at: HERE, is_smooth: false }
        }

        fn wait(&mut self, ms: u64) {
            self.now += Duration::from_millis(ms);
        }

        fn step(&mut self, swipe: Swipe, x: f32, y: f32) {
            self.step_on(TAB, swipe, Point::new(x, y));
        }

        /// Un paso con el ratón sobre esa pestaña.
        fn step_on(&mut self, over: u64, swipe: Swipe, delta: Point) {
            self.wait(16);
            let at = self.at + CORNER;
            let step = Step {
                at,
                delta,
                notches: Point::new(delta.x / Wheel::NOTCH, delta.y / Wheel::NOTCH),
                is_smooth: self.is_smooth,
                modifiers: Modifiers::default(),
                swipe,
                time: self.now,
            };
            let line = &self.tab.line;
            self.gestures.step(over, &step, |id| (id == TAB).then_some((line, CORNER)));
        }

        /// Lo que se le ha dicho a la página desde la última vez.
        fn told(&self) -> Vec<String> {
            let name = |command| match command {
                Command::Wheel(Wheel { at, delta, .. }) => {
                    format!("rueda {} {} en {},{}", delta.x, delta.y, at.x, at.y)
                }
                Command::Ask(Wheel { delta, .. }) => format!("pregunta {} {}", delta.x, delta.y),
                Command::Glided(_, number, Glide { wheel, by, .. }) => {
                    format!("va {number}: {} de {}", by.y, wheel.map_or(0.0, |wheel| wheel.delta.y))
                }
                Command::Lift(after) => format!("acaba en {}", after.as_millis()),
                _ => "otra cosa".to_owned(),
            };
            self.tab.commands.try_iter().map(name).collect()
        }

        /// El número del gesto por el que se ha preguntado.
        fn asked(&self) -> u64 {
            let number = |command| if let Command::Ask(wheel) = command { Some(wheel.gesture) } else { None };
            self.tab.commands.try_iter().find_map(number).expect("ha preguntado")
        }
    }

    #[test]
    fn la_caja_no_cambia_hasta_que_acaba_el_gesto() {
        let mut hand = Hand::new();
        hand.step(Swipe::Begin, 0.0, 0.0);
        assert_eq!(hand.told(), [""; 0], "aún no se ha movido nada");
        hand.step(Swipe::Begin, 0.0, 150.0);
        hand.step(Swipe::Move, 0.0, 100.0);
        assert_eq!(hand.tab.places(), [0, 200], "se queda en el final");
        assert_eq!(hand.told(), ["va 1: 150 de 150", "va 2: 50 de 100"]);
        // Lo que sobra no mueve la de fuera: ni con los dedos ni con la inercia.
        hand.step(Swipe::Move, 0.0, 10.0);
        hand.step(Swipe::End, 0.0, 0.0);
        hand.step(Swipe::Coast, 0.0, 10.0);
        assert_eq!(hand.tab.places(), [0, 200]);
        let told = ["va 2: 0 de 10", "acaba en 100", "va 2: 0 de 10"];
        assert_eq!(hand.told(), told, "la página se entera, por si alguien lo escucha");
        hand.step(Swipe::Coast, 0.0, -30.0);
        assert_eq!(hand.tab.places(), [0, 170], "sigue siendo la misma");
        hand.step(Swipe::Coast, 0.0, 30.0);
        hand.step(Swipe::Rest, 0.0, 0.0);
        // En el siguiente ya sí.
        hand.tab.say(HERE, false);
        hand.step(Swipe::Begin, 0.0, 10.0);
        assert_eq!(hand.tab.places(), [10, 200]);
    }

    #[test]
    fn con_una_rueda_de_muescas_el_gesto_dura_mientras_no_se_pare_ni_se_mueva_el_raton() {
        let mut hand = Hand::new();
        for _ in 0..4 {
            hand.step(Swipe::Notch, 0.0, 100.0);
            hand.wait(300);
        }
        assert_eq!(hand.tab.places(), [0, 200]);
        // El ratón tiembla un poco: es el mismo gesto.
        hand.at.x += 5.0;
        hand.step(Swipe::Notch, 0.0, 100.0);
        assert_eq!(hand.tab.places(), [0, 200]);
        // Se va a otra parte de la misma caja, que ya no puede bajar más.
        hand.at.x += 20.0;
        hand.tab.say(hand.at, false);
        hand.step(Swipe::Notch, 0.0, 100.0);
        assert_eq!(hand.tab.places(), [100, 200]);
        // Y la pausa también empieza otro.
        hand.tab.say(hand.at, false);
        hand.step(Swipe::Notch, 0.0, -10.0);
        assert_eq!(hand.tab.places(), [90, 200], "sin pausa sigue con la ventana");
        hand.wait(500);
        hand.tab.say(hand.at, false);
        hand.step(Swipe::Notch, 0.0, -10.0);
        assert_eq!(hand.tab.places(), [90, 190]);
    }

    #[test]
    fn la_pagina_sabe_cuando_se_acaba_cada_gesto() {
        let mut hand = Hand::new();
        let overs = |hand: &Hand| hand.told().into_iter().filter(|told| told.starts_with("acaba")).collect::<Vec<_>>();
        // Si no se ha movido nada, no se ha acabado nada.
        for swipe in [Swipe::Begin, Swipe::Begin, Swipe::End, Swipe::Begin] {
            hand.step(swipe, 0.0, 0.0);
        }
        assert_eq!(overs(&hand), [""; 0]);
        // Al levantar los dedos puede que siga la inercia. Cuando se para, ya no.
        hand.step(Swipe::Move, 0.0, 10.0);
        hand.step(Swipe::End, 0.0, 0.0);
        assert_eq!(overs(&hand), ["acaba en 100"]);
        hand.step(Swipe::Coast, 0.0, 5.0);
        assert_eq!(overs(&hand), [""; 0]);
        hand.step(Swipe::Rest, 0.0, 0.0);
        assert_eq!(overs(&hand), ["acaba en 0"]);
        // Empezar otro es acabar el que hubiera.
        hand.step(Swipe::Begin, 0.0, 10.0);
        assert_eq!(overs(&hand), [""; 0]);
        hand.step(Swipe::Begin, 0.0, 10.0);
        assert_eq!(overs(&hand), ["acaba en 0"]);
        // De las muescas lo sabe la página, menos cuando el ratón se va a otra parte.
        hand.step(Swipe::Rest, 0.0, 0.0);
        overs(&hand);
        hand.step(Swipe::Notch, 0.0, 10.0);
        hand.step(Swipe::Notch, 0.0, 10.0);
        assert_eq!(overs(&hand), [""; 0]);
        hand.at.x += 20.0;
        hand.step(Swipe::Notch, 0.0, 10.0);
        assert_eq!(overs(&hand), ["acaba en 0"]);
    }

    #[test]
    fn una_muesca_que_va_poco_a_poco_cuenta_desde_donde_acaban_las_de_antes() {
        let mut hand = Hand::new();
        hand.is_smooth = true;
        for _ in 0..3 {
            hand.step(Swipe::Notch, 0.0, 120.0);
        }
        assert_eq!(hand.tab.places(), [0, 0], "el que mueve es el pintor");
        assert_eq!(hand.told(), ["va 0: 0 de 120"; 3]);
        hand.tab.settle();
        assert_eq!(hand.tab.places(), [0, 200], "la tercera no mueve la de fuera");
        assert!(hand.told().iter().all(|told| told.ends_with("de 0")), "los pasos no son de la rueda");
        // Otro gesto sí.
        hand.wait(500);
        hand.tab.say(hand.at, false);
        hand.step(Swipe::Notch, 0.0, 120.0);
        hand.tab.settle();
        assert_eq!(hand.tab.places(), [120, 200]);
    }

    #[test]
    fn se_pregunta_hasta_que_la_pagina_dice_que_no_se_la_queda() {
        let mut hand = Hand::new();
        hand.tab.say(HERE, true);
        hand.step(Swipe::Begin, 1.0, 5.0);
        let first = hand.asked();
        hand.step(Swipe::Move, 1.0, 5.0);
        assert_eq!(hand.told(), ["pregunta 0 5"], "aún no ha contestado");
        hand.gestures.hear(first, Reaction::Taken);
        hand.step(Swipe::Move, 1.0, 5.0);
        assert_eq!(hand.told(), ["pregunta 1 5"], "se la queda, y la quiere entera");
        assert_eq!(hand.tab.places(), [0, 0]);
        hand.gestures.hear(first, Reaction::Nothing);
        hand.step(Swipe::Move, 0.0, 5.0);
        assert_eq!(hand.tab.places(), [0, 5], "ya no se le pregunta");
        // Una respuesta que llega tarde no cambia nada.
        hand.gestures.hear(first, Reaction::Taken);
        hand.step(Swipe::Move, 0.0, 5.0);
        assert_eq!(hand.told(), ["va 1: 5 de 5", "va 2: 5 de 5"]);
        // En el siguiente gesto se vuelve a preguntar.
        hand.tab.say(HERE, true);
        hand.step(Swipe::Begin, 0.0, 5.0);
        assert_ne!(hand.asked(), first);
        hand.gestures.hear(first, Reaction::Nothing);
        hand.step(Swipe::Move, 0.0, 5.0);
        assert_eq!(hand.told(), ["pregunta 0 5"], "esa respuesta era del otro");
    }

    #[test]
    fn se_sigue_con_la_caja_que_haya_movido_la_pagina() {
        let mut hand = Hand::new();
        hand.tab.say(HERE, true);
        hand.step(Swipe::Begin, 0.0, 5.0);
        let (first, node) = (hand.asked(), hand.tab.window);
        hand.gestures.hear(first, Reaction::Moved(Handle { page: 0, node }));
        hand.step(Swipe::Move, 0.0, 5.0);
        assert_eq!(hand.tab.places(), [5, 0]);
        // Si ha sido otra cosa, un marco por ejemplo, el resto es suyo.
        hand.told();
        hand.step(Swipe::Begin, 0.0, 5.0);
        let second = hand.asked();
        hand.gestures.hear(second, Reaction::Elsewhere);
        hand.step(Swipe::Move, 0.0, 5.0);
        hand.step(Swipe::Coast, 0.0, 5.0);
        assert_eq!(hand.told(), ["rueda 0 5 en 50,50"; 2]);
        assert_eq!(hand.tab.places(), [5, 0]);
    }

    #[test]
    fn la_inercia_no_pasa_a_otra_pestana_ni_a_otra_pagina() {
        let mut hand = Hand::new();
        // Empezó en otra pestaña, que ya no se ve.
        hand.step_on(TAB + 1, Swipe::Begin, Point::new(0.0, 5.0));
        hand.step(Swipe::Coast, 0.0, 5.0);
        assert_eq!((hand.told(), hand.tab.places()), (vec![], [0, 0]));
        // Con los dedos aún puestos, en cambio, se mueve lo que hay debajo.
        hand.step(Swipe::Move, 0.0, 5.0);
        assert_eq!(hand.tab.places(), [0, 5]);
        // La página se va a otra a mitad de la inercia.
        hand.step(Swipe::End, 0.0, 0.0);
        hand.tab.turn_page();
        hand.told();
        hand.step(Swipe::Coast, 0.0, 5.0);
        hand.tab.say(HERE, false);
        hand.step(Swipe::Coast, 0.0, 5.0);
        assert_eq!((hand.told(), hand.tab.places()), (vec![], [0, 0]));
        hand.step(Swipe::Rest, 0.0, 0.0);
        hand.step(Swipe::Begin, 0.0, 5.0);
        assert_eq!(hand.tab.places(), [0, 5]);
    }

    #[test]
    fn el_gesto_es_de_donde_empezo_aunque_el_raton_se_vaya() {
        let mut hand = Hand::new();
        hand.step(Swipe::Begin, 0.0, 5.0);
        hand.step_on(INTERFACE, Swipe::Coast, Point::new(0.0, 5.0));
        assert_eq!(hand.tab.places(), [0, 10]);
    }

    #[test]
    fn donde_no_hay_nada_que_mover_lo_decide_la_pagina() {
        let mut hand = Hand::new();
        hand.step(Swipe::Begin, 0.0, -5.0);
        assert_eq!(hand.told(), ["rueda 0 -5 en 50,50"], "ya están las dos arriba");
        // Con el mismo gesto, pero hacia donde sí se puede.
        hand.step(Swipe::Move, 0.0, 5.0);
        assert_eq!(hand.tab.places(), [0, 5]);
    }

    #[test]
    fn lo_que_se_tuercen_los_dedos_no_cuenta() {
        let mut rails = Rails::default();
        let mut keep = |x: f32, y: f32| rails.keep(Point::new(x, y));
        assert_eq!(keep(-1.0, 3.0), Point::new(0.0, 3.0));
        (0..3).for_each(|_| assert_eq!(keep(2.0, 10.0), Point::new(0.0, 10.0)));
        assert_eq!(keep(4.0, 0.0), Point::new(0.0, 0.0), "venía bajando");
        // Si de verdad se cambia de rumbo, en unos pasos se nota.
        assert_eq!(keep(9.0, 8.0), Point::new(9.0, 8.0), "en diagonal");
        for _ in 0..4 {
            keep(9.0, 1.0);
        }
        assert_eq!(keep(9.0, 1.0), Point::new(9.0, 0.0), "a lo ancho");
        assert_eq!(Rails::default().keep(Point::new(60.0, 60.0)), Point::new(60.0, 60.0));
    }
}
