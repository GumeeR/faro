//! Árabe y las demás escrituras cuyas letras se unen.
//!
//! Cada letra tiene hasta cuatro formas según se una o no con sus vecinas. La fuente las da en las características
//! `isol`, `init`, `medi` y `fina`, y aquí se decide cuál toca a cada letra.

use std::ops::Range;

use super::stretch;
use crate::Script;
use crate::shape::ShapeFont;
use crate::shape::buffer::Buffer;
use crate::shape::plan::{Builder, Plan, usage};
use crate::ucd::{self, Joining};

/// Forma de una letra. El valor es su lugar en [`FEATURES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Isolated,
    Final,
    Final2,
    Final3,
    Medial,
    Medial2,
    Initial,
    None,
}

/// Las formas segunda y tercera solo existen en siríaco.
const FEATURES: [&[u8; 4]; 7] = [b"isol", b"fina", b"fin2", b"fin3", b"medi", b"med2", b"init"];

pub(crate) struct ArabicPlan {
    masks: [u32; 7],
    /// La fuente trae en piezas la marca de abreviatura.
    stretches: bool,
}

/// Escrituras, además del árabe y el siríaco, cuyas letras se unen. Son del [compositor universal](super::universal),
/// que usa de aquí solo la elección de la forma.
pub(super) fn joins(script: Script) -> bool {
    const LIST: [&[u8; 4]; 11] =
        [b"Adlm", b"Chrs", b"Mand", b"Mani", b"Mong", b"Nkoo", b"Ougr", b"Phag", b"Phlp", b"Rohg", b"Sogd"];
    LIST.contains(&&script.code())
}

pub(super) fn collect_features(b: &mut Builder, script: Script) {
    // Cada paso va en su grupo: las ligaduras necesitan ver ya las formas definitivas.
    b.enable(b"stch", 0);
    b.pause(Some(stretch::record));
    b.enable(b"ccmp", usage::MANUAL_ZWJ);
    b.enable(b"locl", usage::MANUAL_ZWJ);
    b.pause(None);
    for tag in FEATURES {
        b.reserve(tag, usage::MANUAL_ZWJ);
        b.pause(None);
    }
    b.enable(b"rlig", usage::MANUAL_ZWJ);
    if script == Script::ARABIC {
        // En las demás, las ligaduras obligatorias y las contextuales se aplican a la vez.
        b.pause(None);
    }
    b.enable(b"rclt", usage::MANUAL_ZWJ);
    b.enable(b"calt", usage::MANUAL_ZWJ);
    b.pause(None);
    b.enable(b"mset", 0);
}

impl ArabicPlan {
    pub fn new(plan: &Plan) -> ArabicPlan {
        ArabicPlan { masks: FEATURES.map(|tag| plan.one_mask(tag)), stretches: plan.one_mask(b"stch") != 0 }
    }

    pub fn setup_masks(&self, script: Script, buffer: &mut Buffer, before: &str, after: &str) {
        if self.stretches {
            stretch::mark_words(buffer);
        }
        let mut forms = join(buffer, before, after);
        if script == Script::MONGOLIAN {
            // Los selectores mongoles siguen a su letra.
            for i in 1..forms.len() {
                if matches!(buffer.info[i].code, 0x180b..=0x180d | 0x180f) {
                    forms[i] = forms[i - 1];
                }
            }
        }
        for (info, form) in buffer.info.iter_mut().zip(forms) {
            info.mask |= self.masks.get(form as usize).copied().unwrap_or(0);
        }
    }

    pub fn finish(&self, font: &ShapeFont, buffer: &mut Buffer) {
        if self.stretches {
            stretch::apply(font, buffer);
        }
    }
}

/// Forma que toma la letra anterior, forma provisional de esta y estado siguiente.
type Step = (Form, Form, u8);

/// Máquina que decide las formas. Una fila por estado y una columna por forma de unirse: no se une, por la izquierda,
/// por la derecha, por los dos lados, álaf y dálat o ris.
#[rustfmt::skip]
const STEPS: [[Step; 6]; 7] = {
    use Form::{Final as F, Final2 as F2, Final3 as F3, Initial as I, Isolated as O, Medial as M, Medial2 as M2, None as N};
    [
        // 0: la anterior no se une.
        [(N, N, 0), (N, O, 2), (N, O, 1), (N, O, 2), (N, O, 1), (N, O, 6)],
        // 1: la anterior solo se unía por la derecha, o era un álaf aislado.
        [(N, N, 0), (N, O, 2), (N, O, 1), (N, O, 2), (N, F2, 5), (N, O, 6)],
        // 2: la anterior está aislada y espera compañía.
        [(N, N, 0), (N, O, 2), (I, F, 1), (I, F, 3), (I, F, 4), (I, F, 6)],
        // 3: la anterior es final y espera compañía.
        [(N, N, 0), (N, O, 2), (M, F, 1), (M, F, 3), (M, F, 4), (M, F, 6)],
        // 4: la anterior es un álaf final.
        [(N, N, 0), (N, O, 2), (M2, O, 1), (M2, O, 2), (M2, F2, 5), (M2, O, 6)],
        // 5: la anterior es un álaf final de los otros dos tipos.
        [(N, N, 0), (N, O, 2), (O, O, 1), (O, O, 2), (O, F2, 5), (O, O, 6)],
        // 6: la anterior es un dálat o un ris.
        [(N, N, 0), (N, O, 2), (N, O, 1), (N, O, 2), (N, F3, 5), (N, O, 6)],
    ]
};

