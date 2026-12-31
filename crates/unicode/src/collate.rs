//! Orden alfabético de textos (UTS 10, simplificado).
//!
//! Se compara por criterios sucesivos: primero las letras, sin mirar nada más; si empatan, los acentos; si vuelven a empatar, las
//! mayúsculas. Así `cote`, `coté`, `Coté` y `coter` quedan en ese orden, y los acentos nunca separan palabras que empiezan igual.
//!
//! El orden de las letras es el común a casi todos los idiomas, el de CLDR. De los que tienen uno propio solo está el del español, que
//! pone la `ñ` detrás de la `n`. Los ideogramas van por su código, no por su pronunciación.

use std::cmp::Ordering;

use crate::normalize::{decompose, nfd};
use crate::properties::{combining_class, general_category, has_property, script};
use crate::tables::{
    ACCENTS, CONTRACTIONS, Category, FIRST_CURRENCY, FIRST_DIGIT, LIGATURES, PRIMARY, Property, Script,
};

/// Qué diferencias cuentan. Son los valores de `sensitivity` de `Intl.Collator`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sensitivity {
    /// Solo las letras: `a` = `á` = `A`.
    Base,
    /// Letras y acentos: `a` ≠ `á`, `a` = `A`.
    Accent,
    /// Letras y mayúsculas: `a` = `á`, `a` ≠ `A`.
    Case,
    /// Todo.
    #[default]
    Variant,
}

/// Compara textos por orden alfabético.
///
/// ```
/// use faro_unicode::Collator;
///
/// let mut names = ["Zoe", "ñu", "Ana", "nube", "ágora", "oso", "Agua"];
/// names.sort_by(|a, b| Collator::default().compare(a, b));
/// assert_eq!(names, ["ágora", "Agua", "Ana", "nube", "ñu", "oso", "Zoe"]);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Collator {
    /// Si la `ñ` es una letra aparte, como en español. Si no, es una `n` con una marca.
    pub is_spanish: bool,
    /// Qué diferencias cuentan.
    pub sensitivity: Sensitivity,
    /// Si las cifras seguidas se comparan como un número: `a2` antes que `a10`.
    pub numeric: bool,
    /// Si se pasan por alto los espacios y los signos de puntuación.
    pub ignore_punctuation: bool,
    /// Si a igualdad de letras van antes las mayúsculas.
    pub upper_first: bool,
}

impl Default for Collator {
    fn default() -> Collator {
        Collator {
            is_spanish: true,
            sensitivity: Sensitivity::Variant,
            numeric: false,
            ignore_punctuation: false,
            upper_first: false,
        }
    }
}

/// Lo que aporta un carácter a cada criterio. El cero es no aportar nada.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Element {
    /// Su puesto, con el grupo en el byte alto.
    letter: u32,
    accent: u16,
    /// Mayúsculas, katakana, letras en un círculo…
    variant: u8,
    is_upper: bool,
}

/// Grupos, por orden. El número va en el byte alto de [`Element::letter`].
mod group {
    pub(super) const SYMBOL: u32 = 0 << 24;
    pub(super) const OTHER_SYMBOL: u32 = 1 << 24;
    pub(super) const CURRENCY: u32 = 2 << 24;
    /// Un número entero, con cuántas cifras tiene.
    pub(super) const NUMBER: u32 = 3 << 24;
    pub(super) const LETTER: u32 = 4 << 24;
    pub(super) const OTHER_LETTER: u32 = 5 << 24;
    pub(super) const HAN: u32 = 6 << 24;
    pub(super) const RARE_HAN: u32 = 7 << 24;
}

impl Collator {
    /// En qué orden van `a` y `b`. Son iguales si no los distingue ninguno de los criterios.
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }
        let (a, b) = (self.elements(a), self.elements(b));
        let letters = |e: &Element| Some(e.letter).filter(|&n| n != 0);
        a.iter().filter_map(letters).cmp(b.iter().filter_map(letters)).then_with(|| match self.sensitivity {
            Sensitivity::Base => Ordering::Equal,
            Sensitivity::Accent => compare_accents(&a, &b),
            Sensitivity::Case => compare_case(&a, &b),
            Sensitivity::Variant => compare_accents(&a, &b).then_with(|| self.compare_variants(&a, &b)),
        })
    }

    fn compare_variants(&self, a: &[Element], b: &[Element]) -> Ordering {
        let variants = |elements: &[Element]| -> Vec<u8> { elements.iter().map(|e| e.variant).collect() };
        if self.upper_first {
            return compare_case(b, a).then_with(|| variants(a).cmp(&variants(b)));
        }
        variants(a).cmp(&variants(b))
    }

    fn elements(&self, text: &str) -> Vec<Element> {
        let decomposed;
        let text = if text.is_ascii() {
            text
        } else {
            decomposed = nfd(text);
            &decomposed
        };
        let mut chars: Vec<char> = text.chars().collect();
        let mut out = Vec::with_capacity(chars.len());
        let mut at = 0;
        while let Some(&c) = chars.get(at) {
            if self.numeric && c.is_ascii_digit() {
                at += push_number(&chars[at..], &mut out);
                continue;
            }
            at += 1;
            if self.ignore_punctuation && is_punctuation(c) {
                // Con el signo se van sus marcas.
                at += chars[at..].iter().take_while(|&&c| general_category(c).is_mark()).count();
                continue;
            }
            if let Some((place, rank, variant)) = self.contraction(c, &chars[at..]) {
                chars.remove(at + place);
                let is_upper = has_property(c, Property::Uppercase);
                out.push(Element { letter: group::LETTER | u32::from(rank), accent: 0, variant, is_upper });
                continue;
            }
            push_character(c, &mut out);
        }
        out
    }

    /// Si `c` y una de las marcas que lo siguen forman una letra aparte: dónde está la marca, el puesto de la letra y el desempate.
    fn contraction(&self, c: char, rest: &[char]) -> Option<(usize, u16, u8)> {
        /// Un texto normal no lleva más, y sin tope un montón de marcas costaría el cuadrado.
        const MAX_MARKS: usize = 8;
        if !self.is_spanish && matches!(c, 'n' | 'N') || rest.first().is_none_or(char::is_ascii) {
            return None;
        }
        let mut last_class = 0;
        for (place, &mark) in rest.iter().take(MAX_MARKS).enumerate() {
            let class = combining_class(mark);
            if class == 0 {
                break;
            }
            // Otra marca de la misma clase delante se interpone.
            if class > last_class {
                let key = |r: &&(u16, u16, u16, u8)| (u32::from(r.0), u32::from(r.1)) == (c.into(), mark.into());
                if let Some(&(_, _, rank, variant)) = CONTRACTIONS.iter().find(key) {
                    return Some((place, rank, variant));
                }
            }
            last_class = class;
        }
        None
    }
}

