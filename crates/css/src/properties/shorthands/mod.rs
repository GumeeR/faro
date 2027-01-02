//! Propiedades abreviadas: cómo se reparten entre las largas y cómo se reconstruyen al leerlas.

mod background;
mod border;
mod common;
mod font;
mod grid;
mod legacy;
mod motion;
mod text;

pub(crate) use background::split_layers;
pub(crate) use font::system_font_word;

use super::LonghandId::{self, *};
use super::PropertyValue;
use super::declared::{DeclaredValue, WideKeyword};
use crate::context::ParseContext;
use crate::syntax::{Parser, with_parser};
use crate::values::{Color, ToCss, Value};

/// Largas que va rellenando una abreviada mientras se analiza.
#[derive(Default)]
pub(crate) struct Expansion(Vec<(LonghandId, DeclaredValue)>);

impl Expansion {
    fn set<T: Value>(&mut self, id: LonghandId, value: T) {
        self.push(id, PropertyValue::new(value));
    }

    fn push(&mut self, id: LonghandId, value: PropertyValue) {
        self.0.push((id, DeclaredValue::Value(value)));
    }

    /// La larga no se ha mencionado y queda en `initial`.
    fn omit(&mut self, id: LonghandId) {
        self.0.push((id, DeclaredValue::Wide(WideKeyword::Initial)));
    }

    /// La larga no se ha mencionado, pero el navegador la guarda con su valor inicial escrito.
    fn default_text(&mut self, id: LonghandId, text: &str) {
        let value = with_parser(text, |p| id.parse(p, &ParseContext::default()));
        debug_assert!(value.is_some(), "valor por defecto incorrecto: {}: {text}", id.name());
        self.0.extend(value.map(|value| (id, DeclaredValue::Value(value))));
    }

    /// Las largas con sus valores.
    pub fn finish(self) -> Vec<(LonghandId, DeclaredValue)> {
        self.0
    }
}

/// Valores de las largas de una abreviada, en el orden de la tabla, para volver a escribirla.
pub(crate) struct Parts {
    /// `None` es `initial`.
    texts: Vec<Option<String>>,
    /// Los mismos con su tipo, para las pocas que necesitan mirar dentro.
    values: Vec<Option<PropertyValue>>,
    /// Salen de un estilo calculado y no de una declaración. `getComputedStyle` es menos parco: rara vez omite algo.
    computed: bool,
}

impl Parts {
    /// A partir de valores declarados.
    fn declared(values: &[&DeclaredValue]) -> Parts {
        let typed =
            |value: &&DeclaredValue| if let DeclaredValue::Value(value) = value { Some(value.clone()) } else { None };
        let values: Vec<Option<PropertyValue>> = values.iter().map(typed).collect();
        let texts = values.iter().map(|value| value.as_ref().map(ToCss::to_css_string)).collect();
        Parts { texts, values, computed: false }
    }

    /// A partir de valores calculados y de cómo se escriben.
    fn computed(values: Vec<(PropertyValue, String)>) -> Parts {
        let (values, texts) = values.into_iter().map(|(value, text)| (Some(value), Some(text))).unzip();
        Parts { texts, values, computed: true }
    }

    /// El texto de la larga que ocupa ese lugar, si no es `initial`.
    fn text(&self, i: usize) -> Option<&str> {
        self.texts.get(i)?.as_deref()
    }

    /// El texto, o el valor por defecto si es `initial`.
    fn or<'a>(&'a self, i: usize, default: &'a str) -> &'a str {
        self.text(i).unwrap_or(default)
    }

    /// Verdadero si la larga que ocupa ese lugar es un color calculado y vale `currentcolor`.
    fn is_current_color(&self, i: usize) -> bool {
        let value = self.values.get(i).and_then(Option::as_ref).and_then(PropertyValue::get::<Color>);
        value == Some(&Color::CurrentColor)
    }

    /// Los textos si ninguno es `initial`.
    fn all(&self) -> Option<Vec<&str>> {
        self.texts.iter().map(Option::as_deref).collect()
    }
}

