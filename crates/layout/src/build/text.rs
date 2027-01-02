//! El texto como se ve: espacios juntos, mayúsculas y letras ocultas (CSS Text 3 §2 y §4.1.1).

use std::sync::Arc;

use faro_css::values::{AutoOr, TextSecurity, TextTransform, TextWrapMode, WhiteSpaceCollapse};

use super::Proto;
use crate::offsets::TextOffsets;
use crate::tree::{BoxKind, LayoutBox};

/// Recorre en orden todo el texto de un bloque, porque un espacio desaparece o no según lo que haya antes, aunque esté en otra caja.
///
/// Solo quita lo que no se verá nunca, se repartan como se repartan las líneas. Los espacios que quedan al final de una línea que se parte sola
/// los quita quien la parte.
pub(super) struct Collapser {
    trims: bool,
    /// Se ve todo tal cual, diga lo que diga su `white-space`.
    keeps: bool,
    /// Un espacio aquí no se vería: hay otro delante, o es el principio de una línea.
    after_space: bool,
    /// El que hay delante es de una caja que no se parte.
    after_nowrap: bool,
    /// Última letra puesta, para saber si empieza palabra y qué hacer con un salto de línea entre dos ideogramas.
    last: Option<char>,
}

impl Collapser {
    /// `trims`: los espacios del principio y del final del bloque desaparecen.
    pub fn new(trims: bool) -> Collapser {
        Collapser { trims, keeps: false, after_space: trims, after_nowrap: false, last: None }
    }

    /// El de un campo de una línea, que enseña todos los espacios.
    pub fn keeping() -> Collapser {
        Collapser { keeps: true, ..Collapser::new(false) }
    }

    pub fn run(mut self, children: &mut [Proto]) {
        self.forward(children);
        let mut at_end = self.trims;
        trim_line_ends(children, &mut at_end);
    }

    fn forward(&mut self, children: &mut [Proto]) {
        for child in children {
            match child.b.kind {
                BoxKind::Text(_) => self.text(&mut child.b),
                BoxKind::Inline => self.forward(&mut child.children),
                BoxKind::LineBreak => (self.after_space, self.after_nowrap, self.last) = (true, false, None),
                BoxKind::WordBreak => {}
                _ if child.is_displaced() => {}
                _ => (self.after_space, self.after_nowrap, self.last) = (false, false, None),
            }
        }
    }

    fn text(&mut self, b: &mut LayoutBox) {
        let style = b.style.clone();
        let BoxKind::Text(data) = &mut b.kind else { return };
        let mode = if self.keeps { WhiteSpaceCollapse::Preserve } else { *style.white_space_collapse() };
        let wraps = *style.text_wrap_mode() == TextWrapMode::Wrap;
        let language = match style.locale() {
            AutoOr::Value(locale) => locale.0.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase(),
            AutoOr::Auto => String::new(),
        };
        let mut writer = Writer {
            text: String::with_capacity(data.text.len()),
            offsets: TextOffsets::default(),
            transform: *style.text_transform(),
            security: *style.text_security(),
            language: &language,
            last: self.last,
        };
        let source = data.text.clone();
        let mut rest = &*source;
        while let Some(c) = rest.chars().next() {
            let collapses = match mode {
                WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks => {
                    matches!(c, ' ' | '\t' | '\n' | '\r')
                }
                _ => false,
            };
            if !collapses {
                rest = &rest[c.len_utf8()..];
                (self.after_space, self.after_nowrap) = (mode_starts_line(mode, c), false);
                writer.push(c, rest);
                continue;
            }
            let end = rest.find(|c| !matches!(c, ' ' | '\t' | '\n' | '\r')).unwrap_or(rest.len());
            let (run, after) = rest.split_at(end);
            rest = after;
            if mode == WhiteSpaceCollapse::PreserveBreaks && run.contains('\n') {
                self.preserved_breaks(run, &mut writer);
                continue;
            }
            let vanishes =
                self.after_space || (run.contains('\n') && joins_across_break(writer.last, after.chars().next()));
            if vanishes {
                writer.skip(run.len());
                if self.after_nowrap && wraps {
                    (data.starts_with_break, self.after_nowrap) = (true, false);
                }
            } else {
                writer.push(' ', rest);
                writer.skip(run.len() - 1);
                (self.after_space, self.after_nowrap) = (true, !wraps);
            }
        }
        self.last = writer.last;
        data.text = writer.text.into();
        data.offsets = writer.offsets;
    }

    /// `pre-line`: los saltos se quedan y los espacios que los rodean se van.
    fn preserved_breaks(&mut self, run: &str, writer: &mut Writer<'_>) {
        for c in run.chars() {
            if c == '\n' {
                writer.push('\n', "");
            } else {
                writer.skip(c.len_utf8());
            }
        }
        (self.after_space, self.after_nowrap) = (true, false);
    }
}

/// Tras un salto de línea que se conserva, los espacios que se juntan de la caja siguiente están a principio de línea.
fn mode_starts_line(mode: WhiteSpaceCollapse, c: char) -> bool {
    c == '\n' && mode != WhiteSpaceCollapse::Collapse
}

