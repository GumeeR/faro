//! La cuadrícula de una tabla: qué filas y columnas hay y qué ocupa cada celda (HTML §4.9.12, «Forming a table»).

use std::ops::Range;

use faro_base::Lu;
use faro_css::values::{CaptionSide, Display, DisplayInternal, Visibility};
use faro_dom::{Document, NodeId, names};

use super::declared_width;
use super::widths::Wanted;
use crate::tree::{BoxId, BoxKind, LayoutTree, Source};

/// Columnas que se admiten. Con `colspan=1000` en cada celda, una página pequeña podría pedir millones.
const MAX_COLUMNS: usize = 10_000;

/// Una tabla vista como una cuadrícula.
#[derive(Default)]
pub(super) struct Structure {
    pub top_captions: Vec<BoxId>,
    pub bottom_captions: Vec<BoxId>,
    /// Grupos en el orden en que se ven: la cabecera, los cuerpos y el pie.
    pub groups: Vec<Group>,
    pub rows: Vec<Row>,
    /// Celdas, por filas.
    pub cells: Vec<Cell>,
    /// Los `<col>` y los `<colgroup>`, con las columnas a las que se refieren.
    pub declared: Vec<Declared>,
    pub column_count: usize,
}

pub(super) struct Group {
    pub id: BoxId,
    /// Sus filas. Puede que ninguna, y entonces no lleva separación.
    pub rows: Range<usize>,
    pub is_body: bool,
}

pub(super) struct Row {
    pub id: BoxId,
    /// `visibility: collapse`: la fila desaparece, pero sus celdas siguen contando para el ancho de las columnas.
    pub is_collapsed: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Cell {
    pub id: BoxId,
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
    /// Se escribió para abarcar varias columnas, aunque la tabla no las tenga.
    pub is_wide: bool,
}

pub(super) struct Declared {
    pub id: BoxId,
    /// Puede que la tabla no llegue a tener tantas.
    pub columns: Range<usize>,
    pub is_group: bool,
    /// Lo que piden sus columnas. `None` si no dice nada, o si es un grupo con columnas dentro.
    pub wanted: Option<Wanted>,
    pub is_collapsed: bool,
}

/// Columnas o filas que dice abarcar un `span`.
fn span(document: &Document, tree: &LayoutTree, id: BoxId) -> usize {
    let Source::Element(node) = tree[id].source else { return 1 };
    attribute(document, node).clamp(1, 1000)
}

fn attribute(document: &Document, node: NodeId) -> usize {
    let text = document.attr(node, &names::SPAN).unwrap_or("").trim_ascii_start();
    let digits = &text[..text.bytes().take_while(u8::is_ascii_digit).count()];
    match digits.parse() {
        Ok(n) => n,
        Err(_) if digits.is_empty() => 1,
        Err(_) => usize::MAX,
    }
}

impl Structure {
    /// `is_fixed` dice que el reparto es fijo: entonces cuentan todas las columnas, y si no, solo las que sirven para algo.
    pub fn new(tree: &LayoutTree, document: &Document, table: BoxId, is_fixed: bool) -> Structure {
        let mut out = Structure::default();
        let wanted = |id: BoxId| declared_width(&tree[id].style);
        let mut next = 0;
        let is_collapsed = |id: BoxId| *tree[id].style.visibility() == Visibility::Collapse;
        let mut groups = Vec::new();
        for child in tree[table].children().iter().copied() {
            let b = &tree[child];
            match b.kind {
                _ if b.is_out_of_flow() => {}
                BoxKind::TableCaption if *b.style.caption_side() == CaptionSide::Bottom => {
                    out.bottom_captions.push(child)
                }
                BoxKind::TableCaption => out.top_captions.push(child),
                BoxKind::TableColumn => {
                    out.declare(
                        &mut next,
                        child,
                        span(document, tree, child),
                        false,
                        wanted(child),
                        is_collapsed(child),
                    );
                }
                BoxKind::TableColumnGroup => {
                    let columns =
                        b.children().iter().copied().filter(|c| matches!(tree[*c].kind, BoxKind::TableColumn));
                    let columns: Vec<BoxId> = columns.collect();
                    let first = next;
                    if columns.is_empty() {
                        let span = span(document, tree, child);
                        out.declare(&mut next, child, span, true, wanted(child), is_collapsed(child));
                        continue;
                    }
                    let at = out.declared.len();
                    // Las columnas sin ancho toman el del grupo, si está en píxeles.
                    let common = wanted(child).filter(|w| w.fixed && w.percent.is_none());
                    for column in columns {
                        let is_collapsed = is_collapsed(child) || is_collapsed(column);
                        let span = span(document, tree, column);
                        out.declare(&mut next, column, span, false, wanted(column).or(common), is_collapsed);
                    }
                    // El grupo va delante de sus columnas: se pinta por debajo.
                    out.declared.insert(
                        at,
                        Declared { id: child, columns: first..next, is_group: true, wanted: None, is_collapsed: false },
                    );
                }
                BoxKind::TableRowGroup => groups.push(child),
                _ => {}
            }
        }

        // La primera cabecera se ve arriba del todo y el primer pie, abajo, estén donde estén. Los demás son un cuerpo más.
        let first = |kind| groups.iter().position(|g| *tree[*g].style.display() == Display::Internal(kind));
        let head = first(DisplayInternal::TableHeaderGroup);
        let foot = first(DisplayInternal::TableFooterGroup);
        let bodies = (0..groups.len()).filter(|i| Some(*i) != head && Some(*i) != foot);
        let order: Vec<usize> = head.into_iter().chain(bodies).chain(foot).collect();
        for i in order {
            out.add_group(tree, document, groups[i], Some(i) != head && Some(i) != foot);
        }
        out.count_columns(is_fixed);
        out
    }

