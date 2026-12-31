//! Divide un texto en trozos de una sola escritura, y separa los emoji del texto corriente.
//!
//! Cada trozo se compone por separado: las reglas de una fuente dependen de la escritura, y los emoji se buscan primero
//! en la fuente de emoji. Los dos criterios son los de Chromium.

use std::ops::Range;

use crate::{Script, ucd};

/// Un trozo de texto que se compone de una vez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub range: Range<usize>,
    pub script: Script,
    pub presentation: Presentation,
}

/// Cómo quiere verse un trozo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Presentation {
    /// Texto corriente.
    Text,
    /// Un emoji en color: vale cualquier fuente que lo tenga y, si no, la de emoji.
    Emoji,
    /// Un emoji en color pedido con U+FE0F: solo vale una fuente en color.
    ExplicitEmoji,
    /// Un signo pedido en blanco y negro con U+FE0E: no vale una fuente en color.
    ExplicitText,
}

/// Divide `text[range]`. Lo que hay alrededor también cuenta: una cifra suelta es de la escritura de las letras que
/// tiene delante.
pub(crate) fn itemize(text: &str, range: Range<usize>) -> Vec<Item> {
    let inside = &text[range.clone()];
    let before = previous_script(text, &range);
    // Casi todo el texto es latino sin nada raro, y mirar todas las propiedades de cada carácter cuesta más que
    // componerlo.
    if before.is_none_or(|script| script == Script::LATIN)
        && let Some(script) = simple_script(inside).map(|script| before.unwrap_or(script))
        && !(script == Script::COMMON && range.end < text.len())
    {
        return vec![Item { range, script, presentation: Presentation::Text }];
    }
    let chars: Vec<(usize, char)> = inside.char_indices().map(|(i, c)| (range.start + i, c)).collect();
    let presentations = presentations(&chars);
    let mut items: Vec<Item> = Vec::new();
    let mut scripts = scripts(&chars, before).into_iter().peekable();
    let mut script = Script::COMMON;
    for (i, (at, _)) in chars.iter().enumerate() {
        let starts_script = scripts.next_if(|(first, _)| *first == i).inspect(|(_, s)| script = *s).is_some();
        match items.last_mut() {
            Some(item) if !starts_script && item.presentation == presentations[i] => {}
            _ => {
                if let Some(previous) = items.last_mut() {
                    previous.range.end = *at;
                }
                items.push(Item { range: *at..range.end, script, presentation: presentations[i] });
            }
        }
    }
    // Si no hay ninguna letra, vale la primera de lo que sigue.
    if let [item, ..] = &items[..]
        && item.script == Script::COMMON
        && let Some(script) = text[range.end..].chars().take(CONTEXT).find_map(own_script)
    {
        items.iter_mut().for_each(|item| item.script = script);
    }
    items
}

/// Cuántos caracteres se miran fuera del trozo que se compone.
const CONTEXT: usize = 200;

/// La escritura que ya hay cuando empieza un trozo, si él no empieza por una letra.
fn previous_script(text: &str, range: &Range<usize>) -> Option<Script> {
    let first = text[range.clone()].chars().next()?;
    if range.start == 0 || own_script(first).is_some() {
        return None;
    }
    text[..range.start].chars().rev().take(CONTEXT).find_map(own_script)
}

/// La escritura preferida de un carácter, si no es de los que valen para todas.
fn own_script(c: char) -> Option<Script> {
    let mut found = Vec::new();
    candidates(c, &mut found);
    Some(found[0]).filter(|script| !is_shared(*script))
}

/// La escritura de un texto que solo tiene letras latinas y signos corrientes. `None` si puede haber algo más.
fn simple_script(text: &str) -> Option<Script> {
    let mut has_letters = false;
    for c in text.chars() {
        match c {
            'a'..='z' | 'A'..='Z' => has_letters = true,
            '\0'..='\u{7f}' => {}
            // El punto volado se usa en muchas escrituras.
            '\u{b7}' => return None,
            '\u{80}'..='\u{2b8}' => has_letters |= ucd::script(c.into()) == Script::LATIN,
            '\u{2010}'..='\u{2027}' => {}
            _ => return None,
        }
    }
    Some(if has_letters { Script::LATIN } else { Script::COMMON })
}

fn is_shared(script: Script) -> bool {
    matches!(script, Script::COMMON | Script::INHERITED)
}

/// Las escrituras posibles de un carácter, por orden de preferencia.
fn candidates(c: char, out: &mut Vec<Script>) {
    out.clear();
    match ucd::script_extensions(c.into()) {
        Some(list) => out.extend(list),
        None => out.push(ucd::script(c.into())),
    }
}

