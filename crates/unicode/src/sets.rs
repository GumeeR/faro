//! Conjuntos de códigos, y los que describe `\p{…}`.

use crate::tables::{
    BASIC_EMOJI, BASIC_EMOJI_SINGLES, CATEGORY_NAMES, EMOJI_KEYCAP_SEQUENCE, EXTENSIONS, GENERAL, PROPERTY_NAMES,
    RECORDS, RGI_EMOJI_FLAG_SEQUENCE, RGI_EMOJI_MODIFIER_SEQUENCE, RGI_EMOJI_TAG_SEQUENCE, RGI_EMOJI_ZWJ_SEQUENCE,
    Record, SCRIPT_NAMES,
};

/// El último código de Unicode.
const LAST: u32 = 0x10_ffff;

/// Conjunto de códigos de Unicode, incluidos los sustitutos sueltos, guardado como tramos ordenados que ni se tocan ni se solapan.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CodePointSet {
    ranges: Vec<(u32, u32)>,
}

impl CodePointSet {
    /// El conjunto vacío.
    pub const fn new() -> CodePointSet {
        CodePointSet { ranges: Vec::new() }
    }

    /// Todos los códigos.
    pub fn all() -> CodePointSet {
        CodePointSet { ranges: vec![(0, LAST)] }
    }

    /// El de unos tramos cualesquiera, con los dos extremos incluidos.
    ///
    /// ```
    /// use faro_unicode::CodePointSet;
    ///
    /// let set = CodePointSet::from_ranges([(5, 9), (0, 3), (4, 4), (20, 30)]);
    /// assert_eq!(set.ranges(), [(0, 9), (20, 30)]);
    /// ```
    pub fn from_ranges(ranges: impl IntoIterator<Item = (u32, u32)>) -> CodePointSet {
        let mut ranges: Vec<_> = ranges.into_iter().collect();
        ranges.sort_unstable();
        let mut set = CodePointSet { ranges: Vec::with_capacity(ranges.len()) };
        for (first, last) in ranges {
            set.push(first, last);
        }
        set
    }

    /// Añade un tramo que no empieza antes que los que hay.
    fn push(&mut self, first: u32, last: u32) {
        debug_assert!(first <= last && last <= LAST);
        match self.ranges.last_mut() {
            Some((_, end)) if first <= end.saturating_add(1) => *end = last.max(*end),
            _ => self.ranges.push((first, last)),
        }
    }

    /// Añade un tramo, con los dos extremos incluidos.
    pub fn insert(&mut self, first: u32, last: u32) {
        match self.ranges.last() {
            Some(&(start, _)) if first < start => {
                *self = CodePointSet::from_ranges(self.ranges.iter().copied().chain([(first, last)]));
            }
            _ => self.push(first, last),
        }
    }

    /// Los tramos, en orden y con los dos extremos incluidos.
    pub fn ranges(&self) -> &[(u32, u32)] {
        &self.ranges
    }

    /// Si no hay ninguno.
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Si está el código `c`.
    pub fn contains(&self, c: u32) -> bool {
        let after = self.ranges.partition_point(|&(first, _)| first <= c);
        after > 0 && c <= self.ranges[after - 1].1
    }

    /// Los que están en alguno de los dos.
    #[must_use]
    pub fn union(&self, other: &CodePointSet) -> CodePointSet {
        CodePointSet::from_ranges(self.ranges.iter().chain(&other.ranges).copied())
    }

    /// Los que están en los dos.
    #[must_use]
    pub fn intersection(&self, other: &CodePointSet) -> CodePointSet {
        let (mut i, mut j, mut out) = (0, 0, CodePointSet::new());
        while let (Some(&(a, b)), Some(&(c, d))) = (self.ranges.get(i), other.ranges.get(j)) {
            if a.max(c) <= b.min(d) {
                out.push(a.max(c), b.min(d));
            }
            if b < d {
                i += 1;
            } else {
                j += 1;
            }
        }
        out
    }

    /// Los de este que no están en el otro.
    #[must_use]
    pub fn difference(&self, other: &CodePointSet) -> CodePointSet {
        self.intersection(&other.complement())
    }

    /// Los que no están.
    #[must_use]
    pub fn complement(&self) -> CodePointSet {
        let (mut out, mut next) = (CodePointSet::new(), 0);
        for &(first, last) in &self.ranges {
            if first > next {
                out.push(next, first - 1);
            }
            next = last + 1;
        }
        if next <= LAST {
            out.push(next, LAST);
        }
        out
    }
}

