//! La marca siríaca de abreviatura (U+070F), una raya que se escribe delante de una palabra y la cubre entera.
//!
//! La fuente la da en piezas, con la característica `stch`: las de lugar par se ponen una vez y las de lugar impar se
//! repiten las que haga falta. Eso no se sabe hasta que está medida la palabra, así que se hace al final, con los
//! glifos ya colocados.

use std::ops::Range;

use crate::shape::ShapeFont;
use crate::shape::buffer::{Buffer, GlyphInfo, GlyphPosition, group_end};
use crate::shape::plan::Plan;
use crate::shape::props::glyph;

/// Valores de [`GlyphInfo::category`] en las piezas de una marca.
const FIXED: u8 = 1;
const REPEATED: u8 = 2;

/// Veces que se repite una pieza como mucho.
const MAX_TIMES: f32 = 10_000.0;

fn is_piece(info: &GlyphInfo) -> bool {
    info.category != 0
}

/// Apunta qué caracteres pueden formar parte de la palabra que se abrevia. Más adelante ya serán glifos.
pub(super) fn mark_words(buffer: &mut Buffer) {
    for info in &mut buffer.info {
        // Una palabra latina que venga detrás no es de la abreviatura.
        let is_letter = |c: char| c.is_alphanumeric() && !c.is_lowercase() && !c.is_uppercase();
        let is_letter = char::from_u32(info.code).is_some_and(is_letter);
        info.unicode.set_in_word(is_letter || info.unicode.is_mark() || info.unicode.is_ignorable());
    }
}

/// Reconoce las piezas nada más ponerlas `stch`: más adelante podría haber otros glifos partidos.
pub(super) fn record(_: &Plan, _: &ShapeFont, buffer: &mut Buffer) {
    for info in buffer.info.iter_mut().filter(|i| i.glyph_props & glyph::MULTIPLIED != 0) {
        info.category = if info.ligature.component() % 2 == 0 { FIXED } else { REPEATED };
    }
}

/// Coloca las piezas sobre su palabra. Los glifos ya están en orden visual.
pub(super) fn apply(font: &ShapeFont, buffer: &mut Buffer) {
    let mut marks = Vec::new();
    let mut start = 0;
    while let Some(first) = buffer.info[start..].iter().position(is_piece).map(|i| start + i) {
        let pieces = first..group_end(&buffer.info, first, |_, next| is_piece(next));
        start = pieces.end;
        let word = word_beside(buffer, pieces.clone());
        buffer.unsafe_to_break(first.min(word.start), start.max(word.end));
        marks.push((pieces, word));
    }
    if marks.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(buffer.len());
    let mut added = 0;
    let mut copied = 0;
    for (pieces, word) in marks {
        out.extend((copied..pieces.start).map(|i| (buffer.info[i], buffer.pos[i])));
        copied = pieces.end;
        let width = buffer.pos[word].iter().map(|p| p.advance).sum();
        out.extend(cover(font, buffer, pieces, width, &mut added));
    }
    out.extend((copied..buffer.len()).map(|i| (buffer.info[i], buffer.pos[i])));
    (buffer.info, buffer.pos) = out.into_iter().unzip();
}

/// La palabra que sigue a unas piezas en el texto.
fn word_beside(buffer: &Buffer, pieces: Range<usize>) -> Range<usize> {
    let in_word = |i: &&GlyphInfo| !is_piece(i) && i.unicode.is_in_word();
    if buffer.right_to_left {
        pieces.start - buffer.info[..pieces.start].iter().rev().take_while(in_word).count()..pieces.start
    } else {
        pieces.end..pieces.end + buffer.info[pieces.end..].iter().take_while(in_word).count()
    }
}

