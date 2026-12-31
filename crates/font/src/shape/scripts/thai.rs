//! Tailandés y laosiano: la vocal AM, que se escribe con un carácter y se dibuja a los dos lados del tono, y las
//! fuentes tailandesas antiguas, que traen las marcas ya desplazadas en vez de reglas para moverlas.

use crate::Script;
use crate::shape::ShapeFont;
use crate::shape::buffer::Buffer;
use crate::shape::plan::{GSUB, Plan};
use crate::shape::props::UnicodeProps;

pub(super) fn preprocess(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    split_am(buffer);
    if plan.script == Script::THAI && !plan.chosen[GSUB].exact_script {
        use_private_forms(font, buffer);
    }
}

/// La vocal son un círculo encima y una A detrás. El círculo se apoya en la letra, así que pasa por debajo del tono:
/// `consonante, tono, AM` queda como `consonante, círculo, tono, A`.
fn split_am(buffer: &mut Buffer) {
    // Los caracteres laosianos son los tailandeses más 0x80.
    let to_thai = |c: u32| c & !0x80;
    const SARA_AM: u32 = 0xe33;
    if !buffer.info.iter().any(|i| to_thai(i.code) == SARA_AM) {
        return;
    }
    let is_above = |c: u32| matches!(to_thai(c), 0xe31 | 0xe34..=0xe37 | 0xe3b | 0xe47..=0xe4e);
    buffer.begin_output();
    while buffer.idx < buffer.len() {
        let c = buffer.cur().code;
        if to_thai(c) != SARA_AM {
            buffer.next_glyph();
            continue;
        }
        let circle = c + 0x1a;
        buffer.output_glyph(circle);
        if let Some(info) = buffer.last_written() {
            info.unicode = UnicodeProps::new(circle);
        }
        buffer.replace_glyph(c - 1);

        let end = buffer.before_len();
        let marks = buffer.before()[..end - 2].iter().rev().take_while(|i| is_above(i.code)).count();
        let start = end - 2 - marks;
        if marks > 0 {
            buffer.merge_out_clusters(start, end);
            buffer.rotate_written(start..end - 1);
        } else if start > 0 {
            // La vocal no se puede separar de su consonante.
            buffer.merge_out_clusters(start - 1, end);
        }
    }
    buffer.end_output();
}

/// Lo que se le hace a una marca, o a su letra, para que no se pisen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shift {
    None,
    Down,
    Left,
    DownLeft,
    /// La que cambia es la letra, que pierde el adorno que cuelga de ella.
    NoTail,
}

/// Qué clase de marca es: encima, debajo o, más arriba todavía, un tono.
fn mark_kind(c: u32) -> Option<usize> {
    match c {
        0xe31 | 0xe34..=0xe37 | 0xe47 | 0xe4d | 0xe4e => Some(0),
        0xe38..=0xe3a => Some(1),
        0xe48..=0xe4c => Some(2),
        _ => None,
    }
}

/// Lo que hay encima de una letra según lo que ya lleva: una fila por estado y una columna por clase de marca. El
/// primer estado es el de una letra corriente; el segundo, el de una con un palo que sube; el tercero, el de esa misma
/// con una marca; y el cuarto, el de una que ya está llena.
const ABOVE: [[(Shift, usize); 3]; 4] = [
    [(Shift::None, 3), (Shift::None, 0), (Shift::Down, 3)],
    [(Shift::Left, 2), (Shift::None, 1), (Shift::DownLeft, 2)],
    [(Shift::None, 3), (Shift::None, 2), (Shift::Left, 3)],
    [(Shift::None, 3), (Shift::None, 3), (Shift::None, 3)],
];

/// Lo mismo por debajo: nada, un adorno que se puede quitar y uno que no.
const BELOW: [[(Shift, usize); 3]; 3] = [
    [(Shift::None, 0), (Shift::None, 2), (Shift::None, 0)],
    [(Shift::None, 1), (Shift::NoTail, 2), (Shift::None, 1)],
    [(Shift::None, 2), (Shift::Down, 2), (Shift::None, 2)],
];

