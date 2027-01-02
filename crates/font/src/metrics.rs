//! Medidas de una línea de texto, calculadas como en Chromium para macOS.
//!
//! No hay una sola forma de medir una fuente: `hhea`, `OS/2` y `post` se contradicen a menudo y cada sistema se fía de
//! unas. De estas depende `line-height: normal`, así que un píxel de diferencia mueve toda la página.

use crate::Face;
use crate::emoji;
use crate::shape::ShapeFont;
use crate::tables::name;
use crate::web::FaceRule;

/// Medidas de una fuente a un tamaño, en píxeles y hacia arriba.
///
/// `ascent`, `descent` y `line_gap` ya vienen redondeadas, cada una por su lado. `line-height: normal` es su suma.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FontMetrics {
    /// De la línea base hasta lo más alto de la línea.
    pub ascent: f32,
    /// De la línea base hasta lo más bajo. Positivo si baja.
    pub descent: f32,
    /// Hueco entre dos líneas.
    pub line_gap: f32,
    /// Altura del dibujo de la `x`: la unidad `ex`.
    pub x_height: f32,
    /// Altura de las mayúsculas: la unidad `cap`.
    pub cap_height: f32,
    /// Anchura típica de una letra, la que se usa para dar tamaño a los campos de texto. Es el avance de la `x`.
    pub average_width: f32,
    /// Avance del `0`: la unidad `ch`.
    pub zero_width: f32,
    /// Avance de `水`: la unidad `ic`. Un em si la fuente no lo tiene.
    pub ideograph_width: f32,
    /// Borde superior del subrayado que propone la fuente; negativo si queda bajo la línea base.
    pub underline_position: f32,
    /// Su grosor.
    pub underline_thickness: f32,
    /// Borde superior del tachado que propone la fuente.
    pub strikeout_position: f32,
    /// Su grosor.
    pub strikeout_thickness: f32,
}

/// Medidas que una regla `@font-face` impone a su fuente, en proporción al tamaño.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MetricsOverride {
    /// `ascent-override`.
    pub ascent: Option<f32>,
    /// `descent-override`.
    pub descent: Option<f32>,
    /// `line-gap-override`.
    pub line_gap: Option<f32>,
}

impl FontMetrics {
    pub(crate) fn measure(font: &ShapeFont, rule: Option<&FaceRule>) -> FontMetrics {
        let face = font.face;
        let em = f32::from(face.units_per_em());
        let scale = font.size / em;
        let varied = |value: i16, tag: &[u8; 4]| f32::from(value) + face.metric_delta(tag, font.coords);

        // Los emoji de Apple ocupan más de lo que dicen a tamaños pequeños, también a lo alto.
        let line_scale = if face.is_apple_emoji() { emoji::image_size(font.size) } else { font.size };
        let [ascender, descender, mut line_gap] = line_box(font);
        // A las fuentes descargadas no se les permite juntar las líneas. Algunas del sistema lo hacen.
        if rule.is_some() {
            line_gap = line_gap.max(0.0);
        }
        let overrides = rule.map_or_else(MetricsOverride::default, |rule| rule.metrics);
        let line = |imposed: Option<f32>, units: f32| {
            round(imposed.map_or_else(|| share_of_em(face, units) * line_scale, |value| value * font.size))
        };
        let mut ascent = line(overrides.ascent, ascender);
        let descent = line(overrides.descent, descender);
        if has_tall_line(font) {
            ascent += (0.15 * (ascent + descent) + 0.5).floor();
        }

        let os2 = face.os2().copied().unwrap_or_default();
        // Muchas fuentes no dicen lo que miden sus letras. CoreText lo saca de los dibujos de una letra plana y otra
        // redonda. La que falte se mide con el cuadro de «carácter desconocido», y si faltan todas, a ojo.
        let has_letters = ['x', 'o', 'H', 'O'].iter().any(|c| face.glyph(*c).is_some());
        let top = |c: char| font.bounds(face.glyph(c).unwrap_or(0))[3];
        let guess = |flat: char, round: char, share: f32| {
            if has_letters { (top(flat) + top(round)) / 2.0 } else { ascender * share }.trunc()
        };
        let x_height = match (face.glyph('x'), os2.x_height) {
            (Some(x), _) => font.bounds(x)[3],
            (None, 0) => guess('x', 'o', 2.0 / 3.0),
            (None, height) => varied(height, b"xhgt"),
        };
        let x_height = if x_height > 0.0 { x_height } else { em / 2.0 };
        let cap_height = match os2.cap_height {
            0 => guess('H', 'O', 8.0 / 9.0),
            height => varied(height, b"cpht"),
        };
        let advance = |c: char| face.glyph(c).map(|glyph| font.exact_advance(glyph) * scale);
        let post = face.post();
        FontMetrics {
            ascent,
            descent,
            line_gap: line(overrides.line_gap, line_gap),
            x_height: x_height * scale,
            cap_height: cap_height.max(0.0) * scale,
            average_width: advance('x').unwrap_or(x_height * scale),
            zero_width: advance('0').unwrap_or(font.size / 2.0),
            ideograph_width: advance('水').unwrap_or(font.size),
            underline_position: varied(post.underline_position, b"undo") * scale,
            underline_thickness: varied(post.underline_thickness, b"unds") * scale,
            strikeout_position: varied(os2.strikeout_position, b"stro") * scale,
            strikeout_thickness: varied(os2.strikeout_size, b"strs") * scale,
        }
    }
}

