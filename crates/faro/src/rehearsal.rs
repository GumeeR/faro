//! Un ensayo: maneja la ventana desde un guion, como lo haría una persona, y guarda lo que se ve. Es para las pruebas.
//!
//! Cada línea es una acción: `espera ms`, `ratón x y`, `clic x y [veces]`, `derecho x y`, `pulsa x y`, `suelta x y`, `rueda x y dy`, `muesca x y líneas`
//! (una rueda de las que van a saltos), `desliza x y dy ms` (los dedos sobre un panel táctil: `dy` sesenta veces por segundo), `tecla nombre [⇧⌃⌥⌘]`, `escribe texto`, `compone texto` (vacío si se deja de componer),
//! `inserta texto` (lo que sale de componer), `menú número`, `foto archivo.png` (lo que dibuja Faro), `retrato archivo.png` (lo que enseña el sistema),
//! `captura archivo.png` (lo mismo que «Guardar una captura»), `apunta archivo` (desde ahí, a qué hora pasa cada cosa y se enseña cada imagen: ver
//! [`Notebook`]), `duerme` (a las pestañas que no se ven), `limpia` (suelta ya lo que la pestaña de delante no usa), `tapa` y `destapa` (como si otra ventana la tapara) y `cierra`.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::{Duration, Instant};

use faro_window::{Event, Key, KeyEvent, Modifiers, MouseButton, Swipe};

/// Lo que toca hacer.
pub(crate) enum Step {
    Event(Event),
    /// Lo que ha dibujado Faro.
    Photo(String),
    /// Guardar lo que se ve de la página, como desde el menú pero sin preguntar dónde.
    Capture(String),
    /// Lo que enseña el sistema.
    Portrait(String),
    /// La ventana deja de verse, o vuelve.
    Cover(bool),
    /// Se empieza a apuntar en un archivo.
    Note(String),
    /// Se duermen todas las que no se ven, sin esperar.
    Sleep,
    /// La de delante suelta todo lo que ya no usa.
    Clean,
    Close,
}

pub(crate) struct Rehearsal {
    lines: VecDeque<String>,
    /// Hasta cuándo se espera.
    pub until: Instant,
    pending: VecDeque<Step>,
    /// El gesto que se está haciendo.
    fingers: Option<Fingers>,
}

/// Unos dedos que se deslizan.
struct Fingers {
    at: (f64, f64),
    dy: f64,
    /// Cuándo empezó, los pasos que ha dado y los que tiene que dar.
    start: Instant,
    done: u32,
    count: u32,
}

/// Los pasos por segundo de un gesto.
const PACE: f64 = 60.0;

impl Fingers {
    fn next_time(&self) -> Instant {
        self.start + Duration::from_secs_f64(f64::from(self.done) / PACE)
    }

    fn step(&mut self) -> Step {
        let swipe = if self.done == 0 { Swipe::Begin } else { Swipe::Move };
        self.done += 1;
        self.scroll(self.dy, swipe)
    }

    fn scroll(&self, dy: f64, swipe: Swipe) -> Step {
        let (x, y) = self.at;
        Step::Event(scroll(x, y, dy, swipe))
    }
}

/// Los puntos de cada línea de una rueda de las que van a saltos.
const LINE: f64 = 40.0;

/// Algo que se desplaza hacia abajo tal cual.
fn scroll(x: f64, y: f64, dy: f64, swipe: Swipe) -> Event {
    let (notches, modifiers) = ((0.0, dy / LINE), Modifiers::default());
    Event::Scroll { x, y, dx: 0.0, dy, notches, is_coarse: false, modifiers, swipe }
}

/// Lo que se apunta para medir lo que se nota: una línea por cada cosa que pasa, con los microsegundos desde que se empezó.
///
/// - `rueda hora total`: se ha movido la rueda, y lo que se lleva pedido en total, en puntos.
/// - `suceso hora`: cualquier otra cosa que haga la persona.
/// - `imagen hora altura filas`: se ha enseñado una imagen, con por dónde va la página, en puntos, y los píxeles de alto que han cambiado.
pub(crate) struct Notebook {
    file: BufWriter<File>,
    start: Instant,
    total: f64,
}

