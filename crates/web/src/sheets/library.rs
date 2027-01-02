//! Las hojas que ya se han leído. Mil componentes traen mil `<style>` que dicen lo mismo: se analiza uno y los demás usan ese.
//!
//! Cada hoja lleva un número que dice qué pone: dos con el mismo ponen lo mismo. Una que cambia un guion pasa a tener uno que no tiene nadie.

use std::hash::BuildHasher;
use std::rc::{Rc, Weak};

use faro_base::hash::{FastState, HashMap, HashSet};
use faro_css::{RuleId, Stylesheet};
use faro_url::Url;

use super::{context, descend};

/// Hojas a partir de las cuales se mira cuáles ya no usa nadie.
const MANY: usize = 64;

/// Un texto sin guardarlo entero. La página ya lo tiene, y son muchos.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct Digest {
    length: usize,
    summary: u64,
}

impl Digest {
    pub fn of(text: &str) -> Digest {
        Digest { length: text.len(), summary: FastState::default().hash_one(text) }
    }
}

/// Todo de lo que depende lo que se entiende al leer un texto.
#[derive(PartialEq, Eq, Hash)]
struct Source {
    text: Digest,
    /// La dirección que completa a las que lleva dentro.
    base: String,
    quirks: bool,
}

/// Una hoja a la que le llega otra que importa: su número, el camino hasta el `@import` y el número de la que llega.
type Import = (u64, Box<[RuleId]>, u64);

#[derive(Default)]
pub(super) struct Library {
    numbers: HashMap<Source, u64>,
    imports: HashMap<Import, u64>,
    /// Las que siguen en uso, por su número.
    sheets: HashMap<u64, Weak<Stylesheet>>,
    last: u64,
    /// Las que quedaron la última vez que se quitaron las que sobraban.
    in_use: usize,
}

impl Library {
    /// Un número que no tiene ninguna.
    pub fn fresh(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// La hoja que dice eso, y su número.
    pub fn read(&mut self, text: &str, base: &Url, quirks: bool) -> (Rc<Stylesheet>, u64) {
        let number = self.number(text, base, quirks);
        if let Some(known) = self.get(number) {
            return (known, number);
        }
        let sheet = Rc::new(Stylesheet::parse(text, &context(base, quirks)));
        self.keep(number, &sheet);
        (sheet, number)
    }

    /// Mete en `top`, que tiene ese número, la hoja que importa al final de `path`. Devuelve el número que tiene ahora.
    pub fn import(
        &mut self,
        top: &mut Rc<Stylesheet>,
        number: u64,
        path: &[RuleId],
        text: &str,
        base: &Url,
        quirks: bool,
    ) -> u64 {
        let inner = self.number(text, base, quirks);
        let new = self.last + 1;
        let number = *self.imports.entry((number, path.into(), inner)).or_insert(new);
        self.last = self.last.max(number);
        if let Some(known) = self.get(number) {
            *top = known;
            return number;
        }
        if let Some((rule, outer)) = path.split_last()
            && let Some(parent) = descend(Rc::make_mut(top), outer)
        {
            parent.set_imported(*rule, Stylesheet::parse(text, &context(base, quirks)));
        }
        self.keep(number, top);
        number
    }

    fn number(&mut self, text: &str, base: &Url, quirks: bool) -> u64 {
        let source = Source { text: Digest::of(text), base: base.href(), quirks };
        let new = self.last + 1;
        let number = *self.numbers.entry(source).or_insert(new);
        self.last = self.last.max(number);
        number
    }

    fn get(&self, number: u64) -> Option<Rc<Stylesheet>> {
        self.sheets.get(&number)?.upgrade()
    }

    fn keep(&mut self, number: u64, sheet: &Rc<Stylesheet>) {
        self.sheets.insert(number, Rc::downgrade(sheet));
        if self.sheets.len() < MANY.max(2 * self.in_use) {
            return;
        }
        self.sheets.retain(|_, sheet| sheet.strong_count() > 0);
        self.in_use = self.sheets.len();
        // De una en uso importa también con qué se hizo: así la siguiente que traiga lo mismo acaba en ella.
        let mut used: HashSet<u64> = self.sheets.keys().copied().collect();
        loop {
            let (before, parts) = (used.len(), self.imports.iter().filter(|(_, number)| used.contains(number)));
            let parts: Vec<u64> = parts.flat_map(|((top, _, inner), _)| [*top, *inner]).collect();
            used.extend(parts);
            if used.len() == before {
                break;
            }
        }
        self.imports.retain(|_, number| used.contains(number));
        self.numbers.retain(|_, number| used.contains(number));
    }
}
