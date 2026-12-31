//! Las tablas y cómo se leen.
//!
//! Unicode tiene 1 114 112 códigos, pero casi todos los vecinos se parecen. Por eso cada tabla parte los códigos en bloques iguales y
//! guarda una sola vez cada bloque distinto: un primer vector dice qué bloque toca, y el segundo tiene los valores ([`Trie`]). Consultar
//! son dos lecturas de memoria. Casi siempre el valor es a su vez el número de un registro con varias propiedades, porque hay miles de
//! caracteres con las mismas.

#[rustfmt::skip]
mod bidi;
#[rustfmt::skip]
mod case;
#[rustfmt::skip]
mod collation;
#[rustfmt::skip]
mod emoji;
#[rustfmt::skip]
mod general;
#[rustfmt::skip]
mod names;
#[rustfmt::skip]
mod normalization;
#[rustfmt::skip]
mod segment;

pub(crate) use bidi::{BIDI, BIDI_CLASSES, BRACKETS, JOINING_TYPES, MIRRORS};
pub(crate) use case::{CASE, CASES, EXPANSIONS, UNFOLDS};
pub(crate) use collation::{ACCENTS, CONTRACTIONS, FIRST_CURRENCY, FIRST_DIGIT, LIGATURES, PRIMARY};
pub(crate) use emoji::*;
pub(crate) use general::{EXTENSIONS, GENERAL, PROPERTIES, RECORDS, SCRIPT_CODES, SCRIPTS};
pub(crate) use names::{CATEGORY_NAMES, PROPERTY_NAMES, SCRIPT_NAMES};
pub(crate) use normalization::{COMPOSITIONS, DECOMPOSITIONS, NORMALIZATION, NORMALIZATIONS};
pub(crate) use segment::{Conjunct, Grapheme, Line, SEGMENT, SEGMENTS, Word};

pub use bidi::{BidiClass, JoiningType};
pub use general::{Category, Property, Script};
pub use segment::Width;

/// Tabla de dos niveles: del código al bloque, y del bloque al valor.
pub(crate) struct Trie<T: 'static> {
    /// Logaritmo del tamaño de los bloques.
    shift: u32,
    index: &'static [u16],
    data: &'static [T],
}

impl<T: Copy + PartialEq> Trie<T> {
    /// Valor del código `c`, que no puede pasar de U+10FFFF.
    #[inline]
    pub(crate) fn get(&self, c: u32) -> T {
        let block = usize::from(self.index[(c >> self.shift) as usize]);
        self.data[(block << self.shift) | (c as usize & ((1 << self.shift) - 1))]
    }

    /// Recorre los tramos seguidos de códigos que cumplen `test`: `(primero, último)`.
    ///
    /// No consulta los códigos uno a uno: un bloque repetido o de un solo valor se resuelve de una vez.
    pub(crate) fn for_each_run(&self, test: impl Fn(T) -> bool, mut found: impl FnMut(u32, u32)) {
        /// Lo que se sabe de un bloque: si no lo cumple nadie, si lo cumplen todos o si hay que mirarlo.
        #[derive(Clone, Copy, PartialEq)]
        enum Summary {
            Unknown,
            None,
            All,
            Mixed,
        }
        let size = 1usize << self.shift;
        let mut summaries = vec![Summary::Unknown; self.data.len() >> self.shift];
        let mut start = None;
        let mut step = |c: u32, inside: bool| match (inside, start) {
            (true, None) => start = Some(c),
            (false, Some(first)) => {
                found(first, c - 1);
                start = None;
            }
            _ => {}
        };
        for (i, &block) in self.index.iter().enumerate() {
            let values = &self.data[usize::from(block) << self.shift..][..size];
            let first = (i << self.shift) as u32;
            let summary = &mut summaries[usize::from(block)];
            if *summary == Summary::Unknown {
                *summary = match values.iter().filter(|&&v| test(v)).count() {
                    0 => Summary::None,
                    n if n == size => Summary::All,
                    _ => Summary::Mixed,
                };
            }
            match summary {
                Summary::Mixed => {
                    for (c, &value) in (first..).zip(values) {
                        step(c, test(value));
                    }
                }
                other => step(first, *other == Summary::All),
            }
        }
        step((self.index.len() << self.shift) as u32, false);
    }
}

/// Las propiedades de `\p{…}` que comparten muchos caracteres.
pub(crate) struct Record {
    pub category: Category,
    pub script: Script,
    /// Posición en [`EXTENSIONS`].
    pub extensions: u8,
    /// Un bit por cada [`Property`].
    pub properties: u64,
}

/// De qué lado es una comilla, según su categoría.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum QuoteSide {
    None,
    Opening,
    Closing,
}

/// Lo que hace falta para partir un texto en líneas, palabras y grafemas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Segment {
    pub line: Line,
    pub grapheme: Grapheme,
    pub word: Word,
    pub conjunct: Conjunct,
    pub width: Width,
    /// Anchura asiática `F`, `W` o `H`.
    pub is_east_asian: bool,
    pub quote: QuoteSide,
    /// Sin asignar todavía, pero reservado para emoji.
    pub is_future_emoji: bool,
    pub is_pictographic: bool,
}

impl Segment {
    #[inline]
    pub(crate) fn of(c: char) -> &'static Segment {
        &SEGMENTS[usize::from(SEGMENT.get(c.into()))]
    }
}

/// Lo que hace falta para normalizar.
pub(crate) struct Normalization {
    /// Clase de combinación.
    pub combining: u8,
    /// Descomposición canónica, como posición en [`DECOMPOSITIONS`].
    pub canonical: u16,
    /// Descomposición de compatibilidad.
    pub compatible: u16,
    /// No cambia en NFC ni puede unirse a lo que tenga delante.
    pub nfc_inert: bool,
    /// Lo mismo en NFKC.
    pub nfkc_inert: bool,
}

impl Normalization {
    #[inline]
    pub(crate) fn of(c: char) -> &'static Normalization {
        &NORMALIZATIONS[usize::from(NORMALIZATION.get(c.into()))]
    }
}

/// Mayúsculas, minúsculas, título y plegado.
pub(crate) struct Case {
    pub upper: i32,
    pub lower: i32,
    pub title: i32,
    pub fold: i32,
    /// Posiciones en [`EXPANSIONS`].
    pub full_upper: u16,
    pub full_lower: u16,
    pub full_title: u16,
    pub full_fold: u16,
}

impl Case {
    #[inline]
    pub(crate) fn of(c: u32) -> &'static Case {
        &CASES[usize::from(CASE.get(c))]
    }
}

/// Cadena de un almacén en el que cada una lleva delante su longitud.
#[inline]
pub(crate) fn pooled(pool: &'static [u32], at: u16) -> impl DoubleEndedIterator<Item = char> + Clone {
    let at = usize::from(at);
    pool[at + 1..][..pool[at] as usize]
        .iter()
        .map(|&c| char::from_u32(c).expect("las tablas solo tienen caracteres válidos"))
}