fn compare_case(a: &[Element], b: &[Element]) -> Ordering {
    let upper =
        |elements: &[Element]| -> Vec<bool> { elements.iter().filter(|e| e.letter != 0).map(|e| e.is_upper).collect() };
    upper(a).cmp(&upper(b))
}

/// Un acento vale más que no tener ninguno, y se compara letra a letra: cada una aporta un uno antes que los suyos.
fn compare_accents(a: &[Element], b: &[Element]) -> Ordering {
    let accents = |elements: &[Element]| -> Vec<u16> {
        let each =
            elements.iter().flat_map(|e| [u16::from(e.letter != 0), if e.accent == 0 { 0 } else { e.accent + 1 }]);
        each.filter(|&n| n != 0).collect()
    };
    accents(a).cmp(&accents(b))
}

fn is_punctuation(c: char) -> bool {
    let category = general_category(c);
    category.is_punctuation() || c.is_whitespace()
}

/// Añade el número por el que empieza `text` y devuelve cuántas cifras tenía. Un número con más cifras es mayor, así que van delante.
fn push_number(text: &[char], out: &mut Vec<Element>) -> usize {
    let digits = text.iter().take_while(|c| c.is_ascii_digit()).count();
    let zeros = text[..digits].iter().take_while(|&&c| c == '0').count();
    let element = |value: u32| Element {
        letter: group::NUMBER | value.min((1 << 24) - 1),
        accent: 0,
        variant: 0,
        is_upper: false,
    };
    out.push(element((digits - zeros) as u32));
    out.extend(text[zeros..digits].iter().map(|&digit| element(u32::from(digit))));
    digits
}

fn push_character(c: char, out: &mut Vec<Element>) {
    let code = u32::from(c);
    let rank = PRIMARY.get(code);
    let is_upper = has_property(c, Property::Uppercase);
    let (accent, variant) = u16::try_from(code)
        .ok()
        .and_then(|code| ACCENTS.binary_search_by_key(&code, |r| r.0).ok())
        .map_or((0, 0), |at| (ACCENTS[at].1, ACCENTS[at].2));
    if rank != 0 {
        let group = match rank {
            FIRST_DIGIT.. => group::LETTER,
            FIRST_CURRENCY.. => group::CURRENCY,
            _ => group::SYMBOL,
        };
        return out.push(Element { letter: group | u32::from(rank), accent, variant, is_upper });
    }
    if accent != 0 {
        return out.push(Element { letter: 0, accent, variant, is_upper });
    }
    let start = out.len();
    if let Some((_, letters)) = LIGATURES.iter().find(|(l, _)| u32::from(*l) == code) {
        letters.chars().for_each(|c| push_character(c, out));
        // Va detrás de las dos letras sueltas, como si llevara una marca.
        out[start].accent = u16::MAX - 1;
        return;
    }
    decompose(c, true, |part| {
        if part != c {
            push_character(part, out);
        }
    });
    if out.len() > start {
        // Una variante de compatibilidad (`ﬁ`, `①`) va detrás de lo que representa.
        out[start..].iter_mut().for_each(|e| e.variant = e.variant.saturating_add(3));
        return;
    }
    let category = general_category(c);
    let group = match (category, script(c)) {
        (Category::Control | Category::Format | Category::NonspacingMark | Category::EnclosingMark, _) => return,
        (_, Script::Han) if ('\u{4e00}'..='\u{9fff}').contains(&c) => group::HAN,
        (_, Script::Han) => group::RARE_HAN,
        _ if category.is_letter() || category.is_number() => group::OTHER_LETTER,
        _ => group::OTHER_SYMBOL,
    };
    out.push(Element { letter: group | code, accent: 0, variant: 0, is_upper });
}
