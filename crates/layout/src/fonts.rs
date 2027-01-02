//! De las propiedades de texto a lo que se le pide a la crate de fuentes.

use std::sync::Arc;

use faro_base::Lu;
use faro_css::values::{
    AutoNone, AutoOr, BoxSize, FontFamily, FontKerning, FontStyle, FontVariantCaps, FontVariantEastAsian,
    FontVariantLigatures, FontVariantNumeric, FontVariantPosition, GenericFamily as CssGeneric, LineHeight, NormalOr,
};
use faro_css::{ComputedStyle, FontMetrics};
use faro_font::{Caps, Family, Feature, Font, FontContext, FontRequest, GenericFamily, Slope, Synthesis, Tag};

/// Lo que un estilo pide para su texto. También sirve para las unidades `ex` y `ch` y para `measureText` de un lienzo.
pub fn font_request(style: &ComputedStyle) -> FontRequest {
    let families = style.font_family().0.iter().map(|family| match family {
        FontFamily::Named(name) => Family::Named(name.clone()),
        FontFamily::Generic(generic) => Family::Generic(match generic {
            CssGeneric::Serif => GenericFamily::Serif,
            CssGeneric::SansSerif => GenericFamily::SansSerif,
            CssGeneric::Monospace => GenericFamily::Monospace,
            CssGeneric::Cursive => GenericFamily::Cursive,
            CssGeneric::Fantasy => GenericFamily::Fantasy,
            CssGeneric::SystemUi => GenericFamily::SystemUi,
            CssGeneric::Math => GenericFamily::Math,
        }),
    });
    let mut variations = match style.font_variation_settings() {
        NormalOr::Normal => Vec::new(),
        NormalOr::Value(settings) => settings.0.iter().map(|(tag, value)| (Tag::new(&tag.0), *value)).collect(),
    };
    if *style.font_optical_sizing() == AutoNone::None {
        // Va primero: lo que se pida a mano manda.
        variations.insert(0, (Tag::new(b"opsz"), f32::NAN));
    }
    FontRequest {
        families: families.collect(),
        // Blink busca las fuentes con dos decimales, y el resto de la medida se pierde.
        size: (style.font_size().drawn_px() * 100.0).floor() / 100.0,
        weight: *style.font_weight(),
        stretch: style.font_stretch().0,
        slope: match style.font_style() {
            FontStyle::Normal => Slope::Normal,
            FontStyle::Italic => Slope::Italic,
            // Sin ángulo son catorce grados (CSS Fonts 4 §2.4).
            FontStyle::Oblique(angle) => Slope::Oblique(angle.as_ref().map_or(14.0, |a| a.0)),
        },
        features: features(style).into(),
        variations: variations.into(),
        caps: match style.font_variant_caps() {
            FontVariantCaps::Normal => Caps::Normal,
            FontVariantCaps::SmallCaps => Caps::Small,
            FontVariantCaps::AllSmallCaps => Caps::AllSmall,
            FontVariantCaps::PetiteCaps => Caps::Petite,
            FontVariantCaps::AllPetiteCaps => Caps::AllPetite,
            FontVariantCaps::Unicase => Caps::Unicase,
            FontVariantCaps::TitlingCaps => Caps::Titling,
        },
        language: match style.locale() {
            AutoOr::Auto => None,
            AutoOr::Value(locale) => Some(locale.0.clone()),
        },
        synthesis: Synthesis {
            weight: *style.font_synthesis_weight() == AutoNone::Auto,
            style: *style.font_synthesis_style() == AutoNone::Auto,
            small_caps: *style.font_synthesis_small_caps() == AutoNone::Auto,
        },
    }
}

/// Medidas de la fuente de un estilo para las unidades `ex`, `ch`, `cap`, `ic` y `lh`. Es lo que hay que darle a la crate de estilos.
pub fn unit_metrics(fonts: &FontContext, style: &ComputedStyle) -> FontMetrics {
    let font = fonts.primary(&font_request(style));
    let m = font.metrics();
    FontMetrics {
        x_height: m.x_height,
        zero_advance: m.zero_width,
        cap_height: m.cap_height,
        ideograph_advance: m.ideograph_width,
        line_height: normal_line_height(&font).to_f32(),
    }
}

