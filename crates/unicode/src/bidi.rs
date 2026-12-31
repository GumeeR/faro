//! Texto que mezcla sentidos: qué va de izquierda a derecha y qué de derecha a izquierda (UAX 9).
//!
//! El hebreo y el árabe se leen de derecha a izquierda, pero sus números y las palabras latinas que citan, al revés. El algoritmo da a
//! cada carácter un nivel: los pares van hacia la derecha y los impares hacia la izquierda. Después basta con dar la vuelta a los tramos
//! de cada nivel, del más alto al más bajo ([`visual_order`]).

mod resolve;

use crate::properties::bidi_class;
use crate::tables::BidiClass;
use resolve::Paragraph;

/// Sentido de un párrafo.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BaseDirection {
    /// De izquierda a derecha.
    #[default]
    LeftToRight,
    /// De derecha a izquierda.
    RightToLeft,
    /// El de su primera letra; de izquierda a derecha si no tiene ninguna.
    Auto,
}

/// El nivel de cada byte de `text`. Cada `\n` acaba un párrafo; con [`BaseDirection::Auto`], cada uno elige su sentido.
///
/// Los espacios que acaban en un tabulador o en el final del párrafo llevan ya el nivel del párrafo (regla L1). Los que quedan al final
/// de una línea que se corta antes tiene que cambiarlos quien corta.
///
/// ```
/// use faro_unicode::{BaseDirection, bidi_levels};
///
/// assert_eq!(bidi_levels("ab אב 12", BaseDirection::LeftToRight), [0, 0, 0, 1, 1, 1, 1, 1, 2, 2]);
/// ```
pub fn bidi_levels(text: &str, base: BaseDirection) -> Vec<u8> {
    let mut levels = Vec::with_capacity(text.len());
    let mut start = 0;
    while start < text.len() {
        let separator = text[start..].char_indices().find(|&(_, c)| bidi_class(c) == BidiClass::ParagraphSeparator);
        let end = separator.map_or(text.len(), |(at, c)| start + at + c.len_utf8());
        paragraph_levels(&text[start..end], base, &mut levels);
        start = end;
    }
    levels
}

fn paragraph_levels(text: &str, base: BaseDirection, out: &mut Vec<u8>) {
    // Sin nada que vaya hacia la izquierda no hay nada que resolver. Es lo que pasa casi siempre.
    if base != BaseDirection::RightToLeft && !text.chars().any(|c| is_right_to_left(bidi_class(c))) {
        out.resize(out.len() + text.len(), 0);
        return;
    }
    let mut paragraph = Paragraph::new(text, base);
    paragraph.resolve();
    for (c, &level) in text.chars().zip(paragraph.levels()) {
        out.resize(out.len() + c.len_utf8(), level);
    }
}

/// Si un carácter de esta clase puede dar a algo un nivel que no sea cero en un párrafo de izquierda a derecha.
fn is_right_to_left(class: BidiClass) -> bool {
    use BidiClass::{
        ArabicLetter, ArabicNumber, FirstStrongIsolate, LeftToRightEmbedding, LeftToRightIsolate, LeftToRightOverride,
        Right, RightToLeftEmbedding, RightToLeftIsolate, RightToLeftOverride,
    };
    matches!(
        class,
        Right
            | ArabicLetter
            | ArabicNumber
            | RightToLeftEmbedding
            | RightToLeftOverride
            | RightToLeftIsolate
            | LeftToRightEmbedding
            | LeftToRightOverride
            | LeftToRightIsolate
            | FirstStrongIsolate
    )
}

/// Sentido de un texto según su primera letra (reglas P2 y P3), o `None` si no tiene ninguna. No mira dentro de los trozos aislados.
///
/// Es lo que hace `dir="auto"`.
///
/// ```
/// use faro_unicode::{BaseDirection, first_strong_direction};
///
/// assert_eq!(first_strong_direction("123 שלום"), Some(BaseDirection::RightToLeft));
/// assert_eq!(first_strong_direction("123"), None);
/// ```
pub fn first_strong_direction(text: &str) -> Option<BaseDirection> {
    resolve::first_strong(text.chars().map(bidi_class))
        .map(|rtl| if rtl { BaseDirection::RightToLeft } else { BaseDirection::LeftToRight })
}

/// En qué orden se ven, de izquierda a derecha, unos tramos con estos niveles (regla L2).
///
/// ```
/// use faro_unicode::visual_order;
///
/// // «ab», luego dos trozos en hebreo con un número entre ellos.
/// assert_eq!(visual_order(&[0, 1, 2, 1]), [0, 3, 2, 1]);
/// ```
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let highest = levels.iter().copied().max().unwrap_or(0);
    let lowest_odd = levels.iter().copied().filter(|level| level % 2 == 1).min().unwrap_or(u8::MAX);
    for level in (lowest_odd..=highest).rev() {
        let mut start = 0;
        while start < levels.len() {
            // Los tramos ya vueltos son de nivel mayor, así que los límites siguen siendo los del orden original.
            let length = levels[start..].iter().take_while(|&&l| l >= level).count();
            order[start..start + length].reverse();
            start += length + 1;
        }
    }
    order
}
