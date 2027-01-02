//! Propiedades lógicas: `margin-inline-start` es `margin-left` o `margin-right` según hacia dónde se escriba.

use crate::values::{Direction, TextOrientation, WritingMode};

/// Las propiedades lógicas con sus equivalentes físicas. Las de cuatro lados van en el orden arriba, derecha, abajo, izquierda;
/// las de esquinas, desde la superior izquierda en el sentido del reloj, y las de ejes, horizontal y vertical.
macro_rules! with_logical_longhands {
    ($callback:ident) => {
        $callback! {
            MarginBlockStart "margin-block-start" BlockStart [MarginTop MarginRight MarginBottom MarginLeft];
            MarginBlockEnd "margin-block-end" BlockEnd [MarginTop MarginRight MarginBottom MarginLeft];
            MarginInlineStart "margin-inline-start" InlineStart [MarginTop MarginRight MarginBottom MarginLeft];
            MarginInlineEnd "margin-inline-end" InlineEnd [MarginTop MarginRight MarginBottom MarginLeft];
            PaddingBlockStart "padding-block-start" BlockStart [PaddingTop PaddingRight PaddingBottom PaddingLeft];
            PaddingBlockEnd "padding-block-end" BlockEnd [PaddingTop PaddingRight PaddingBottom PaddingLeft];
            PaddingInlineStart "padding-inline-start" InlineStart [PaddingTop PaddingRight PaddingBottom PaddingLeft];
            PaddingInlineEnd "padding-inline-end" InlineEnd [PaddingTop PaddingRight PaddingBottom PaddingLeft];
            InsetBlockStart "inset-block-start" BlockStart [Top Right Bottom Left];
            InsetBlockEnd "inset-block-end" BlockEnd [Top Right Bottom Left];
            InsetInlineStart "inset-inline-start" InlineStart [Top Right Bottom Left];
            InsetInlineEnd "inset-inline-end" InlineEnd [Top Right Bottom Left];
            BorderBlockStartWidth "border-block-start-width"
                BlockStart [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth];
            BorderBlockEndWidth "border-block-end-width"
                BlockEnd [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth];
            BorderInlineStartWidth "border-inline-start-width"
                InlineStart [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth];
            BorderInlineEndWidth "border-inline-end-width"
                InlineEnd [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth];
            BorderBlockStartStyle "border-block-start-style"
                BlockStart [BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle];
            BorderBlockEndStyle "border-block-end-style"
                BlockEnd [BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle];
            BorderInlineStartStyle "border-inline-start-style"
                InlineStart [BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle];
            BorderInlineEndStyle "border-inline-end-style"
                InlineEnd [BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle];
            BorderBlockStartColor "border-block-start-color"
                BlockStart [BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor];
            BorderBlockEndColor "border-block-end-color"
                BlockEnd [BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor];
            BorderInlineStartColor "border-inline-start-color"
                InlineStart [BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor];
            BorderInlineEndColor "border-inline-end-color"
                InlineEnd [BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor];
            BorderStartStartRadius "border-start-start-radius" StartStart
                [BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius BorderBottomLeftRadius];
            BorderStartEndRadius "border-start-end-radius" StartEnd
                [BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius BorderBottomLeftRadius];
            BorderEndStartRadius "border-end-start-radius" EndStart
                [BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius BorderBottomLeftRadius];
            BorderEndEndRadius "border-end-end-radius" EndEnd
                [BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius BorderBottomLeftRadius];
            ScrollMarginBlockStart "scroll-margin-block-start"
                BlockStart [ScrollMarginTop ScrollMarginRight ScrollMarginBottom ScrollMarginLeft];
            ScrollMarginBlockEnd "scroll-margin-block-end"
                BlockEnd [ScrollMarginTop ScrollMarginRight ScrollMarginBottom ScrollMarginLeft];
            ScrollMarginInlineStart "scroll-margin-inline-start"
                InlineStart [ScrollMarginTop ScrollMarginRight ScrollMarginBottom ScrollMarginLeft];
            ScrollMarginInlineEnd "scroll-margin-inline-end"
                InlineEnd [ScrollMarginTop ScrollMarginRight ScrollMarginBottom ScrollMarginLeft];
            ScrollPaddingBlockStart "scroll-padding-block-start"
                BlockStart [ScrollPaddingTop ScrollPaddingRight ScrollPaddingBottom ScrollPaddingLeft];
            ScrollPaddingBlockEnd "scroll-padding-block-end"
                BlockEnd [ScrollPaddingTop ScrollPaddingRight ScrollPaddingBottom ScrollPaddingLeft];
            ScrollPaddingInlineStart "scroll-padding-inline-start"
                InlineStart [ScrollPaddingTop ScrollPaddingRight ScrollPaddingBottom ScrollPaddingLeft];
            ScrollPaddingInlineEnd "scroll-padding-inline-end"
                InlineEnd [ScrollPaddingTop ScrollPaddingRight ScrollPaddingBottom ScrollPaddingLeft];
            InlineSize "inline-size" Inline [Width Height];
            BlockSize "block-size" Block [Width Height];
            MinInlineSize "min-inline-size" Inline [MinWidth MinHeight];
            MinBlockSize "min-block-size" Block [MinWidth MinHeight];
            MaxInlineSize "max-inline-size" Inline [MaxWidth MaxHeight];
            MaxBlockSize "max-block-size" Block [MaxWidth MaxHeight];
            ContainIntrinsicInlineSize "contain-intrinsic-inline-size" Inline [ContainIntrinsicWidth ContainIntrinsicHeight];
            ContainIntrinsicBlockSize "contain-intrinsic-block-size" Block [ContainIntrinsicWidth ContainIntrinsicHeight];
            OverflowInline "overflow-inline" Inline [OverflowX OverflowY];
            OverflowBlock "overflow-block" Block [OverflowX OverflowY];
            OverscrollBehaviorInline "overscroll-behavior-inline" Inline [OverscrollBehaviorX OverscrollBehaviorY];
            OverscrollBehaviorBlock "overscroll-behavior-block" Block [OverscrollBehaviorX OverscrollBehaviorY];
        }
    };
}

