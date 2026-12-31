//! Qué dibujos se usan de una fuente que tiene varios (CSS Fonts 4 §6 y §7): `font-variant-*`, los ajustes OpenType, el idioma y la
//! paleta.

use std::sync::Arc;

use super::generic::NormalOr;
use super::ident::CustomIdent;
use super::macros::{keywords, plain, plain_animation};
use super::numeric::{Integer, Number};
use super::{Animate, Blend, CssWriter, Magnify, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

macro_rules! font_flags {
    ($(#[$meta:meta])* $Name:ident, keep_order: $keep:literal { $($(#[$doc:meta])* $CONST:ident = $bit:literal $text:literal group $group:literal;)+ }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
        pub struct $Name(u16);

        impl $Name {
            $($(#[$doc])* #[doc = concat!("`", $text, "`.")] pub const $CONST: $Name = $Name(1 << $bit);)+

            /// Ninguna: `normal`.
            pub const NORMAL: $Name = $Name(0);

            const TABLE: &'static [(u16, &'static str, u8)] = &[$((1 << $bit, $text, $group)),+];

            /// Verdadero si están activadas todas las otras.
            pub const fn contains(self, other: $Name) -> bool {
                self.0 & other.0 == other.0
            }
        }

        impl FontFlags for $Name {
            const KEEP_ORDER: bool = $keep;
            const TABLE: &'static [(u16, &'static str, u8)] = $Name::TABLE;
            fn from_bits(bits: u16) -> $Name {
                $Name(bits)
            }
        }

        impl ToCss for $Name {
            /// En el orden de la norma, o `normal` si no hay ninguna.
            fn to_css(&self, w: &mut CssWriter) {
                if self.0 == 0 {
                    return w.raw("normal");
                }
                for (bit, text, _) in $Name::TABLE {
                    if self.0 & bit != 0 {
                        w.word(text);
                    }
                }
            }
        }

        plain_animation! { $Name }
    };
}

/// Conjuntos de palabras de `font-variant-*`: cada una pertenece a un grupo del que solo se admite una.
pub(crate) trait FontFlags: Copy {
    /// Al serializar lo escrito se respeta el orden del autor.
    const KEEP_ORDER: bool;
    const TABLE: &'static [(u16, &'static str, u8)];
    fn from_bits(bits: u16) -> Self;
}

/// Palabras de `font-variant-*` como se escribieron: índices en la tabla.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedFlags<T> {
    words: Vec<u8>,
    kind: std::marker::PhantomData<T>,
}

impl<T: FontFlags> SpecifiedFlags<T> {
    pub const fn normal() -> Self {
        SpecifiedFlags { words: Vec::new(), kind: std::marker::PhantomData }
    }

    /// Añade la próxima palabra si es de este conjunto y su grupo sigue libre.
    pub fn parse_word(&mut self, p: &mut Parser<'_>) -> bool {
        p.attempt(|p| {
            let name = p.ident()?;
            let index = T::TABLE.iter().position(|(_, text, _)| name.eq_ignore_ascii_case(text))?;
            let group = T::TABLE[index].2;
            if self.words.iter().any(|w| T::TABLE[usize::from(*w)].2 == group) {
                return None;
            }
            self.words.push(index as u8);
            Some(())
        })
        .is_some()
    }
}

impl<T: FontFlags> Parse for SpecifiedFlags<T> {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let mut out = Self::normal();
        if p.keyword("normal") {
            return Some(out);
        }
        while out.parse_word(p) {}
        (!out.words.is_empty()).then_some(out)
    }
}

impl<T: FontFlags> ToCss for SpecifiedFlags<T> {
    fn to_css(&self, w: &mut CssWriter) {
        if self.words.is_empty() {
            return w.raw("normal");
        }
        let mut words = self.words.clone();
        if !T::KEEP_ORDER {
            words.sort_unstable();
        }
        for index in words {
            w.word(T::TABLE[usize::from(index)].1);
        }
    }
}

impl<T: FontFlags> ToComputed for SpecifiedFlags<T> {
    type Computed = T;
    fn to_computed(&self, _: &ComputeContext<'_>) -> T {
        T::from_bits(self.words.iter().fold(0, |bits, w| bits | T::TABLE[usize::from(*w)].0))
    }
}

font_flags! {
    /// Valor de `font-variant-ligatures`.
    FontVariantLigatures, keep_order: true {
        COMMON = 0 "common-ligatures" group 0;
        NO_COMMON = 1 "no-common-ligatures" group 0;
        DISCRETIONARY = 2 "discretionary-ligatures" group 1;
        NO_DISCRETIONARY = 3 "no-discretionary-ligatures" group 1;
        HISTORICAL = 4 "historical-ligatures" group 2;
        NO_HISTORICAL = 5 "no-historical-ligatures" group 2;
        CONTEXTUAL = 6 "contextual" group 3;
        NO_CONTEXTUAL = 7 "no-contextual" group 3;
    }
}

