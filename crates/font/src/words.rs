//! Palabras ya compuestas, para no repetir el trabajo.
//!
//! Una página repite mucho: las mismas palabras en cada párrafo, y los mismos párrafos cada vez que cambia el ancho de
//! la ventana. Aquí se guarda cada palabra con el espacio que lleva detrás, o un trozo entero de texto si en su fuente
//! las palabras dependen unas de otras.

use faro_base::hash::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::compose::Piece;
use crate::itemize::Presentation;
use crate::shape::punctuation;
use crate::shape::spaces::Joint;
use crate::tables::otl::Interest;
use crate::ucd::{self, Joining};
use crate::{Direction, GlyphId, Script};

/// Glifos que se guardan antes de vaciarlo todo y volver a empezar. Son unos diez megas.
const MAX_GLYPHS: usize = 300_000;
/// Lo que ocupa una entrada además de sus glifos, contado en glifos.
const ENTRY_COST: usize = 8;
/// Textos más largos no se guardan enteros.
const MAX_TEXT: usize = 4096;

/// De qué depende cómo se compone una palabra además de sus letras.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Setting {
    /// Número de la lista de fuentes.
    pub list: u32,
    pub script: Script,
    pub presentation: Presentation,
    pub direction: Direction,
}

/// Las palabras compuestas de una misma manera.
pub(crate) struct Table {
    /// Qué tiene que ver el espacio con la palabra siguiente en la primera fuente de la lista.
    pub interest: Interest,
    words: HashMap<Box<str>, Arc<[Piece]>>,
    joints: HashMap<GlyphId, Joint>,
    glyph_count: usize,
}

#[derive(Default)]
pub(crate) struct Words {
    tables: HashMap<Setting, Table>,
    glyph_count: usize,
}

impl Words {
    /// Saca una tabla para usarla. Hay que devolverla con [`put`](Self::put).
    pub fn take(&mut self, setting: Setting) -> Option<Table> {
        let table = self.tables.remove(&setting)?;
        self.glyph_count -= table.glyph_count;
        Some(table)
    }

    pub fn put(&mut self, setting: Setting, table: Table) {
        if self.glyph_count + table.glyph_count > MAX_GLYPHS {
            self.clear();
        }
        self.glyph_count += table.glyph_count;
        self.tables.insert(setting, table);
    }

    pub fn clear(&mut self) {
        *self = Words::default();
    }
}

impl Table {
    pub fn new(interest: Interest) -> Table {
        // La propia tabla también ocupa: cuenta como una entrada.
        Table { interest, words: HashMap::default(), joints: HashMap::default(), glyph_count: ENTRY_COST }
    }

    pub fn get(&self, text: &str) -> Option<Arc<[Piece]>> {
        self.words.get(text).cloned()
    }

    /// Guarda una palabra. Las posiciones de sus trozos se cuentan desde su primera letra.
    pub fn insert(&mut self, text: &str, pieces: Arc<[Piece]>) {
        if text.len() > MAX_TEXT {
            return;
        }
        self.glyph_count += pieces.iter().map(|piece| piece.glyphs.len()).sum::<usize>() + ENTRY_COST;
        self.words.insert(text.into(), pieces);
        if self.glyph_count > MAX_GLYPHS {
            *self = Table::new(self.interest);
        }
    }

    /// Lo que cambia al poner un espacio delante de un glifo.
    pub fn joint(&mut self, first: GlyphId, measure: impl FnOnce() -> Joint) -> Joint {
        *self.joints.entry(first).or_insert_with(measure)
    }
}

/// Divide un texto en palabras, cada una con los espacios que lleva detrás.
pub(crate) fn split(text: &str) -> impl DoubleEndedIterator<Item = Range<usize>> {
    let bytes = text.as_bytes();
    let starts_word = |i: usize| match bytes.get(i + 1) {
        Some(b' ') | None => false,
        Some(byte) if byte.is_ascii() => true,
        // Una marca o un carácter invisible detrás del espacio son parte de él.
        Some(_) => text[i + 1..].chars().next().is_some_and(|c| !joins_previous(c.into())),
    };
    let mut starts = vec![0];
    starts.extend((0..bytes.len()).filter(|i| bytes[*i] == b' ' && starts_word(*i)).map(|i| i + 1));
    let len = text.len();
    (0..starts.len()).map(move |i| starts[i]..starts.get(i + 1).copied().unwrap_or(len))
}

fn joins_previous(c: u32) -> bool {
    ucd::mark(c).is_some() || ucd::is_default_ignorable(c) || ucd::is_emoji_modifier(c) || matches!(c, 0xff9e | 0xff9f)
}

/// Verdadero si lo que rodea a un trozo no influye en él: ni las letras de fuera se unen a las de dentro ni hay que
/// acercar sus signos.
pub(crate) fn is_apart(text: &str, range: &Range<usize>) -> bool {
    let inside = &text[range.clone()];
    let is_apart = |outside: Option<char>, inside: Option<char>| {
        let Some((outside, inside)) = outside.zip(inside) else { return true };
        ucd::joining(outside.into()) == Joining::None && !punctuation::may_meet(outside, inside)
    };
    is_apart(text[..range.start].chars().next_back(), inside.chars().next())
        && is_apart(text[range.end..].chars().next(), inside.chars().next_back())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn division_en_palabras() {
        let split = |text| -> Vec<&str> { split(text).map(|range| &text[range]).collect() };
        assert_eq!(split("uno  dos tres "), ["uno  ", "dos ", "tres "]);
        assert_eq!(split(" a"), [" ", "a"]);
        assert_eq!(split(""), [""]);
        assert_eq!(split("a \u{301}b ñu"), ["a \u{301}b ", "ñu"], "el acento va sobre el espacio");
        assert_eq!(split("a\u{a0}b"), ["a\u{a0}b"]);
    }

    #[test]
    fn el_contexto_solo_cuenta_si_se_une() {
        assert!(is_apart("abc", &(1..2)));
        assert!(!is_apart("سلام", &(2..4)));
        assert!(is_apart("سلام عليكم", &(9..19)));
        assert!(!is_apart("a\u{301}", &(0..1)));
        assert!(!is_apart("a」「", &(4..7)) && is_apart("a「", &(1..4)));
    }
}
