//! Motor de composición: de una lista de caracteres a una lista de glifos colocados.
//!
//! Es lo que en Chromium hace HarfBuzz, y sigue sus mismos pasos y en el mismo orden, porque las fuentes se diseñan
//! probándolas con él, más el primero, que es de Blink:
//!
//! 1. Se marcan los signos chinos que van demasiado separados ([`punctuation`]).
//! 2. Se anotan las propiedades de cada carácter y se agrupan en grafemas ([`props`]).
//! 3. Se eligen las reglas de la fuente para esta escritura e idioma ([`plan`]).
//! 4. Cada escritura prepara su texto ([`scripts`]) y se componen o descomponen los acentos según lo que haya en la
//!    fuente ([`normalize`]).
//! 5. Los caracteres pasan a ser glifos y se sustituyen, con `GSUB` ([`gsub`]) o con `morx` ([`aat`]).
//! 6. Se colocan, con `GPOS` ([`gpos`]), `kerx` o `kern` ([`kern`]), o a ojo si no hay nada ([`fallback`]).
//!
//! Aquí todo va en unidades de la fuente y con la y hacia arriba. El tamaño, el espaciado de CSS y la elección de
//! fuente se aplican fuera.

pub(crate) mod aat;
mod apply;
pub(crate) mod buffer;
mod context;
mod fallback;
mod gpos;
mod gsub;
pub(crate) mod kern;
mod language;
mod normalize;
pub(crate) mod plan;
pub(crate) mod props;
pub(crate) mod punctuation;
mod scripts;
pub(crate) mod spaces;
mod would;

use std::ops::RangeInclusive;

use apply::{Apply, Stage};
use buffer::{Buffer, glyph_flag, group_end};
use plan::{GPOS, GSUB, Plan};
use props::glyph;
use scripts::ZeroMarks;
pub(crate) use scripts::forms::synthesize as synthesize_arabic_forms;

use crate::tables::aat::DELETED;
use crate::tables::cmap::Variant;
use crate::tables::otl::LayoutTable;
use crate::ucd;
use crate::{Face, Script, Tag};

/// Sentido de la escritura.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Direction {
    /// De izquierda a derecha.
    #[default]
    LeftToRight,
    /// De derecha a izquierda.
    RightToLeft,
}

/// Una característica de OpenType encendida o apagada, como en `font-feature-settings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Feature {
    /// Su etiqueta: `liga`, `smcp`, `ss01`…
    pub tag: Tag,
    /// Cero la apaga, uno la enciende y otro número elige una variante.
    pub value: u32,
}

impl Feature {
    /// Una característica con un valor.
    pub const fn new(tag: &[u8; 4], value: u32) -> Feature {
        Feature { tag: Tag::new(tag), value }
    }
}

/// Lo que la composición necesita saber de una fuente.
pub(crate) struct ShapeFont<'a> {
    pub face: &'a Face,
    /// Influencia de las variaciones en `HVAR` y `GDEF`: vacías si la fuente está en su diseño por defecto.
    pub coords: &'a [f32],
    pub hvar_scalars: &'a [f32],
    pub gdef_scalars: &'a [f32],
    /// Tamaño en píxeles, del que depende `trak`.
    pub size: f32,
    /// Por cuánto se multiplican los avances. Solo cambia en los emoji de Apple, que a tamaños pequeños ocupan más.
    pub advance_scale: f32,
    /// Los únicos caracteres que se le pueden pedir, si su regla `@font-face` los limita.
    pub ranges: Option<&'a [RangeInclusive<u32>]>,
}