type ParseShorthand = fn(&mut Parser<'_>, &ParseContext, &mut Expansion, &[LonghandId]) -> Option<()>;
type WriteShorthand = fn(&Parts) -> Option<String>;

struct ShorthandInfo {
    name: &'static str,
    longhands: &'static [LonghandId],
    parse: ParseShorthand,
    write: WriteShorthand,
}

macro_rules! define_shorthands {
    ($($Variant:ident $name:literal [$($longhand:ident)+] $parse:path, $write:path;)+) => {
        /// Una propiedad abreviada.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum ShorthandId {
            $(
                #[doc = concat!("`", $name, "`")]
                $Variant,
            )+
        }

        impl ShorthandId {
            /// Todas, en el orden de la tabla.
            pub const ALL: &'static [ShorthandId] = &[$(ShorthandId::$Variant),+];
        }

        static SHORTHANDS: &[ShorthandInfo] = &[$(ShorthandInfo {
            name: $name,
            longhands: &[$($longhand),+],
            parse: $parse,
            write: $write,
        }),+];
    };
}

// Al escribir un bloque de declaraciones se prueban en este orden, así que las que abarcan más van delante.
define_shorthands! {
    Border "border" [
        BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth
        BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle
        BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor
        BorderImageSource BorderImageSlice BorderImageWidth BorderImageOutset BorderImageRepeat
    ] border::parse_border, border::write_border;
    BorderBlock "border-block" [
        BorderBlockStartWidth BorderBlockEndWidth BorderBlockStartStyle BorderBlockEndStyle
        BorderBlockStartColor BorderBlockEndColor
    ] border::parse_line, border::write_axis;
    BorderInline "border-inline" [
        BorderInlineStartWidth BorderInlineEndWidth BorderInlineStartStyle BorderInlineEndStyle
        BorderInlineStartColor BorderInlineEndColor
    ] border::parse_line, border::write_axis;
    BorderWidth "border-width" [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth]
        common::parse_quirky_sides, common::write_sides;
    BorderStyle "border-style" [BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle]
        common::parse_sides, common::write_sides;
    BorderColor "border-color" [BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor]
        common::parse_quirky_sides, common::write_sides;
    BorderTop "border-top" [BorderTopWidth BorderTopStyle BorderTopColor] border::parse_line, border::write_side;
    BorderRight "border-right" [BorderRightWidth BorderRightStyle BorderRightColor] border::parse_line, border::write_side;
    BorderBottom "border-bottom" [BorderBottomWidth BorderBottomStyle BorderBottomColor]
        border::parse_line, border::write_side;
    BorderLeft "border-left" [BorderLeftWidth BorderLeftStyle BorderLeftColor] border::parse_line, border::write_side;
    BorderBlockStart "border-block-start" [BorderBlockStartWidth BorderBlockStartStyle BorderBlockStartColor]
        common::parse_any_order, border::write_logical_side;
    BorderBlockEnd "border-block-end" [BorderBlockEndWidth BorderBlockEndStyle BorderBlockEndColor]
        common::parse_any_order, border::write_logical_side;
    BorderInlineStart "border-inline-start" [BorderInlineStartWidth BorderInlineStartStyle BorderInlineStartColor]
        common::parse_any_order, border::write_logical_side;
    BorderInlineEnd "border-inline-end" [BorderInlineEndWidth BorderInlineEndStyle BorderInlineEndColor]
        common::parse_any_order, border::write_logical_side;
    BorderBlockWidth "border-block-width" [BorderBlockStartWidth BorderBlockEndWidth]
        common::parse_pair, common::write_pair;
    BorderBlockStyle "border-block-style" [BorderBlockStartStyle BorderBlockEndStyle]
        common::parse_pair, common::write_pair;
    BorderBlockColor "border-block-color" [BorderBlockStartColor BorderBlockEndColor]
        common::parse_pair, common::write_pair;
    BorderInlineWidth "border-inline-width" [BorderInlineStartWidth BorderInlineEndWidth]
        common::parse_pair, common::write_pair;
    BorderInlineStyle "border-inline-style" [BorderInlineStartStyle BorderInlineEndStyle]
        common::parse_pair, common::write_pair;
    BorderInlineColor "border-inline-color" [BorderInlineStartColor BorderInlineEndColor]
        common::parse_pair, common::write_pair;
    BorderImage "border-image" [
        BorderImageSource BorderImageSlice BorderImageWidth BorderImageOutset BorderImageRepeat
    ] border::parse_image, border::write_image;
    BorderRadius "border-radius" [
        BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius BorderBottomLeftRadius
    ] border::parse_radius, border::write_radius;
    Outline "outline" [OutlineWidth OutlineStyle OutlineColor] common::parse_any_order, common::write_any_order;
    Margin "margin" [MarginTop MarginRight MarginBottom MarginLeft] common::parse_quirky_sides, common::write_sides;
    MarginBlock "margin-block" [MarginBlockStart MarginBlockEnd] common::parse_pair, common::write_pair;
    MarginInline "margin-inline" [MarginInlineStart MarginInlineEnd] common::parse_pair, common::write_pair;
    Padding "padding" [PaddingTop PaddingRight PaddingBottom PaddingLeft]
        common::parse_quirky_sides, common::write_sides;
    PaddingBlock "padding-block" [PaddingBlockStart PaddingBlockEnd] common::parse_pair, common::write_pair;
    PaddingInline "padding-inline" [PaddingInlineStart PaddingInlineEnd] common::parse_pair, common::write_pair;
    Inset "inset" [Top Right Bottom Left] common::parse_sides, common::write_sides;
    InsetBlock "inset-block" [InsetBlockStart InsetBlockEnd] common::parse_pair, common::write_pair;
    InsetInline "inset-inline" [InsetInlineStart InsetInlineEnd] common::parse_pair, common::write_pair;
    ScrollMargin "scroll-margin" [ScrollMarginTop ScrollMarginRight ScrollMarginBottom ScrollMarginLeft]
        common::parse_sides, common::write_sides;
    ScrollMarginBlock "scroll-margin-block" [ScrollMarginBlockStart ScrollMarginBlockEnd]
        common::parse_pair, common::write_pair;
    ScrollMarginInline "scroll-margin-inline" [ScrollMarginInlineStart ScrollMarginInlineEnd]
        common::parse_pair, common::write_pair;
    ScrollPadding "scroll-padding" [ScrollPaddingTop ScrollPaddingRight ScrollPaddingBottom ScrollPaddingLeft]
        common::parse_sides, common::write_sides;
    ScrollPaddingBlock "scroll-padding-block" [ScrollPaddingBlockStart ScrollPaddingBlockEnd]
        common::parse_pair, common::write_pair;
    ScrollPaddingInline "scroll-padding-inline" [ScrollPaddingInlineStart ScrollPaddingInlineEnd]
        common::parse_pair, common::write_pair;
    Overflow "overflow" [OverflowX OverflowY] common::parse_pair, common::write_pair;
    OverscrollBehavior "overscroll-behavior" [OverscrollBehaviorX OverscrollBehaviorY]
        common::parse_pair, common::write_pair;
    ContainIntrinsicSize "contain-intrinsic-size" [ContainIntrinsicWidth ContainIntrinsicHeight]
        common::parse_pair, common::write_pair;
    Gap "gap" [RowGap ColumnGap] common::parse_pair, common::write_pair;
    PlaceContent "place-content" [AlignContent JustifyContent] common::parse_place_content, common::write_pair;
    PlaceItems "place-items" [AlignItems JustifyItems] common::parse_pair, common::write_pair;
    PlaceSelf "place-self" [AlignSelf JustifySelf] common::parse_pair, common::write_pair;
    Flex "flex" [FlexGrow FlexShrink FlexBasis] common::parse_flex, common::write_flex;
    FlexFlow "flex-flow" [FlexDirection FlexWrap] common::parse_flex_flow, common::write_flex_flow;
    PositionTry "position-try" [PositionTryOrder PositionTryFallbacks]
        common::parse_position_try, common::write_position_try;
    Columns "columns" [ColumnWidth ColumnCount] common::parse_columns, common::write_columns;
    ColumnRule "column-rule" [ColumnRuleWidth ColumnRuleStyle ColumnRuleColor]
        border::parse_line, border::write_column_rule;
    Container "container" [ContainerName ContainerType] common::parse_container, common::write_container;
    ListStyle "list-style" [ListStylePosition ListStyleImage ListStyleType]
        common::parse_list_style, common::write_list_style;
    Marker "marker" [MarkerStart MarkerMid MarkerEnd] common::parse_marker, common::write_marker;
    Background "background" [
        BackgroundImage BackgroundPositionX BackgroundPositionY BackgroundSize BackgroundRepeat BackgroundAttachment
        BackgroundOrigin BackgroundClip BackgroundColor
    ] background::parse_background, background::write_background;
    BackgroundPosition "background-position" [BackgroundPositionX BackgroundPositionY]
        background::parse_position, background::write_position;
    Mask "mask" [
        MaskImage MaskPositionX MaskPositionY MaskSize MaskRepeat MaskOrigin MaskClip MaskComposite MaskMode
    ] background::parse_mask, background::write_mask;
    MaskPosition "mask-position" [MaskPositionX MaskPositionY]
        background::parse_position, background::write_position;
    Font "font" [
        FontStyle FontVariantCaps FontVariantLigatures FontVariantNumeric FontVariantEastAsian FontVariantAlternates
        FontSizeAdjust FontLanguageOverride FontKerning FontOpticalSizing FontFeatureSettings FontVariationSettings
        FontVariantPosition FontVariantEmoji FontWeight FontStretch FontSize LineHeight FontFamily
    ] font::parse_font, font::write_font;
    FontVariant "font-variant" [
        FontVariantLigatures FontVariantNumeric FontVariantEastAsian FontVariantCaps FontVariantAlternates
        FontVariantPosition FontVariantEmoji
    ] font::parse_variant, font::write_variant;
    FontSynthesis "font-synthesis" [FontSynthesisWeight FontSynthesisStyle FontSynthesisSmallCaps]
        font::parse_synthesis, font::write_synthesis;
    Grid "grid" [GridTemplateRows GridTemplateColumns GridTemplateAreas GridAutoFlow GridAutoColumns GridAutoRows]
        grid::parse_grid, grid::write_grid;
    GridTemplate "grid-template" [GridTemplateRows GridTemplateColumns GridTemplateAreas]
        grid::parse_template, grid::write_template;
    GridArea "grid-area" [GridRowStart GridColumnStart GridRowEnd GridColumnEnd] grid::parse_area, grid::write_area;
    GridRow "grid-row" [GridRowStart GridRowEnd] grid::parse_line, grid::write_line;
    GridColumn "grid-column" [GridColumnStart GridColumnEnd] grid::parse_line, grid::write_line;
    Animation "animation" [
        AnimationDuration AnimationTimingFunction AnimationDelay AnimationIterationCount AnimationDirection
        AnimationFillMode AnimationPlayState AnimationName
    ] motion::parse_animation, motion::write_animation;
    Transition "transition" [
        TransitionBehavior TransitionDuration TransitionTimingFunction TransitionDelay TransitionProperty
    ] motion::parse_transition, motion::write_transition;
    TextWrap "text-wrap" [TextWrapMode TextWrapStyle] text::parse_text_wrap, text::write_text_wrap;
    WhiteSpace "white-space" [WhiteSpaceCollapse TextWrapMode] text::parse_white_space, text::write_white_space;
    TextBox "text-box" [TextBoxTrim TextBoxEdge] text::parse_text_box, text::write_text_box;
    TextDecoration "text-decoration" [
        TextDecorationLine TextDecorationThickness TextDecorationStyle TextDecorationColor
    ] common::parse_any_order, text::write_text_decoration;
    TextEmphasis "text-emphasis" [TextEmphasisStyle TextEmphasisColor] common::parse_any_order, common::write_any_order;
    TextStroke "-webkit-text-stroke" [WebkitTextStrokeWidth WebkitTextStrokeColor]
        common::parse_any_order, common::write_any_order;
    // Nombres antiguos con otras palabras. No resumen nada: son otra forma de escribir una larga, y un bloque de declaraciones
    // nunca se reconstruye con ellos.
    PageBreakBefore "page-break-before" [BreakBefore] legacy::parse_page_break, legacy::write_page_break;
    PageBreakAfter "page-break-after" [BreakAfter] legacy::parse_page_break, legacy::write_page_break;
    PageBreakInside "page-break-inside" [BreakInside] legacy::parse_break_inside, legacy::write_page_break_inside;
    WebkitColumnBreakBefore "-webkit-column-break-before" [BreakBefore]
        legacy::parse_column_break, legacy::write_column_break;
    WebkitColumnBreakAfter "-webkit-column-break-after" [BreakAfter]
        legacy::parse_column_break, legacy::write_column_break;
    WebkitColumnBreakInside "-webkit-column-break-inside" [BreakInside]
        legacy::parse_break_inside, legacy::write_column_break_inside;
    WebkitBackgroundSize "-webkit-background-size" [BackgroundSize]
        legacy::parse_background_size, legacy::write_single;
    WebkitWritingMode "-webkit-writing-mode" [WritingMode] legacy::parse_writing_mode, legacy::write_single;
    WebkitTextOrientation "-webkit-text-orientation" [TextOrientation]
        legacy::parse_text_orientation, legacy::write_text_orientation;
    WebkitTextCombine "-webkit-text-combine" [TextCombineUpright]
        legacy::parse_text_combine, legacy::write_text_combine;
}

