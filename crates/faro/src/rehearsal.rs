//! Un ensayo: maneja la ventana desde un guion, como lo haría una persona, y guarda lo que se ve. Es para las pruebas.
//!
//! Cada línea es una acción: `espera ms`, `ratón x y`, `clic x y [veces]`, `derecho x y`, `pulsa x y`, `suelta x y`, `rueda x y dy`, `tecla nombre [⇧⌃⌥⌘]`,
//! `escribe texto`, `compone texto` (vacío si se deja de componer), `inserta texto` (lo que sale de componer), `menú número`, `foto archivo.png` (lo que dibuja Faro),
//! `retrato archivo.png` (lo que enseña el sistema), `duerme` (a las pestañas que no se ven) y `cierra`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use faro_window::{Event, Key, KeyEvent, Modifiers, MouseButton};

/// Lo que toca hacer.
pub(crate) enum Step {
    Event(Event),
    /// Lo que ha dibujado Faro.
    Photo(String),
    /// Lo que enseña el sistema.
    Portrait(String),
    /// Se duermen todas las que no se ven, sin esperar.
    Sleep,
    Close,
}

pub(crate) struct Rehearsal {
    lines: VecDeque<String>,
    /// Hasta cuándo se espera.
    pub until: Instant,
    pending: VecDeque<Step>,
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
        Ok(Rehearsal { lines: lines.map(str::to_owned).collect(), until: Instant::now(), pending: VecDeque::new() })
    }

    /// Lo siguiente, si ya es la hora.
    pub fn next(&mut self) -> Option<Step> {
        if let Some(step) = self.pending.pop_front() {
            return Some(step);
        }
        if Instant::now() < self.until {
            return None;
        }
        let Some(line) = self.lines.pop_front() else { return Some(Step::Close) };
        self.read(&line);
        // Entre una cosa y otra, lo que tarda una persona.
        self.until = self.until.max(Instant::now() + Duration::from_millis(60));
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
            "rueda" => add(Event::Scroll { x, y, dx: 0.0, dy: number(2), modifiers: plain }),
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
            "retrato" => self.pending.push_back(Step::Portrait(rest.to_owned())),
            "duerme" => self.pending.push_back(Step::Sleep),
            "cierra" => self.pending.push_back(Step::Close),
            _ => eprintln!("faro: el ensayo no entiende «{line}»"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_acento_se_ensaya_como_llega_de_la_ventana() {
        let mut rehearsal = Rehearsal { lines: VecDeque::new(), until: Instant::now(), pending: VecDeque::new() };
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
