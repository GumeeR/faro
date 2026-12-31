//! Contadores, viñetas y comillas (CSS Lists 3, CSS Content 3 §4).

use std::cell::Cell;
use std::sync::Arc;

use faro_css::ComputedStyle;
use faro_css::values::{AutoOr, CounterStyle, Display, Quotes};
use faro_dom::{Document, NodeId, names};

use super::number;
use crate::tree::MarkerShape;

/// Contador con el que se numeran las listas.
const LIST_ITEM: &str = "list-item";

struct Counter {
    name: Arc<str>,
    value: i32,
    /// Nivel del elemento que lo creó.
    depth: u32,
}

/// Contadores a la vista en un punto del documento.
///
/// Uno lo ven el elemento que lo crea, sus descendientes y los hermanos que le siguen. Basta una pila: al salir de un elemento se quitan los
/// que crearon sus hijos, y los suyos quedan para los hermanos.
#[derive(Default)]
pub(super) struct Counters {
    stack: Vec<Counter>,
    depth: u32,
    /// Cambios que se han hecho.
    pub changes: u32,
    /// Alguien ha escrito el valor de alguno.
    pub was_read: Cell<bool>,
}

/// Cambios del contador de las listas que salen del documento y no de la hoja de estilos.
#[derive(Clone, Copy, Default)]
pub(super) struct Numbering {
    reset: Option<i32>,
    increment: Option<i32>,
    set: Option<i32>,
}

impl Counters {
    pub fn enter(&mut self) {
        self.depth += 1;
    }

    pub fn leave(&mut self) {
        let depth = self.depth;
        while self.stack.last().is_some_and(|c| c.depth > depth) {
            self.stack.pop();
        }
        self.depth -= 1;
    }

    /// Aplica `counter-reset`, `counter-increment` y `counter-set`, en ese orden.
    pub fn apply(&mut self, style: &ComputedStyle, numbering: Option<Numbering>) {
        let numbering = numbering.unwrap_or_default();
        if let Some(value) = numbering.reset {
            self.reset(LIST_ITEM, value);
        }
        for change in style.counter_reset().iter() {
            self.reset(&change.name.0, change.value);
        }
        let own_increment = style.counter_increment().iter().any(|c| &*c.name.0 == LIST_ITEM);
        if let Some(by) = numbering.increment.filter(|_| !own_increment) {
            let counter = self.get_mut(LIST_ITEM);
            counter.value = counter.value.saturating_add(by);
        }
        for change in style.counter_increment().iter() {
            let counter = self.get_mut(&change.name.0);
            counter.value = counter.value.saturating_add(change.value);
        }
        if let Some(value) = numbering.set {
            self.get_mut(LIST_ITEM).value = value;
        }
        for change in style.counter_set().iter() {
            self.get_mut(&change.name.0).value = change.value;
        }
    }

    fn reset(&mut self, name: &str, value: i32) {
        self.changes += 1;
        // El de un hermano anterior deja sitio al nuevo; el de un antepasado sigue ahí, debajo.
        match self.stack.iter_mut().rev().find(|c| &*c.name == name) {
            Some(counter) if counter.depth == self.depth => counter.value = value,
            _ => self.stack.push(Counter { name: name.into(), value, depth: self.depth }),
        }
    }

    fn get_mut(&mut self, name: &str) -> &mut Counter {
        self.changes += 1;
        let at = self.stack.iter().rposition(|c| &*c.name == name).unwrap_or_else(|| {
            self.stack.push(Counter { name: name.into(), value: 0, depth: self.depth });
            self.stack.len() - 1
        });
        &mut self.stack[at]
    }

    fn value(&self, name: &str) -> i32 {
        self.was_read.set(true);
        self.stack.iter().rev().find(|c| &*c.name == name).map_or(0, |c| c.value)
    }

    /// `counter()`.
    pub fn text(&self, name: &str, style: &CounterStyle) -> String {
        write(style, self.value(name))
    }

    /// `counters()`: todos los que tienen ese nombre, de fuera adentro.
    pub fn nested_text(&self, name: &str, separator: &str, style: &CounterStyle) -> String {
        self.was_read.set(true);
        let all = self.stack.iter().filter(|c| &*c.name == name).map(|c| write(style, c.value)).collect::<Vec<_>>();
        if all.is_empty() { write(style, 0) } else { all.join(separator) }
    }

