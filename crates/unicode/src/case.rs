//! Mayúsculas, minúsculas, títulos y plegado, con las reglas de cada idioma.
//!
//! Casi todo es carácter a carácter, pero no siempre: `ß` da dos letras, `Σ` depende de si acaba palabra, el turco distingue la i con
//! punto de la que no lo tiene, el lituano escribe el punto debajo de la tilde y el griego pierde las tildes en mayúsculas.

mod greek;

use crate::properties::{combining_class, has_property};
use crate::tables::{Case, EXPANSIONS, Property, UNFOLDS, pooled};

/// Idiomas con reglas propias para las mayúsculas.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CaseLanguage {
    /// Cualquiera sin reglas propias.
    #[default]
    Other,
    /// Turco y azerí.
    Turkic,
    /// Lituano.
    Lithuanian,
    /// Griego.
    Greek,
    /// Neerlandés: solo cambia los títulos, porque `ij` cuenta como una letra.
    Dutch,
}

impl CaseLanguage {
    /// El de una etiqueta de idioma como `tr-TR`.
    ///
    /// ```
    /// use faro_unicode::CaseLanguage;
    ///
    /// assert_eq!(CaseLanguage::from_tag("tr-TR"), CaseLanguage::Turkic);
    /// assert_eq!(CaseLanguage::from_tag("es"), CaseLanguage::Other);
    /// ```
    pub fn from_tag(tag: &str) -> CaseLanguage {
        let language = tag.split(['-', '_']).next().unwrap_or("");
        match language.to_ascii_lowercase().as_str() {
            "tr" | "az" | "tur" | "aze" => CaseLanguage::Turkic,
            "lt" | "lit" => CaseLanguage::Lithuanian,
            "el" | "ell" => CaseLanguage::Greek,
            "nl" | "nld" => CaseLanguage::Dutch,
            _ => CaseLanguage::Other,
        }
    }
}

const DOT_ABOVE: char = '\u{307}';
const DOTLESS_I: char = 'ı';
const DOTTED_CAPITAL_I: char = 'İ';

fn shift(c: char, distance: i32) -> char {
    char::from_u32(u32::from(c).wrapping_add_signed(distance)).expect("las tablas solo llevan a caracteres válidos")
}

/// La mayúscula de `c`, si es un solo carácter; si no, `c`.
pub fn to_upper(c: char) -> char {
    shift(c, Case::of(c.into()).upper)
}

/// La minúscula de `c`, si es un solo carácter; si no, `c`.
pub fn to_lower(c: char) -> char {
    shift(c, Case::of(c.into()).lower)
}

/// Plegado simple: lo que comparan las expresiones regulares con las marcas `i` y `u`.
///
/// ```
/// use faro_unicode::fold_simple;
///
/// assert_eq!(fold_simple('K'), 'k');
/// assert_eq!(fold_simple('\u{212a}'), 'k', "el signo de los kelvin también es una ka");
/// ```
pub fn fold_simple(c: char) -> char {
    shift(c, Case::of(c.into()).fold)
}

/// Los caracteres distintos de `c` cuyo plegado simple es `c`.
///
/// ```
/// use faro_unicode::unfold_simple;
///
/// assert_eq!(unfold_simple('k').collect::<String>(), "K\u{212a}");
/// ```
pub fn unfold_simple(c: char) -> impl Iterator<Item = char> {
    let c = u32::from(c);
    let start = UNFOLDS.partition_point(|&(folded, _)| folded < c);
    UNFOLDS[start..]
        .iter()
        .take_while(move |&&(folded, _)| folded == c)
        .filter_map(|&(_, source)| char::from_u32(source))
}

fn push_mapped(out: &mut String, c: char, distance: i32, full: u16) {
    match full {
        0 => out.push(shift(c, distance)),
        at => out.extend(pooled(&EXPANSIONS, at)),
    }
}

/// Plegado completo de un texto: dos textos que solo se distinguen en las mayúsculas dan lo mismo.
///
/// ```
/// use faro_unicode::fold;
///
/// assert_eq!(fold("STRASSE"), fold("Straße"));
/// ```
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let case = Case::of(c.into());
        push_mapped(&mut out, c, case.fold, case.full_fold);
    }
    out
}

/// `text` en mayúsculas.
///
/// ```
/// use faro_unicode::{CaseLanguage, uppercase};
///
/// assert_eq!(uppercase("weiß", CaseLanguage::Other), "WEISS");
/// assert_eq!(uppercase("iyi", CaseLanguage::Turkic), "İYİ");
/// assert_eq!(uppercase("Μαΐου", CaseLanguage::Greek), "ΜΑΪΟΥ");
/// ```
pub fn uppercase(text: &str, language: CaseLanguage) -> String {
    if language == CaseLanguage::Greek {
        return greek::uppercase(text);
    }
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        match (language, c) {
            (CaseLanguage::Turkic, 'i') => out.push(DOTTED_CAPITAL_I),
            // La i minúscula lituana conserva el punto bajo una tilde; la mayúscula no lo tiene.
            (CaseLanguage::Lithuanian, DOT_ABOVE) if follows_soft_dotted(&text[..at]) => {}
            _ => push_upper(&mut out, c),
        }
    }
    out
}

