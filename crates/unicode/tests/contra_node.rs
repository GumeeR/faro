//! Propiedades, cortes, normalización y mayúsculas contra Node (`herramientas/unicode_casos.mjs` genera los datos).

mod comun;

use comun::{Tally, number, positions, rows, text, to_utf16};
use faro_unicode::*;

/// Los caracteres de un tramo.
fn characters(first: u32, last: u32) -> impl Iterator<Item = char> {
    (first..=last).filter_map(char::from_u32)
}

#[test]
fn propiedades() {
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/propiedades.json")) {
        let name = text(&row[0]);
        let set = match name.split_once('=') {
            Some((name, value)) => property_set(name, Some(value)),
            None => property_set(name, None),
        };
        let set = set.unwrap_or_else(|| panic!("no existe {name}"));
        let hash = set.ranges().iter().flat_map(|&(a, b)| [a, b]).fold(0x811c_9dc5_u32, |hash, n| {
            (0..3).fold(hash, |hash, k| (hash ^ (n >> (8 * k)) & 255).wrapping_mul(0x0100_0193))
        });
        tally.check(|| name.to_owned(), (set.ranges().len() as u32, hash), (number(&row[1]), number(&row[2])));
    }
    tally.finish("propiedades");
}

/// Un par de bits por plantilla, según se corte antes o después del carácter: como en el guion.
fn signature(c: char, templates: &[(&str, &str)], breaks: impl Fn(&str) -> Vec<usize>) -> u32 {
    templates.iter().fold(0, |bits, (before, after)| {
        let found = breaks(&format!("{before}{c}{after}"));
        let has = |at: usize| u32::from(found.contains(&at));
        bits * 4 + has(before.len()) * 2 + has(before.len() + c.len_utf8())
    })
}

fn grapheme_breaks(text: &str) -> Vec<usize> {
    let mut at = 0;
    let ends = graphemes(text).map(|g| {
        at += g.len();
        at
    });
    ends.filter(|&at| at < text.len()).collect()
}

fn word_breaks(text: &str) -> Vec<usize> {
    words(text).map(|w| w.start).skip(1).collect()
}

/// Compara la firma de cada carácter. Para no tardar, de los tramos largos solo se miran los extremos y uno de cada cien.
fn check_characters(what: &str, data: &str, signature: impl Fn(char) -> u32, known: impl Fn(char) -> bool) {
    let mut tally = Tally::default();
    for row in rows(data) {
        let (first, last, want) = (number(&row[0]), number(&row[1]), number(&row[2]));
        for c in characters(first, last) {
            let n = u32::from(c);
            if (n - first < 50 || last - n < 50 || n % 101 == 0) && !known(c) {
                tally.check(|| format!("U+{n:04X}"), format!("{:b}", signature(c)), format!("{want:b}"));
            }
        }
    }
    tally.finish(what);
}

const GRAPHEME_TEMPLATES: [(&str, &str); 8] = [
    ("a", "a"),
    ("क\u{94d}", "\u{94d}क"),
    ("😀\u{200d}", "\u{200d}😀"),
    ("\u{1100}", "\u{1161}"),
    ("\u{ac00}", "\u{11a8}"),
    ("\r", "\n"),
    ("🇪", "🇸"),
    ("\u{600}", "\u{300}"),
];

#[test]
fn grafemas_de_cada_caracter() {
    let data = include_str!("datos/grafemas-caracteres.json");
    check_characters("grafemas", data, |c| signature(c, &GRAPHEME_TEMPLATES, grapheme_breaks), |_| false);
}

#[test]
fn grafemas() {
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/grafemas.json")) {
        let input = text(&row[0]);
        let breaks = grapheme_breaks(input);
        tally.check(|| format!("{input:?}"), to_utf16(input, breaks.iter().copied()), positions(&row[1]));
        // Hacia atrás se tienen que encontrar las mismas.
        let mut back = vec![input.len()];
        while *back.last().unwrap() > 0 {
            back.push(previous_grapheme(input, *back.last().unwrap()));
        }
        back.reverse();
        tally.check(|| format!("{input:?} hacia atrás"), back[1..back.len() - 1].to_vec(), breaks);
    }
    tally.finish("grafemas");
}

const WORD_TEMPLATES: [(&str, &str); 10] = [
    ("a", "a"),
    ("1", "1"),
    ("א", "א"),
    ("_", "_"),
    ("ア", "ア"),
    (" ", " "),
    ("a\u{200d}", "\u{301}a"),
    ("a.", ".a"),
    ("1,", ",1"),
    ("🇪", "🇸"),
];

