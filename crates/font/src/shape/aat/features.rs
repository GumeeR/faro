//! De las características de OpenType, que son las que pide CSS, a las de Apple.
//!
//! Las de Apple son parejas de tipo y opción: `smcp` es «minúsculas, como versalitas». Cada cadena de `morx` dice qué
//! bits enciende y apaga cada pareja.

use super::morx::{Chain, Morx};
use crate::shape::Feature;
use crate::{Face, Tag};

/// Bits encendidos en cada cadena de `morx`.
#[derive(Default)]
pub(crate) struct Selection {
    pub flags: Vec<u32>,
}

/// Una característica de Apple pedida.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Setting {
    kind: u16,
    value: u16,
    is_exclusive: bool,
}

const LETTER_CASE: u16 = 3;
const CHARACTER_ALTERNATIVES: u16 = 17;
const LOWER_CASE: u16 = 37;
const UPPER_CASE: u16 = 38;
const LANGUAGE: u16 = 39;
/// Opción «versalitas» de los tipos «caja», que ya no se usa, y «minúsculas».
const SMALL_CAPS: u16 = 3;
const LOWER_CASE_SMALL_CAPS: u16 = 1;
const UPPER_CASE_SMALL_CAPS: u16 = 1;

impl Selection {
    pub fn new(face: &Face, features: &[Feature], language: Option<&str>) -> Selection {
        let Some(morx) = face.morx() else { return Selection::default() };
        let settings = requested(face, features);
        Selection { flags: morx.chains.iter().map(|chain| chain_flags(chain, morx, &settings, language)).collect() }
    }
}

/// Verdadero si la fuente tiene versalitas para las minúsculas (`smcp`) o para las mayúsculas (`c2sc`). De lo demás,
/// Chromium no se entera.
pub(crate) fn has_small_caps(face: &Face, tag: Tag) -> bool {
    let offers = |kind, option| face.feat().is_some_and(|feat| feat.offers(kind, option));
    match &tag.to_u32().to_be_bytes() {
        b"smcp" => offers(LOWER_CASE, LOWER_CASE_SMALL_CAPS) || offers(LETTER_CASE, SMALL_CAPS),
        b"c2sc" => offers(UPPER_CASE, UPPER_CASE_SMALL_CAPS),
        _ => false,
    }
}

/// Traduce las características y quita las repetidas. Como en CSS, de cada una cuenta la última.
fn requested(face: &Face, features: &[Feature]) -> Vec<Setting> {
    let Some(feat) = face.feat() else { return Vec::new() };
    let mut settings: Vec<Setting> = Vec::new();
    for feature in features {
        let (kind, value, is_exclusive) = if feature.tag == Tag::new(b"aalt") {
            if feat.is_exclusive(CHARACTER_ALTERNATIVES).is_none() {
                continue;
            }
            (CHARACTER_ALTERNATIVES, feature.value as u16, true)
        } else {
            let Ok(i) = MAPPING.binary_search_by_key(&feature.tag, |m| Tag::new(m.0)) else { continue };
            let (tag, kind, on, off) = MAPPING[i];
            let exclusive =
                feat.is_exclusive(kind).or_else(|| feat.is_exclusive(LETTER_CASE).filter(|_| tag == b"smcp"));
            let Some(is_exclusive) = exclusive else { continue };
            (kind, if feature.value != 0 { on } else { off }, is_exclusive)
        };
        // Las opciones que no se excluyen van por parejas: la par enciende y la impar apaga.
        settings.retain(|s| s.kind != kind || !(s.is_exclusive || s.value & !1 == value & !1));
        settings.push(Setting { kind, value, is_exclusive });
    }
    settings
}

fn chain_flags(chain: &Chain, morx: &Morx, settings: &[Setting], language: Option<&str>) -> u32 {
    let has = |kind, value| settings.iter().any(|s| s.kind == kind && s.value == value);
    let mut flags = chain.default_flags;
    for feature in &chain.features {
        let is_on = has(feature.kind, feature.setting)
            || (feature.kind == LETTER_CASE && feature.setting == SMALL_CAPS && has(LOWER_CASE, LOWER_CASE_SMALL_CAPS))
            || (feature.kind == LANGUAGE && morx.language_matches(feature.setting, language));
        if is_on {
            flags = flags & feature.disable | feature.enable;
        }
    }
    flags
}

/// Característica de OpenType, tipo de Apple y opciones para encenderla y apagarla.
#[rustfmt::skip]
const MAPPING: [(&[u8; 4], u16, u16, u16); 75] = [
    (b"afrc", 11, 1, 0), (b"c2pc", 38, 2, 0), (b"c2sc", 38, 1, 0), (b"calt", 36, 0, 1), (b"case", 33, 0, 1),
    (b"clig", 1, 18, 19), (b"cpsp", 33, 2, 3), (b"cswh", 36, 4, 5), (b"dlig", 1, 4, 5), (b"expt", 20, 10, 16),
    (b"frac", 11, 2, 0), (b"fwid", 22, 1, 7), (b"halt", 22, 6, 7), (b"hist", 40, 0, 1), (b"hkna", 34, 0, 1),
    (b"hlig", 1, 20, 21), (b"hngl", 23, 1, 0), (b"hojo", 20, 12, 16), (b"hwid", 22, 2, 7), (b"ital", 32, 2, 3),
    (b"jp04", 20, 11, 16), (b"jp78", 20, 2, 16), (b"jp83", 20, 3, 16), (b"jp90", 20, 4, 16), (b"liga", 1, 2, 3),
    (b"lnum", 21, 1, 2), (b"mgrk", 15, 10, 11), (b"nlck", 20, 13, 16), (b"onum", 21, 0, 2), (b"ordn", 10, 3, 0),
    (b"palt", 22, 5, 7), (b"pcap", 37, 2, 0), (b"pkna", 22, 0, 7), (b"pnum", 6, 1, 4), (b"pwid", 22, 0, 7),
    (b"qwid", 22, 4, 7), (b"rlig", 1, 0, 1), (b"ruby", 28, 2, 3), (b"sinf", 10, 4, 0), (b"smcp", 37, 1, 0),
    (b"smpl", 20, 1, 16), (b"ss01", 35, 2, 3), (b"ss02", 35, 4, 5), (b"ss03", 35, 6, 7), (b"ss04", 35, 8, 9),
    (b"ss05", 35, 10, 11), (b"ss06", 35, 12, 13), (b"ss07", 35, 14, 15), (b"ss08", 35, 16, 17), (b"ss09", 35, 18, 19),
    (b"ss10", 35, 20, 21), (b"ss11", 35, 22, 23), (b"ss12", 35, 24, 25), (b"ss13", 35, 26, 27), (b"ss14", 35, 28, 29),
    (b"ss15", 35, 30, 31), (b"ss16", 35, 32, 33), (b"ss17", 35, 34, 35), (b"ss18", 35, 36, 37), (b"ss19", 35, 38, 39),
    (b"ss20", 35, 40, 41), (b"subs", 10, 2, 0), (b"sups", 10, 1, 0), (b"swsh", 36, 2, 3), (b"titl", 19, 4, 0),
    (b"tnam", 20, 14, 16), (b"tnum", 6, 0, 4), (b"trad", 20, 0, 16), (b"twid", 22, 3, 7), (b"unic", 3, 14, 15),
    (b"valt", 22, 5, 7), (b"vert", 4, 0, 1), (b"vhal", 22, 6, 7), (b"vkna", 34, 2, 3), (b"zero", 14, 4, 5),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_tabla_esta_ordenada() {
        assert!(MAPPING.is_sorted_by_key(|m| m.0));
    }
}