fn column(joining: Joining) -> Option<usize> {
    Some(match joining {
        Joining::Transparent => return None,
        Joining::None => 0,
        Joining::Left => 1,
        Joining::Right => 2,
        Joining::Dual | Joining::Causing => 3,
        Joining::Alaph => 4,
        Joining::DalathRish => 5,
    })
}

/// Marcas seguidas que se miran fuera del tramo antes de rendirse.
const MAX_LOOK: usize = 64;

/// La forma de cada letra.
fn join(buffer: &mut Buffer, before: &str, after: &str) -> Vec<Form> {
    let mut forms = vec![Form::None; buffer.len()];
    let mut state = 0;
    let outside = |c: char| column(ucd::joining(c.into()));
    if let Some(column) = before.chars().rev().take(MAX_LOOK).find_map(outside) {
        state = STEPS[0][column].2;
    }
    let mut previous = None;
    for i in 0..buffer.len() {
        let Some(column) = column(ucd::joining(buffer.info[i].code)) else { continue };
        let (before, form, next) = STEPS[usize::from(state)][column];
        if let Some(p) = previous.filter(|_| before != Form::None) {
            forms[p] = before;
            buffer.unsafe_to_break(p, i + 1);
        }
        forms[i] = form;
        (previous, state) = (Some(i), next);
    }
    if let (Some(p), Some(column)) = (previous, after.chars().take(MAX_LOOK).find_map(outside)) {
        let (before, ..) = STEPS[usize::from(state)][column];
        if before != Form::None {
            forms[p] = before;
        }
    }
    forms
}

/// Pone delante de las demás las marcas que modifican a la letra, como la hamza (norma UTR 53).
pub(super) fn reorder_marks(buffer: &mut Buffer, marks: Range<usize>) {
    use crate::shape::props::class;
    let mut start = marks.start;
    let mut i = start;
    for wanted in [class::BELOW, class::ABOVE] {
        let class_of = |buffer: &Buffer, i: usize| buffer.info[i].unicode.combining_class();
        while i < marks.end && class_of(buffer, i) < wanted {
            i += 1;
        }
        let is_modifier = |j: &usize| class_of(buffer, *j) == wanted && MODIFIERS.contains(&buffer.info[*j].code);
        let count = (i..marks.end).take_while(is_modifier).count();
        if count == 0 {
            continue;
        }
        buffer.merge_clusters(start, i + count);
        buffer.info[start..i + count].rotate_right(count);
        // Se les cambia la clase para que la lista siga ordenada; al colocarlas a ojo vuelven a ser de abajo y de
        // arriba.
        let class = if wanted == class::BELOW { 25 } else { 26 };
        buffer.info[start..start + count].iter_mut().for_each(|m| m.unicode.class = class);
        start += count;
        i += count;
    }
}

const MODIFIERS: [u32; 14] =
    [0x654, 0x655, 0x658, 0x6dc, 0x6e3, 0x6e7, 0x6e8, 0x8ca, 0x8cb, 0x8cd, 0x8ce, 0x8cf, 0x8d3, 0x8f3];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::buffer::GlyphInfo;
    use crate::shape::props::UnicodeProps;

    fn buffer(text: &str) -> Buffer {
        let info = |(i, c): (usize, char)| GlyphInfo {
            code: c.into(),
            cluster: i as u32,
            unicode: UnicodeProps::new(c.into()),
            ..Default::default()
        };
        Buffer::new(true, text.char_indices().map(info).collect())
    }

    #[test]
    fn formas() {
        use Form::{Final, Initial, Isolated, Medial, None};
        assert_eq!(join(&mut buffer("سلام"), "", ""), [Initial, Medial, Final, Isolated], "el álef no se une a la mim");
        assert_eq!(join(&mut buffer("بَب"), "", ""), [Initial, None, Final], "la vocal no separa");
        assert_eq!(join(&mut buffer("ب\u{200c}ب"), "", ""), [Isolated, None, Isolated], "U+200C separa");
        assert_eq!(join(&mut buffer("ب\u{200d}"), "", ""), [Initial, Final], "U+200D une");
        assert_eq!(join(&mut buffer("ب"), "ب", "ب"), [Medial], "cuenta el texto de alrededor");
        assert_eq!(join(&mut buffer("ب"), "ا", ""), [Isolated]);
    }

    #[test]
    fn la_hamza_va_delante() {
        // Fatha y hamza: la segunda modifica la letra y pasa delante.
        let mut b = buffer("ي\u{64e}\u{654}");
        reorder_marks(&mut b, 1..3);
        assert_eq!(b.info.iter().map(|i| i.code).collect::<Vec<_>>(), [0x64a, 0x654, 0x64e]);
    }
}