#[test]
fn palabras_de_cada_caracter() {
    let data = include_str!("datos/palabras-caracteres.json");
    let signature = |c: char| {
        let is_word = words(c.encode_utf8(&mut [0; 4])).next().unwrap().is_word;
        signature(c, &WORD_TEMPLATES, word_breaks) * 2 + u32::from(is_word)
    };
    // Node las parte con un diccionario.
    let uses_dictionary = |c| match script(c) {
        Script::Thai | Script::Lao | Script::Khmer | Script::Myanmar => general_category(c).is_letter(),
        Script::Katakana | Script::Hiragana => true,
        Script::Han => {
            matches!(c, '々' | '〻' | '北' | '南' | '然' | '\u{f963}' | '\u{2f82b}' | '\u{2e80}'..='\u{2fdf}' | '\u{16fe2}'..='\u{16fff}')
        }
        // Medias marcas de sonoridad del katakana, y signos que repiten o anotan ideogramas.
        _ => matches!(c, '〱'..='〵' | '\u{ff9e}' | '\u{ff9f}' | '\u{16fe2}'..='\u{16fff}'),
    };
    check_characters("palabras", data, signature, uses_dictionary);
}

#[test]
fn palabras() {
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/palabras.json")) {
        let input = text(&row[0]);
        let is_word: String = words(input).map(|w| if w.is_word { '1' } else { '0' }).collect();
        let got = (to_utf16(input, word_breaks(input)), is_word);
        tally.check(|| format!("{input:?}"), got, (positions(&row[1]), text(&row[2]).to_owned()));
    }
    tally.finish("palabras");
}

fn forms(text: &str) -> [String; 4] {
    [nfc(text), nfd(text), nfkc(text), nfkd(text)]
}

#[test]
fn normalizar() {
    let mut tally = Tally::default();
    let mut changed = std::collections::HashSet::new();
    for data in [include_str!("datos/normalizar.json"), include_str!("datos/normalizar-mezclas.json")] {
        for row in rows(data) {
            let input = text(&row[0]);
            changed.extend(input.chars());
            let want = [1, 2, 3, 4].map(|i| text(&row[i]).to_owned());
            tally.check(|| format!("{:?}", input.escape_unicode().to_string()), forms(input), want);
        }
    }
    // Los que no están en los datos no cambian. De las sílabas coreanas solo hay una muestra.
    for c in characters(0, 0x10_ffff).filter(|c| !changed.contains(c) && !('가'..='힣').contains(c)) {
        let input = c.to_string();
        tally.check(|| format!("U+{:04X}", u32::from(c)), forms(&input).iter().all(|f| *f == input), true);
    }
    tally.finish("normalizar");
}

#[test]
fn orden_de_las_marcas() {
    const OTHERS: [char; 10] = [
        '\u{327}', '\u{345}', '\u{300}', '\u{31b}', '\u{5b0}', '\u{334}', '\u{94d}', '\u{3099}', '\u{302a}', '\u{360}',
    ];
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/normalizar-orden.json")) {
        for c in characters(number(&row[0]), number(&row[1])) {
            let moves = |text: String| u32::from(nfd(&text) != text);
            let bits =
                OTHERS.iter().fold(0, |bits, o| bits * 4 + moves(format!("a{c}{o}")) + 2 * moves(format!("a{o}{c}")));
            tally.check(|| format!("U+{:04X}", u32::from(c)), bits, number(&row[2]));
        }
    }
    tally.finish("orden de las marcas");
}

#[test]
fn mayusculas() {
    let mut tally = Tally::default();
    let mut changed = std::collections::HashSet::new();
    let both = |text: &str, language| [uppercase(text, language), lowercase(text, language)];
    for row in rows(include_str!("datos/mayusculas.json")) {
        let input = text(&row[0]);
        changed.extend(input.chars());
        tally.check(|| input.to_owned(), both(input, CaseLanguage::Other), [1, 2].map(|i| text(&row[i]).to_owned()));
    }
    for c in characters(0, 0x10_ffff).filter(|c| !changed.contains(c)) {
        let input = c.to_string();
        tally.check(|| input.clone(), both(&input, CaseLanguage::Other), [input.clone(), input.clone()]);
    }
    for row in rows(include_str!("datos/mayusculas-idiomas.json")) {
        let (language, input) = (text(&row[0]), text(&row[1]));
        let want = [2, 3].map(|i| text(&row[i]).escape_unicode().to_string());
        let got = both(input, CaseLanguage::from_tag(language)).map(|s| s.escape_unicode().to_string());
        tally.check(|| format!("{language} {input:?} {}", input.escape_unicode()), got, want);
    }
    tally.finish("mayúsculas");
}

#[test]
fn orden_alfabetico() {
    let spanish = Collator::default();
    let options = [
        spanish,
        Collator { is_spanish: false, ..spanish },
        Collator { sensitivity: Sensitivity::Base, ..spanish },
        Collator { sensitivity: Sensitivity::Accent, ..spanish },
        Collator { sensitivity: Sensitivity::Case, ..spanish },
        Collator { numeric: true, ..spanish },
        Collator { ignore_punctuation: true, ..spanish },
        Collator { upper_first: true, ..spanish },
    ];
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/orden.json")) {
        let (collator, a, b) = (options[number(&row[0]) as usize], text(&row[1]), text(&row[2]));
        let want = row[3].as_f64().unwrap() as i32;
        tally.check(|| format!("{a:?} y {b:?} {collator:?}"), collator.compare(a, b) as i32, want);
        assert_eq!(collator.compare(b, a), collator.compare(a, b).reverse(), "{a:?} {b:?}");
    }
    tally.finish("orden alfabético");
}