/// Las piezas repetidas hasta cubrir `width`. `added` es cuántos glifos se han añadido ya al texto.
fn cover(
    font: &ShapeFont,
    buffer: &mut Buffer,
    pieces: Range<usize>,
    width: f32,
    added: &mut usize,
) -> Vec<(GlyphInfo, GlyphPosition)> {
    let advance = |info: &GlyphInfo| font.advance(info.code as u16);
    let total =
        |kind: u8| -> f32 { buffer.info[pieces.clone()].iter().filter(|i| i.category == kind).map(advance).sum() };
    let (repeated, mut rest) = (total(REPEATED), width - total(FIXED));
    let kinds = buffer.info[pieces.clone()].iter().filter(|i| i.category == REPEATED).count();

    // Si no caben un número justo de veces, se pone una más y se solapan un poco. El tope es para las fuentes con una
    // pieza que no mide nada.
    let mut times =
        if repeated > 0.0 && rest > repeated { (rest / repeated).ceil().min(MAX_TIMES) as usize } else { 1 };
    if !buffer.grow(*added + (times - 1) * kinds) {
        times = 1;
    }
    *added += (times - 1) * kinds;
    let excess = times as f32 * repeated - rest;
    let mut overlap = 0.0;
    if times > 1 && excess > 0.0 {
        overlap = excess / ((times - 1) * kinds) as f32;
        rest = 0.0;
    }

    // Se colocan en el sentido de la escritura, desde donde empieza la palabra.
    let mut x = rest / 2.0;
    let mut placed = Vec::new();
    for k in 0..pieces.len() {
        let i = if buffer.right_to_left { pieces.end - 1 - k } else { pieces.start + k };
        let (info, advance) = (buffer.info[i], advance(&buffer.info[i]));
        for n in 0..if info.category == REPEATED { times } else { 1 } {
            let step = if n == 0 { advance } else { advance - overlap };
            let left = if buffer.right_to_left { x - step } else { x };
            x = if buffer.right_to_left { left } else { left + step };
            placed.push((info, GlyphPosition { advance: 0.0, x: left, ..buffer.pos[i] }));
        }
    }
    if buffer.right_to_left {
        placed.reverse();
    }
    placed
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{Face, FontFile};

    /// Compone unas piezas (`-` fija, `~` repetida) delante de una palabra de letras de un em, y devuelve dónde quedan.
    /// La fuente de pruebas tiene glifos de un em, de 0,6 y de 0,5; `~` es el de 0,6 y `-` el de 0,5.
    fn stretched(right_to_left: bool, pieces: &str, letters: usize) -> Vec<f32> {
        let data = include_bytes!("../../../tests/datos/faro-test.ttf").to_vec();
        let face = Face::new(&Arc::new(FontFile::from_bytes(data).expect("fuente")), 0).expect("fuente");
        let [coords, hvar_scalars, gdef_scalars]: [&[f32]; 3] = [&[]; 3];
        let font =
            ShapeFont { face: &face, coords, hvar_scalars, gdef_scalars, size: 16.0, advance_scale: 1.0, ranges: None };
        let glyph = |c: char| u32::from(font.glyph(c.into()).expect("glifo"));
        let piece = |c: char| match c {
            '-' => GlyphInfo { code: glyph('i'), category: FIXED, ..Default::default() },
            _ => GlyphInfo { code: glyph('0'), category: REPEATED, ..Default::default() },
        };
        let mut letter = GlyphInfo { code: glyph('a'), cluster: 1, ..Default::default() };
        letter.unicode.set_in_word(true);
        let mut buffer = Buffer::new(false, pieces.chars().map(piece).chain(vec![letter; letters]).collect());
        buffer.start_positions();
        buffer.info.iter().zip(&mut buffer.pos).for_each(|(info, pos)| pos.advance = font.advance(info.code as u16));
        if right_to_left {
            buffer.right_to_left = true;
            buffer.reverse();
        }
        apply(&font, &mut buffer);
        let placed = buffer.info.iter().zip(&buffer.pos).filter(|(info, _)| is_piece(info));
        placed.map(|(_, pos)| (pos.x * 100.0).round() / 100.0).collect()
    }

    #[test]
    fn las_piezas_cubren_la_palabra() {
        // Dos ems: quedan 1000 entre las piezas fijas, y con dos de 600 sobran 200.
        assert_eq!(stretched(false, "-~-", 2), [0.0, 500.0, 1100.0, 1500.0]);
        assert_eq!(stretched(true, "-~-", 2), [-2000.0, -1500.0, -1100.0, -500.0], "la palabra queda a la izquierda");
        assert_eq!(stretched(true, "-~", 5).len(), 1 + 8);
        assert_eq!(stretched(true, "~", 0), [-600.0], "sin palabra no se repite nada");
    }

    #[test]
    fn una_palabra_interminable() {
        assert_eq!(stretched(true, "~", 5000).len(), 8334);
        assert_eq!(stretched(true, "~", 7000).len(), 10_000, "no pasa del tope");
    }
}