/// Las abreviadas en las que una palabra global o una variable deja las largas en otro orden que un valor corriente.
static WIDE_ORDER: [(ShorthandId, &[LonghandId]); 7] = [
    (
        ShorthandId::Border,
        &[
            BorderTopColor,
            BorderTopStyle,
            BorderTopWidth,
            BorderRightColor,
            BorderRightStyle,
            BorderRightWidth,
            BorderBottomColor,
            BorderBottomStyle,
            BorderBottomWidth,
            BorderLeftColor,
            BorderLeftStyle,
            BorderLeftWidth,
            BorderImageSource,
            BorderImageSlice,
            BorderImageWidth,
            BorderImageOutset,
            BorderImageRepeat,
        ],
    ),
    (
        ShorthandId::BorderBlock,
        &[
            BorderBlockStartColor,
            BorderBlockStartStyle,
            BorderBlockStartWidth,
            BorderBlockEndColor,
            BorderBlockEndStyle,
            BorderBlockEndWidth,
        ],
    ),
    (
        ShorthandId::BorderInline,
        &[
            BorderInlineStartColor,
            BorderInlineStartStyle,
            BorderInlineStartWidth,
            BorderInlineEndColor,
            BorderInlineEndStyle,
            BorderInlineEndWidth,
        ],
    ),
    (
        ShorthandId::Font,
        &[
            FontStyle,
            FontVariantLigatures,
            FontVariantCaps,
            FontVariantNumeric,
            FontVariantEastAsian,
            FontVariantAlternates,
            FontVariantPosition,
            FontVariantEmoji,
            FontWeight,
            FontStretch,
            FontSize,
            LineHeight,
            FontFamily,
            FontOpticalSizing,
            FontSizeAdjust,
            FontKerning,
            FontFeatureSettings,
            FontVariationSettings,
            FontLanguageOverride,
        ],
    ),
    (
        ShorthandId::FontVariant,
        &[
            FontVariantLigatures,
            FontVariantCaps,
            FontVariantNumeric,
            FontVariantEastAsian,
            FontVariantAlternates,
            FontVariantPosition,
            FontVariantEmoji,
        ],
    ),
    (
        ShorthandId::Grid,
        &[GridTemplateRows, GridTemplateColumns, GridTemplateAreas, GridAutoFlow, GridAutoRows, GridAutoColumns],
    ),
    (
        ShorthandId::Transition,
        &[TransitionProperty, TransitionDuration, TransitionTimingFunction, TransitionDelay, TransitionBehavior],
    ),
];