impl ShapeFont<'_> {
    pub fn glyph(&self, c: u32) -> Option<u16> {
        if self.ranges.is_some_and(|ranges| !ranges.iter().any(|range| range.contains(&c))) {
            return None;
        }
        let cmap = self.face.cmap();
        cmap.glyph(c).or_else(|| stand_ins(c).iter().find_map(|other| cmap.glyph(*other)))
    }

    pub fn has_glyph(&self, c: u32) -> bool {
        self.glyph(c).is_some()
    }

    /// Avance de un glifo al componer texto.
    pub fn advance(&self, glyph: u16) -> f32 {
        let advance = self.exact_advance(glyph);
        // En las fuentes que ajustan el espaciado con `trak`, Chromium no pregunta los avances a CoreText sino a
        // HarfBuzz, que los redondea a unidades enteras. En una línea larga se nota.
        if !self.coords.is_empty() && self.face.has_table(b"trak") { advance.round() } else { advance }
    }

    /// Avance de un glifo por sí solo, como lo dan las unidades `ch` e `ic`.
    pub fn exact_advance(&self, glyph: u16) -> f32 {
        self.face.advance(glyph, self.coords, self.hvar_scalars) * self.advance_scale
    }

    /// Cuánto se separa cada letra de la siguiente a este tamaño, según `trak`.
    pub fn tracking(&self) -> f32 {
        self.face.trak().map_or(0.0, |trak| trak.tracking(self.size))
    }

    /// El glifo de un carácter seguido de un selector de variante, si la fuente tiene esa pareja.
    pub fn variant(&self, c: u32, selector: u32) -> Option<u16> {
        match self.face.cmap().variant(c, selector)? {
            Variant::Default => self.glyph(c),
            Variant::Glyph(glyph) => Some(glyph),
        }
    }

    /// Caja del dibujo de un glifo: `[izquierda, abajo, derecha, arriba]`.
    pub fn bounds(&self, glyph: u16) -> [f32; 4] {
        self.face.bounds(glyph, self.coords)
    }

    fn em(&self) -> f32 {
        self.face.units_per_em().into()
    }
}

/// Con qué se dibujan unos pocos caracteres que casi ninguna fuente trae. Son los que CoreText da por hechos.
fn stand_ins(c: u32) -> &'static [u32] {
    match c {
        // Un tabulador o un salto de línea que llegue hasta aquí es un espacio más.
        0x09 | 0x0a | 0x0d | 0x2028 | 0x2029 => &[0x20],
        0x2010 | 0x2011 => &[0x2d],
        0x2060 => &[0x200b, 0xfeff],
        0xfeff => &[0x200b, 0x2060],
        _ => &[],
    }
}

/// Verdadero si la fuente tiene sustituciones para una característica en una escritura. De las que usan las tablas de
/// Apple solo se reconocen las versalitas.
pub(crate) fn can_substitute(face: &Face, script: Script, language: Option<&str>, tag: Tag) -> bool {
    if face.morx().is_some() {
        return aat::features::has_small_caps(face, tag);
    }
    let languages = language.map(language::language_tags).unwrap_or_default();
    let find = |gsub: &LayoutTable| gsub.find_feature(gsub.select(&language::script_tags(script), &languages), tag);
    face.gsub().is_some_and(|gsub| find(gsub).is_some())
}

/// Compone lo que hay en `buffer`. `before` y `after` son el texto de alrededor, que en árabe decide la forma de las
/// letras de los extremos. Al acabar, los glifos están en orden visual, de izquierda a derecha.
pub(crate) fn shape(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer, before: &str, after: &str) {
    if buffer.info.is_empty() {
        return;
    }
    buffer.info.iter_mut().for_each(|i| i.mask = 0);
    punctuation::trim(plan, font, buffer, before, after);
    shape_all(plan, font, buffer, before, after);
}