/// Se queda con las escrituras de `current` en las que también puede ir lo siguiente. Falso, sin tocar nada, si no hay
/// ninguna.
fn merge(current: &mut Vec<Script>, next: &[Script]) -> bool {
    if is_shared(next[0]) {
        return true;
    }
    if is_shared(current[0]) {
        current.clear();
        current.extend(next);
        return true;
    }
    if !current.iter().any(|script| next.contains(script)) {
        return false;
    }
    let keeps_preferred = next.contains(&current[0]);
    current.retain(|script| next.contains(script));
    // Si la preferida ya no vale, manda la de lo nuevo.
    if !keeps_preferred && let Some(i) = current.iter().position(|script| *script == next[0]) {
        current[..=i].rotate_right(1);
    }
    true
}

/// Dónde empieza cada escritura (UAX n.º 24), con los detalles de Chromium. Los signos comunes van con lo que tienen
/// delante, y un paréntesis que se cierra, con la escritura en la que se abrió. Una marca que solo es de una escritura
/// no se junta con las letras de otra: si es de las que llevan un círculo de puntos cuando van sueltas, lo llevará.
/// `before` es la escritura que ya había.
fn scripts(chars: &[(usize, char)], before: Option<Script>) -> Vec<(usize, Script)> {
    /// Un texto que solo abre paréntesis no tiene por qué ocupar cada vez más.
    const MAX_DEPTH: usize = 32;
    let mut current = vec![before.unwrap_or(Script::COMMON)];
    let mut runs: Vec<(usize, Script)> = vec![(0, current[0])];
    // La de los signos que casi siempre son de una sola escritura, por si no hay ninguna letra.
    let mut hint = Script::COMMON;
    let mut open: Vec<(u32, usize)> = Vec::new();
    let (mut next, mut after) = (Vec::new(), Vec::new());
    if let Some((_, c)) = chars.first() {
        candidates(*c, &mut after);
    }
    for (i, (_, c)) in chars.iter().enumerate() {
        std::mem::swap(&mut next, &mut after);
        // Un espacio o una raya con una marca encima son de la escritura de la marca.
        candidates(chars.get(i + 1).map_or(' ', |(_, c)| *c), &mut after);
        if after[0] == Script::INHERITED && after.len() > 1 {
            if next[0] == Script::COMMON {
                next.clear();
                next.extend(&after[1..]);
            }
            after.truncate(1);
        }
        let code = u32::from(*c);
        if let Some(closing) = ucd::closing_bracket(code) {
            if open.len() == MAX_DEPTH {
                open.remove(0);
            }
            open.push((closing, runs.len() - 1));
        } else if let Some(depth) = open.iter().rposition(|(closing, _)| *closing == code) {
            let run = open[depth].1;
            open.truncate(depth);
            // Si se abrió en este mismo tramo no hay nada que decidir.
            next.clear();
            next.push(if run + 1 < runs.len() { runs[run].1 } else { Script::COMMON });
        }
        if !merge(&mut current, &next) {
            std::mem::swap(&mut current, &mut next);
            if i == 0 {
                runs.clear();
            }
            runs.push((i, Script::COMMON));
        } else if hint == Script::COMMON && is_shared(current[0]) && next.len() == 2 {
            hint = next[1];
        }
        // `runs` y `current` nunca están vacías.
        runs.last_mut().expect("siempre hay un tramo").1 = if is_shared(current[0]) { hint } else { current[0] };
    }
    runs
}

/// Cómo se ve cada carácter, según las secuencias de emoji de UTS n.º 51.
fn presentations(chars: &[(usize, char)]) -> Vec<Presentation> {
    let mut out = vec![Presentation::Text; chars.len()];
    let code = |i: usize| chars.get(i).map_or(0, |(_, c)| u32::from(*c));
    let mut i = 0;
    while i < chars.len() {
        let (len, presentation) = sequence(&|k| code(i + k));
        out[i..i + len].fill(presentation);
        i += len;
    }
    out
}

const TEXT_SELECTOR: u32 = 0xfe0e;
const EMOJI_SELECTOR: u32 = 0xfe0f;
const JOINER: u32 = 0x200d;
const KEYCAP: u32 = 0x20e3;
/// La señal de prohibido que se pone encima de otro signo.
const PROHIBITION: u32 = 0x20e0;
const BLACK_FLAG: u32 = 0x1f3f4;

