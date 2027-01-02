//! Recortar lo que sobra encima de la primera línea de una caja y debajo de la última (CSS Inline 3 §5, `text-box-trim`).
//!
//! Lo pide una caja y lo hace el bloque en el que está la línea, que puede estar varios niveles más adentro: cada contenedor se lo pasa a su primer hijo y
//! al último, mientras no haya un borde ni un relleno entre medias. Queda apuntado en la caja, para poder volver a hacerla sin mirar lo que la rodea.

use std::ops::Range;

use faro_base::Lu;
use faro_css::ComputedStyle;
use faro_css::values::{AutoOr, TextBoxEdge, TextBoxTrim, TextEdgeOver, TextEdgeUnder};

use crate::columns;
use crate::engine::Frame;
use crate::fonts::TextStyle;
use crate::tree::{BoxKind, LayoutBox, LayoutTree};

/// Por qué lados se recorta una caja.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Trim {
    pub start: bool,
    pub end: bool,
}

impl Trim {
    const NONE: Trim = Trim { start: false, end: false };

    /// Lo que pide el estilo de una caja para ella.
    pub fn of_style(style: &ComputedStyle) -> Trim {
        match style.text_box_trim() {
            TextBoxTrim::None => Trim::NONE,
            TextBoxTrim::TrimStart => Trim { start: true, end: false },
            TextBoxTrim::TrimEnd => Trim { start: false, end: true },
            TextBoxTrim::TrimBoth => Trim { start: true, end: true },
        }
    }

    /// Lo que se recorta del contenido de una caja: lo que pide ella y lo que le pide quien la contiene.
    pub fn of(b: &LayoutBox, frame: &Frame) -> Trim {
        let own = Trim::of_style(&b.style);
        if own == Trim::NONE && b.trimmed == Trim::NONE {
            return Trim::NONE;
        }
        // Cada columna tiene su primera línea y su última, y recortar solo las de los extremos las descuadraría.
        if b.field.is_some() || b.is_fieldset || columns::is_multicol(b) {
            return Trim::NONE;
        }
        let insets = frame.insets();
        Trim {
            start: own.start || b.trimmed.start && insets.top == Lu::ZERO,
            end: own.end || b.trimmed.end && insets.bottom == Lu::ZERO,
        }
    }

    /// El primero y el último de los hijos a los que les toca, si se recorta algo.
    pub fn ends(self, tree: &LayoutTree, b: &LayoutBox, run: &Range<usize>) -> (Option<usize>, Option<usize>) {
        if self == Trim::NONE {
            return (None, None);
        }
        let is_in_flow = |i: &usize| {
            let child = &tree[b.children()[*i]];
            !child.is_out_of_flow() && child.float.is_none() && !child.is_apart()
        };
        let first = run.clone().find(is_in_flow).filter(|_| self.start);
        (first, run.clone().rfind(is_in_flow).filter(|_| self.end))
    }

    /// Lo que le toca al hijo `i`. Las tablas, las rejillas y las cajas flexibles no lo pasan a lo que llevan dentro.
    pub fn for_child(b: &LayoutBox, i: usize, (first, last): (Option<usize>, Option<usize>)) -> Trim {
        if !matches!(b.kind, BoxKind::Block) {
            return Trim::NONE;
        }
        Trim { start: first == Some(i), end: last == Some(i) }
    }
}

/// Hasta dónde llega el texto de un estilo por encima y por debajo de su línea base.
pub(crate) fn edges(style: &ComputedStyle, text: &TextStyle) -> (Lu, Lu) {
    let AutoOr::Value(TextBoxEdge { over, under }) = *style.text_box_edge() else { return (text.ascent, text.descent) };
    let over = match over {
        TextEdgeOver::Text => text.ascent,
        TextEdgeOver::Cap => Lu::from_f32_round(text.font.metrics().cap_height),
        TextEdgeOver::Ex => Lu::from_f32_round(text.font.metrics().x_height),
    };
    (over, if under == TextEdgeUnder::Text { text.descent } else { Lu::ZERO })
}
