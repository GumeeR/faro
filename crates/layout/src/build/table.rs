//! Lo que falta alrededor de las partes de una tabla (CSS Tables 3 §3.3, CSS 2 §17.2.1).

use std::sync::Arc;

use faro_css::ComputedStyle;
use faro_dom::{Document, NodeId, names};

use super::{Builder, Proto};
use crate::tree::{BoxKind, CellSpan, Source};

/// Límites de `rowspan` y `colspan` de HTML.
const MAX_ROWS: u32 = 65534;
const MAX_COLUMNS: u32 = 1000;

/// Filas y columnas que dicen ocupar los atributos de una celda. La posición la pone después la maquetación.
pub(super) fn spans(document: &Document, cell: NodeId) -> CellSpan {
    let read = |name, zero: u32, max: u32| {
        let text = document.attr(cell, name).unwrap_or("").trim_ascii_start();
        let digits = &text[..text.bytes().take_while(u8::is_ascii_digit).count()];
        match digits.parse::<u32>() {
            Ok(0) => zero,
            Ok(n) => n.min(max),
            // No es un número, o es uno que no cabe.
            Err(_) if digits.is_empty() => 1,
            Err(_) => max,
        }
    };
    // `rowspan=0` significa «hasta el final del grupo»: se guarda el máximo, que se recorta al colocarla.
    CellSpan {
        row: 0,
        column: 0,
        rows: read(&names::ROWSPAN, MAX_ROWS, MAX_ROWS),
        columns: read(&names::COLSPAN, 1, MAX_COLUMNS),
    }
}

/// Es una parte de una tabla, que no puede estar en cualquier sitio.
fn is_part(proto: &Proto) -> bool {
    matches!(
        proto.b.kind,
        BoxKind::TableCaption
            | BoxKind::TableColumnGroup
            | BoxKind::TableColumn
            | BoxKind::TableRowGroup
            | BoxKind::TableRow
            | BoxKind::TableCell(_)
    )
}

fn anonymous(kind: BoxKind, style: &Arc<ComputedStyle>) -> Proto {
    Proto::new(Source::Anonymous, kind, Arc::new(ComputedStyle::inheriting(style)))
}

impl Builder<'_> {
    /// Mete en una tabla anónima las partes sueltas que haya entre los hijos de una caja que no es de tabla.
    pub(super) fn wrap_strays(&mut self, children: Vec<Proto>, style: &Arc<ComputedStyle>, inline: bool) -> Vec<Proto> {
        if !children.iter().any(is_part) {
            return children;
        }
        let mut out: Vec<Proto> = Vec::new();
        let mut run: Vec<Proto> = Vec::new();
        let close = |builder: &mut Self, run: &mut Vec<Proto>, out: &mut Vec<Proto>| {
            if run.is_empty() {
                return;
            }
            // Los espacios del final no son de la tabla.
            let mut after = Vec::new();
            while run.last().is_some_and(|last| !is_part(last)) {
                after.extend(run.pop());
            }
            let mut table = anonymous(BoxKind::Table(Box::default()), style);
            table.b.shrinks = true;
            table.b.inline_level = inline;
            let inner = table.b.style.clone();
            table.children = builder.table_children(std::mem::take(run), &inner);
            out.push(table);
            out.extend(after.into_iter().rev());
        };
        for child in children {
            if is_part(&child) || (!run.is_empty() && (child.is_blank() || child.b.is_out_of_flow())) {
                run.push(child);
            } else {
                close(self, &mut run, &mut out);
                out.push(child);
            }
        }
        close(self, &mut run, &mut out);
        out
    }

    /// Hijos de una tabla: títulos, columnas y grupos de filas.
    pub(super) fn table_children(&mut self, children: Vec<Proto>, style: &Arc<ComputedStyle>) -> Vec<Proto> {
        // Las filas sueltas comparten grupo, y lo que no es nada de una tabla va en una fila.
        let children = self.wrap_runs(children, style, BoxKind::TableRowGroup, |c| {
            matches!(
                c.b.kind,
                BoxKind::TableCaption | BoxKind::TableColumnGroup | BoxKind::TableColumn | BoxKind::TableRowGroup
            )
        });
        // Una columna fuera de un grupo tiene el suyo propio, sin caja: no cambia nada, así que se deja donde está.
        children
    }

    /// Hijos de un grupo: filas.
    pub(super) fn row_group_children(&mut self, children: Vec<Proto>, style: &Arc<ComputedStyle>) -> Vec<Proto> {
        self.wrap_runs(children, style, BoxKind::TableRow, |c| matches!(c.b.kind, BoxKind::TableRow))
    }

    /// Hijos de una fila: celdas.
    pub(super) fn row_children(&mut self, children: Vec<Proto>, style: &Arc<ComputedStyle>) -> Vec<Proto> {
        let cell = BoxKind::TableCell(CellSpan { row: 0, column: 0, rows: 1, columns: 1 });
        self.wrap_runs(children, style, cell, |c| matches!(c.b.kind, BoxKind::TableCell(_)))
    }

    /// Junta lo que `fits` no admite en cajas anónimas de clase `wrapper`, que a su vez completan lo que les falte. Los espacios se tiran.
    fn wrap_runs(
        &mut self,
        children: Vec<Proto>,
        style: &Arc<ComputedStyle>,
        wrapper: BoxKind,
        fits: impl Fn(&Proto) -> bool,
    ) -> Vec<Proto> {
        let mut out: Vec<Proto> = Vec::new();
        let mut run: Vec<Proto> = Vec::new();
        let close = |builder: &mut Self, run: &mut Vec<Proto>, out: &mut Vec<Proto>| {
            if run.iter().all(|c| c.is_blank() || c.b.is_out_of_flow()) {
                out.extend(run.drain(..).filter(|c| c.b.is_out_of_flow()));
                return;
            }
            let mut proto = anonymous(wrapper.clone(), style);
            let inner = proto.b.style.clone();
            let run = std::mem::take(run);
            proto.children = match wrapper {
                BoxKind::TableRowGroup => builder.row_group_children(run, &inner),
                BoxKind::TableRow => builder.row_children(run, &inner),
                _ => builder.flow(run, &inner),
            };
            out.push(proto);
        };
        for child in children {
            if fits(&child) {
                close(self, &mut run, &mut out);
                out.push(child);
            } else {
                run.push(child);
            }
        }
        close(self, &mut run, &mut out);
        out
    }
}