/// Lo mismo, respetando lo que ya esté anotado en la máscara de cada carácter.
fn shape_all(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer, before: &str, after: &str) {
    buffer.info.iter_mut().for_each(|i| i.mask |= plan.global_mask);
    if set_unicode_props(buffer) {
        form_clusters(buffer);
    }
    use_native_direction(plan, buffer);
    plan.shaper.preprocess(plan, font, buffer);

    if plan.direction == Direction::RightToLeft {
        mirror(plan, font, buffer);
    }
    normalize::normalize(plan, font, buffer);
    mark_fractions(plan, buffer);
    plan.shaper.setup_masks(plan, buffer, before, after);
    if plan.fallback_marks {
        fallback::recategorize_marks(buffer);
    }
    buffer.info.iter_mut().for_each(|i| i.code = i.glyph.into());

    substitute(plan, font, buffer);
    if plan.apply_morx && plan.apply_gpos {
        remove_glyphs(buffer, |i| i.code == DELETED);
    }
    position(plan, font, buffer);
    if buffer.right_to_left {
        buffer.reverse();
    }

    if plan.apply_morx && !plan.apply_gpos {
        remove_glyphs(buffer, |i| i.code == DELETED);
    }
    hide_ignorables(font, buffer);
    plan.shaper.finish(plan, font, buffer);
    // Los glifos de un mismo grupo no se separan: si no se puede cortar delante de uno, tampoco delante de los demás.
    for items in buffer.info.chunk_by_mut(|a, b| a.cluster == b.cluster).filter(|items| items.len() > 1) {
        let flags = items.iter().fold(0, |flags, i| flags | i.mask) & glyph_flag::UNSAFE_TO_BREAK;
        items.iter_mut().for_each(|i| i.mask |= flags);
    }
}

/// Anota las propiedades de cada carácter. Devuelve si hay algo que no sea ASCII.
fn set_unicode_props(buffer: &mut Buffer) -> bool {
    let info = &mut buffer.info;
    let mut has_non_ascii = false;
    let mut i = 0;
    while i < info.len() {
        let c = info[i].code;
        info[i].unicode = props::UnicodeProps::new(c);
        has_non_ascii |= c >= 0x80;
        // Qué se une al grafema anterior además de las marcas.
        let joins = match c {
            0x200d => {
                // Un U+200D une también lo que le sigue, si es un emoji.
                if let Some(next) = info.get_mut(i + 1).filter(|n| ucd::is_pictographic(n.code)) {
                    next.unicode = props::UnicodeProps::new(next.code);
                    next.unicode.set_continuation(true);
                    info[i].unicode.set_continuation(true);
                    i += 1;
                }
                true
            }
            _ if ucd::is_emoji_modifier(c) => true,
            // Los indicadores regionales van de dos en dos: cada pareja es una bandera.
            _ if ucd::is_regional_indicator(c) => {
                i > 0 && ucd::is_regional_indicator(info[i - 1].code) && !info[i - 1].unicode.is_continuation()
            }
            _ => matches!(c, 0xff9e | 0xff9f | 0xe0020..=0xe007f),
        };
        if joins {
            info[i].unicode.set_continuation(true);
        }
        i += 1;
    }
    has_non_ascii
}

/// Los caracteres de un grafema comparten posición en el texto: el cursor no puede quedar entre ellos.
fn form_clusters(buffer: &mut Buffer) {
    let mut start = 0;
    while start < buffer.len() {
        let end = group_end(&buffer.info, start, |_, next| next.unicode.is_continuation());
        buffer.merge_clusters(start, end);
        start = end;
    }
}

/// Las reglas de una escritura suponen su sentido natural. Si el texto va al revés (letras latinas con `direction:
/// rtl`), se da la vuelta y se compone como si fuera al derecho.
fn use_native_direction(plan: &Plan, buffer: &mut Buffer) {
    use scripts::NativeDirection;
    let mut native = scripts::native_direction(plan.script);
    if native == NativeDirection::RightToLeft && !buffer.right_to_left {
        // Los números de una escritura de derecha a izquierda van de izquierda a derecha.
        let is_letter = |c| char::from_u32(c).is_some_and(char::is_alphabetic) && ucd::mark(c).is_none();
        let has = |test: &dyn Fn(u32) -> bool| buffer.info.iter().any(|i| test(i.code));
        if has(&|c| ucd::is_digit(c) || ucd::is_regional_indicator(c)) && !has(&is_letter) {
            native = NativeDirection::LeftToRight;
        }
    }
    let is_native = match native {
        NativeDirection::LeftToRight => !buffer.right_to_left,
        NativeDirection::RightToLeft => buffer.right_to_left,
        NativeDirection::Any => true,
    };
    if !is_native {
        buffer.reverse_groups(|_, next| next.unicode.is_continuation());
        buffer.right_to_left = !buffer.right_to_left;
    }
}

