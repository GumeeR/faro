//! Partir un texto en frases: el anexo 29 de Unicode, que para esto no necesita saber el idioma.
//!
//! La clase de cada carácter no está en las tablas de `faro-unicode`, así que se deduce de sus propiedades, que es como la define el anexo.
//! Comprobada con la de ICU carácter a carácter.

use faro_unicode::{Category, Property, general_category, has_property};

/// `Sentence_Break`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Cr,
    Lf,
    /// Fin de párrafo que no es ninguno de los anteriores.
    Separator,
    /// No cuenta para nada: es como si no estuviera.
    Transparent,
    Space,
    Lower,
    Upper,
    /// Una letra de las escrituras que no distinguen mayúsculas.
    OtherLetter,
    Numeric,
    /// Un punto, que no siempre acaba la frase.
    Dot,
    /// Lo que la acaba siempre: «!», «?», «。»…
    Terminator,
    /// Una coma, dos puntos: la frase sigue.
    Continue,
    /// Comillas y paréntesis.
    Close,
    Other,
}

fn class(c: char) -> Class {
    use Category as C;
    let is = |property| has_property(c, property);
    let category = general_category(c);
    match c {
        '\r' => Class::Cr,
        '\n' => Class::Lf,
        '\u{85}' | '\u{2028}' | '\u{2029}' => Class::Separator,
        '.' | '\u{2024}' | '\u{fe52}' | '\u{ff0e}' => Class::Dot,
        ',' | '-' | ':' | ';' | '\u{37e}' | '\u{55d}' | '\u{60c}' | '\u{60d}' | '\u{7f8}' | '\u{1802}' | '\u{1808}'
        | '\u{2013}' | '\u{2014}' | '\u{3001}' | '\u{fe10}' | '\u{fe11}' | '\u{fe13}' | '\u{fe14}' | '\u{fe31}'
        | '\u{fe32}' | '\u{fe50}' | '\u{fe51}' | '\u{fe54}' | '\u{fe55}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0c}'
        | '\u{ff0d}' | '\u{ff1a}' | '\u{ff1b}' | '\u{ff64}' => Class::Continue,
        '"'
        | '\''
        | '\u{275b}'..='\u{2760}'
        | '\u{1f676}'..='\u{1f678}'
        | '\u{2e00}'..='\u{2e0d}'
        | '\u{2e1c}'
        | '\u{2e1d}'
        | '\u{2e20}'
        | '\u{2e21}' => Class::Close,
        // Signos árabes que van delante de un número y lo abarcan.
        '\u{600}'..='\u{605}'
        | '\u{6dd}'
        | '\u{890}'
        | '\u{891}'
        | '\u{8e2}'
        | '\u{110bd}'
        | '\u{110cd}'
        | '\u{66b}'
        | '\u{66c}'
        | '\u{19da}' => Class::Numeric,
        '\u{5f3}' => Class::OtherLetter,
        _ if is(Property::GraphemeExtend) || matches!(category, C::SpacingMark | C::Format) => Class::Transparent,
        _ if is(Property::WhiteSpace) => Class::Space,
        // Las minúsculas georgianas no tienen más mayúsculas que las de los titulares.
        '\u{10d0}'..='\u{10fa}' | '\u{10fd}'..='\u{10ff}' | '\u{1c90}'..='\u{1cba}' | '\u{1cbd}'..='\u{1cbf}' => {
            Class::OtherLetter
        }
        _ if is(Property::Lowercase) => Class::Lower,
        _ if is(Property::Uppercase) || category == C::TitlecaseLetter => Class::Upper,
        _ if is(Property::Alphabetic) => Class::OtherLetter,
        _ if category == C::DecimalNumber => Class::Numeric,
        _ if is(Property::SentenceTerminal) => Class::Terminator,
        _ => match category {
            C::OpenPunctuation | C::ClosePunctuation | C::InitialPunctuation | C::FinalPunctuation => Class::Close,
            _ => Class::Other,
        },
    }
}

/// Hasta dónde se ha llegado de un posible final: `SATerm Close* Sp*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Ending {
    None,
    Term,
    Close,
    Space,
}

/// Lo que mide la primera frase de `text`, en octetos.
///
/// Solo se mira hacia delante cuando de eso depende que la frase acabe, y no más allá de la palabra siguiente: el tiempo es proporcional
/// al texto aunque esté hecho para que no lo sea.
pub(super) fn next_sentence(text: &str) -> usize {
    let mut ending = Ending::None;
    // Si lo que acaba es un punto, y si va detrás de una letra, como en «EE.UU.».
    let (mut is_dot, mut is_initial) = (false, false);
    let mut last = Class::Other;
    let mut raw = Class::Other;
    for (at, c) in text.char_indices() {
        let next = class(c);
        let is_after_paragraph = matches!(raw, Class::Cr | Class::Lf | Class::Separator);
        if is_after_paragraph && !(raw == Class::Cr && next == Class::Lf) {
            return at;
        }
        raw = next;
        if next == Class::Transparent {
            continue;
        }
        let continues = match next {
            _ if ending == Ending::None => true,
            Class::Dot | Class::Terminator | Class::Continue => true,
            Class::Space | Class::Cr | Class::Lf | Class::Separator => true,
            Class::Close if ending <= Ending::Close => true,
            Class::Numeric if is_dot && ending == Ending::Term => true,
            Class::Upper if is_initial && ending == Ending::Term => true,
            _ => is_dot && is_lower_ahead(&text[at..]),
        };
        if !continues {
            return at;
        }
        ending = match next {
            Class::Dot | Class::Terminator => {
                is_dot = next == Class::Dot;
                is_initial = is_dot && matches!(last, Class::Lower | Class::Upper);
                Ending::Term
            }
            Class::Close if ending != Ending::None && ending <= Ending::Close => Ending::Close,
            Class::Space if ending != Ending::None => Ending::Space,
            _ => Ending::None,
        };
        last = next;
    }
    text.len()
}

/// Si lo primero que hay que sea letra o final es una minúscula: entonces el punto era de una abreviatura.
fn is_lower_ahead(text: &str) -> bool {
    let is_decisive = |class: &Class| {
        !matches!(
            class,
            Class::Transparent | Class::Space | Class::Numeric | Class::Continue | Class::Close | Class::Other
        )
    };
    text.chars().map(class).find(is_decisive) == Some(Class::Lower)
}