impl ShorthandId {
    fn info(self) -> &'static ShorthandInfo {
        &SHORTHANDS[self as usize]
    }

    /// Cómo se escribe.
    pub fn name(self) -> &'static str {
        self.info().name
    }

    /// Las largas que resume.
    pub fn longhands(self) -> &'static [LonghandId] {
        self.info().longhands
    }

    /// Las mismas, en el orden en que quedan en un bloque si la abreviada vale una palabra global o lleva variables.
    pub(crate) fn wide_longhands(self) -> &'static [LonghandId] {
        WIDE_ORDER.iter().find(|(id, _)| *id == self).map_or(self.longhands(), |(_, longhands)| longhands)
    }

    /// Verdadero si es el nombre antiguo de una sola larga.
    pub(crate) fn is_legacy(self) -> bool {
        self.longhands().len() == 1
    }

    /// Analiza un valor que ocupa todo lo que queda y lo reparte. Se dan todas las largas, también las que no se nombran.
    pub(crate) fn parse(self, p: &mut Parser<'_>, cx: &ParseContext) -> Option<Vec<(LonghandId, DeclaredValue)>> {
        let mut out = Expansion::default();
        (self.info().parse)(p, cx, &mut out, self.info().longhands)?;
        debug_assert_eq!(out.0.len(), self.longhands().len(), "{}: faltan largas", self.name());
        p.is_done().then(|| out.finish())
    }

    /// Reconstruye la abreviada a partir de los valores de sus largas, en el orden de la tabla. `None` si no hay forma de
    /// escribir esa combinación.
    pub(crate) fn write(self, values: &[&DeclaredValue]) -> Option<String> {
        let first = *values.first()?;
        if values.iter().all(|value| *value == first) {
            match first {
                DeclaredValue::Wide(wide) => return Some(wide.as_str().to_owned()),
                DeclaredValue::Unparsed(unparsed) if unparsed.shorthand == Some(self) => {
                    return Some(unparsed.text.to_string());
                }
                _ => {}
            }
        }
        let unknown = |value: &&DeclaredValue| match value {
            DeclaredValue::Value(_) => false,
            DeclaredValue::Wide(WideKeyword::Initial) => !self.omits_longhands(),
            DeclaredValue::Wide(_) | DeclaredValue::Unparsed(_) => true,
        };
        if values.iter().any(unknown) {
            return None;
        }
        (self.info().write)(&Parts::declared(values))
    }

    /// Verdadero si lo que no se menciona queda en `initial`, y entonces una larga con ese valor cabe en la abreviada. En las
    /// demás, lo que falta se guarda con su valor inicial escrito, y `initial` solo puede venir de la propia larga.
    fn omits_longhands(self) -> bool {
        use ShorthandId::*;
        matches!(
            self,
            BorderBlockStart
                | BorderBlockEnd
                | BorderInlineStart
                | BorderInlineEnd
                | ColumnRule
                | ListStyle
                | Mask
                | Outline
                | TextDecoration
                | TextEmphasis
                | TextStroke
                | TextWrap
                | WhiteSpace
        )
    }

    /// Lo que enseña `getComputedStyle` de la abreviada, a partir de los valores calculados de sus largas.
    pub(crate) fn write_computed(self, values: Vec<(PropertyValue, String)>) -> String {
        (self.info().write)(&Parts::computed(values)).unwrap_or_default()
    }
}
