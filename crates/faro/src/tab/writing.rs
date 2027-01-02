//! Lo que la página deja en la mesa: lo que se ve de ella, por dónde va cada cosa y qué movería la rueda bajo el ratón.

use faro_base::Lu;
use faro_web::Wheeled;

use super::desk::{Handle, Hint, Written};
use super::*;

/// Lo que se espera a las hojas de estilos y a las fuentes antes de enseñar la página sin ellas.
const PATIENCE: Duration = Duration::from_millis(1500);
/// Lo que se escribe de más por cada lado, en píxeles de la página: lo que se puede desplazar sin contar con ella. Más allá se vería en blanco. Cuesta menos
/// de una milésima de segundo hasta en las webs más cargadas.
const FAR: f32 = 4000.0;
/// Lo mismo en una que se anima sin parar y que nadie está moviendo: lo de lejos se tiraría sesenta veces por segundo.
const NEAR: f32 = 1000.0;
/// A partir de cuánto entre un dibujo y otro no se repinta sin parar. La mayoría de los GIF van a diez imágenes por segundo, y con uno a la vista, o en
/// lo que se escribe de más, se repinta cada cien milisegundos.
const RESTLESS: Duration = Duration::from_millis(250);
/// Lo que tiene que llevar sin parar para escribir poco. Al cargar, o al pasar el ratón por encima, también cambia varias veces seguidas.
const STREAK: Duration = Duration::from_secs(1);
/// Lo que dura un gesto después de cada paso. La página puede quedarse ocupada en cualquier momento, y entonces hace falta lo de lejos.
const SLIDING: Duration = Duration::from_secs(1);
/// Lo que tiene que llevar tranquila para escribir lo de lejos.
const CALM: Duration = Duration::from_millis(300);
/// Cada cuánto se vuelve a mirar qué hay bajo el ratón mientras algo se mueve.
const GLANCE: Duration = Duration::from_millis(100);

/// Lo que ha hecho la página con un paso de la rueda.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Reaction {
    /// Se lo ha quedado.
    Taken,
    /// Ha movido esta caja.
    Moved(Handle),
    /// Ha movido otra cosa, que la ventana no puede mover.
    Elsewhere,
    /// No había nada que mover.
    Nothing,
}

/// Lo que la pestaña lleva contado en la mesa.
#[derive(Default)]
pub(super) struct Writing {
    /// Qué página es, y el último empujón de la ventana que ha atendido.
    pub page: u64,
    pub heard: u64,
    /// El cursor puede estar en otro sitio aunque la página no haya cambiado.
    pub is_caret_stale: bool,
    /// Dónde ha estado el ratón por última vez, en puntos.
    pub spot: Option<Point>,
    /// Las cajas con barra de lo último que se ha escrito.
    boxes: Vec<NodeId>,
    /// Lo que se ha dicho por última vez: por dónde va cada una, hasta qué empujón y dónde está el cursor.
    said: (Vec<Point<Lu>>, u64, Option<Caret>),
    margin: Margin,
    glance: Paced,
    hint: Paced,
    pointer: Paced,
    asks_everywhere: Option<bool>,
    /// Hay algo que dibujar y todavía no se puede. Lo que se mueve en la página no cuenta hasta que se pueda: ya avisará quien haga falta.
    is_held: bool,
}

impl Writing {
    /// Hay otra página.
    pub fn turn(&mut self, page: u64) {
        *self = Writing { page, heard: self.heard, spot: self.spot, ..Writing::default() };
    }

    /// Mientras no se ve no hay nada que mirar.
    pub fn rest(&mut self) {
        (self.margin, self.glance, self.hint, self.pointer) = Default::default();
    }

    /// El ratón está en este punto de la pestaña.
    pub fn point(&mut self, at: Point) {
        self.spot = Some(at);
        self.hint.due = Some(Instant::now());
    }

    /// Se ha movido algo con la rueda, y bajo el ratón hay ahora otra cosa. `at` es dónde está, si se sabe.
    pub fn slide(&mut self, at: Option<Point>) {
        let now = Instant::now();
        self.spot = at.or(self.spot);
        self.glance.ask(now);
        self.margin.slide(now);
    }

