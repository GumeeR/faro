//! Lo que se hace cuando la fuente no dice cómo: anchos de espacios que no tiene y marcas colocadas a ojo.

use super::buffer::{Buffer, GlyphInfo};
use super::props::{class, glyph};
use super::{ShapeFont, is_invisible};

/// Ancho de un espacio especial.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SpaceWidth {
    /// El del espacio normal.
    Normal,
    /// Una parte del em.
    Em(f32),
    /// Una cifra.
    Figure,
    /// Un punto.
    Punctuation,
    /// Medio espacio.
    Narrow,
}

/// Los espacios que se pueden dibujar con el normal. Falta U+3000 porque Chromium prefiere el de una fuente china o
/// japonesa, que cuadra con los caracteres de alrededor.
const SPACES: [(u32, SpaceWidth); 15] = [
    (0x20, SpaceWidth::Normal),
    (0xa0, SpaceWidth::Normal),
    (0x2000, SpaceWidth::Em(1.0 / 2.0)),
    (0x2001, SpaceWidth::Em(1.0)),
    (0x2002, SpaceWidth::Em(1.0 / 2.0)),
    (0x2003, SpaceWidth::Em(1.0)),
    (0x2004, SpaceWidth::Em(1.0 / 3.0)),
    (0x2005, SpaceWidth::Em(1.0 / 4.0)),
    (0x2006, SpaceWidth::Em(1.0 / 6.0)),
    (0x2007, SpaceWidth::Figure),
    (0x2008, SpaceWidth::Punctuation),
    (0x2009, SpaceWidth::Em(1.0 / 5.0)),
    (0x200a, SpaceWidth::Em(1.0 / 16.0)),
    (0x202f, SpaceWidth::Narrow),
    (0x205f, SpaceWidth::Em(4.0 / 18.0)),
];

/// Número de un espacio en [`SPACES`], contando desde uno para que el cero signifique «ninguno».
pub(crate) fn space_kind(c: u32) -> Option<u8> {
    SPACES.binary_search_by_key(&c, |s| s.0).ok().map(|i| i as u8 + 1)
}

/// Pone a los espacios que la fuente no tiene, y que se dibujan con el normal, el ancho que les toca.
pub(crate) fn set_space_widths(font: &ShapeFont, buffer: &mut Buffer) {
    for (info, pos) in buffer.info.iter().zip(&mut buffer.pos) {
        let kind = info.unicode.substitute_space().filter(|_| info.glyph_props & glyph::LIGATED == 0);
        let Some((_, width)) = kind.and_then(|k| SPACES.get(usize::from(k) - 1)) else { continue };
        let advance_of = |list: &[u8]| list.iter().find_map(|c| font.glyph(u32::from(*c))).map(|g| font.advance(g));
        pos.advance = match width {
            SpaceWidth::Normal => pos.advance,
            SpaceWidth::Em(part) => font.em() * part,
            SpaceWidth::Figure => advance_of(b"0123456789").unwrap_or(pos.advance),
            SpaceWidth::Punctuation => advance_of(b".,").unwrap_or(pos.advance),
            SpaceWidth::Narrow => pos.advance / 2.0,
        };
    }
}

/// Convierte la clase de combinación, que solo sirve para ordenar, en la que dice por dónde se engancha la marca.
pub(crate) fn recategorize_marks(buffer: &mut Buffer) {
    for info in buffer.info.iter_mut().filter(|i| i.unicode.is_nonspacing_mark()) {
        info.unicode.class = attachment_class(info.code, info.unicode.class);
    }
}

fn attachment_class(c: u32, sorted: u8) -> u8 {
    match (c, sorted) {
        (_, 200..) => sorted,
        // Tailandés y laosiano, cuyas vocales no tienen clase.
        (0xe31 | 0xe34..=0xe37 | 0xe47 | 0xe4c..=0xe4e, 0) => class::ABOVE_RIGHT,
        (0xeb1 | 0xeb4..=0xeb7 | 0xebb | 0xecc | 0xecd, 0) => class::ABOVE,
        (0xebc, 0) => class::BELOW,
        (0xe3a, _) => class::BELOW_RIGHT,
        // Hebreo: casi todos los puntos van debajo.
        (_, 15..=25) => class::BELOW,
        (_, 11 | 14) => class::ABOVE_LEFT,
        (_, 13) => class::ATTACHED_ABOVE,
        (_, 10) => class::ABOVE_RIGHT,
        (_, 26) => class::ABOVE,
        // Árabe y siríaco: solo las dos kasras van debajo.
        (_, 30 | 33) => class::BELOW,
        (_, 27..=36) => class::ABOVE,
        // Tonos y vocales de Tailandia, Laos y el Tíbet.
        (_, 3) => class::BELOW_RIGHT,
        (_, 107) => class::ABOVE_RIGHT,
        (_, 118 | 129 | 131) => class::BELOW,
        (_, 122 | 132) => class::ABOVE,
        _ => sorted,
    }
}

/// Caja que ocupan una letra y las marcas que ya lleva encima, con la y hacia arriba.
#[derive(Clone, Copy)]
struct Extents {
    left: f32,
    width: f32,
    top: f32,
    bottom: f32,
}

