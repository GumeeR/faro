//! Si el texto se puede componer palabra a palabra.
//!
//! Componer cada palabra por su cuenta permite guardarla y no repetir el trabajo, pero solo da lo mismo que componer la
//! línea entera si en la fuente no hay reglas que miren a los dos lados de un espacio. Casi ninguna las tiene, salvo
//! una: muchas acercan ciertas letras al espacio que llevan delante. Ese ajuste depende solo de la letra, así que se
//! calcula aparte.

use super::buffer::{Buffer, GlyphInfo, GlyphPosition};
use super::plan::{GPOS, GSUB, Plan};
use super::props::{UnicodeProps, glyph};
use super::{ShapeFont, gsub, position};
use crate::Direction;
use crate::tables::otl::{GPOS_EXTENSION, GSUB_EXTENSION, Interest};

/// Lo que cambian un espacio y el primer glifo de la palabra siguiente al ponerlos juntos.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Joint {
    pub space: Change,
    pub first: Change,
}

/// Cuánto crece el avance de un glifo y cuánto se desplaza su dibujo.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Change {
    pub advance: f32,
    pub x: f32,
}

const SPACE: u32 = 0x20;

/// Qué tiene que ver el espacio con lo que le sigue, con un plan y una fuente.
pub(crate) fn interest(plan: &Plan, font: &ShapeFont) -> Interest {
    let Some(space) = font.glyph(SPACE) else { return Interest::Context };
    let right_to_left = plan.direction == Direction::RightToLeft;
    let face = font.face;
    if plan.apply_morx && !face.morx().is_none_or(|morx| morx.is_boundary(&plan.aat.flags, space, right_to_left)) {
        return Interest::Context;
    }
    let in_tables = |table: usize| {
        let (layout, extension) =
            if table == GSUB { (plan.gsub(face), GSUB_EXTENSION) } else { (face.gpos(), GPOS_EXTENSION) };
        let lookups = plan.lookups[table].iter();
        let interest = |layout: &crate::tables::otl::LayoutTable, index| {
            layout.lookup(index, extension).map_or(Interest::None, |lookup| layout.interest(lookup, space, extension))
        };
        layout.and_then(|layout| lookups.map(|planned| interest(layout, planned.index)).max()).unwrap_or(Interest::None)
    };
    let mut found = if plan.apply_morx { Interest::None } else { in_tables(GSUB) };
    if plan.apply_gpos {
        found = found.max(in_tables(GPOS));
    }
    for kerning in [face.kerx().filter(|_| plan.apply_kerx), face.kern().filter(|_| plan.apply_kern)] {
        found = found.max(kerning.map_or(Interest::None, |kerning| kerning.interest(space, right_to_left)));
    }
    found
}

/// Mide lo que se ajustan un espacio y el primer glifo de la palabra siguiente, en unidades de la fuente multiplicadas
/// por `scale`.
pub(crate) fn joint(plan: &Plan, font: &ShapeFont, first: u16, scale: f32) -> Joint {
    let Some(space) = font.glyph(SPACE) else { return Joint::default() };
    // Los glifos de una palabra ya compuesta no recuerdan de qué carácter vienen, pero aquí basta con que se vean.
    let info = |code: u16, c: u32| GlyphInfo {
        code: code.into(),
        mask: plan.global_mask,
        unicode: UnicodeProps::new(c),
        glyph_props: match font.face.gdef().filter(|_| !plan.guess_glyph_classes) {
            Some(gdef) => gsub::glyph_props(gdef, code),
            None => glyph::BASE,
        },
        ..GlyphInfo::default()
    };
    let (space, first) = (info(space, SPACE), info(first, 'x'.into()));
    let place = |items: &[GlyphInfo]| -> Vec<GlyphPosition> {
        let mut buffer = Buffer::new(plan.direction == Direction::RightToLeft, items.to_vec());
        position(plan, font, &mut buffer);
        buffer.pos
    };
    let together = place(&[space, first]);
    let change = |i: usize, alone: &GlyphInfo| {
        let alone = place(std::slice::from_ref(alone));
        Change { advance: (together[i].advance - alone[0].advance) * scale, x: (together[i].x - alone[0].x) * scale }
    };
    Joint { space: change(0, &space), first: change(1, &first) }
}
