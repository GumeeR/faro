//! Palabras (UAX 29 §4), para seleccionar con doble clic y mover el cursor de palabra en palabra.
//!
//! Con dos retoques que hace la ICU, y por tanto los navegadores: las sílabas coreanas no se juntan con letras de otras escrituras, y sí se
//! juntan entre sí las tailandesas, laosianas, jemeres y birmanas.
//!
//! No hay diccionario. En las escrituras que no separan las palabras con espacios se corta letra a letra (chino, hiragana) o no se corta
//! (tailandés, lao, jemer y birmano).

use crate::properties::{general_category, script};
use crate::tables::{Script, Segment, Word};

/// Un trozo de texto entre dos fronteras de palabra: una palabra, o los espacios y signos que las separan.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WordSegment<'a> {
    /// Dónde empieza, en bytes.
    pub start: usize,
    /// El trozo.
    pub text: &'a str,
    /// Si es una palabra o un número, y no espacios ni signos.
    pub is_word: bool,
}

/// Parte `text` en palabras y lo que hay entre ellas.
///
/// ```
/// use faro_unicode::words;
///
/// let words: Vec<_> = words("Son 3,5 can't!").filter(|w| w.is_word).map(|w| w.text).collect();
/// assert_eq!(words, ["Son", "3,5", "can't"]);
/// ```
pub fn words(text: &str) -> impl Iterator<Item = WordSegment<'_>> {
    let mut start = 0;
    std::iter::from_fn(move || {
        if start == text.len() {
            return None;
        }
        let (length, is_word) = next_word(&text[start..]);
        let segment = WordSegment { start, text: &text[start..start + length], is_word };
        start += length;
        Some(segment)
    })
}

/// La clase de un carácter y, para la regla WB3c, si es un emoji.
fn class(c: char) -> (Word, bool) {
    let segment = Segment::of(c);
    (segment.word, segment.is_pictographic)
}

/// Lo que no cuenta al mirar los vecinos (WB4).
fn is_transparent(class: Word) -> bool {
    matches!(class, Word::Extend | Word::Format | Word::Zwj)
}

fn is_letter(class: Word) -> bool {
    matches!(class, Word::Letter | Word::HebrewLetter)
}

/// Longitud del primer trozo de `text`, que no está vacío, y si es una palabra.
fn next_word(text: &str) -> (usize, bool) {
    use Word::{
        Cr, DoubleQuote, ExtendNumLet, Hangul, HebrewLetter, Katakana, Lf, MidLetter, MidNum, MidNumLet, Newline,
        Numeric, RegionalIndicator, SingleQuote, Space, Zwj,
    };
    let mut chars = text.char_indices();
    let Some((_, first)) = chars.next() else { return (0, false) };
    // `last` es el último que cuenta; `before_last`, el que lo precede; `raw`, el último de verdad.
    let (mut last, _) = class(first);
    let mut before_last = None;
    let mut raw = last;
    let mut half_flag = last == RegionalIndicator;
    let mut is_word = is_letter(last) || matches!(last, Numeric | Katakana | Hangul) || is_ideograph(first, last);
    while let Some((at, c)) = chars.next() {
        let (next, is_pictographic) = class(c);
        let following = || chars.clone().map(|(_, c)| class(c).0).find(|&c| !is_transparent(c));
        let joins = match (raw, next) {
            (Cr, Lf) => true,
            (Newline | Cr | Lf, _) | (_, Newline | Cr | Lf) => false,
            (Zwj, _) if is_pictographic => {
                // Lo que acaba en emoji ya no es una palabra.
                is_word = false;
                (before_last, last, raw) = (Some(last), next, next);
                continue;
            }
            (Space, Space) => true,
            (_, next) if is_transparent(next) => {
                raw = next;
                continue;
            }
            _ => match (last, next) {
                (a, b) if is_letter(a) && is_letter(b) => true,
                (a, MidLetter | MidNumLet | SingleQuote) if is_letter(a) && following().is_some_and(is_letter) => true,
                (MidLetter | MidNumLet | SingleQuote, b) if is_letter(b) && before_last.is_some_and(is_letter) => true,
                (HebrewLetter, SingleQuote) => true,
                (HebrewLetter, DoubleQuote) => following() == Some(HebrewLetter),
                (DoubleQuote, HebrewLetter) => before_last == Some(HebrewLetter),
                (Numeric, Numeric) => true,
                (a, Numeric) if is_letter(a) => true,
                (Numeric, b) if is_letter(b) => true,
                (MidNum | MidNumLet | SingleQuote, Numeric) => before_last == Some(Numeric),
                (Numeric, MidNum | MidNumLet | SingleQuote) => following() == Some(Numeric),
                (Katakana, Katakana) | (Hangul, Hangul) => true,
                (a, ExtendNumLet) => is_letter(a) || matches!(a, Numeric | Katakana | ExtendNumLet),
                (ExtendNumLet, b) => is_letter(b) || matches!(b, Numeric | Katakana),
                (RegionalIndicator, RegionalIndicator) => half_flag,
                _ => false,
            },
        };
        if !joins {
            return (at, is_word);
        }
        is_word |= is_letter(next) || matches!(next, Numeric | Katakana);
        half_flag = next == RegionalIndicator && !half_flag;
        before_last = Some(last);
        last = next;
        raw = next;
    }
    (text.len(), is_word)
}

/// Los caracteres de las escrituras sin espacios, que cada uno por su lado cuentan como palabra.
fn is_ideograph(c: char, class: Word) -> bool {
    class == Word::Other && (general_category(c).is_letter() || matches!(script(c), Script::Han | Script::Hiragana))
}