impl Notebook {
    pub fn open(path: &str) -> std::io::Result<Notebook> {
        Ok(Notebook { file: BufWriter::new(File::create(path)?), start: Instant::now(), total: 0.0 })
    }

    fn write(&mut self, kind: &str, rest: std::fmt::Arguments<'_>) {
        let now = self.start.elapsed().as_micros();
        // Es para medir: si no se puede escribir, se verá que falta.
        let _ = writeln!(self.file, "{kind} {now}{rest}");
    }

    pub fn event(&mut self, event: &Event) {
        if let Event::Scroll { dy, .. } = event {
            self.total += dy;
            let total = self.total;
            self.write("rueda", format_args!(" {total:.2}"));
        } else {
            self.write("suceso", format_args!(""));
        }
    }

    pub fn frame(&mut self, top: f32, rows: usize) {
        self.write("imagen", format_args!(" {top:.2} {rows}"));
    }
}

/// Los nombres con los que llegan las teclas.
const NAMES: &[&str] = &[
    "Enter",
    "Tab",
    "Escape",
    "Backspace",
    "Delete",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
    "Home",
    "End",
    "PageUp",
    "PageDown",
];

fn modifiers(text: &str) -> Modifiers {
    Modifiers {
        shift: text.contains('⇧'),
        control: text.contains('⌃'),
        option: text.contains('⌥'),
        command: text.contains('⌘'),
    }
}

impl Rehearsal {
    pub fn open(path: &std::path::Path) -> Result<Rehearsal, String> {
        let text =
            std::fs::read_to_string(path).map_err(|error| format!("no se puede leer {}: {error}", path.display()))?;
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
        let lines = lines.map(str::to_owned).collect();
        Ok(Rehearsal { lines, until: Instant::now(), pending: VecDeque::new(), fingers: None })
    }

    /// Lo siguiente, si ya es la hora.
    pub fn next(&mut self) -> Option<Step> {
        if let Some(step) = self.pending.pop_front() {
            return Some(step);
        }
        if Instant::now() < self.until {
            return None;
        }
        if let Some(fingers) = &mut self.fingers {
            let step = fingers.step();
            self.until = fingers.next_time();
            if fingers.done == fingers.count {
                self.pending.push_back(fingers.scroll(0.0, Swipe::End));
                self.fingers = None;
            }
            return Some(step);
        }
        let Some(line) = self.lines.pop_front() else { return Some(Step::Close) };
        self.read(&line);
        // Entre una cosa y otra, lo que tarda una persona. Un gesto empieza ya.
        if self.fingers.is_none() {
            self.until = self.until.max(Instant::now() + Duration::from_millis(60));
        }
        self.pending.pop_front()
    }

