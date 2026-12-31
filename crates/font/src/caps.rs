//! Versalitas: las de la fuente si las tiene y, si no, mayúsculas encogidas.

use crate::{Caps, Feature, Font, FontRequest, Script, ucd};

/// Tamaño de las versalitas fingidas respecto al del texto.
const FAKE_SIZE: f32 = 0.7;

/// Cómo se consiguen las versalitas de un trozo con una fuente.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CapsPlan {
    /// Con estas características, si hay alguna.
    Features(&'static [Feature]),
    /// Con mayúsculas a menor tamaño.
    Fake(Shrunk),
    /// Pasando a minúscula todo lo que no lo es y pidiendo sus versalitas. Es como se unifica la altura cuando la
    /// fuente no tiene `unic`.
    LowerThenSmall,
}

/// Qué letras se encogen. A todas se las pone en mayúscula.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shrunk {
    Lowercase,
    Others,
    All,
}

/// Versalitas para las minúsculas.
pub(crate) const SMALL: &[Feature] = &[Feature::new(b"smcp", 1)];

impl CapsPlan {
    pub fn new(font: &Font, script: Script, request: &FontRequest) -> CapsPlan {
        const ALL_SMALL: &[Feature] = &[Feature::new(b"smcp", 1), Feature::new(b"c2sc", 1)];
        const PETITE: &[Feature] = &[Feature::new(b"pcap", 1)];
        const ALL_PETITE: &[Feature] = &[Feature::new(b"pcap", 1), Feature::new(b"c2pc", 1)];
        const UNICASE: &[Feature] = &[Feature::new(b"unic", 1)];
        const TITLING: &[Feature] = &[Feature::new(b"titl", 1)];
        // Lo mejor primero. Si la fuente no tiene nada de la lista, se finge.
        let (choices, shrunk): (&[&'static [Feature]], _) = match request.caps {
            Caps::Normal => return CapsPlan::Features(&[]),
            Caps::Small => (&[SMALL], Shrunk::Lowercase),
            Caps::AllSmall => (&[ALL_SMALL], Shrunk::All),
            Caps::Petite => (&[PETITE, SMALL], Shrunk::Lowercase),
            Caps::AllPetite => (&[ALL_PETITE, ALL_SMALL], Shrunk::All),
            Caps::Unicase => (&[UNICASE], Shrunk::Others),
            Caps::Titling => return CapsPlan::Features(TITLING),
        };
        let language = request.language.as_deref();
        let has_all = |list: &[Feature]| list.iter().all(|f| font.can_substitute(script, language, f.tag));
        if let Some(features) = choices.iter().find(|list| has_all(list)) {
            CapsPlan::Features(features)
        } else if request.caps == Caps::Unicase && has_all(SMALL) {
            CapsPlan::LowerThenSmall
        } else if request.synthesis.small_caps {
            CapsPlan::Fake(shrunk)
        } else {
            CapsPlan::Features(&[])
        }
    }
}

/// Tamaño de las versalitas fingidas. Chromium lo redondea a píxeles enteros.
pub(crate) fn fake_size(size: f32) -> f32 {
    (size * FAKE_SIZE + 0.5).floor()
}

/// Divide un texto en trozos que se encogen y trozos que no: `(dónde acaba, si se encoge)`.
pub(crate) fn split(text: &str, shrunk: Shrunk) -> Vec<(usize, bool)> {
    if shrunk == Shrunk::All {
        return vec![(text.len(), true)];
    }
    let mut parts: Vec<(usize, bool)> = Vec::new();
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        let is_lower = c.to_uppercase().next() != Some(c);
        let shrinks = is_lower == (shrunk == Shrunk::Lowercase);
        match parts.last_mut() {
            // Las marcas van con su letra.
            Some(part) if part.1 == shrinks || ucd::combining_class(c.into()) != 0 => part.0 = end,
            _ => parts.push((end, shrinks)),
        }
    }
    parts
}

/// Las mayúsculas de un texto. Cada una con la posición de la letra de la que sale, porque `ß` son dos.
pub(crate) fn uppercase<'a>(
    text: &'a str,
    start: usize,
    language: Option<&str>,
) -> impl Iterator<Item = (char, u32)> + 'a {
    // En turco y en azerí la `i` conserva el punto.
    let keeps_dot = language.is_some_and(|l| matches!(l.split(['-', '_']).next(), Some("tr" | "az")));
    text.char_indices().flat_map(move |(at, c)| {
        let c = if c == 'i' && keeps_dot { 'İ' } else { c };
        c.to_uppercase().map(move |upper| (upper, (start + at) as u32))
    })
}

/// Las minúsculas de un texto, con las posiciones de sus letras.
pub(crate) fn lowercase(text: &str, start: usize) -> impl Iterator<Item = (char, u32)> {
    text.char_indices().flat_map(move |(at, c)| c.to_lowercase().map(move |lower| (lower, (start + at) as u32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn que_se_encoge() {
        assert_eq!(split("Añ1e\u{301}", Shrunk::Lowercase), [(1, false), (3, true), (4, false), (7, true)]);
        assert_eq!(split("Añ1", Shrunk::Others), [(1, true), (3, false), (4, true)]);
        assert_eq!(split("Añ1", Shrunk::All), [(4, true)]);
        assert_eq!(split("", Shrunk::Lowercase), []);
    }

    #[test]
    fn mayusculas_con_su_posicion() {
        let upper = |text, language| uppercase(text, 10, language).collect::<Vec<_>>();
        assert_eq!(upper("ßé", None), [('S', 10), ('S', 10), ('É', 12)]);
        assert_eq!((upper("i", Some("tr-TR")), upper("i", Some("es"))), (vec![('İ', 10)], vec![('I', 10)]));
    }
}