/// Características de OpenType que piden `font-variant-*`, `font-kerning` y `font-feature-settings`. Si dos tocan la misma manda la última,
/// que es la del nivel más bajo (CSS Fonts 4 §7.2).
fn features(style: &ComputedStyle) -> Vec<Feature> {
    let mut out = Vec::new();
    let mut add = |tag: &[u8; 4], value: u32| out.push(Feature::new(tag, value));

    // Con las letras separadas a mano las ligaduras opcionales quedan mal, y la norma pide quitarlas (CSS Text 3 §7.2).
    let ligatures = style.font_variant_ligatures().0;
    let is_spaced = !style.letter_spacing().0.is_zero();
    let has = |flag| ligatures.contains(flag);
    if has(FontVariantLigatures::NO_COMMON) || (is_spaced && !has(FontVariantLigatures::COMMON)) {
        add(b"liga", 0);
        add(b"clig", 0);
    } else if has(FontVariantLigatures::COMMON) {
        add(b"liga", 1);
        add(b"clig", 1);
    }
    for (on, off, tag) in [
        (FontVariantLigatures::DISCRETIONARY, FontVariantLigatures::NO_DISCRETIONARY, b"dlig"),
        (FontVariantLigatures::HISTORICAL, FontVariantLigatures::NO_HISTORICAL, b"hlig"),
        (FontVariantLigatures::CONTEXTUAL, FontVariantLigatures::NO_CONTEXTUAL, b"calt"),
    ] {
        if has(on) {
            add(tag, 1);
        } else if has(off) {
            add(tag, 0);
        }
    }

    let numeric = style.font_variant_numeric();
    for (flag, tag) in [
        (FontVariantNumeric::LINING, b"lnum"),
        (FontVariantNumeric::OLDSTYLE, b"onum"),
        (FontVariantNumeric::PROPORTIONAL, b"pnum"),
        (FontVariantNumeric::TABULAR, b"tnum"),
        (FontVariantNumeric::DIAGONAL_FRACTIONS, b"frac"),
        (FontVariantNumeric::STACKED_FRACTIONS, b"afrc"),
        (FontVariantNumeric::ORDINAL, b"ordn"),
        (FontVariantNumeric::SLASHED_ZERO, b"zero"),
    ] {
        if numeric.contains(flag) {
            add(tag, 1);
        }
    }
    let east_asian = style.font_variant_east_asian();
    for (flag, tag) in [
        (FontVariantEastAsian::JIS78, b"jp78"),
        (FontVariantEastAsian::JIS83, b"jp83"),
        (FontVariantEastAsian::JIS90, b"jp90"),
        (FontVariantEastAsian::JIS04, b"jp04"),
        (FontVariantEastAsian::SIMPLIFIED, b"smpl"),
        (FontVariantEastAsian::TRADITIONAL, b"trad"),
        (FontVariantEastAsian::FULL_WIDTH, b"fwid"),
        (FontVariantEastAsian::PROPORTIONAL_WIDTH, b"pwid"),
        (FontVariantEastAsian::RUBY, b"ruby"),
    ] {
        if east_asian.contains(flag) {
            add(tag, 1);
        }
    }
    if style.font_variant_alternates().has_historical_forms() {
        add(b"hist", 1);
    }
    match style.font_variant_position() {
        FontVariantPosition::Normal => {}
        FontVariantPosition::Sub => add(b"subs", 1),
        FontVariantPosition::Super => add(b"sups", 1),
    }
    if *style.font_kerning() == FontKerning::None {
        add(b"kern", 0);
    }
    if let NormalOr::Value(settings) = style.font_feature_settings() {
        out.extend(
            settings.0.iter().map(|(tag, value)| Feature { tag: Tag::new(&tag.0), value: (*value).max(0) as u32 }),
        );
    }
    out
}

/// Lo que hace falta de un estilo para componer y medir su texto.
#[derive(Clone)]
pub(crate) struct TextStyle {
    pub request: FontRequest,
    /// La fuente que da la altura de la línea.
    pub font: Arc<Font>,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    /// De la línea base hacia arriba y hacia abajo, en píxeles enteros como los usa Chromium.
    pub ascent: Lu,
    pub descent: Lu,
    pub line_height: Lu,
    /// `line-height: normal`: las fuentes alternativas que se usen también dan altura a la línea.
    pub is_normal_height: bool,
}

impl TextStyle {
    /// Con este y con otro, las letras salen iguales.
    pub fn shapes_like(&self, other: &TextStyle) -> bool {
        let spacing = |style: &TextStyle| (style.letter_spacing, style.word_spacing);
        spacing(self) == spacing(other) && self.request == other.request
    }

    pub fn new(fonts: &FontContext, style: &ComputedStyle) -> TextStyle {
        let request = font_request(style);
        let font = fonts.primary(&request);
        let size = request.size;
        let own_height = style.line_height().to_px(size).map(Lu::from_f32);
        TextStyle {
            letter_spacing: style.letter_spacing().0.resolve(size),
            word_spacing: style.word_spacing().resolve(size),
            ascent: whole_extent(&font).0,
            descent: whole_extent(&font).1,
            line_height: own_height.unwrap_or_else(|| normal_line_height(&font)),
            is_normal_height: *style.line_height() == LineHeight::Normal,
            font,
            request,
        }
    }

    /// El de un campo de una línea. Como en Chromium, su `line-height` no cuenta si no caben las letras o si el campo ya tiene un alto mayor: la línea va
    /// centrada en él de todas formas.
    pub fn of_field(fonts: &FontContext, style: &ComputedStyle) -> TextStyle {
        let mut own = TextStyle::new(fonts, style);
        let fixed = match style.height() {
            BoxSize::Length(height) if !height.has_percentage() => Lu::from_f32(height.resolve(0.0)),
            _ => Lu::ZERO,
        };
        if !own.is_normal_height && (Lu::from_f32(own.request.size) >= own.line_height || fixed > own.line_height) {
            (own.line_height, own.is_normal_height) = (normal_line_height(&own.font), true);
        }
        own
    }
}

/// Lo que sube y baja una fuente desde su línea base, en píxeles enteros. Como en Chromium, medio píxel sube si es de lo primero y baja si es de lo
/// segundo.
pub(crate) fn whole_extent(font: &Font) -> (Lu, Lu) {
    let m = font.metrics();
    (Lu::px(m.ascent.round() as i32), Lu::px((m.descent - 0.5).ceil() as i32))
}

/// Altura de línea que pide una fuente.
pub(crate) fn normal_line_height(font: &Font) -> Lu {
    let (ascent, descent) = whole_extent(font);
    ascent + descent + Lu::px(font.metrics().line_gap.round() as i32)
}