/// La secuencia que empieza en un punto del texto: cuántos caracteres ocupa y cómo se ve. `at(k)` es el carácter que
/// está `k` más allá.
fn sequence(at: &impl Fn(usize) -> u32) -> (usize, Presentation) {
    let first = at(0);
    if ucd::is_regional_indicator(first) && ucd::is_regional_indicator(at(1)) {
        return (2, Presentation::Emoji);
    }
    // Aquí entran también las cifras, `#` y `*`, que son emoji en las teclas.
    if first < 0x80 && !matches!(at(1), EMOJI_SELECTOR | TEXT_SELECTOR | PROHIBITION) || !ucd::is_emoji(first) {
        return (1, Presentation::Text);
    }
    if at(1) == TEXT_SELECTOR {
        return (2, Presentation::ExplicitText);
    }
    if at(1) == PROHIBITION {
        return (2, Presentation::Emoji);
    }
    if at(1) == EMOJI_SELECTOR && at(2) == KEYCAP && (matches!(first, 0x23 | 0x2a) || ucd::is_digit(first)) {
        return (3, Presentation::ExplicitEmoji);
    }
    // Una bandera regional: bandera negra, letras invisibles y un final.
    if first == BLACK_FLAG {
        let tags = (1..).take_while(|k| matches!(at(*k), 0xe0020..=0xe007e)).count();
        if tags > 0 && at(1 + tags) == 0xe007f {
            return (tags + 2, Presentation::Emoji);
        }
    }
    let (mut len, mut presentation) = element(at, 0);
    // Varios emoji unidos en uno, como las familias.
    while at(len) == JOINER && ucd::is_emoji(at(len + 1)) && at(len + 1) >= 0x80 {
        let next = |k| at(k);
        let (more, part) = element(&next, len + 1);
        len += 1 + more;
        presentation = if part == Presentation::ExplicitEmoji { part } else { presentation.max_color() };
    }
    (len, presentation)
}

/// Un emoji con su selector o su tono de piel.
fn element(at: &impl Fn(usize) -> u32, from: usize) -> (usize, Presentation) {
    let c = at(from);
    if at(from + 1) == EMOJI_SELECTOR {
        return (2, Presentation::ExplicitEmoji);
    }
    let is_base = ucd::is_emoji_modifier_base(c);
    if is_base && ucd::is_emoji_modifier(at(from + 1)) {
        return (2, Presentation::Emoji);
    }
    let is_color = is_base || c == BLACK_FLAG || ucd::is_emoji_presentation(c);
    (1, if is_color { Presentation::Emoji } else { Presentation::Text })
}

impl Presentation {
    /// Lo que se une a un emoji también lo es.
    fn max_color(self) -> Presentation {
        if self == Presentation::Text { Presentation::Emoji } else { self }
    }
}

#[cfg(test)]
mod tests {
    /// El camino corto tiene que dar lo mismo que el largo con cualquier carácter que acepte.
    #[test]
    fn el_texto_sencillo_se_divide_igual() {
        for c in ('\0'..='\u{2fff}').filter(|c| simple_script(&c.to_string()).is_some()) {
            for (text, chars) in
                [(format!("{c}"), vec![c]), (format!("a{c}"), vec!['a', c]), (format!("{c}a"), vec![c, 'a'])]
            {
                let chars: Vec<(usize, char)> = chars.into_iter().enumerate().collect();
                assert_eq!(scripts(&chars, None), [(0, simple_script(&text).unwrap())], "{text:?}");
                assert!(presentations(&chars).iter().all(|p| *p == Presentation::Text), "{text:?}");
            }
        }
    }

    use super::*;

    /// Los trozos de un texto, como `Latn:hola` o `Zyyy!:😀`.
    fn split(text: &str) -> Vec<String> {
        let items = itemize(text, 0..text.len());
        assert_eq!(items.first().map(|i| i.range.start), Some(0));
        assert_eq!(items.last().map(|i| i.range.end), Some(text.len()));
        assert!(items.windows(2).all(|w| w[0].range.end == w[1].range.start && !w[0].range.is_empty()));
        let show = |item: &Item| {
            let mark = match item.presentation {
                Presentation::Text => "",
                Presentation::Emoji => "!",
                Presentation::ExplicitEmoji => "!!",
                Presentation::ExplicitText => "?",
            };
            format!("{}{mark}:{}", String::from_utf8_lossy(&item.script.code()), &text[item.range.clone()])
        };
        items.iter().map(show).collect()
    }

    #[test]
    fn escrituras() {
        assert_eq!(split("Hola, mundo"), ["Latn:Hola, mundo"]);
        assert_eq!(split("123"), ["Zyyy:123"]);
        assert_eq!(split("¡Año nuevo! Привет"), ["Latn:¡Año nuevo! ", "Cyrl:Привет"]);
        assert_eq!(split("«漢字»かな。"), ["Hani:«漢字»", "Hira:かな。"]);
        assert_eq!(split("(שלום) abc"), ["Hebr:(שלום) ", "Latn:abc"]);
        // El paréntesis se cierra en la escritura en que se abrió, aunque dentro haya otra.
        assert_eq!(split("ab (שלום) cd"), ["Latn:ab (", "Hebr:שלום", "Latn:) cd"]);
        assert_eq!(split("ab (שלום [ג] ד) cd"), ["Latn:ab (", "Hebr:שלום [ג] ד", "Latn:) cd"]);
        assert_eq!(split("ñ) ש) ("), ["Latn:ñ) ", "Hebr:ש) ("]);
    }