    /// La página ha cambiado, y puede querer otro puntero aunque el ratón no se mueva: los reproductores lo esconden al rato de estar quieto.
    pub fn change(&mut self) {
        self.pointer.ask(Instant::now());
    }

    /// Cuándo toca hacer algo aunque no pase nada.
    fn next(&self) -> Option<Instant> {
        [self.margin.due, self.glance.due, self.hint.due, self.pointer.due].into_iter().flatten().min()
    }
}

/// Algo que basta con hacer cada [`GLANCE`]: enseguida si hace rato de la última vez y, si no, cuando toque.
#[derive(Default)]
struct Paced {
    last: Option<Instant>,
    due: Option<Instant>,
}

impl Paced {
    fn ask(&mut self, now: Instant) {
        self.due.get_or_insert(self.last.map_or(now, |last| now.max(last + GLANCE)));
    }

    /// Si toca ya. Quien pregunta lo hace.
    fn take(&mut self, now: Instant) -> bool {
        let is_due = self.due.is_some_and(|due| due <= now);
        if is_due {
            (self.last, self.due) = (Some(now), None);
        }
        is_due
    }
}

/// Cuánto se escribe de más.
#[derive(Default)]
struct Margin {
    /// Desde cuándo no para de escribirse, y cuándo se escribió lo último.
    streak: Option<(Instant, Instant)>,
    /// Cuándo se ha movido algo con la rueda por última vez.
    slid: Option<Instant>,
    /// Se escribió poco: cuándo hay que escribir más si no vuelve a cambiar.
    due: Option<Instant>,
}

impl Margin {
    fn next(&mut self, now: Instant) -> f32 {
        let going = self.streak.filter(|(_, last)| now < *last + RESTLESS);
        let since = going.map_or(now, |(since, _)| since);
        let is_sliding = self.slid.is_some_and(|slid| now < slid + SLIDING);
        let is_near = now >= since + STREAK && !is_sliding;
        (self.streak, self.due) = (Some((since, now)), is_near.then(|| now + CALM));
        if is_near { NEAR } else { FAR }
    }

    /// Empieza o sigue un gesto. Si se había escrito poco, hace falta más ya.
    fn slide(&mut self, now: Instant) {
        self.slid = Some(now);
        self.due = self.due.map(|_| now);
    }

    fn take(&mut self, now: Instant) -> bool {
        self.due.take_if(|due| *due <= now).is_some()
    }
}

impl Tab {
    /// Deja en la mesa lo que haya cambiado.
    pub(super) fn draw(&mut self) {
        let now = Instant::now();
        self.is_stale |= self.writing.margin.take(now);
        if let Some(to) = self.scroll {
            self.page.scroll_to(to);
            if self.page.scroll_position() == to || !self.page.is_loading() {
                self.scroll = None;
            }
        }
        self.writing.is_held = self.is_early();
        if !self.is_seen() || self.writing.is_held {
            return;
        }
        if !self.is_stale && !self.page.needs_roll() {
            return self.keep_up(now);
        }
        // Como mucho hay uno esperando: si el pintor no da abasto, los de en medio no los iba a ver nadie.
        self.writing.is_held = !self.desk.is_ready();
        if !self.writing.is_held {
            self.write(now);
        }
    }

    /// Falta algo que da forma a la página, y hace poco que se ha abierto.
    fn is_early(&self) -> bool {
        self.page.is_unready() && self.opened.elapsed() < PATIENCE
    }

    /// Escribe lo que se ve y lo que hay alrededor.
    fn write(&mut self, now: Instant) {
        let margin = if self.is_interface { 0.0 } else { self.writing.margin.next(now) };
        let roll = self.page.roll(margin);
        let (told, caret) = (self.page.offsets(), self.page.caret());
        let pixels = |points: f32| ((points * self.view.scale).round() as u32).clamp(1, 16_384);
        let written = Written {
            scale: self.view.scale * self.zoom,
            size: (pixels(self.view.size.width), pixels(self.view.size.height)),
            zoom: self.zoom,
            window: self.page.read(|document| document.root()),
            top: self.page.scroll_position().y,
            heights: (self.page.size().height, self.page_size().height),
            born: self.opened + self.page.hour_zero(),
            roll,
        };
        self.writing.boxes = written.roll.scrollers().iter().map(|scroller| scroller.node).collect();
        self.desk.write(written, &told, self.writing.heard, caret);
        self.writing.said = (told, self.writing.heard, caret);
        (self.is_stale, self.writing.is_caret_stale) = (false, false);
        self.writing.hint.ask(now);
    }