/// En un tramo de derecha a izquierda, `(` se dibuja como `)`.
fn mirror(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    for info in &mut buffer.info {
        match ucd::mirror(info.code).filter(|c| font.has_glyph(*c)) {
            Some(mirrored) => info.code = mirrored,
            None => info.mask |= plan.rtlm_mask,
        }
    }
}

/// Activa las fracciones donde haya cifras a los dos lados de U+2044.
fn mark_fractions(plan: &Plan, buffer: &mut Buffer) {
    if plan.frac_mask == 0 && (plan.numr_mask == 0 || plan.dnom_mask == 0) {
        return;
    }
    let (mut before, mut after) = (plan.numr_mask | plan.frac_mask, plan.frac_mask | plan.dnom_mask);
    if buffer.right_to_left {
        (before, after) = (after, before);
    }
    let mut from = 0;
    while let Some(slash) = buffer.info[from..].iter().position(|i| i.code == 0x2044).map(|i| from + i) {
        let digits = |i: &&buffer::GlyphInfo| ucd::is_digit(i.code);
        let start = slash - buffer.info[from..slash].iter().rev().take_while(digits).count();
        let end = slash + 1 + buffer.info[slash + 1..].iter().take_while(digits).count();
        if start < slash && end > slash + 1 {
            buffer.unsafe_to_break(start, end);
            buffer.info[start..slash].iter_mut().for_each(|i| i.mask |= before);
            buffer.info[slash].mask |= plan.frac_mask;
            buffer.info[slash + 1..end].iter_mut().for_each(|i| i.mask |= after);
        }
        from = end;
    }
}

fn substitute(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    let gdef = font.face.gdef();
    for info in &mut buffer.info {
        info.ligature = props::Ligature::default();
        info.glyph_props = if plan.guess_glyph_classes {
            // Los caracteres invisibles nunca cuentan como marcas: algunas fuentes mongolas dependen de ello.
            if info.unicode.is_nonspacing_mark() && !info.unicode.is_ignorable() { glyph::MARK } else { glyph::BASE }
        } else {
            gdef.map_or(0, |g| gsub::glyph_props(g, info.code as u16))
        };
    }
    if plan.apply_morx {
        if let Some(morx) = font.face.morx() {
            morx.apply(&plan.aat.flags, gdef, buffer);
        }
    } else {
        apply_lookups(plan, GSUB, plan.gsub(font.face), font, buffer);
    }
}

/// Pasa el texto por todas las reglas de una tabla, grupo a grupo.
fn apply_lookups(plan: &Plan, which: usize, table: Option<&LayoutTable>, font: &ShapeFont, buffer: &mut Buffer) {
    let stage = if which == GSUB { Stage::Substitution } else { Stage::Positioning };
    buffer.update_digest();
    let mut start = 0;
    for group in &plan.stages[which] {
        for planned in &plan.lookups[which][start..group.end] {
            let Some(table) = table else { break };
            let mut c = Apply::new(table, font.face.gdef(), font.gdef_scalars, buffer, stage);
            let Some(lookup) = c.lookup(planned.index).filter(|l| l.digest.may_intersect(&c.buffer.digest)) else {
                continue;
            };
            c.configure(planned, lookup);
            c.run(lookup);
        }
        start = group.end;
        if let Some(pause) = group.pause {
            pause(plan, font, buffer);
            buffer.update_digest();
        }
    }
}