    /// Texto de la viñeta de una lista numerada, con lo que la separa del contenido.
    pub fn marker_text(&self, style: &CounterStyle) -> String {
        let suffix = match style {
            CounterStyle::Named(name) => number::suffix(&name.0),
            CounterStyle::Symbols(..) => " ",
        };
        self.text(LIST_ITEM, style) + suffix
    }
}

fn write(style: &CounterStyle, value: i32) -> String {
    use faro_css::values::SymbolsSystem;
    match style {
        CounterStyle::Named(name) => match &*name.0 {
            "none" => String::new(),
            "disc" => "•".into(),
            "circle" => "◦".into(),
            "square" => "▪".into(),
            "disclosure-open" => "▾".into(),
            "disclosure-closed" => "▸".into(),
            name => number::format(name, value),
        },
        CounterStyle::Symbols(system, symbols) => {
            let count = symbols.len() as i32;
            let at = |i: i32| symbols.get(usize::try_from(i).unwrap_or(usize::MAX)).map(|s| s.to_string());
            let text = match system {
                _ if count == 0 => None,
                SymbolsSystem::Cyclic => at((value.wrapping_sub(1)).rem_euclid(count)),
                SymbolsSystem::Fixed => at(value.wrapping_sub(1)),
                // El símbolo se repite una vez por vuelta. Se acota para que un contador enorme no llene la memoria.
                SymbolsSystem::Symbolic if value > 0 => {
                    at((value - 1) % count).map(|s| s.repeat(((value - 1) / count + 1).min(100) as usize))
                }
                SymbolsSystem::Alphabetic if value > 0 && count > 1 => {
                    let (mut rest, mut parts) = (value, Vec::new());
                    while rest > 0 {
                        parts.extend(at((rest - 1) % count));
                        rest = (rest - 1) / count;
                    }
                    Some(parts.into_iter().rev().collect())
                }
                SymbolsSystem::Numeric if count > 1 => {
                    let (mut rest, mut parts) = (value.unsigned_abs(), Vec::new());
                    loop {
                        parts.extend(at((rest % count as u32) as i32));
                        rest /= count as u32;
                        if rest == 0 {
                            break;
                        }
                    }
                    let sign = if value < 0 { "-" } else { "" };
                    Some(sign.to_string() + &parts.into_iter().rev().collect::<String>())
                }
                _ => None,
            };
            text.unwrap_or_else(|| value.to_string())
        }
    }
}

/// Viñeta que se dibuja en vez de escribirse.
pub(super) fn marker_shape(style: &CounterStyle) -> Option<MarkerShape> {
    let CounterStyle::Named(name) = style else { return None };
    Some(match &*name.0 {
        "disc" => MarkerShape::Disc,
        "circle" => MarkerShape::Circle,
        "square" => MarkerShape::Square,
        "disclosure-open" => MarkerShape::DisclosureOpen,
        "disclosure-closed" => MarkerShape::DisclosureClosed,
        _ => return None,
    })
}

/// Lo que hacen `<ol>`, `<ul>` y `<li>` con el contador de las listas.
pub(super) fn list_numbering(document: &Document, node: NodeId, style: &ComputedStyle) -> Option<Numbering> {
    let mut out = Numbering::default();
    match document.html_name(node) {
        Some(&names::OL) => {
            let reversed = document.attr(node, &names::REVERSED).is_some();
            let start = integer(document.attr(node, &names::START));
            // Al revés se empieza por el número de elementos que hay.
            let first = start.unwrap_or_else(|| if reversed { count_items(document, node) } else { 1 });
            out.reset = Some(if reversed { first.saturating_add(1) } else { first.saturating_sub(1) });
        }
        Some(&names::UL | &names::MENU | &names::DIR) => out.reset = Some(0),
        Some(&names::LI) => out.set = integer(document.attr(node, &names::VALUE)),
        _ => {}
    }
    if matches!(style.display(), Display::Box { list_item: true, .. }) {
        let list = document.parent_element(node).filter(|p| document.is_html(*p, &names::OL));
        let reversed = list.is_some_and(|l| document.attr(l, &names::REVERSED).is_some());
        out.increment = Some(if reversed { -1 } else { 1 });
    } else {
        out.set = None;
    }
    Some(out)
}