font_flags! {
    /// Valor de `font-variant-numeric`.
    FontVariantNumeric, keep_order: true {
        LINING = 0 "lining-nums" group 0;
        OLDSTYLE = 1 "oldstyle-nums" group 0;
        PROPORTIONAL = 2 "proportional-nums" group 1;
        TABULAR = 3 "tabular-nums" group 1;
        DIAGONAL_FRACTIONS = 4 "diagonal-fractions" group 2;
        STACKED_FRACTIONS = 5 "stacked-fractions" group 2;
        ORDINAL = 6 "ordinal" group 3;
        SLASHED_ZERO = 7 "slashed-zero" group 4;
    }
}

font_flags! {
    /// Valor de `font-variant-east-asian`.
    FontVariantEastAsian, keep_order: false {
        JIS78 = 0 "jis78" group 0;
        JIS83 = 1 "jis83" group 0;
        JIS90 = 2 "jis90" group 0;
        JIS04 = 3 "jis04" group 0;
        SIMPLIFIED = 4 "simplified" group 0;
        TRADITIONAL = 5 "traditional" group 0;
        FULL_WIDTH = 6 "full-width" group 1;
        PROPORTIONAL_WIDTH = 7 "proportional-width" group 1;
        RUBY = 8 "ruby" group 2;
    }
}

/// `font-variant-ligatures` como se escribió, que además de las palabras admite `none`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedLigatures {
    None,
    Flags(SpecifiedFlags<FontVariantLigatures>),
}

impl FontVariantLigatures {
    /// `none`: ninguna ligadura.
    pub const NONE: FontVariantLigatures = FontVariantLigatures(0b1010_1010);
}

impl Parse for SpecifiedLigatures {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(SpecifiedLigatures::None);
        }
        SpecifiedFlags::parse(p, cx).map(SpecifiedLigatures::Flags)
    }
}

impl ToCss for SpecifiedLigatures {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedLigatures::None => w.raw("none"),
            SpecifiedLigatures::Flags(flags) => flags.to_css(w),
        }
    }
}

impl ToComputed for SpecifiedLigatures {
    type Computed = NoneOrLigatures;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> NoneOrLigatures {
        NoneOrLigatures(match self {
            SpecifiedLigatures::None => FontVariantLigatures::NONE,
            SpecifiedLigatures::Flags(flags) => flags.to_computed(cx),
        })
    }
}

/// Valor de `font-variant-ligatures`: el conjunto de palabras, donde las cuatro negaciones juntas son `none`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoneOrLigatures(pub FontVariantLigatures);

impl NoneOrLigatures {
    /// `normal`.
    pub const NORMAL: NoneOrLigatures = NoneOrLigatures(FontVariantLigatures::NORMAL);
}

impl ToCss for NoneOrLigatures {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0 == FontVariantLigatures::NONE { w.raw("none") } else { self.0.to_css(w) }
    }
}

plain_animation! { NoneOrLigatures }

keywords! {
    /// `font-variant-caps`.
    pub enum FontVariantCaps {
        Normal = "normal",
        SmallCaps = "small-caps",
        AllSmallCaps = "all-small-caps",
        PetiteCaps = "petite-caps",
        AllPetiteCaps = "all-petite-caps",
        Unicase = "unicase",
        TitlingCaps = "titling-caps",
    }
}

keywords! {
    /// `font-variant-position`.
    pub enum FontVariantPosition { Normal = "normal", Sub = "sub", Super = "super" }
}

keywords! {
    /// `font-variant-emoji`.
    pub enum FontVariantEmoji { Normal = "normal", Text = "text", Emoji = "emoji", Unicode = "unicode" }
}

keywords! {
    /// `font-kerning`.
    pub enum FontKerning { Auto = "auto", Normal = "normal", None = "none" }
}

keywords! {
    /// `auto` o `none`: `font-optical-sizing` y las tres partes de `font-synthesis`.
    pub enum AutoNone { Auto = "auto", None = "none" }
}

/// Dibujos alternativos que se piden por nombre: `styleset(a, b)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlternateGlyphs {
    /// Función: su posición en el orden de la norma.
    kind: AlternateKind,
    /// Nombres definidos en `@font-feature-values`.
    names: Vec<CustomIdent>,
}