/// Cuánto sube una línea, cuánto baja y cuánto se separa de la siguiente, en unidades de la fuente.
///
/// Manda `hhea`, aunque la fuente pida en `OS/2` que se usen las suyas. Estas solo cuentan si `hhea` está vacía.
fn line_box(font: &ShapeFont) -> [f32; 3] {
    let face = font.face;
    let os2 = face.os2().copied().unwrap_or_default();
    let varied = |value: i16, tag: &[u8; 4]| f32::from(value) + face.metric_delta(tag, font.coords);
    let [up, down, gap] = if face.hhea.ascender > 0 {
        let hhea = &face.hhea;
        [varied(hhea.ascender, b"hasc"), varied(hhea.descender, b"hdsc"), varied(hhea.line_gap, b"hlgp")]
    } else if os2.typo_ascender > 0 {
        [os2.typo_ascender, os2.typo_descender, os2.typo_line_gap].map(f32::from)
    } else {
        [f32::from(os2.win_ascent), f32::from(os2.win_descent), 0.0]
    };
    // Algunas fuentes escriben la profundidad en positivo.
    [up, down.abs(), gap]
}

/// Divide una medida por el em con la precisión de CoreText: dieciséis bits de decimales o, en las fuentes CFF,
/// veintisiete para la escala. A veces eso decide hacia dónde se redondea un medio píxel.
fn share_of_em(face: &Face, units: f32) -> f32 {
    let em = f64::from(face.units_per_em());
    let round_to = |value: f64, bits: i32| (value * 2f64.powi(bits)).round() / 2f64.powi(bits);
    let units = f64::from(units);
    (if face.is_cff() { units * round_to(1.0 / em, 27) } else { round_to(units / em, 16) }) as f32
}

/// Times, Helvetica y Courier tienen las líneas más juntas que Times New Roman, Arial y Courier New, con las que se
/// diseñaron las webs. Los navegadores de Mac les suben la altura un 15 % para que ocupen lo mismo.
fn has_tall_line(font: &ShapeFont) -> bool {
    let Some(table) = font.face.table(b"name") else { return false };
    let names = name::parse(&table, |id| id == name::id::FAMILY);
    matches!(name::best(&names, name::id::FAMILY), Some("Times" | "Helvetica" | "Courier"))
}

/// Los medios píxeles se redondean hacia arriba, también los negativos.
fn round(value: f32) -> f32 {
    (value + 0.5).floor()
}