/// Coloca las marcas por su clase: centradas encima, debajo, a un lado…
pub(crate) fn place_marks(font: &ShapeFont, buffer: &mut Buffer) {
    let mut base = 0;
    while base < buffer.len() {
        if buffer.info[base].unicode.is_mark() {
            base += 1;
            continue;
        }
        // Lo que no se ve, como las letras que ha absorbido una ligadura de `morx`, no separa la base de sus marcas.
        let follows = |i: &GlyphInfo| i.unicode.is_mark() || is_invisible(i);
        let end = base + 1 + buffer.info[base + 1..].iter().take_while(|i| follows(i)).count();
        if end > base + 1 {
            place_around(font, buffer, base, end);
        }
        base = end;
    }
}

fn place_around(font: &ShapeFont, buffer: &mut Buffer, base: usize, end: usize) {
    buffer.unsafe_to_break(base, end);
    let base_glyph = buffer.info[base].code as u16;
    let [_, bottom, _, top] = font.bounds(base_glyph);
    let base_pos = buffer.pos[base];
    // En horizontal se centra respecto al avance, que también sirve para las letras sin tinta.
    let whole =
        Extents { left: 0.0, width: font.advance(base_glyph), top: top + base_pos.y, bottom: bottom + base_pos.y };
    let ligature = buffer.info[base].ligature;
    let parts = ligature.component_count(buffer.info[base].glyph_props);
    // El origen de la marca está donde haya llegado el lápiz.
    let mut pen = if buffer.right_to_left { 0.0 } else { -base_pos.advance };
    let (mut last_part, mut last_class) = (None, u8::MAX);
    let (mut part_box, mut stack) = (whole, whole);
    for i in base + 1..end {
        if is_invisible(&buffer.info[i]) {
            continue;
        }
        let mark_class = buffer.info[i].unicode.combining_class();
        if mark_class == 0 {
            let advance = buffer.pos[i].advance;
            pen += if buffer.right_to_left { advance } else { -advance };
            continue;
        }
        if parts > 1 {
            // Cada letra de una ligadura se lleva una parte igual del ancho.
            let own = buffer.info[i].ligature;
            let is_own = ligature.id() != 0 && ligature.id() == own.id() && (1..=parts).contains(&own.component());
            let part = if is_own { own.component() - 1 } else { parts - 1 };
            if last_part != Some(part) {
                (last_part, last_class, part_box) = (Some(part), u8::MAX, whole);
                let place = if buffer.right_to_left { parts - 1 - part } else { part };
                part_box.width /= f32::from(parts);
                part_box.left += f32::from(place) * part_box.width;
            }
        }
        // Las marcas de la misma clase se apilan; las de otra, vuelven a la letra.
        if last_class != mark_class {
            (last_class, stack) = (mark_class, part_box);
        }
        place_one(font, buffer, i, mark_class, &mut stack);
        buffer.pos[i].advance = 0.0;
        buffer.pos[i].x += pen;
    }
}

fn place_one(font: &ShapeFont, buffer: &mut Buffer, i: usize, mark_class: u8, stack: &mut Extents) {
    let [left, bottom, right, top] = font.bounds(buffer.info[i].code as u16);
    let (width, height) = (right - left, top - bottom);
    let gap = font.em() / 16.0;
    let right_to_left = buffer.right_to_left;
    let pos = &mut buffer.pos[i];

    let center = stack.left + (stack.width - width) / 2.0;
    pos.x = -left
        + match mark_class {
            // Las marcas dobles van entre esta letra y la siguiente.
            class::DOUBLE_BELOW | class::DOUBLE_ABOVE if right_to_left => stack.left - width / 2.0,
            class::DOUBLE_BELOW | class::DOUBLE_ABOVE => stack.left + stack.width - width / 2.0,
            class::ATTACHED_BELOW_LEFT | class::BELOW_LEFT | class::ABOVE_LEFT => stack.left,
            class::ATTACHED_ABOVE_RIGHT | class::BELOW_RIGHT | class::ABOVE_RIGHT => stack.left + stack.width - width,
            _ => center,
        };
    pos.y = 0.0;
    let is_attached = matches!(
        mark_class,
        class::ATTACHED_BELOW_LEFT | class::ATTACHED_BELOW | class::ATTACHED_ABOVE | class::ATTACHED_ABOVE_RIGHT
    );
    let gap = if is_attached { 0.0 } else { gap };
    match mark_class {
        class::DOUBLE_BELOW
        | class::BELOW_LEFT
        | class::BELOW
        | class::BELOW_RIGHT
        | class::ATTACHED_BELOW_LEFT
        | class::ATTACHED_BELOW => {
            stack.bottom -= gap;
            // Una marca de debajo nunca sube.
            pos.y = (stack.bottom - top).min(0.0);
            stack.bottom = pos.y + bottom;
        }
        class::DOUBLE_ABOVE
        | class::ABOVE_LEFT
        | class::ABOVE
        | class::ABOVE_RIGHT
        | class::ATTACHED_ABOVE
        | class::ATTACHED_ABOVE_RIGHT => {
            stack.top += gap;
            pos.y = stack.top - bottom;
            // Una de encima puede bajar, pero solo la mitad: si la letra es baja, la marca sigue pareciendo un acento.
            if pos.y <= 0.0 {
                let half = -pos.y / 2.0;
                stack.top += half;
                pos.y += half;
            }
            stack.top += height;
        }
        _ => {}
    }
}
