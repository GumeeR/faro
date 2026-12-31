//! Propiedades de un carácter suelto.

use crate::tables::{
    BIDI, BIDI_CLASSES, EXTENSIONS, GENERAL, JOINING_TYPES, MIRRORS, PROPERTIES, RECORDS, Record, SCRIPT_CODES,
    SCRIPTS, Segment,
};
use crate::tables::{BidiClass, Category, JoiningType, Normalization, Property, Script, Width};

fn record(c: char) -> &'static Record {
    &RECORDS[usize::from(GENERAL.get(c.into()))]
}

/// Categoría general de `c`.
///
/// ```
/// use faro_unicode::{Category, general_category};
///
/// assert_eq!(general_category('ñ'), Category::LowercaseLetter);
/// assert_eq!(general_category('€'), Category::CurrencySymbol);
/// ```
pub fn general_category(c: char) -> Category {
    record(c).category
}

/// Escritura de `c`.
pub fn script(c: char) -> Script {
    record(c).script
}

/// Todas las escrituras en las que se usa `c`. La mayoría de los caracteres solo tienen la suya.
///
/// ```
/// use faro_unicode::{Script, script, script_extensions};
///
/// // La marca de vocal larga es común al hiragana y al katakana.
/// assert_eq!(script('ー'), Script::Common);
/// assert_eq!(script_extensions('ー'), [Script::Hiragana, Script::Katakana]);
/// ```
pub fn script_extensions(c: char) -> &'static [Script] {
    let record = record(c);
    match EXTENSIONS[usize::from(record.extensions)] {
        [] => std::slice::from_ref(&SCRIPTS[record.script as usize]),
        several => several,
    }
}

/// Si `c` tiene una propiedad de sí o no.
///
/// ```
/// use faro_unicode::{Property, has_property};
///
/// assert!(has_property('\u{3000}', Property::WhiteSpace));
/// assert!(has_property('👍', Property::EmojiModifierBase));
/// ```
#[inline]
pub fn has_property(c: char, property: Property) -> bool {
    record(c).properties >> (property as u32) & 1 == 1
}

/// Si `c` puede empezar un identificador (`ID_Start`).
#[inline]
pub fn is_id_start(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphabetic() } else { has_property(c, Property::IDStart) }
}

/// Si `c` puede seguir en un identificador (`ID_Continue`).
#[inline]
pub fn is_id_continue(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphanumeric() || c == '_' } else { has_property(c, Property::IDContinue) }
}

/// Clase canónica de combinación de `c`; cero si no es una marca que se ordene.
pub fn combining_class(c: char) -> u8 {
    Normalization::of(c).combining
}

/// Clase bidireccional de `c`.
#[inline]
pub fn bidi_class(c: char) -> BidiClass {
    BIDI_CLASSES[usize::from(BIDI.get(c.into()) & 31)]
}

/// Cómo se une `c` a sus vecinas en árabe, siríaco y otras escrituras cursivas.
pub fn joining_type(c: char) -> JoiningType {
    JOINING_TYPES[usize::from(BIDI.get(c.into()) >> 5)]
}

/// El carácter con el que se dibuja `c` cuando el texto va de derecha a izquierda: `(` por `)`.
pub fn mirrored(c: char) -> Option<char> {
    let at = MIRRORS.binary_search_by_key(&u32::from(c), |&(from, _)| from).ok()?;
    char::from_u32(MIRRORS[at].1)
}

/// Anchura asiática de `c` (UAX 11).
pub fn east_asian_width(c: char) -> Width {
    Segment::of(c).width
}

impl Category {
    /// Si es una de las categorías de marcas: `Mn`, `Mc` o `Me`.
    pub fn is_mark(self) -> bool {
        matches!(self, Category::NonspacingMark | Category::SpacingMark | Category::EnclosingMark)
    }

    /// Si es una letra: `Lu`, `Ll`, `Lt`, `Lm` o `Lo`.
    pub fn is_letter(self) -> bool {
        (self as u32) <= Category::OtherLetter as u32
    }

    /// Si es un número: `Nd`, `Nl` o `No`.
    pub fn is_number(self) -> bool {
        matches!(self, Category::DecimalNumber | Category::LetterNumber | Category::OtherNumber)
    }

    /// Si es un signo de puntuación.
    pub fn is_punctuation(self) -> bool {
        (Category::ConnectorPunctuation as u32..=Category::OtherPunctuation as u32).contains(&(self as u32))
    }
}

impl Script {
    /// Código ISO 15924: `Latn`, `Arab`…
    pub fn code(self) -> &'static str {
        SCRIPT_CODES[self as usize]
    }

    /// La escritura que tiene ese código.
    ///
    /// ```
    /// use faro_unicode::Script;
    ///
    /// assert_eq!(Script::from_code("Grek"), Some(Script::Greek));
    /// ```
    pub fn from_code(code: &str) -> Option<Script> {
        SCRIPT_CODES.iter().position(|&c| c == code).map(|i| SCRIPTS[i])
    }
}

impl Property {
    /// Todas las propiedades de sí o no.
    pub fn all() -> &'static [Property] {
        &PROPERTIES
    }
}