fn position(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    buffer.start_positions();
    for (info, pos) in buffer.info.iter().zip(&mut buffer.pos) {
        pos.advance = if info.code == DELETED { 0.0 } else { font.advance(info.code as u16) };
    }
    fallback::set_space_widths(font, buffer);

    let shift = plan.shift_zeroed_marks && !buffer.right_to_left;
    let when = if plan.zero_marks { plan.shaper.zero_marks() } else { ZeroMarks::Never };
    if when == ZeroMarks::Early {
        zero_mark_advances(buffer, shift);
    }
    if plan.apply_gpos {
        apply_lookups(plan, GPOS, font.face.gpos(), font, buffer);
    } else if let Some(kerx) = font.face.kerx().filter(|_| plan.apply_kerx) {
        kerx.apply(buffer, font.face.ankr(), plan.kern_mask);
    }
    if let Some(kern) = font.face.kern().filter(|_| plan.apply_kern) {
        kern.apply(buffer, None, plan.kern_mask);
    }
    let tracking = font.tracking();
    if tracking != 0.0 {
        for (i, (info, pos)) in buffer.info.iter().zip(&mut buffer.pos).enumerate() {
            if i == 0 || !info.unicode.is_continuation() {
                pos.advance += tracking;
            }
        }
    }
    if when == ZeroMarks::Late {
        zero_mark_advances(buffer, shift);
    }
    for (info, pos) in buffer.info.iter().zip(&mut buffer.pos) {
        if is_invisible(info) || info.code == DELETED {
            (pos.advance, pos.x, pos.y) = (0.0, 0.0, 0.0);
        }
    }
    gpos::resolve_attachments(buffer);
    if plan.fallback_marks {
        fallback::place_marks(font, buffer);
    }
}

/// Las marcas no ocupan sitio, aunque algunas fuentes les pongan ancho.
fn zero_mark_advances(buffer: &mut Buffer, shift: bool) {
    for (info, pos) in buffer.info.iter().zip(&mut buffer.pos) {
        if info.glyph_props & glyph::MARK != 0 {
            if shift {
                pos.x -= pos.advance;
            }
            pos.advance = 0.0;
        }
    }
}

/// Caracteres como U+200B, si ninguna regla de la fuente les ha dado un glifo.
fn is_invisible(info: &buffer::GlyphInfo) -> bool {
    info.unicode.is_ignorable() && info.glyph_props & glyph::SUBSTITUTED == 0
}

/// Los caracteres invisibles se cambian por un espacio sin ancho; si la fuente no tiene espacio, se quitan.
fn hide_ignorables(font: &ShapeFont, buffer: &mut Buffer) {
    if !buffer.info.iter().any(is_invisible) {
        return;
    }
    match font.glyph(0x20) {
        Some(space) => buffer.info.iter_mut().filter(|i| is_invisible(i)).for_each(|i| i.code = space.into()),
        None => remove_glyphs(buffer, is_invisible),
    }
}

/// Quita glifos ya colocados sin perder el texto que representan.
fn remove_glyphs(buffer: &mut Buffer, remove: impl Fn(&buffer::GlyphInfo) -> bool) {
    let mut kept = 0;
    for i in 0..buffer.len() {
        if !remove(&buffer.info[i]) {
            buffer.info[kept] = buffer.info[i];
            if !buffer.pos.is_empty() {
                buffer.pos[kept] = buffer.pos[i];
            }
            kept += 1;
            continue;
        }
        let removed = buffer.info[i];
        if buffer.info.get(i + 1).is_some_and(|n| n.cluster == removed.cluster) {
            continue;
        }
        if kept > 0 {
            buffer.absorb_into(kept, removed);
        } else if i + 1 < buffer.len() {
            buffer.merge_clusters(i, i + 2);
        }
    }
    buffer.info.truncate(kept);
    buffer.pos.truncate(kept);
}