    fn declare(
        &mut self,
        next: &mut usize,
        id: BoxId,
        span: usize,
        is_group: bool,
        wanted: Option<Wanted>,
        is_collapsed: bool,
    ) {
        let start = *next;
        *next = (start + span).min(MAX_COLUMNS);
        self.declared.push(Declared { id, columns: start..*next, is_group, wanted, is_collapsed });
    }

    /// Las columnas del final en las que no empieza ninguna celda y a las que nadie da un ancho no existen, y las celdas que llegarían hasta
    /// ellas se quedan en la última.
    fn count_columns(&mut self, is_fixed: bool) {
        let used = self.cells.iter().map(|c| c.column + if is_fixed { c.columns } else { 1 });
        let has_width = |w: &Wanted| w.max > Lu::ZERO || w.percent.is_some();
        let sized = self.declared.iter().filter(|d| is_fixed || d.wanted.as_ref().is_some_and(has_width));
        self.column_count = used.chain(sized.map(|d| d.columns.end)).max().unwrap_or(0);
        for cell in &mut self.cells {
            cell.columns = cell.columns.min(self.column_count - cell.column);
        }
    }

    fn add_group(&mut self, tree: &LayoutTree, document: &Document, id: BoxId, is_body: bool) {
        let first = self.rows.len();
        let in_flow = |id: BoxId| tree[id].children().iter().copied().filter(|c| !tree[*c].is_out_of_flow());
        let rows: Vec<BoxId> = in_flow(id).filter(|r| matches!(tree[*r].kind, BoxKind::TableRow)).collect();
        let last = first + rows.len();
        // Primera fila en la que cada columna vuelve a estar libre.
        let mut free_at: Vec<usize> = Vec::new();
        for (r, row) in (first..).zip(rows) {
            let is_collapsed = *tree[row].style.visibility() == Visibility::Collapse;
            self.rows.push(Row { id: row, is_collapsed });
            let mut column = 0;
            for cell in in_flow(row) {
                if !matches!(tree[cell].kind, BoxKind::TableCell(_)) {
                    continue;
                }
                // Lo que lleva apuntado la caja ya está recortado si no es la primera vez que se mira la tabla.
                let span = crate::build::cell_span(document, tree[cell].source);
                while free_at.get(column).is_some_and(|free| *free > r) {
                    column += 1;
                }
                // Lo que no cabe se amontona en la última columna.
                column = column.min(MAX_COLUMNS - 1);
                let columns = (span.columns as usize).min(MAX_COLUMNS - column);
                // Una celda no se sale de su grupo de filas.
                let rows = (span.rows as usize).min(last - r);
                self.cells.push(Cell { id: cell, row: r, column, rows, columns, is_wide: columns > 1 });
                if free_at.len() < column + columns {
                    free_at.resize(column + columns, 0);
                }
                for free in &mut free_at[column..column + columns] {
                    *free = (*free).max(r + rows);
                }
                column += columns;
            }
        }
        self.groups.push(Group { id, rows: first..last, is_body });
    }
}
