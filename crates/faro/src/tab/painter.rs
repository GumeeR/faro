//! El pintor de una pestaña: el hilo que dibuja lo que hay en la mesa y se lo da a la ventana.
//!
//! No necesita a la página, que puede llevar segundos con un guion: le basta con lo último que escribió y con lo que la ventana haya movido después.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::Duration;

use faro_base::{Lu, Point};
use faro_paint::{Rasterizer, Roll};
use faro_web::{Caret, Glide};

use super::desk::{Desk, Handle, Job, Task, Written, box_of, shift_of};
use super::sheet::{Drawing, Sheet};
use super::{Command, Floating, Frame, Report, Reporter, scaled};

/// Lo que puede llegar a ocupar su pila. Las franjas las dibujan otros hilos.
const STACK_SIZE: usize = 8 << 20;

struct Painter {
    desk: Arc<Desk>,
    report: Reporter,
    /// El canal de la página.
    page: Sender<Command>,
    /// La interfaz deja ver lo de debajo.
    is_interface: bool,
    rasterizer: Rasterizer,
    sheet: Sheet,
    /// Lo que está enseñando la ventana.
    shown: Option<(Arc<Drawing>, Look)>,
    /// Los vídeos que tiene puestos.
    films: Vec<Floating>,
}

/// Lo que va con un dibujo sin ser parte de él.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    caret: Option<Caret>,
    /// Qué parte de la página se ve: por dónde va y cuánto es, de cero a uno.
    part: Option<(f32, f32)>,
}

/// Abre el hilo. Termina al cerrar la mesa. Sin él no se vería nunca nada, así que si no se puede abrir, o si falla, se pierde la pestaña, y no las demás.
/// Lo cuenta el hilo de la página, que es quien acaba el último.
pub(super) fn spawn(
    desk: Arc<Desk>,
    report: Reporter,
    page: Sender<Command>,
    hurry: Arc<AtomicBool>,
    is_interface: bool,
) -> Option<JoinHandle<()>> {
    let (table, sender) = (desk.clone(), page.clone());
    let give_up = move || {
        table.break_down();
        // La página puede estar en un guion que no termina.
        hurry.store(true, Ordering::Relaxed);
        let _ = sender.send(Command::Close);
    };
    let fail = give_up.clone();
    let body = move || {
        let (rasterizer, sheet, shown, films) = (rasterizer(), Sheet::default(), None, Vec::new());
        let painter = Painter { desk, report, page, is_interface, rasterizer, sheet, shown, films };
        if std::panic::catch_unwind(AssertUnwindSafe(|| painter.run())).is_err() {
            fail();
        }
    };
    let thread = std::thread::Builder::new().name("pintor".into()).stack_size(STACK_SIZE).spawn(body);
    let thread = thread.inspect_err(|error| {
        eprintln!("faro: no se puede dibujar la pestaña: {error}");
        give_up();
    });
    thread.ok()
}

/// Los hilos que ayudan al pintor también van por delante: si no, con el equipo ocupado tendría que esperarlos.
fn rasterizer() -> Rasterizer {
    Rasterizer::with_start(|| faro_window::put_thread_first(true))
}

impl Painter {
    fn run(mut self) {
        faro_window::put_thread_first(true);
        let page = self.page.clone();
        // Si la página ya no está, no hay a quién decírselo.
        let tell = move |handle: Handle, number: u64, by: Point<Lu>| {
            let _ = page.send(Command::Glided(handle.page, number, Glide { wheel: None, node: handle.node, by }));
        };
        loop {
            match self.desk.wait(&tell) {
                Task::Paint(job) => self.paint(job),
                Task::Trim => self.sheet.trim(),
                Task::Pass => self.desk.pass(),
                // Los vídeos siguen apuntados: la página no los ha vuelto a coger.
                Task::Rest => (self.rasterizer, self.sheet, self.shown) = (rasterizer(), Sheet::default(), None),
                Task::End => return,
            }
        }
    }

    fn paint(&mut self, job: Job) {
        let Job { written, hour, places, caret, is_lost, is_awaited } = job;
        if is_awaited {
            // Si la página ya no está, no hay a quién decírselo.
            let _ = self.page.send(Command::Wake);
        }
        if is_lost {
            self.shown = None;
        }
        let roll = written.at(hour);
        let next = roll.next_move(&places).map(|next| written.born + Duration::from_secs_f64(next.max(0.0) / 1000.0));
        self.desk.stir(next, hour);
        let mut list = roll.through(&places);
        if !self.is_interface {
            list.float();
        }
        let films: Vec<Floating> =
            list.floating().filter_map(|(film, at)| Floating::new(film, at, written.scale)).collect();
        self.show_films(&films);
        let drawing = Arc::new(Drawing { list, scale: written.scale, size: written.size });
        let part = if self.is_interface { None } else { written.part(&places) };
        let look = Look { caret: caret.and_then(|caret| written.caret(&roll, caret, &places)), part };
        if self.shown.as_ref().is_some_and(|(old, seen)| *seen == look && drawing.looks_like(old)) {
            if self.films != films {
                self.films.clone_from(&films);
                (self.report)(Report::Films(films));
            }
            return self.desk.keep();
        }
        let delivery = self.desk.spend();
        let Some(shown) = self.sheet.draw(&drawing, &self.rasterizer, self.is_interface) else {
            // Sin memoria para lo nuevo se sigue viendo lo de antes.
            self.shown = None;
            return self.desk.retry();
        };
        self.shown = Some((drawing, look));
        self.films.clone_from(&films);
        let (Look { caret, part }, depth) = (look, written.depth(&places));
        (self.report)(Report::Frame(Frame { shown, caret, part, depth, films, delivery }));
    }

    /// De las imágenes de estos vídeos se entera la ventana sin pasar por la página. De los que ya no van por su cuenta, vuelve a encargarse ella.
    fn show_films(&self, films: &[Floating]) {
        let has = |films: &[Floating], film: &Floating| films.iter().any(|other| other.screen == film.screen);
        for old in self.films.iter().filter(|old| !has(films, old)) {
            old.screen.unwatch();
        }
        for new in films.iter().filter(|new| !has(&self.films, new)) {
            let report = self.report.clone();
            new.screen.watch(move || report(Report::Film));
        }
    }
}

impl Written {
    /// Dónde se ve el cursor, en puntos, con las cajas por ahí. `None` si no se ve.
    fn caret(&self, roll: &Roll, caret: Caret, places: &[Point<Lu>]) -> Option<Caret> {
        let mut rect = caret.rect.translate(shift_of(roll, &caret, places));
        if let Some(i) = box_of(roll, &caret) {
            rect = rect.intersect(&roll.port(i, places)?)?;
        }
        Some(Caret { rect: scaled(rect, self.zoom), ..caret })
    }

    /// Qué parte de la página se ve, si no cabe entera.
    fn part(&self, places: &[Point<Lu>]) -> Option<(f32, f32)> {
        let window = self.roll.scrollers().iter().position(|scroller| scroller.node == self.window);
        let top = window.and_then(|i| places.get(i)).map_or(self.top, |place| place.y.to_f32());
        let (whole, seen) = self.heights;
        (whole > seen + 1.0).then(|| (top / whole, seen / whole))
    }

    /// Lo que han bajado todas las cajas, en puntos. Es para medir si se mueven a tiempo.
    fn depth(&self, places: &[Point<Lu>]) -> f32 {
        let all = places.iter().map(|place| place.y.to_f32()).sum::<f32>();
        self.zoom * if places.is_empty() { self.top } else { all }
    }
}