/// Estados de los que parte una letra, por encima y por debajo.
fn start(c: u32) -> (usize, usize) {
    match c {
        0xe1b | 0xe1d | 0xe1f => (1, 0),
        0xe0d | 0xe10 => (0, 1),
        0xe0e | 0xe0f => (0, 2),
        0xe01..=0xe2e => (0, 0),
        // Sobre lo que no es una consonante no se mueve nada.
        _ => (3, 2),
    }
}

/// Dónde están las versiones desplazadas: el carácter, el de uso privado de las fuentes de Windows y el de las de Mac.
#[rustfmt::skip]
const PRIVATE_FORMS: &[(Shift, u32, u32, u32)] = &[
    (Shift::Down, 0xe48, 0xf70a, 0xf88b), (Shift::Down, 0xe49, 0xf70b, 0xf88e), (Shift::Down, 0xe4a, 0xf70c, 0xf891),
    (Shift::Down, 0xe4b, 0xf70d, 0xf894), (Shift::Down, 0xe4c, 0xf70e, 0xf897), (Shift::Down, 0xe38, 0xf718, 0xf89b),
    (Shift::Down, 0xe39, 0xf719, 0xf89c), (Shift::Down, 0xe3a, 0xf71a, 0xf89d),
    (Shift::DownLeft, 0xe48, 0xf705, 0xf88c), (Shift::DownLeft, 0xe49, 0xf706, 0xf88f), (Shift::DownLeft, 0xe4a, 0xf707, 0xf892),
    (Shift::DownLeft, 0xe4b, 0xf708, 0xf895), (Shift::DownLeft, 0xe4c, 0xf709, 0xf898),
    (Shift::Left, 0xe48, 0xf713, 0xf88a), (Shift::Left, 0xe49, 0xf714, 0xf88d), (Shift::Left, 0xe4a, 0xf715, 0xf890),
    (Shift::Left, 0xe4b, 0xf716, 0xf893), (Shift::Left, 0xe4c, 0xf717, 0xf896), (Shift::Left, 0xe31, 0xf710, 0xf884),
    (Shift::Left, 0xe34, 0xf701, 0xf885), (Shift::Left, 0xe35, 0xf702, 0xf886), (Shift::Left, 0xe36, 0xf703, 0xf887),
    (Shift::Left, 0xe37, 0xf704, 0xf888), (Shift::Left, 0xe47, 0xf712, 0xf889), (Shift::Left, 0xe4d, 0xf711, 0xf899),
    (Shift::NoTail, 0xe0d, 0xf70f, 0xf89a), (Shift::NoTail, 0xe10, 0xf700, 0xf89e),
];

/// Cambia las marcas que se pisarían por las versiones desplazadas que tenga la fuente.
fn use_private_forms(font: &ShapeFont, buffer: &mut Buffer) {
    let shifted = |c: u32, shift: Shift| {
        let (_, _, windows, mac) = PRIVATE_FORMS.iter().find(|(s, from, ..)| (*s, *from) == (shift, c))?;
        [*windows, *mac].into_iter().find(|c| font.has_glyph(*c))
    };
    let (mut above, mut below) = start(0);
    let mut letter = 0;
    for i in 0..buffer.len() {
        let c = buffer.info[i].code;
        let Some(kind) = mark_kind(c) else {
            (above, below) = start(c);
            letter = i;
            continue;
        };
        let (up, down) = (ABOVE[above][kind], BELOW[below][kind]);
        (above, below) = (up.1, down.1);
        // Una de las dos cosas no hace nada.
        let shift = if up.0 == Shift::None { down.0 } else { up.0 };
        buffer.unsafe_to_break(letter, i);
        let target = if shift == Shift::NoTail { letter } else { i };
        if let Some(new) = shifted(buffer.info[target].code, shift) {
            buffer.info[target].code = new;
        }
    }
}
