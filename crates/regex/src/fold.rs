//! Qué caracteres son el mismo cuando no se distinguen las mayúsculas (`Canonicalize`, ECMA-262 §22.2.2.7.3).
//!
//! Hay dos nociones. Sin la marca `u` se comparan las mayúsculas, como en los años noventa, con la salvedad de que nada de fuera de ASCII
//! equivale a algo de dentro. Con `u` o `v` se usa el plegado de Unicode, y entonces `K` (kelvin) sí equivale a `k`.

use std::sync::LazyLock;

use faro_unicode::{CaseLanguage, CodePointSet, fold_simple, property_set, uppercase};

/// Las equivalencias de una de las dos nociones.
struct Classes {
    /// Cada carácter que tiene equivalentes, con su representante. En orden.
    canonical: Vec<(u32, u32)>,
    /// Lo mismo al revés: representante y equivalente, él incluido. En orden.
    members: Vec<(u32, u32)>,
}

impl Classes {
    /// `property` es la que tienen todos los que cambian, para no tener que probar con los demás.
    fn new(property: &str, canonicalize: impl Fn(char) -> char) -> Classes {
        let candidates = property_set(property, None).expect("la propiedad existe");
        let characters = candidates.ranges().iter().flat_map(|&(first, last)| first..=last).filter_map(char::from_u32);
        let changing = characters.map(|c| (u32::from(c), u32::from(canonicalize(c)))).filter(|(c, to)| c != to);
        let canonical: Vec<(u32, u32)> = changing.collect();
        let mut members: Vec<(u32, u32)> = canonical.iter().flat_map(|&(c, to)| [(to, c), (to, to)]).collect();
        members.sort_unstable();
        members.dedup();
        Classes { canonical, members }
    }

    fn canonicalize(&self, c: u32) -> u32 {
        self.canonical.binary_search_by_key(&c, |p| p.0).map_or(c, |at| self.canonical[at].1)
    }

    /// `c` y todos sus equivalentes.
    fn equivalents(&self, c: u32) -> impl Iterator<Item = u32> {
        let canonical = self.canonicalize(c);
        let start = self.members.partition_point(|p| p.0 < canonical);
        let members = self.members[start..].iter().take_while(move |p| p.0 == canonical).map(|p| p.1);
        // El que no tiene equivalentes no está en la tabla.
        members.chain((self.members.get(start).is_none_or(|p| p.0 != canonical)).then_some(c))
    }

    /// Añade al conjunto los equivalentes de los que ya están.
    fn close(&self, set: &CodePointSet) -> CodePointSet {
        let extra = self.members.chunk_by(|a, b| a.0 == b.0).filter(|class| class.iter().any(|p| set.contains(p.1)));
        CodePointSet::from_ranges(set.ranges().iter().copied().chain(extra.flatten().map(|p| (p.1, p.1))))
    }
}

/// Sin la marca `u`: la mayúscula, si es una sola unidad y no pasa de fuera de ASCII a dentro.
static UPPERCASE: LazyLock<Classes> = LazyLock::new(|| {
    Classes::new("Changes_When_Uppercased", |c| {
        if u32::from(c) > 0xffff {
            return c;
        }
        let upper = uppercase(c.encode_utf8(&mut [0; 4]), CaseLanguage::Other);
        let mut chars = upper.chars();
        match (chars.next(), chars.next()) {
            (Some(up), None) if u32::from(up) <= 0xffff && (c.is_ascii() || !up.is_ascii()) => up,
            _ => c,
        }
    })
});

/// Con `u` o `v`: el plegado simple de Unicode.
static FOLDING: LazyLock<Classes> = LazyLock::new(|| Classes::new("Changes_When_Casefolded", fold_simple));

fn classes(unicode: bool) -> &'static Classes {
    if unicode { &FOLDING } else { &UPPERCASE }
}

/// El representante de los equivalentes a `c`.
#[inline]
pub(crate) fn canonicalize(c: u32, unicode: bool) -> u32 {
    match char::from_u32(c) {
        Some(c) if c.is_ascii() => {
            let c = if unicode { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() };
            c.into()
        }
        _ => classes(unicode).canonicalize(c),
    }
}

/// `c` y sus equivalentes, sin repetir y en orden.
pub(crate) fn equivalents(c: u32, unicode: bool) -> Vec<u32> {
    let mut all: Vec<u32> = classes(unicode).equivalents(c).collect();
    all.sort_unstable();
    all
}

/// El conjunto con los equivalentes de todos los suyos.
pub(crate) fn close(set: &CodePointSet, unicode: bool) -> CodePointSet {
    classes(unicode).close(set)
}

/// Cada código sustituido por su plegado: `MaybeSimpleCaseFolding`, para los conjuntos de la marca `v`.
pub(crate) fn fold_set(set: &CodePointSet) -> CodePointSet {
    let changing = CodePointSet::from_ranges(FOLDING.canonical.iter().map(|p| (p.0, p.0)));
    let folded = set.intersection(&changing);
    let folded = folded.ranges().iter().flat_map(|&(a, b)| a..=b).map(|c| FOLDING.canonicalize(c));
    set.difference(&changing).union(&CodePointSet::from_ranges(folded.map(|c| (c, c))))
}

/// Todos los que son su propio plegado: el universo de los conjuntos de `v` cuando no se distinguen las mayúsculas.
pub(crate) fn folded_universe() -> CodePointSet {
    CodePointSet::from_ranges(FOLDING.canonical.iter().map(|p| (p.0, p.0))).complement()
}
