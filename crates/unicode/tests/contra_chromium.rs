//! Cortes de línea y bidi contra Chromium (`herramientas/unicode_chromium.mjs` genera los datos).

mod comun;

use comun::{Tally, number, positions, rows, text, to_utf16};
use faro_unicode::*;

/// Las combinaciones del guion, en el mismo orden, y si están en japonés.
const CONFIGURATIONS: [(WordBreak, Strictness, bool); 11] = [
    (WordBreak::Normal, Strictness::Normal, false),
    (WordBreak::Normal, Strictness::Strict, false),
    (WordBreak::Normal, Strictness::Loose, false),
    (WordBreak::Normal, Strictness::Anywhere, false),
    (WordBreak::BreakAll, Strictness::Normal, false),
    (WordBreak::KeepAll, Strictness::Normal, false),
    (WordBreak::BreakAll, Strictness::Strict, false),
    (WordBreak::Normal, Strictness::Normal, true),
    (WordBreak::Normal, Strictness::Loose, true),
    (WordBreak::Normal, Strictness::Strict, true),
    (WordBreak::KeepAll, Strictness::Loose, false),
];

#[test]
fn lineas() {
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/lineas.json")) {
        let input = text(&row[0]);
        let (word_break, strictness, is_cjk) = CONFIGURATIONS[number(&row[1]) as usize];
        let options = LineBreakOptions { word_break, strictness };
        let found = line_breaks_in_language(input, &[(0..input.len(), options)], |_| is_cjk);
        let got = to_utf16(input, found.iter().map(|b| b.at));
        tally.check(|| format!("{input:?} {word_break:?} {strictness:?} {is_cjk}"), got, positions(&row[2]));
        assert!(found.iter().all(|b| b.mandatory == input[..b.at].ends_with('\n')), "{input:?}");
    }
    tally.finish("líneas");
}

#[test]
fn lineas_de_cada_caracter() {
    const TEMPLATES: [(&str, &str); 7] =
        [("é", "é"), ("漢", "漢"), ("٣", "٣"), ("\u{202f}", "é"), ("»", "«"), ("、", "、"), ("‰", "±")];
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/lineas-caracteres.json")) {
        let (first, last, want) = (number(&row[0]), number(&row[1]), number(&row[2]));
        for c in (first..=last).filter_map(char::from_u32) {
            let n = u32::from(c);
            if n - first >= 50 && last - n >= 50 && !n.is_multiple_of(101) {
                continue;
            }
            let got = TEMPLATES.iter().fold(0, |bits, (before, after)| {
                let found = line_breaks(&format!("{before}{c}{after}"), &[]);
                let has = |at: usize| u32::from(found.iter().any(|b| b.at == at));
                bits * 4 + has(before.len()) * 2 + has(before.len() + c.len_utf8())
            });
            tally.check(|| format!("U+{n:04X}"), format!("{got:014b}"), format!("{want:014b}"));
        }
    }
    tally.finish("líneas de cada carácter");
}

fn direction(name: &str) -> BaseDirection {
    match name {
        "ltr" => BaseDirection::LeftToRight,
        "rtl" => BaseDirection::RightToLeft,
        _ => BaseDirection::Auto,
    }
}

#[test]
fn orden_visual() {
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/bidi-orden.json")) {
        let (input, base) = (text(&row[0]), text(&row[1]));
        let levels = bidi_levels(input, direction(base));
        let by_char: Vec<u8> = input.char_indices().map(|(at, _)| levels[at]).collect();
        // Solo cuentan los que se ven.
        let want = positions(&row[2]);
        let got: Vec<usize> = visual_order(&by_char).into_iter().filter(|i| want.contains(i)).collect();
        tally.check(|| format!("{base} {input:?} {by_char:?}"), got, want);
    }
    tally.finish("orden visual");
}

#[test]
fn niveles() {
    let mut tally = Tally::default();
    for row in rows(include_str!("datos/bidi-niveles.json")) {
        let (input, base) = (text(&row[0]), text(&row[1]));
        let levels = bidi_levels(input, direction(base));
        // El nivel de los controles, que no se ven, lo deja el anexo a gusto de cada cual.
        let is_visible = |c: char| {
            let class = bidi_class(c);
            !matches!(class, BidiClass::BoundaryNeutral | BidiClass::PopDirectionalFormat)
                && !('\u{202a}'..='\u{202e}').contains(&c)
        };
        let chars = || input.char_indices().enumerate().filter(|&(_, (_, c))| is_visible(c));
        let want: Vec<usize> = {
            let all = positions(&row[2]);
            chars().map(|(i, _)| all[i]).collect()
        };
        let mut got: Vec<usize> = chars().map(|(_, (at, _))| levels[at].into()).collect();
        // Si todo va en el mismo sentido, la ICU no se molesta en distinguir niveles.
        if want.windows(2).all(|w| w[0] == w[1]) && got.iter().all(|level| level % 2 == want[0] % 2) {
            got.clone_from(&want);
        }
        tally.check(|| format!("{base} {input:?}"), got, want);
    }
    tally.finish("niveles");
}