/// Un salto de línea del código entre dos ideogramas no es un espacio: en chino y en japonés las palabras no se separan (CSS Text 3 §4.1.3).
fn joins_across_break(before: Option<char>, after: Option<char>) -> bool {
    let (Some(a), Some(b)) = (before, after) else { return false };
    if a == '\u{200b}' || b == '\u{200b}' {
        return true;
    }
    let is_wide = |c: char| {
        matches!(u32::from(c),
            0x2e80..=0x303f | 0x3041..=0x31ff | 0x3220..=0x4dbf | 0x4e00..=0x9fff | 0xa000..=0xa4cf | 0xf900..=0xfaff
            | 0xfe30..=0xfe4f | 0xff01..=0xff60 | 0x20000..=0x3ffff)
    };
    is_wide(a) && is_wide(b)
}

/// Quita el espacio que queda al final del bloque o delante de un salto forzado. Recorre al revés; `at_end` dice si lo que viene detrás es
/// un final de línea.
fn trim_line_ends(children: &mut [Proto], at_end: &mut bool) {
    for child in children.iter_mut().rev() {
        let is_displaced = child.is_displaced();
        match &mut child.b.kind {
            BoxKind::Text(data) => {
                let collapses = matches!(
                    child.b.style.white_space_collapse(),
                    WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks
                );
                if *at_end && collapses && data.text.ends_with(' ') {
                    data.text = Arc::from(&data.text[..data.text.len() - 1]);
                    data.offsets.pop_shown(1);
                }
                match data.text.chars().next() {
                    None => {}
                    Some(first) => {
                        *at_end = !matches!(child.b.style.white_space_collapse(), WhiteSpaceCollapse::Collapse)
                            && first == '\n'
                    }
                }
            }
            BoxKind::Inline => trim_line_ends(&mut child.children, at_end),
            BoxKind::LineBreak => *at_end = true,
            BoxKind::WordBreak => {}
            _ if is_displaced => {}
            _ => *at_end = false,
        }
    }
}

/// Escribe el texto transformado y apunta de dónde sale cada parte.
struct Writer<'a> {
    text: String,
    offsets: TextOffsets,
    transform: TextTransform,
    security: TextSecurity,
    language: &'a str,
    last: Option<char>,
}

impl Writer<'_> {
    /// Texto del documento que no se ve.
    fn skip(&mut self, len: usize) {
        self.offsets.push(0, len as u32);
    }

    /// Una letra del documento. `rest` es lo que la sigue.
    fn push(&mut self, c: char, rest: &str) {
        let before = self.text.len();
        let mask = match self.security {
            TextSecurity::None => None,
            TextSecurity::Disc => Some('•'),
            TextSecurity::Circle => Some('◦'),
            TextSecurity::Square => Some('■'),
        };
        match (mask, self.transform) {
            (Some(mask), _) if !matches!(c, '\n') => self.text.push(mask),
            (_, TextTransform::Uppercase) => uppercase(c, rest, self.language, &mut self.text),
            (_, TextTransform::Lowercase) => lowercase(c, self.last, rest, self.language, &mut self.text),
            (_, TextTransform::Capitalize) if starts_word(self.last, c) => match titlecase(c) {
                Some(title) => self.text.push(title),
                None => uppercase(c, "x", self.language, &mut self.text),
            },
            _ => self.text.push(c),
        }
        self.last = Some(c);
        self.offsets.push((self.text.len() - before) as u32, c.len_utf8() as u32);
    }
}

fn starts_word(before: Option<char>, c: char) -> bool {
    // El apóstrofo no separa palabras: «l'eau» y «it's» solo llevan la primera mayúscula.
    c.is_alphabetic() && !before.is_some_and(|b| b.is_alphanumeric() || matches!(b, '\'' | '’' | '\u{300}'..='\u{36f}'))
}

/// Dígrafos con una forma propia para principio de palabra.
fn titlecase(c: char) -> Option<char> {
    Some(match c {
        'Ǆ' | 'ǅ' | 'ǆ' => 'ǅ',
        'Ǉ' | 'ǈ' | 'ǉ' => 'ǈ',
        'Ǌ' | 'ǋ' | 'ǌ' => 'ǋ',
        'Ǳ' | 'ǲ' | 'ǳ' => 'ǲ',
        _ => return None,
    })
}

fn uppercase(c: char, _rest: &str, language: &str, out: &mut String) {
    match (language, c) {
        ("tr" | "az", 'i') => out.push('İ'),
        ("lt", '\u{307}') => {}
        // En griego las mayúsculas pierden la tilde, pero no la diéresis.
        ("el", _) => match c {
            'ά' | 'Ά' => out.push('Α'),
            'έ' | 'Έ' => out.push('Ε'),
            'ή' | 'Ή' => out.push('Η'),
            'ί' | 'Ί' => out.push('Ι'),
            'ό' | 'Ό' => out.push('Ο'),
            'ύ' | 'Ύ' => out.push('Υ'),
            'ώ' | 'Ώ' => out.push('Ω'),
            'ΐ' => out.push('Ϊ'),
            'ΰ' => out.push('Ϋ'),
            _ => out.extend(c.to_uppercase()),
        },
        _ => out.extend(c.to_uppercase()),
    }
}

fn lowercase(c: char, before: Option<char>, rest: &str, language: &str, out: &mut String) {
    match (language, c) {
        ("tr" | "az", 'I') => out.push('ı'),
        ("tr" | "az", 'İ') => out.push('i'),
        // La sigma tiene otra forma al final de palabra.
        (_, 'Σ') => {
            let ends = !rest.chars().next().is_some_and(char::is_alphabetic) && before.is_some_and(char::is_alphabetic);
            out.push(if ends { 'ς' } else { 'σ' });
        }
        _ => out.extend(c.to_lowercase()),
    }
}