    /// Lo escrito vale: basta con decir por dónde va cada caja y dónde está el cursor.
    fn keep_up(&mut self, now: Instant) {
        let (told, heard) = (self.page.offsets(), self.writing.heard);
        let is_stale = std::mem::take(&mut self.writing.is_caret_stale);
        let caret = is_stale.then(|| self.page.caret()).filter(|caret| *caret != self.writing.said.2);
        let is_moved = (&told, heard) != (&self.writing.said.0, self.writing.said.1);
        if !is_moved && caret.is_none() {
            return;
        }
        self.desk.move_to(&told, heard, caret);
        self.writing.said = (told, heard, caret.unwrap_or(self.writing.said.2));
        if is_moved {
            self.writing.hint.ask(now);
        }
    }

    /// Al moverse la página, el ratón está sobre otra cosa.
    pub(super) fn glance(&mut self) {
        let now = Instant::now();
        if self.writing.pointer.take(now) && self.mouse.is_some() {
            self.look_at_pointer();
        }
        if !self.writing.glance.take(now) {
            return;
        }
        if let Some((at, modifiers)) = self.mouse {
            self.page.mouse(self.to_page(at), Mouse::Move, modifiers);
            self.look_at_pointer();
        }
        self.writing.hint.due = Some(now);
    }

    /// Cuenta qué movería la rueda donde está el ratón, para que la ventana no lo tenga que preguntar.
    pub(super) fn publish(&mut self) {
        let is_due = self.writing.hint.take(Instant::now());
        // La interfaz decide siempre ella.
        if !self.is_seen() || self.is_interface {
            return;
        }
        let asks = self.page.asks_everywhere();
        let hint = self.writing.spot.filter(|_| is_due).map(|at| {
            let slope = self.page.slope(self.to_page(at));
            Hint { at, heard: self.writing.heard, slope }
        });
        if hint.is_some() || self.writing.asks_everywhere != Some(asks) {
            self.writing.asks_everywhere = Some(asks);
            self.desk.publish(hint, asks);
        }
    }

    /// Mueve lo que toque con la rueda, y dice qué ha sido.
    pub(super) fn wheel(&mut self, wheel: &Wheel) -> Reaction {
        let before = self.page.offsets();
        let wheeled = self.page.wheel(&self.on_page(wheel));
        self.writing.slide(Some(wheel.at));
        match wheeled {
            Wheeled::Taken => Reaction::Taken,
            Wheeled::Nothing => Reaction::Nothing,
            Wheeled::Moved(node) => {
                self.scroll = None;
                let (after, boxes) = (self.page.offsets(), &self.writing.boxes);
                let mut moved = before.iter().zip(&after).zip(boxes).filter(|((old, new), _)| old != new);
                // Si se mueve alguna más, algo hace la página con la rueda, y es mejor que siga ella.
                let is_alone = moved.all(|(_, other)| Some(*other) == node);
                match node.filter(|node| is_alone && boxes.contains(node)) {
                    Some(node) => Reaction::Moved(Handle { page: self.writing.page, node }),
                    None => Reaction::Elsewhere,
                }
            }
        }
    }

    /// Lo que se puede dormir si no llega nada.
    pub(super) fn patience(&self) -> Option<Duration> {
        let is_held = self.writing.is_held;
        let next = if is_held { self.page.next_task() } else { self.page.next_wakeup() };
        let next = next.into_iter().chain(self.page.next_upkeep()).min();
        let next = next.map(|at| at.saturating_sub(self.opened.elapsed()));
        if let Some(since) = self.unseen_since {
            return next.map(|wait| wait.max(unhurried(since.elapsed(), || self.page.is_sounding())));
        }
        let own = self.writing.next().map(|at| at.saturating_duration_since(Instant::now()));
        // Pasado un rato se dibuja con lo que haya.
        let late = (is_held && self.is_early()).then(|| PATIENCE.saturating_sub(self.opened.elapsed()));
        next.into_iter().chain(own).chain(late).min()
    }
}