    #[test]
    fn marcas() {
        assert_eq!(
            split("e\u{301}\u{951}"),
            ["Latn:e\u{301}\u{951}"],
            "las que comparten varias escrituras van con cualquier letra"
        );
        assert_eq!(split("क\u{947}\u{951}"), ["Deva:क\u{947}\u{951}"]);
        assert_eq!(
            split("a\u{947}b"),
            ["Latn:a", "Deva:\u{947}", "Latn:b"],
            "una vocal índica no se junta con una letra latina"
        );
        assert_eq!(split("a \u{947}"), ["Latn:a ", "Deva:\u{947}"]);
        assert_eq!(split(" \u{64b}"), ["Arab: \u{64b}"], "el espacio toma la escritura de la marca que lleva encima");
        assert_eq!(split("\u{301}"), ["Zyyy:\u{301}"]);
    }

    #[test]
    fn signos_de_varias_escrituras() {
        assert_eq!(split("ー"), ["Hira:ー"], "el alargador, solo, va con el primero de los dos silabarios");
        assert_eq!(split("カー"), ["Kana:カー"]);
        assert_eq!(split("ーカ"), ["Kana:ーカ"]);
        assert_eq!(split("क। খ।"), ["Deva:क। ", "Beng:খ।"], "el punto índico es de todas");
        assert_eq!(split("a\u{e000}b"), ["Latn:a", "Zzzz:\u{e000}", "Latn:b"]);
    }

    #[test]
    fn lo_de_alrededor() {
        let script = |text: &str, part: &str| {
            let start = text.find(part).unwrap();
            itemize(text, start..start + part.len()).iter().map(|item| item.script).collect::<Vec<_>>()
        };
        assert_eq!(script("a 12 я", "12"), [Script::LATIN], "como lo de delante");
        assert_eq!(script("я 12 a", "12"), [Script::new(b"Cyrl")]);
        assert_eq!(script("я 12 a", "12 a"), [Script::new(b"Cyrl"), Script::LATIN]);
        assert_eq!(script("12 a я", "12"), [Script::LATIN], "si delante no hay letras, como lo de detrás");
        assert_eq!(script("12 я a", "12"), [Script::new(b"Cyrl")]);
        assert_eq!(script("12 😀", "12"), [Script::COMMON]);
        assert_eq!(script("я漢", "漢"), [Script::HAN]);
    }

    #[test]
    fn emoji() {
        assert_eq!(split("hola 😀 sí"), ["Latn:hola ", "Latn!:😀", "Latn: sí"]);
        assert_eq!(split("❤ ❤\u{fe0f} ⌚\u{fe0e}"), ["Zyyy:❤ ", "Zyyy!!:❤\u{fe0f}", "Zyyy: ", "Zyyy?:⌚\u{fe0e}"]);
        assert_eq!(split("1\u{fe0f}\u{20e3}2"), ["Zyyy!!:1\u{fe0f}\u{20e3}", "Zyyy:2"]);
        assert_eq!(split("1\u{20e3}"), ["Zyyy:1\u{20e3}"], "sin selector es una cifra dentro de un cuadro");
        assert_eq!(split("👍🏽👨‍👩‍👧🇪🇸é"), ["Latn!:👍🏽👨‍👩‍👧🇪🇸", "Latn:é"]);
        assert_eq!(split("❤\u{200d}🔥"), ["Zyyy!:❤\u{200d}🔥"], "unido a un emoji, el corazón también lo es");
        assert_eq!(split("☝"), ["Zyyy!:☝"], "todo lo que admite tono de piel se ve en color");
        assert_eq!(split("🏴\u{e0065}\u{e007f}x"), ["Latn!:🏴\u{e0065}\u{e007f}", "Latn:x"]);
        assert_eq!(split("🧑\u{200d}"), ["Zyyy!:🧑", "Zyyy:\u{200d}"]);
    }

    #[test]
    fn un_trozo_de_en_medio() {
        let items = itemize("año 漢字 x", 5..8);
        assert_eq!(items, [Item { range: 5..8, script: Script::HAN, presentation: Presentation::Text }]);
        assert_eq!(itemize("ñ", 0..0), []);
    }

    #[test]
    fn muchos_parentesis_abiertos_no_cuestan_mas() {
        let text = "é(".repeat(20_000) + "я" + &")".repeat(20_000);
        assert_eq!(itemize(&text, 0..text.len()).len(), 3);
    }
}
