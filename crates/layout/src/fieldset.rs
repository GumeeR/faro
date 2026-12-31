//! La leyenda de un `<fieldset>` (HTML §15.3.13): va sobre el borde de arriba, y si es más alta que él, el contenido baja lo que falte.

use faro_base::{Lu, Point};
use faro_css::values::{AutoOr, Direction};

use crate::engine::{Engine, MinMax, Space};
use crate::inline::align_shift;
use crate::sizing;
use crate::tree::{BoxId, LayoutTree};

fn legend_of(tree: &LayoutTree, id: BoxId) -> Option<BoxId> {
    tree[id].children().iter().copied().find(|c| tree[*c].is_legend)
}

/// Coloca la leyenda y apunta cuánto ensancha el borde. Hay que hacerlo antes de decidir las medidas del `<fieldset>`.
pub(crate) fn place_legend(engine: &mut Engine<'_>, id: BoxId, space: &Space) {
    engine.tree[id].legend_excess = Lu::ZERO;
    let Some(legend) = legend_of(&engine.tree, id) else { return };
    let frame = sizing::frame(engine, id, space);
    let size = engine.layout(legend, Space::new(frame.width, frame.percent()).shrinking()).size;

    // El margen de arriba no cuenta: siempre está centrada en el borde, o arriba del todo si no cabe.
    let border = frame.edges.border.top;
    let y = ((border - size.height) / 2).non_negative();
    let b = &engine.tree[legend];
    let excess = (y + size.height + b.margin.bottom - border).non_negative();

    // A los lados se coloca según su `text-align`, salvo que sus márgenes sean automáticos.
    let style = b.style.clone();
    let free = (frame.width - size.width - b.margin.horizontal()).non_negative();
    let rtl = *engine.tree[id].style.direction() == Direction::Rtl;
    let shift = match (*style.margin_left() == AutoOr::Auto, *style.margin_right() == AutoOr::Auto) {
        (true, true) => free / 2,
        (true, false) => free,
        (false, true) => Lu::ZERO,
        (false, false) => align_shift(*style.text_align(), rtl, free),
    };
    let x = frame.content_origin().x + b.margin.left + shift;
    engine.place(legend, Point::new(x, y), frame.percent());
    engine.tree[id].legend_excess = excess;
}

/// Los anchos del contenido de una caja, contando con que quepa su leyenda.
pub(crate) fn with_legend(engine: &mut Engine<'_>, id: BoxId, content: MinMax) -> MinMax {
    let legend = if engine.tree[id].is_fieldset { legend_of(&engine.tree, id) } else { None };
    let Some(legend) = legend else { return content };
    let own = engine.contribution(legend, None, None);
    MinMax { min: content.min.max(own.min), max: content.max.max(own.max) }
}
