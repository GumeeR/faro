//! Maquetación: de un documento con estilos a cajas con posición.
//!
//! [`layout`] construye el árbol de cajas, elige el algoritmo de cada una y devuelve un [`LayoutTree`] con la geometría de todo, incluido
//! cada tramo de texto con sus glifos. [`StackingTree`] dice qué va encima de qué.
//!
//! # Cómo está hecha
//!
//! - `build` decide qué cajas hay: anónimas, viñetas, contenido generado, controles de formulario.
//! - `engine` reparte el trabajo y recuerda las medidas de prueba. `sizing` pasa las propiedades de tamaño a píxeles.
//! - Un módulo por algoritmo: `block` (y `floats`), `inline`, `flex`, `grid`, `table`, `columns`, `absolute` y `replaced`.
//! - `anchored` coloca al final las cajas que van al lado de otra (`anchor()`, `position-area`), y prueba sus alternativas si no caben.
//! - `again` vuelve a colocar solo lo que ha cambiado, y `graft` cambia unas cajas por otras sin tocar las demás.
//! - `overflow` mide lo que se sale cuando todo está colocado, y `query` contesta a JavaScript y al ratón.
//!
//! # Lo que no hace
//!
//! - **Escritura vertical.** `writing-mode` se lee, pero todo se maqueta en horizontal.
//! - **Páginas.** Los saltos de página no existen; los de columna, sí.

mod absolute;
mod again;
mod align;
mod anchored;
mod block;
mod build;
mod columns;
mod engine;
mod fieldset;
mod flex;
mod floats;
mod fonts;
mod graft;
mod grid;
mod inline;
mod input;
mod offsets;
mod outline;
mod overflow;
mod places;
mod query;
mod quirks;
mod replaced;
mod scroll;
mod sizing;
mod stacking;
mod sticky;
mod table;
mod tree;
mod trim;

use faro_base::{Lu, Size};
use faro_dom::Document;
use faro_font::FontContext;

pub use again::{Changes, layout_anchored, layout_changes};
pub use anchored::{Anchored, Pull, Recall};
pub use build::{list_rows, overflow_source};
pub use fonts::{font_request, unit_metrics};
pub use grid::TrackList;
pub use inline::TextMemory;
pub use input::{ContentSource, DatePart, NaturalSize, StyleSource};
pub use offsets::TextOffsets;
pub use query::{Hit, Ride, Sight, TextPosition};
pub use scroll::{ScrollOffsets, on_pixel};
pub use stacking::{
    Broods, Layer, LayerId, Phases, Span, StackingTree, creates_stacking_context, paint_order_children,
};
pub use sticky::Peg;
pub use tree::{
    BorderStrip, BoxId, BoxKind, CellSpan, ColumnSlice, Columns, DatePiece, GlyphRun, InlineFragment, LayoutBox,
    LayoutTree, Line, LineItem, MarkerShape, Pseudo, Replaced, ReplacedKind, Restyled, Source, Sticky, TableData,
    TextData, TextFragment, TextRole,
};

/// Maqueta un documento en una ventana de `viewport` píxeles de CSS.
pub fn layout(
    document: &Document,
    styles: &dyn StyleSource,
    content: &dyn ContentSource,
    fonts: &FontContext,
    viewport: Size<Lu>,
) -> LayoutTree {
    layout_again(document, styles, content, fonts, viewport, &mut TextMemory::new())
}

/// Lo mismo, aprovechando el texto que ya se compuso la vez anterior. Da igual que `memory` sea de otro documento: solo se usa lo que sale idéntico.
pub fn layout_again(
    document: &Document,
    styles: &dyn StyleSource,
    content: &dyn ContentSource,
    fonts: &FontContext,
    viewport: Size<Lu>,
    memory: &mut TextMemory,
) -> LayoutTree {
    let tree = build::build(document, styles, content, fonts, viewport);
    let around = anchored::Around { document, styles, content };
    engine::Engine::new(tree, document, fonts, memory).run(around)
}
