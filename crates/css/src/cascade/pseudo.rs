//! Qué propiedades acepta cada pseudoelemento (CSS Pseudo-Elements 4).
//!
//! `::before` es una caja como otra cualquiera, pero la primera línea de un párrafo o el texto seleccionado no lo son: ahí la página solo
//! puede cambiar unas pocas cosas, y lo demás que diga se pasa por alto. Las reglas del navegador no tienen ese límite.

use std::sync::LazyLock;

use crate::properties::LonghandId::{self, *};
use crate::properties::LonghandSet;
use crate::selectors::PseudoElement;

/// Propiedades seguidas en la tabla: la primera y la última.
type Run = (LonghandId, LonghandId);

/// `font-language-override`, que está en medio, no se admite en ninguno.
const FONT: Run = (FontFamily, FontSizeAdjust);
const FONT_SYNTHESIS: Run = (FontPalette, FontSynthesisSmallCaps);
const DECORATION: Run = (TextDecorationLine, TextDecorationThickness);
const BACKGROUND: Run = (BackgroundColor, BackgroundBlendMode);

/// `::first-line`, y también `::first-letter`: lo que se le puede hacer a un trozo de línea.
const LINE: (&[Run], &[LonghandId]) = (
    &[FONT, FONT_SYNTHESIS, DECORATION, BACKGROUND],
    &[
        LineHeight,
        LetterSpacing,
        WordSpacing,
        TextTransform,
        TextJustify,
        TextShadow,
        TextDecorationSkipInk,
        TextUnderlineOffset,
        TextUnderlinePosition,
        WebkitFontSmoothing,
        Color,
        Visibility,
        Opacity,
        VerticalAlign,
        BoxShadow,
    ],
);

/// Lo que además se le puede hacer a la primera letra, que sí tiene caja.
const LETTER: &[Run] = &[(MarginTop, PaddingLeft), (BorderTopWidth, BorderImageRepeat), (Float, Float)];

const MARKER: (&[Run], &[LonghandId]) = (
    &[FONT, FONT_SYNTHESIS, (AnimationName, AnimationComposition), (TransitionProperty, TransitionBehavior)],
    &[
        LineHeight,
        Direction,
        UnicodeBidi,
        TextOrientation,
        TextCombineUpright,
        TextTransform,
        WhiteSpaceCollapse,
        TextWrapMode,
        TextWrapStyle,
        WordBreak,
        OverflowWrap,
        LineBreak,
        Hyphens,
        TabSize,
        LetterSpacing,
        WordSpacing,
        TextShadow,
        TextDecorationSkipInk,
        TextEmphasisStyle,
        TextEmphasisPosition,
        TextEmphasisColor,
        Color,
        Content,
        Quotes,
        Cursor,
    ],
);

/// Texto resaltado: `::selection` y los que se le parecen no pueden mover ni una letra.
const HIGHLIGHT: (&[Run], &[LonghandId]) = (
    &[DECORATION],
    &[
        Color,
        BackgroundColor,
        TextShadow,
        TextDecorationSkipInk,
        TextUnderlineOffset,
        TextEmphasisColor,
        Fill,
        Stroke,
        StrokeWidth,
    ],
);

fn set((runs, single): (&[Run], &[LonghandId])) -> LonghandSet {
    let within = |id: LonghandId| runs.iter().any(|(first, last)| (*first..=*last).contains(&id));
    let physical = LonghandId::ALL[..LonghandId::PHYSICAL_COUNT].iter().copied();
    physical.filter(|id| within(*id) || single.contains(id)).collect()
}

/// Las propiedades físicas que la página puede cambiar en un pseudoelemento; `None` si son todas. Las variables no tienen límite.
pub(super) fn accepted(pseudo: &PseudoElement) -> Option<&'static LonghandSet> {
    static SETS: LazyLock<[LonghandSet; 4]> = LazyLock::new(|| {
        let first_letter = set(LINE).iter().chain(set((LETTER, &[])).iter()).collect();
        // `ruby-position` coloca la lectura de toda la línea.
        let first_line = set(LINE).iter().chain([RubyPosition]).collect();
        [first_line, first_letter, set(MARKER), set(HIGHLIGHT)]
    });
    let [first_line, first_letter, marker, highlight] = &*SETS;
    match pseudo {
        PseudoElement::FirstLine => Some(first_line),
        PseudoElement::FirstLetter => Some(first_letter),
        PseudoElement::Marker => Some(marker),
        pseudo => pseudo.is_highlight().then_some(highlight),
    }
}