fn lookup<T: Copy>(table: &[(&str, T)], name: &str) -> Option<T> {
    table.binary_search_by_key(&name, |&(n, _)| n).ok().map(|i| table[i].1)
}

fn records(test: impl Fn(&Record) -> bool) -> CodePointSet {
    // El veredicto de cada registro se calcula una vez; después solo se recorren números.
    let accepted: Vec<bool> = RECORDS.iter().map(test).collect();
    let mut out = CodePointSet::new();
    GENERAL.for_each_run(|i| accepted[usize::from(i)], |first, last| out.push(first, last));
    out
}

/// Los códigos de `\p{name}` o `\p{name=value}`, o `None` si no existe.
///
/// Los nombres son los de ECMAScript: `General_Category`, `Script`, `Script_Extensions` y sus abreviaturas con valor, y las categorías y
/// las propiedades de sí o no sin él. Se distinguen las mayúsculas y no se admiten variantes.
///
/// ```
/// use faro_unicode::property_set;
///
/// assert!(property_set("Script", Some("Greek")).unwrap().contains('λ'.into()));
/// assert!(property_set("Lu", None).unwrap().contains('Ñ'.into()));
/// assert!(property_set("lu", None).is_none());
/// ```
pub fn property_set(name: &str, value: Option<&str>) -> Option<CodePointSet> {
    let Some(value) = value else {
        return match name {
            "Any" => Some(CodePointSet::all()),
            "ASCII" => Some(CodePointSet::from_ranges([(0, 0x7f)])),
            "Assigned" => property_set("Cn", None).map(|set| set.complement()),
            _ => match lookup(&PROPERTY_NAMES, name) {
                Some(property) => Some(records(|r| r.properties >> (property as u32) & 1 == 1)),
                None => property_set("General_Category", Some(name)),
            },
        };
    };
    match name {
        "General_Category" | "gc" => {
            let mask = lookup(&CATEGORY_NAMES, value)?;
            Some(records(|r| mask >> (r.category as u32) & 1 == 1))
        }
        "Script" | "sc" => {
            let script = lookup(&SCRIPT_NAMES, value)?;
            Some(records(|r| r.script == script))
        }
        "Script_Extensions" | "scx" => {
            let script = lookup(&SCRIPT_NAMES, value)?;
            Some(records(|r| match EXTENSIONS[usize::from(r.extensions)] {
                [] => r.script == script,
                several => several.contains(&script),
            }))
        }
        _ => None,
    }
}

/// Lo que abarca una propiedad de cadenas: caracteres sueltos y secuencias de varios.
#[derive(Clone, Debug, Default)]
pub struct StringSet {
    /// Los de un solo carácter.
    pub singles: CodePointSet,
    /// Las secuencias de varios, en grupos.
    pub strings: Vec<&'static [&'static str]>,
}

/// Las cadenas de `\p{name}` cuando es una propiedad de cadenas, que solo valen con la marca `v`: `RGI_Emoji` y las que la forman.
pub fn string_property(name: &str) -> Option<StringSet> {
    let singles = || CodePointSet::from_ranges(BASIC_EMOJI_SINGLES.iter().copied());
    let strings =
        |lists: &[&'static [&'static str]]| StringSet { singles: CodePointSet::new(), strings: lists.to_vec() };
    Some(match name {
        "Basic_Emoji" => StringSet { singles: singles(), ..strings(&[&BASIC_EMOJI]) },
        "Emoji_Keycap_Sequence" => strings(&[&EMOJI_KEYCAP_SEQUENCE]),
        "RGI_Emoji_Modifier_Sequence" => strings(&[&RGI_EMOJI_MODIFIER_SEQUENCE]),
        "RGI_Emoji_Flag_Sequence" => strings(&[&RGI_EMOJI_FLAG_SEQUENCE]),
        "RGI_Emoji_Tag_Sequence" => strings(&[&RGI_EMOJI_TAG_SEQUENCE]),
        "RGI_Emoji_ZWJ_Sequence" => strings(&[&RGI_EMOJI_ZWJ_SEQUENCE]),
        "RGI_Emoji" => StringSet {
            singles: singles(),
            ..strings(&[
                &BASIC_EMOJI,
                &EMOJI_KEYCAP_SEQUENCE,
                &RGI_EMOJI_MODIFIER_SEQUENCE,
                &RGI_EMOJI_FLAG_SEQUENCE,
                &RGI_EMOJI_TAG_SEQUENCE,
                &RGI_EMOJI_ZWJ_SEQUENCE,
            ])
        },
        _ => return None,
    })
}