fn push_upper(out: &mut String, c: char) {
    if c.is_ascii() {
        return out.push(c.to_ascii_uppercase());
    }
    let case = Case::of(c.into());
    push_mapped(out, c, case.upper, case.full_upper);
}

/// `text` en minúsculas.
///
/// ```
/// use faro_unicode::{CaseLanguage, lowercase};
///
/// assert_eq!(lowercase("ΟΔΥΣΣΕΥΣ", CaseLanguage::Other), "οδυσσευς");
/// assert_eq!(lowercase("ISPARTA", CaseLanguage::Turkic), "ısparta");
/// ```
pub fn lowercase(text: &str, language: CaseLanguage) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if c.is_ascii() && c != 'I' && c != 'J' {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        let rest = &text[at + c.len_utf8()..];
        match (language, c) {
            (_, 'Σ') => out.push(if ends_word(&text[..at], rest) { 'ς' } else { 'σ' }),
            (CaseLanguage::Turkic, 'I') => out.push(if is_before(rest, |c| c == DOT_ABOVE) { 'i' } else { DOTLESS_I }),
            (CaseLanguage::Turkic, DOTTED_CAPITAL_I) => out.push('i'),
            (CaseLanguage::Turkic, DOT_ABOVE) if follows(&text[..at], |c| c == 'I') => {}
            (CaseLanguage::Lithuanian, 'I' | 'J' | 'Į') => {
                out.push(to_lower(c));
                if is_before(rest, |c| combining_class(c) == ABOVE) {
                    out.push(DOT_ABOVE);
                }
            }
            (CaseLanguage::Lithuanian, 'Ì') => out.push_str("i\u{307}\u{300}"),
            (CaseLanguage::Lithuanian, 'Í') => out.push_str("i\u{307}\u{301}"),
            (CaseLanguage::Lithuanian, 'Ĩ') => out.push_str("i\u{307}\u{303}"),
            _ => {
                let case = Case::of(c.into());
                push_mapped(&mut out, c, case.lower, case.full_lower);
            }
        }
    }
    out
}

/// Pone en mayúscula de título la primera letra de `word`, que tiene que empezar en ella, y deja igual el resto.
///
/// No es lo mismo que la mayúscula: `ǆ` da `ǅ`, no `Ǆ`.
///
/// ```
/// use faro_unicode::{CaseLanguage, capitalize_word};
///
/// assert_eq!(capitalize_word("ǆungla", CaseLanguage::Other), "ǅungla");
/// assert_eq!(capitalize_word("ijsland", CaseLanguage::Dutch), "IJsland");
/// ```
pub fn capitalize_word(word: &str, language: CaseLanguage) -> String {
    let mut chars = word.chars();
    let Some(first) = chars.next() else { return String::new() };
    let mut out = String::with_capacity(word.len());
    match (language, first) {
        (CaseLanguage::Turkic, 'i') => out.push(DOTTED_CAPITAL_I),
        (CaseLanguage::Dutch, 'i' | 'I') if chars.as_str().starts_with(['j', 'J']) => {
            out.push_str("IJ");
            chars.next();
        }
        _ => {
            let case = Case::of(first.into());
            push_mapped(&mut out, first, case.title, case.full_title);
        }
    }
    out.push_str(chars.as_str());
    out
}

/// Clase de combinación de las marcas que van encima de la letra.
const ABOVE: u8 = 230;

/// Si lo siguiente que ocupa el sitio de encima de la letra cumple `test`. Las marcas de otros sitios no cuentan.
fn is_before(rest: &str, test: impl Fn(char) -> bool) -> bool {
    for c in rest.chars() {
        if test(c) {
            return true;
        }
        if matches!(combining_class(c), 0 | ABOVE) {
            return false;
        }
    }
    false
}

/// Si la letra a la que acompaña lo que viene cumple `test`, sin otra marca encima.
fn follows(before: &str, test: impl Fn(char) -> bool) -> bool {
    for c in before.chars().rev() {
        if test(c) {
            return true;
        }
        if matches!(combining_class(c), 0 | ABOVE) {
            return false;
        }
    }
    false
}

fn follows_soft_dotted(before: &str) -> bool {
    follows(before, |c| has_property(c, Property::SoftDotted))
}

/// Si una letra es la última de su palabra: tiene otra delante y ninguna detrás, sin contar apóstrofos ni marcas.
fn ends_word(before: &str, after: &str) -> bool {
    let counts = |c: &char| !has_property(*c, Property::CaseIgnorable);
    let cased = |c: char| has_property(c, Property::Cased);
    before.chars().rev().find(counts).is_some_and(cased) && !after.chars().find(counts).is_some_and(cased)
}