keywords! {
    /// Funciones de `font-variant-alternates`.
    pub enum AlternateKind {
        Stylistic = "stylistic",
        HistoricalForms = "historical-forms",
        Styleset = "styleset",
        CharacterVariant = "character-variant",
        Swash = "swash",
        Ornaments = "ornaments",
        Annotation = "annotation",
    }
}

/// Valor de `font-variant-alternates`; vacío es `normal`. Los nombres se conservan, pero como `@font-feature-values` no se lee, solo
/// `historical-forms` cambia el dibujo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontVariantAlternates(Arc<[AlternateGlyphs]>);

impl FontVariantAlternates {
    pub(crate) fn normal() -> FontVariantAlternates {
        FontVariantAlternates(Arc::new([]))
    }

    /// Pide las formas históricas (`hist`).
    pub fn has_historical_forms(&self) -> bool {
        self.0.iter().any(|a| a.kind == AlternateKind::HistoricalForms)
    }

    pub(crate) fn from_items(mut items: Vec<AlternateGlyphs>) -> FontVariantAlternates {
        items.sort_by_key(|a| a.kind as u8);
        FontVariantAlternates(items.into())
    }
}

impl AlternateGlyphs {
    /// Añade la próxima función a la lista si no estaba ya.
    pub(crate) fn parse_into(p: &mut Parser<'_>, out: &mut Vec<AlternateGlyphs>) -> bool {
        p.attempt(|p| {
            let item = if p.keyword("historical-forms") {
                AlternateGlyphs { kind: AlternateKind::HistoricalForms, names: Vec::new() }
            } else {
                let (name, mut args) = p.function()?;
                let kind = AlternateKind::from_keyword(name).filter(|k| *k != AlternateKind::HistoricalForms)?;
                let names = args.comma_list(|p| CustomIdent::parse_except(p, &[]))?;
                // Solo estas dos pueden pedir varios a la vez.
                let many = matches!(kind, AlternateKind::Styleset | AlternateKind::CharacterVariant);
                (many || names.len() == 1).then_some(())?;
                AlternateGlyphs { kind, names }
            };
            if out.iter().any(|other| other.kind == item.kind) {
                return None;
            }
            out.push(item);
            Some(())
        })
        .is_some()
    }
}

impl Parse for FontVariantAlternates {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("normal") {
            return Some(FontVariantAlternates::normal());
        }
        let mut items = Vec::new();
        while AlternateGlyphs::parse_into(p, &mut items) {}
        (!items.is_empty()).then(|| FontVariantAlternates::from_items(items))
    }
}

impl ToCss for FontVariantAlternates {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0.is_empty() {
            w.raw("normal");
        }
        for item in self.0.iter() {
            w.word(item.kind.as_str());
            if !item.names.is_empty() {
                w.char('(');
                w.list(&item.names, ", ");
                w.char(')');
            }
        }
    }
}

plain! { FontVariantAlternates }

/// Etiqueta OpenType de cuatro caracteres.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpenTypeTag(pub [u8; 4]);

impl OpenTypeTag {
    fn parse(p: &mut Parser<'_>) -> Option<OpenTypeTag> {
        let bytes: [u8; 4] = p.string()?.as_bytes().try_into().ok()?;
        bytes.iter().all(|b| (0x20..0x7f).contains(b)).then_some(OpenTypeTag(bytes))
    }
}

impl ToCss for OpenTypeTag {
    fn to_css(&self, w: &mut CssWriter) {
        w.string(std::str::from_utf8(&self.0).unwrap_or_default());
    }
}

/// Lista de etiquetas con su valor: `font-feature-settings` y `font-variation-settings`.
#[derive(Debug, Clone, PartialEq)]
pub struct TagSettings<V>(pub Arc<[(OpenTypeTag, V)]>);

/// Valor de una característica: `on`, `off` o un número.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FeatureValue(Integer);

impl Parse for FeatureValue {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let value = if p.keyword("on") {
            Integer::literal(1)
        } else if p.keyword("off") {
            Integer::literal(0)
        } else {
            // Un negativo no significa nada, pero los navegadores lo dejan pasar.
            Integer::parse(p, cx)?
        };
        Some(FeatureValue(value))
    }
}

impl Parse for TagSettings<FeatureValue> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let items = p.comma_list(|p| {
            let tag = OpenTypeTag::parse(p)?;
            let value = p.attempt(|p| FeatureValue::parse(p, cx)).unwrap_or(FeatureValue(Integer::literal(1)));
            Some((tag, value))
        });
        items.map(|items| TagSettings(items.into()))
    }
}

impl Parse for TagSettings<Number> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        p.comma_list(|p| Some((OpenTypeTag::parse(p)?, Number::parse(p, cx)?))).map(|items| TagSettings(items.into()))
    }
}

