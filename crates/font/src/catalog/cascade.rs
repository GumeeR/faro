//! Con qué fuentes se completa otra a la que le faltan caracteres.
//!
//! Son las listas de CoreText, que es a quien pregunta Chromium en macOS, y dependen del aspecto de la fuente que se
//! completa: a una con remates le busca otra con remates. Si nada de la lista tiene el carácter se mira en todas las
//! demás.

use std::cmp::Ordering;

use super::scan::Style;
use super::{Catalog, EntryId};
use crate::matching::BOLD;

/// Las familias que se prueban para un carácter, por orden. Las que empiezan por un punto son las internas de Apple.
fn families(style: Style, c: char) -> impl Iterator<Item = &'static str> {
    let (first, rest): (&[&str], &[&[&str]]) = match style {
        // Times New Roman tiene letras árabes, pero para ellas se prefiere una fuente hecha para el árabe.
        Style::Serif if is_arabic(c) => (&[], &[SERIF_WORLD]),
        Style::Serif => (&["Times New Roman"], &[&["Lucida Grande"], SERIF_WORLD]),
        Style::Script => (&["Apple Chancery", "Snell Roundhand"], &[SERIF_WORLD]),
        Style::SansSerif => (&["Helvetica", "Lucida Grande"], &[SANS_ASIA, &["Thonburi"], SANS_WORLD]),
        Style::Monospace => {
            const LATIN: &[&str] = &["Courier New", "Helvetica", "Lucida Grande"];
            (&["Menlo", "Monaco"], &[LATIN, SANS_ASIA, &["Ayuthaya"], SANS_WORLD])
        }
        // Los signos japoneses que también son un emoji.
        Style::System if matches!(c, '㊗' | '㊙' | '🈷') => (&[".Hiragino Kaku Gothic Interface"], &[SYSTEM_WORLD]),
        Style::System => (&[".SF NS", ".SF Georgian", "Helvetica Neue"], &[SYSTEM_WORLD]),
    };
    first.iter().copied().chain(symbols(c)).chain(rest.iter().copied().flatten().chain(REST).copied())
}

fn is_arabic(c: char) -> bool {
    matches!(u32::from(c), 0x600..=0x6ff | 0x750..=0x77f | 0xfb50..=0xfdff | 0xfe70..=0xfefc)
}

/// Los símbolos salen casi siempre de las mismas fuentes, sea como sea la que se completa.
fn symbols(c: char) -> Option<&'static str> {
    match u32::from(c) {
        0x2701..=0x2705 | 0x270a..=0x27be => Some("Zapf Dingbats"),
        0x2800..=0x28ff => Some("Apple Braille"),
        0x2139 | 0x2200..=0x22ff | 0x2610..=0x2612 | 0x27c0..=0x27eb | 0x2980..=0x2aff => Some("Apple Symbols"),
        _ => None,
    }
}

const SERIF_WORLD: &[&str] = &[
    "Geeza Pro",
    "Noto Nastaliq Urdu",
    "Kokonor",
    "Songti SC",
    "Songti TC",
    "Hiragino Mincho ProN",
    "AppleMyungjo",
    "Noto Serif Myanmar",
    "Noto Sans Zawgyi",
    "Thonburi",
    "ITF Devanagari",
    "Kohinoor Bangla",
    "Kohinoor Gujarati",
    "Mukta Mahee",
    "Kannada MN",
    "Khmer MN",
    "Lao MN",
    "Malayalam MN",
    "Oriya MN",
    "Sinhala MN",
    "Tamil Sangam MN",
    "Kohinoor Telugu",
];

const SANS_ASIA: &[&str] = &[
    "PingFang SC",
    "PingFang TC",
    "PingFang HK",
    "PingFang MO",
    "Hiragino Sans",
    "Hiragino Sans GB",
    "Apple SD Gothic Neo",
    "Geeza Pro",
    "Noto Nastaliq Urdu",
    "Noto Sans Myanmar",
    "Noto Sans Zawgyi",
];

const SANS_WORLD: &[&str] = &[
    "Kohinoor Devanagari",
    "Kailasa",
    "Kohinoor Bangla",
    "Kohinoor Gujarati",
    "Mukta Mahee",
    "Noto Sans Kannada",
    "Khmer Sangam MN",
    "Lao Sangam MN",
    "Malayalam Sangam MN",
    "Noto Sans Oriya",
    "Sinhala Sangam MN",
    "Tamil Sangam MN",
    "Kohinoor Telugu",
];

