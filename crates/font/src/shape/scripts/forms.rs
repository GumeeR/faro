//! Fuentes árabes sin reglas.
//!
//! Las anteriores a OpenType traen cada forma de las letras como si fuera un carácter más (U+FB50–U+FEFC, las *formas
//! de presentación*) y no dicen nada de cuándo se usa cada una. Aquí se les escribe la tabla `GSUB` que les falta, y se
//! componen como cualquier otra.

use crate::ucd::arabic;

/// Regla que se salta las marcas: la vocal que lleve una lam no impide que se ligue con su álef.
const IGNORE_MARKS: u16 = 8;

/// Una tabla `GSUB` con lo que se puede hacer con los glifos que hay, o `None` si no hay ninguna forma.
pub(crate) fn synthesize(glyph: impl Fn(u32) -> Option<u16>) -> Option<Vec<u8>> {
    let mut lookups: Vec<Vec<u8>> = Vec::new();
    let mut features: Vec<(&[u8; 4], Vec<u16>)> = Vec::new();
    for (i, tag) in [b"isol", b"fina", b"init", b"medi"].into_iter().enumerate() {
        let form = |(letter, forms): &(u32, [u32; 4])| Some((glyph(*letter)?, glyph(forms[i])?));
        let mut pairs: Vec<(u16, u16)> = arabic::forms().iter().filter_map(form).filter(|(a, b)| a != b).collect();
        pairs.sort_unstable();
        pairs.dedup_by_key(|(from, _)| *from);
        if !pairs.is_empty() {
            features.push((tag, vec![lookups.len() as u16]));
            lookups.push(lookup(1, IGNORE_MARKS, single(&pairs)));
        }
    }
    if features.is_empty() {
        return None;
    }
    let mut required = Vec::new();
    for (list, flags) in [(arabic::ligatures(), IGNORE_MARKS), (arabic::mark_ligatures(), 0)] {
        let known = |(parts, whole): &(&[u32], u32)| {
            let parts = parts.iter().map(|c| glyph(*c)).collect::<Option<Vec<u16>>>()?;
            Some((parts, glyph(*whole)?))
        };
        let found: Vec<(Vec<u16>, u16)> = list.iter().filter_map(known).collect();
        if !found.is_empty() {
            required.push(lookups.len() as u16);
            lookups.push(lookup(4, flags, ligature(found)));
        }
    }
    if !required.is_empty() {
        features.push((b"rlig", required));
    }

    features.sort_by_key(|(tag, _)| *tag);
    let count = features.len() as u16;
    // Una escritura con un idioma por defecto que usa todas las características.
    let mut system = words([4, 0, 0, 0xffff, count]);
    system.extend(words(0..count));
    let scripts = [words([1]), b"arab".to_vec(), words([8]), system].concat();
    let mut records = words([count]);
    let mut lists = Vec::new();
    for (tag, indices) in &features {
        records.extend(*tag);
        records.extend(words([2 + count * 6 + lists.len() as u16]));
        lists.extend(words([0, indices.len() as u16].into_iter().chain(indices.iter().copied())));
    }
    let features = [records, lists].concat();
    let starts = [10, 10 + scripts.len(), 10 + scripts.len() + features.len()].map(|at| at as u16);
    Some([words([1, 0]), words(starts), scripts, features, with_offsets(&[], lookups)].concat())
}

fn words(values: impl IntoIterator<Item = u16>) -> Vec<u8> {
    values.into_iter().flat_map(u16::to_be_bytes).collect()
}

/// Los valores `head`, cuántas partes hay, dónde empieza cada una y las partes. En una tabla de estas nunca se llega a
/// los 64 KB.
fn with_offsets(head: &[u16], parts: Vec<Vec<u8>>) -> Vec<u8> {
    let mut at = (head.len() + 1 + parts.len()) * 2;
    let mut out = words(head.iter().copied().chain([parts.len() as u16]));
    for part in &parts {
        out.extend(words([at as u16]));
        at += part.len();
    }
    out.extend(parts.concat());
    out
}

fn lookup(kind: u16, flags: u16, subtable: Vec<u8>) -> Vec<u8> {
    with_offsets(&[kind, flags], vec![subtable])
}

fn coverage(glyphs: impl ExactSizeIterator<Item = u16>) -> Vec<u8> {
    let mut out = words([1, glyphs.len() as u16]);
    out.extend(words(glyphs));
    out
}

/// Sustitución de un glifo por otro.
fn single(pairs: &[(u16, u16)]) -> Vec<u8> {
    let count = pairs.len() as u16;
    let mut out = words([2, 6 + count * 2, count]);
    out.extend(words(pairs.iter().map(|(_, to)| *to)));
    out.extend(coverage(pairs.iter().map(|(from, _)| *from)));
    out
}

/// Sustitución de varios glifos por uno. Las que empiezan igual se prueban de la más larga a la más corta.
fn ligature(mut list: Vec<(Vec<u16>, u16)>) -> Vec<u8> {
    list.sort_by_key(|(parts, _)| (parts[0], std::cmp::Reverse(parts.len())));
    let sets: Vec<&[(Vec<u16>, u16)]> = list.chunk_by(|a, b| a.0[0] == b.0[0]).collect();
    let covered = coverage(sets.iter().map(|set| set[0].0[0]));
    let write = |(parts, whole): &(Vec<u16>, u16)| {
        words([*whole, parts.len() as u16].into_iter().chain(parts[1..].iter().copied()))
    };
    let mut at = 6 + sets.len() * 2;
    let mut out = words([1, at as u16, sets.len() as u16]);
    at += covered.len();
    let mut body = covered;
    for set in sets {
        out.extend(words([at as u16]));
        let set = with_offsets(&[], set.iter().map(write).collect());
        at += set.len();
        body.extend(set);
    }
    out.extend(body);
    out
}