pub(crate) use with_logical_longhands;

/// Lado, esquina o eje al que se refiere una propiedad lógica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogicalPlace {
    BlockStart,
    BlockEnd,
    InlineStart,
    InlineEnd,
    StartStart,
    StartEnd,
    EndStart,
    EndEnd,
    Inline,
    Block,
}

/// Cómo quedan los ejes de un elemento sobre la pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Axes {
    /// Las líneas van de arriba abajo.
    pub vertical: bool,
    /// Los bloques se apilan hacia la izquierda.
    pub block_flipped: bool,
    /// El texto avanza hacia la izquierda o hacia arriba.
    pub inline_flipped: bool,
}

impl Axes {
    /// Los ejes que resultan de esas propiedades.
    pub fn new(writing_mode: WritingMode, direction: Direction, orientation: TextOrientation) -> Axes {
        // Con las letras de pie en vertical, la dirección siempre cuenta como de izquierda a derecha.
        let upright = writing_mode.is_vertical() && orientation == TextOrientation::Upright;
        let rtl = direction == Direction::Rtl && !upright;
        Axes {
            vertical: writing_mode.is_vertical(),
            block_flipped: matches!(writing_mode, WritingMode::VerticalRl | WritingMode::SidewaysRl),
            // `sideways-lr` se lee de abajo arriba.
            inline_flipped: rtl != (writing_mode == WritingMode::SidewaysLr),
        }
    }

    /// El lado por el que empiezan los bloques y el lado por el que empiezan las líneas, contando desde el de arriba como el reloj.
    pub(crate) fn starts(self) -> (usize, usize) {
        (self.physical_index(LogicalPlace::BlockStart), self.physical_index(LogicalPlace::InlineStart))
    }

    /// Posición de un lugar lógico en la lista de sus equivalentes físicos.
    pub(crate) fn physical_index(self, place: LogicalPlace) -> usize {
        const TOP: usize = 0;
        const RIGHT: usize = 1;
        const BOTTOM: usize = 2;
        const LEFT: usize = 3;
        let block_start = match (self.vertical, self.block_flipped) {
            (false, _) => TOP,
            (true, true) => RIGHT,
            (true, false) => LEFT,
        };
        let inline_start = match (self.vertical, self.inline_flipped) {
            (false, false) => LEFT,
            (false, true) => RIGHT,
            (true, false) => TOP,
            (true, true) => BOTTOM,
        };
        let opposite = |side: usize| (side + 2) % 4;
        // Cada esquina está entre un lado y el siguiente en el sentido del reloj, contando desde la superior izquierda.
        let corner = |a: usize, b: usize| match (a.min(b), a.max(b)) {
            (TOP, LEFT) => 0,
            (TOP, _) => 1,
            (RIGHT, _) => 2,
            _ => 3,
        };
        match place {
            LogicalPlace::BlockStart => block_start,
            LogicalPlace::BlockEnd => opposite(block_start),
            LogicalPlace::InlineStart => inline_start,
            LogicalPlace::InlineEnd => opposite(inline_start),
            LogicalPlace::StartStart => corner(block_start, inline_start),
            LogicalPlace::StartEnd => corner(block_start, opposite(inline_start)),
            LogicalPlace::EndStart => corner(opposite(block_start), inline_start),
            LogicalPlace::EndEnd => corner(opposite(block_start), opposite(inline_start)),
            LogicalPlace::Inline => usize::from(self.vertical),
            LogicalPlace::Block => usize::from(!self.vertical),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lados_y_esquinas() {
        let axes = |mode, direction| Axes::new(mode, direction, TextOrientation::Mixed);
        let sides = |axes: Axes| {
            [LogicalPlace::BlockStart, LogicalPlace::InlineStart, LogicalPlace::StartStart, LogicalPlace::EndStart]
                .map(|p| axes.physical_index(p))
        };
        assert_eq!(sides(axes(WritingMode::HorizontalTb, Direction::Ltr)), [0, 3, 0, 3]);
        assert_eq!(sides(axes(WritingMode::HorizontalTb, Direction::Rtl)), [0, 1, 1, 2]);
        assert_eq!(sides(axes(WritingMode::VerticalRl, Direction::Ltr)), [1, 0, 1, 0]);
        assert_eq!(sides(axes(WritingMode::VerticalLr, Direction::Rtl)), [3, 2, 3, 2]);
        assert_eq!(sides(axes(WritingMode::SidewaysLr, Direction::Ltr)), [3, 2, 3, 2]);
        let upright = Axes::new(WritingMode::VerticalRl, Direction::Rtl, TextOrientation::Upright);
        assert_eq!(upright.physical_index(LogicalPlace::InlineStart), 0);
    }
}