const SYSTEM_WORLD: &[&str] = &[
    ".SF Arabic",
    ".DecoType Nastaleeq Urdu UI",
    ".PingFang UI SC",
    ".CJK Symbols Fallback SC",
    ".PingFang UI TC",
    ".PingFang UI HK",
    ".PingFang UI MO",
    ".Hiragino Kaku Gothic Interface",
    ".Apple SD Gothic NeoI",
    "Noto Sans Myanmar",
    "Noto Sans Zawgyi",
    ".SF Hebrew",
    ".ThonburiUI",
    ".SF Bangla",
    ".SF Devanagari",
    ".SF Gujarati",
    ".SF Gurmukhi",
    ".SF Kannada",
    ".SF Malayalam",
    ".SF Odia",
    ".SF Tamil",
    ".SF Telugu",
    "Kohinoor Devanagari",
    "Kokonor",
    "Khmer Sangam MN",
    "Lao Sangam MN",
    "Sinhala Sangam MN",
    ".SF Armenian",
    ".Lucida Grande UI",
];

/// Lo que cierra todas las listas.
const REST: &[&str] = &[
    "Noto Sans Armenian",
    "Euphemia UCAS",
    "Helvetica",
    "Menlo",
    "Apple Symbols",
    "STIX Two Math",
    "Galvji",
    "Kefa III",
    "Apple Color Emoji",
    "PingFang HK",
    "PingFang TC",
    "PingFang SC",
    // Las habituales en Linux.
    "DejaVu Sans",
    "Noto Sans",
    "Noto Sans CJK SC",
    "Noto Sans Symbols",
    "Noto Sans Symbols2",
    "Liberation Sans",
    "FreeSans",
    "Droid Sans Fallback",
];

impl Catalog {
    /// Una fuente que tenga el carácter `c` para completar a otra de estilo `style`, con el peso y la inclinación más
    /// parecidos a los pedidos.
    pub fn substitute(&self, c: char, style: Style, weight: f32, is_slanted: bool) -> Option<EntryId> {
        // Si la más parecida no lo tiene, se prueba con la corriente o la negrita. Ninguna otra: mejor otra familia que
        // una letra mucho más fina o más gruesa que las de al lado.
        let basic = if weight < BOLD { 400.0 } else { 700.0 };
        let closest = |members: &[EntryId]| {
            let mut choices =
                [weight, basic].into_iter().filter_map(|weight| self.closest(members, weight, is_slanted));
            choices.find(|id| self.entry(*id).has(c))
        };
        if let Some(id) = families(style, c).find_map(|family| closest(self.family(family))) {
            return Some(id);
        }
        let id = self.by_script.iter().find(|id| self.entry(**id).has(c)).copied()?;
        closest(self.family(self.entry(id).family())).or(Some(id))
    }

    /// La fuente de una familia que más se parece a lo pedido. El peso importa más que la inclinación.
    fn closest(&self, members: &[EntryId], weight: f32, is_slanted: bool) -> Option<EntryId> {
        let wanted = heaviness(weight);
        let distance = |id: &EntryId| {
            let entry = self.entry(*id);
            ((entry.heaviness() - wanted).abs(), entry.traits().is_slanted != is_slanted)
        };
        members.iter().copied().min_by(|a, b| distance(a).partial_cmp(&distance(b)).unwrap_or(Ordering::Equal))
    }
}

/// Lo gruesa que se ve una letra, de −1 a 1, en la escala de CoreText: entre la fina y la normal hay mucha más
/// diferencia que entre la seminegrita y la negrita, así que a un peso de 500 se le parece más un 700 que un 400.
pub(super) fn heaviness(weight: f32) -> f32 {
    const SCALE: [f32; 10] = [-1.0, -0.8, -0.6, -0.4, 0.0, 0.23, 0.3, 0.4, 0.56, 0.62];
    let at = (weight / 100.0).clamp(0.0, 9.0);
    let (low, high) = (SCALE[at as usize], SCALE[(at as usize + 1).min(9)]);
    low + (high - low) * at.fract()
}