fn count_items(document: &Document, list: NodeId) -> i32 {
    let count = document.element_children(list).filter(|c| document.is_html(*c, &names::LI)).count();
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// Entero de un atributo de HTML, con lo que haya detrás ignorado.
fn integer(text: Option<&str>) -> Option<i32> {
    let text = text?.trim_ascii_start();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text).bytes().take_while(u8::is_ascii_digit).count();
    let sign = text.len() - text.strip_prefix(['-', '+']).unwrap_or(text).len();
    text[..sign + digits].parse().ok()
}

/// Comillas de apertura o de cierre en el nivel `depth`.
pub(super) fn quote(style: &ComputedStyle, depth: usize, open: bool) -> Arc<str> {
    let side = usize::from(!open);
    match style.quotes() {
        Quotes::None => "".into(),
        Quotes::Pairs(pairs) => {
            pairs.get(depth.min(pairs.len().saturating_sub(1))).map_or("".into(), |p| p[side].clone())
        }
        Quotes::Auto => {
            let language = match style.locale() {
                AutoOr::Value(locale) => locale.0.to_ascii_lowercase(),
                AutoOr::Auto => String::new(),
            };
            let pairs = quotes_of(language.split('-').next().unwrap_or(""));
            pairs[depth.min(1)][side].into()
        }
    }
}

/// Comillas de primer y de segundo nivel de cada idioma, según CLDR.
fn quotes_of(language: &str) -> [[&'static str; 2]; 2] {
    const ANGLE: [&str; 2] = ["«", "»"];
    const DOUBLE: [&str; 2] = ["“", "”"];
    const SINGLE: [&str; 2] = ["‘", "’"];
    const LOW_DOUBLE: [&str; 2] = ["„", "“"];
    const LOW_SINGLE: [&str; 2] = ["‚", "‘"];
    match language {
        "es" | "it" | "pt" | "ca" | "gl" | "eu" | "el" => [ANGLE, DOUBLE],
        "fr" | "hy" => [ANGLE, ANGLE],
        "de" | "cs" | "sk" | "sl" | "is" | "bg" | "lt" => [LOW_DOUBLE, LOW_SINGLE],
        "ru" | "uk" | "be" => [ANGLE, LOW_DOUBLE],
        "pl" | "ro" | "hu" => [["„", "”"], ANGLE],
        "da" | "nb" | "no" | "nn" => [ANGLE, SINGLE],
        "sv" | "fi" => [["”", "”"], ["’", "’"]],
        "ja" | "zh" => [["「", "」"], ["『", "』"]],
        "he" => [["”", "”"], ["’", "’"]],
        _ => [DOUBLE, SINGLE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_contador_lo_ven_los_descendientes_y_los_hermanos_que_siguen() {
        let mut c = Counters::default();
        c.enter();
        c.enter();
        c.reset("x", 5);
        c.enter();
        assert_eq!(c.value("x"), 5, "dentro");
        c.leave();
        c.leave();
        c.enter();
        c.get_mut("x").value += 1;
        assert_eq!(c.value("x"), 6, "un hermano que viene detrás");
        c.leave();
        c.leave();
        assert_eq!(c.value("x"), 0, "fuera del padre ya no existe");
    }

    #[test]
    fn los_anidados_se_apilan_y_los_hermanos_se_sustituyen() {
        let decimal = CounterStyle::named("decimal");
        let mut c = Counters::default();
        c.enter();
        c.enter();
        c.reset("n", 1);
        c.enter();
        c.reset("n", 2);
        assert_eq!(c.nested_text("n", ".", &decimal), "1.2");
        c.leave();
        c.enter();
        c.reset("n", 9);
        assert_eq!(c.nested_text("n", ".", &decimal), "1.9");
        c.leave();
        c.leave();
        assert_eq!(c.nested_text("n", ".", &decimal), "1", "el del hermano de fuera sigue a la vista");
        c.leave();
        assert_eq!(c.nested_text("n", ".", &decimal), "0", "sin ninguno a la vista vale cero");
    }

    #[test]
    fn numeros_de_atributos() {
        assert_eq!(integer(Some(" 12px")), Some(12));
        assert_eq!(integer(Some("-3")), Some(-3));
        assert_eq!(integer(Some("+4")), Some(4));
        assert_eq!(integer(Some("x")), None);
        assert_eq!(integer(Some("99999999999")), None);
        assert_eq!(integer(None), None);
    }
}