fn write_tags<V>(w: &mut CssWriter, items: &[(OpenTypeTag, V)], write_value: impl Fn(&mut CssWriter, &V)) {
    for (i, (tag, value)) in items.iter().enumerate() {
        if i > 0 {
            w.raw(", ");
        }
        tag.to_css(w);
        write_value(w, value);
    }
}

impl ToCss for TagSettings<FeatureValue> {
    fn to_css(&self, w: &mut CssWriter) {
        write_tags(w, &self.0, |w, value| {
            if value.0 != Integer::literal(1) {
                w.part(&value.0);
            }
        });
    }
}

impl ToCss for TagSettings<Number> {
    fn to_css(&self, w: &mut CssWriter) {
        write_tags(w, &self.0, CssWriter::part);
    }
}

impl ToCss for TagSettings<i32> {
    fn to_css(&self, w: &mut CssWriter) {
        write_tags(w, &self.0, |w, value| {
            if *value != 1 {
                w.part(value);
            }
        });
    }
}

impl ToCss for TagSettings<f32> {
    fn to_css(&self, w: &mut CssWriter) {
        write_tags(w, &self.0, CssWriter::part);
    }
}

/// Ordena por etiqueta y deja solo la última aparición de cada una.
fn canonical<V: Clone>(items: impl Iterator<Item = (OpenTypeTag, V)>) -> Arc<[(OpenTypeTag, V)]> {
    items.collect::<std::collections::BTreeMap<_, _>>().into_iter().collect()
}

impl ToComputed for TagSettings<FeatureValue> {
    type Computed = TagSettings<i32>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TagSettings<i32> {
        TagSettings(canonical(self.0.iter().map(|(tag, value)| (*tag, value.0.to_computed(cx)))))
    }
}

impl ToComputed for TagSettings<Number> {
    type Computed = TagSettings<f32>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TagSettings<f32> {
        TagSettings(canonical(self.0.iter().map(|(tag, value)| (*tag, value.to_computed(cx)))))
    }
}

plain_animation! { TagSettings<i32> }

impl Magnify for TagSettings<f32> {}

impl Animate for TagSettings<f32> {
    /// Eje a eje, si los dos lados hablan de los mismos.
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if self.0.len() != to.0.len() {
            return None;
        }
        let items = self
            .0
            .iter()
            .zip(to.0.iter())
            .map(|((tag, a), (other, b))| (tag == other).then(|| a.animate(b, blend).map(|v| (*tag, v))).flatten());
        items.collect::<Option<Arc<[_]>>>().map(TagSettings)
    }
}

impl<V: Clone> NormalOr<TagSettings<V>> {
    /// La lista, vacía si es `normal`.
    pub(crate) fn into_settings(self) -> TagSettings<V> {
        match self {
            NormalOr::Normal => TagSettings(Arc::new([])),
            NormalOr::Value(settings) => settings,
        }
    }
}

/// `font-feature-settings` como se escribió.
pub(crate) type SpecifiedFeatures = NormalOr<TagSettings<FeatureValue>>;
/// `font-variation-settings` como se escribió.
pub(crate) type SpecifiedVariations = NormalOr<TagSettings<Number>>;

/// Idioma OpenType que fuerza `font-language-override`: de una a cuatro letras.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageTag(pub Arc<str>);

impl Parse for LanguageTag {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let text = p.string()?;
        ((1..=4).contains(&text.len()) && text.bytes().all(|b| (0x20..0x7f).contains(&b)))
            .then(|| LanguageTag(text.into()))
    }
}

impl ToCss for LanguageTag {
    fn to_css(&self, w: &mut CssWriter) {
        w.string(&self.0);
    }
}

plain! { LanguageTag }

/// Valor de `font-palette`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontPalette {
    /// La paleta por defecto.
    Normal,
    /// La que la fuente recomienda sobre fondo claro.
    Light,
    /// La que recomienda sobre fondo oscuro.
    Dark,
    /// Una definida con `@font-palette-values`.
    Custom(CustomIdent),
}

impl Parse for FontPalette {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        for (word, palette) in
            [("normal", FontPalette::Normal), ("light", FontPalette::Light), ("dark", FontPalette::Dark)]
        {
            if p.keyword(word) {
                return Some(palette);
            }
        }
        CustomIdent::parse_except(p, &[]).filter(|name| name.0.starts_with("--")).map(FontPalette::Custom)
    }
}

impl ToCss for FontPalette {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            FontPalette::Normal => w.raw("normal"),
            FontPalette::Light => w.raw("light"),
            FontPalette::Dark => w.raw("dark"),
            FontPalette::Custom(name) => name.to_css(w),
        }
    }
}

plain! { FontPalette }