    fn read(&mut self, line: &str) {
        let (order, rest) = line.split_once(' ').unwrap_or((line, ""));
        let words: Vec<&str> = rest.split_whitespace().collect();
        let number = |i: usize| words.get(i).and_then(|word| word.parse::<f64>().ok()).unwrap_or(0.0);
        let (x, y, plain) = (number(0), number(1), Modifiers::default());
        let mut add = |event| self.pending.push_back(Step::Event(event));
        let down = |button, clicks| Event::MouseDown { button, x, y, clicks, modifiers: plain };
        let up = |button| Event::MouseUp { button, x, y, modifiers: plain };
        match order {
            "espera" => self.until = Instant::now() + Duration::from_millis(x as u64),
            "ratón" => add(Event::MouseMoved { x, y, modifiers: plain }),
            "clic" => {
                add(Event::MouseMoved { x, y, modifiers: plain });
                for clicks in 1..=number(2).max(1.0) as u32 {
                    add(down(MouseButton::Left, clicks));
                    add(up(MouseButton::Left));
                }
            }
            "pulsa" => add(down(MouseButton::Left, 1)),
            "suelta" => add(up(MouseButton::Left)),
            "derecho" => {
                add(down(MouseButton::Right, 1));
                add(up(MouseButton::Right));
            }
            "rueda" => add(scroll(x, y, number(2), Swipe::Notch)),
            "muesca" => {
                let (count, modifiers) = (number(2), plain);
                let (dy, notches) = (count * LINE, (0.0, count));
                add(Event::Scroll { x, y, dx: 0.0, dy, notches, is_coarse: true, modifiers, swipe: Swipe::Notch });
            }
            "desliza" => {
                let count = (number(3) / 1000.0 * PACE).round().max(1.0) as u32;
                self.fingers = Some(Fingers { at: (x, y), dy: number(2), start: Instant::now(), done: 0, count });
            }
            "tecla" => {
                let name = words.first().copied().unwrap_or("");
                let code = if name == "Dead" { "Quote" } else { "" };
                let key = match NAMES.iter().find(|known| **known == name) {
                    Some(known) => Key::Named(known),
                    None if name == "Dead" => Key::Dead,
                    None => Key::Char(name.chars().next().unwrap_or(' ')),
                };
                let modifiers = modifiers(words.get(1).copied().unwrap_or(""));
                let event = KeyEvent { key, code, modifiers, repeat: false };
                add(Event::KeyDown(event.clone()));
                add(Event::KeyUp(event));
            }
            "escribe" => {
                for c in rest.chars() {
                    let event = KeyEvent { key: Key::Char(c), code: "", modifiers: plain, repeat: false };
                    add(Event::KeyDown(event.clone()));
                    add(Event::Text(c.to_string()));
                    add(Event::KeyUp(event));
                }
            }
            "compone" => add(Event::Composing(rest.to_owned())),
            "inserta" => add(Event::Text(rest.to_owned())),
            "menú" => add(Event::Menu(x as u32)),
            "foto" => self.pending.push_back(Step::Photo(rest.to_owned())),
            "tapa" | "destapa" => self.pending.push_back(Step::Cover(order == "tapa")),
            "captura" => self.pending.push_back(Step::Capture(rest.to_owned())),
            "retrato" => self.pending.push_back(Step::Portrait(rest.to_owned())),
            "apunta" => self.pending.push_back(Step::Note(rest.to_owned())),
            "duerme" => self.pending.push_back(Step::Sleep),
            "limpia" => self.pending.push_back(Step::Clean),
            "cierra" => self.pending.push_back(Step::Close),
            _ => eprintln!("faro: el ensayo no entiende «{line}»"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> Rehearsal {
        Rehearsal { lines: VecDeque::new(), until: Instant::now(), pending: VecDeque::new(), fingers: None }
    }

    #[test]
    fn un_gesto_da_sus_pasos_sin_adelantarse() {
        let mut rehearsal = blank();
        rehearsal.lines.push_back("desliza 10 20 5 100".into());
        let (start, mut steps) = (Instant::now(), Vec::new());
        loop {
            match rehearsal.next() {
                Some(Step::Event(Event::Scroll { x: 10.0, y: 20.0, dy, swipe, .. })) => {
                    let least = f64::from(steps.len() as u32) / PACE;
                    assert!(swipe == Swipe::End || start.elapsed().as_secs_f64() >= least, "{steps:?}");
                    steps.push((dy, swipe));
                }
                Some(Step::Close) => break,
                Some(_) => panic!("solo hay desplazamientos"),
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        let mut expected = vec![(5.0, Swipe::Move); 6];
        expected[0].1 = Swipe::Begin;
        expected.push((0.0, Swipe::End));
        assert_eq!(steps, expected);
    }

    #[test]
    fn un_acento_se_ensaya_como_llega_de_la_ventana() {
        let mut rehearsal = blank();
        for line in ["tecla Dead", "compone ´", "inserta á"] {
            rehearsal.read(line);
        }
        let mut events = rehearsal.pending.into_iter().filter_map(|step| match step {
            Step::Event(event) => Some(event),
            _ => None,
        });
        assert!(matches!(events.next(), Some(Event::KeyDown(KeyEvent { key: Key::Dead, code: "Quote", .. }))));
        assert!(matches!(events.next(), Some(Event::KeyUp(_))));
        assert!(matches!(events.next(), Some(Event::Composing(text)) if text == "´"));
        assert!(matches!(events.next(), Some(Event::Text(text)) if text == "á"));
    }
}