/// Cada cuánto se atienden, como mucho, los temporizadores de una página que no ve nadie. Lo mismo que Chrome: pasados diez segundos, una vez por segundo.
/// La que suena puede estar preparando lo que se oirá enseguida.
fn unhurried(unseen: Duration, is_sounding: impl FnOnce() -> bool) -> Duration {
    let is_forgotten = unseen >= Duration::from_secs(10) && !is_sounding();
    Duration::from_millis(if is_forgotten { 1000 } else { 250 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_que_no_ve_nadie_se_despierta_poco() {
        let every = |seconds, is_sounding| unhurried(Duration::from_secs(seconds), || is_sounding).as_millis();
        assert_eq!([every(0, false), every(9, false), every(10, false), every(3600, false)], [250, 250, 1000, 1000]);
        assert_eq!([every(0, true), every(3600, true)], [250, 250]);
    }

    #[test]
    fn lo_que_se_mira_de_vez_en_cuando_se_mira_tambien_al_final() {
        let (start, mut paced, mut looks) = (Instant::now(), Paced::default(), Vec::new());
        // Pasos cada 16 ms durante medio segundo, y después nada.
        for ms in 0..1000 {
            let now = start + Duration::from_millis(ms);
            if ms % 16 == 0 && ms <= 500 {
                paced.ask(now);
            }
            if paced.take(now) {
                looks.push(ms);
            }
        }
        assert_eq!(looks[0], 0, "la primera, enseguida");
        assert!(looks.windows(2).all(|pair| pair[1] - pair[0] >= 100), "{looks:?}");
        assert!((5..=7).contains(&looks.len()) && looks.last().is_some_and(|last| *last >= 496), "{looks:?}");
    }

    #[test]
    fn una_pagina_que_no_para_escribe_poco_y_al_calmarse_mas() {
        let (start, mut margin) = (Instant::now(), Margin::default());
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(margin.next(at(0)), FAR);
        assert!(!margin.take(at(5000)), "ya tiene lo de lejos");
        // Varios cambios seguidos no son una animación sin fin.
        for ms in (6000..7000).step_by(16) {
            assert_eq!(margin.next(at(ms)), FAR, "{ms}");
        }
        for ms in (7008..8000).step_by(16) {
            assert_eq!(margin.next(at(ms)), NEAR, "{ms}");
            assert!(!margin.take(at(ms + 16)));
        }
        assert!(!margin.take(at(8283)) && margin.take(at(8284)));
        assert!(!margin.take(at(8285)), "una vez basta");
        assert_eq!(margin.next(at(8285)), FAR);
        // Un GIF de diez imágenes por segundo tampoco para, aunque alguna llegue tarde.
        for ms in (0..50).map(|i| 10_000 + i * 100 + (i % 5) * 9) {
            assert_eq!(margin.next(at(ms)), if ms < 11_000 { FAR } else { NEAR }, "{ms}");
            assert!(!margin.take(at(ms + 99)), "entre dos imágenes no da tiempo a calmarse");
        }
    }

    #[test]
    fn al_deslizar_siempre_se_escribe_lo_de_lejos() {
        let (start, mut margin) = (Instant::now(), Margin::default());
        let at = |ms| start + Duration::from_millis(ms);
        let mut written = Vec::new();
        // Una animación que no para, y un gesto de medio segundo.
        for ms in (0..6000).step_by(16) {
            if (3000..3500).contains(&ms) {
                margin.slide(at(ms));
            }
            // En cuanto se mueve algo no se espera ni al cambio siguiente.
            assert_eq!(margin.take(at(ms)), ms == 3008, "{ms}");
            written.push((ms, margin.next(at(ms))));
        }
        let near =
            |from: u64, to: u64| written.iter().filter(|(ms, far)| (from..to).contains(ms) && *far == NEAR).count();
        assert_eq!((near(0, 1000), near(3000, 4480)), (0, 0));
        assert!(near(1008, 3000) > 100 && near(4500, 6000) > 90);
    }
}
