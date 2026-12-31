//! Bordes compartidos: `border-collapse: collapse` (CSS 2 §17.6.2).
//!
//! Entre dos celdas hay un solo borde, y se lo disputan las celdas, sus filas, sus grupos, sus columnas y la tabla. Aquí se decide quién
//! gana cada tramo. Cada celda se queda con medio borde a cada lado, y la tabla, con medio borde alrededor.

use faro_base::{Lu, Rect, Sides};
use faro_css::values::{BorderStyle, Color};

use super::structure::Structure;
use crate::sizing;
use crate::tree::{BorderStrip, BoxId, LayoutTree};

/// Tramos que se admiten. Una tabla mayor se queda con los bordes de cada celda, sin juntarlos.
const MAX_EDGES: usize = 4_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

/// El borde que va ganando en un tramo, del alto de una fila o del ancho de una columna.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Strip {
    width: Lu,
    style: BorderStyle,
    owner: Option<(BoxId, Side)>,
}

impl Strip {
    const NONE: Strip = Strip { width: Lu::ZERO, style: BorderStyle::None, owner: None };
    /// Por aquí no pasa ningún borde: es el interior de una celda que ocupa varias.
    const BLOCKED: Strip = Strip { width: Lu::ZERO, style: BorderStyle::Hidden, owner: None };

    /// `hidden` gana a todo y no se dibuja; después gana el más ancho y, a igual ancho, el estilo que va más tarde en la lista. Si siguen
    /// empatados se queda el que estaba, de modo que se preguntan por orden: celdas, filas, grupos, columnas y tabla.
    fn offer(&mut self, other: Strip) {
        let rank = |s: &Strip| (s.style == BorderStyle::Hidden, s.width, s.style as u8);
        if rank(&other) > rank(self) {
            *self = other;
        }
    }
}

/// Los bordes ya decididos de una tabla.
pub(super) struct Collapsed {
    rows: usize,
    columns: usize,
    /// Por cada fila, un tramo delante de cada columna y otro al final.
    vertical: Vec<Strip>,
    /// Por cada columna, un tramo encima de cada fila y otro debajo de la última.
    horizontal: Vec<Strip>,
    rtl: bool,
}

impl Collapsed {
    /// Decide los bordes. `None` si la tabla está vacía o es enorme.
    pub fn new(tree: &LayoutTree, table: BoxId, structure: &Structure, rtl: bool) -> Option<Collapsed> {
        let (rows, columns) = (structure.rows.len(), structure.column_count);
        if rows == 0 || columns == 0 || (rows + 1).saturating_mul(columns + 1) > MAX_EDGES {
            return None;
        }
        let mut out = Collapsed {
            rows,
            columns,
            vertical: vec![Strip::NONE; rows * (columns + 1)],
            horizontal: vec![Strip::NONE; (rows + 1) * columns],
            rtl,
        };
        for cell in &structure.cells {
            out.offer(tree, cell.id, (cell.row, cell.row + cell.rows), (cell.column, cell.column + cell.columns));
            out.block_inside(cell.row..cell.row + cell.rows, cell.column..cell.column + cell.columns);
        }
        for (r, row) in structure.rows.iter().enumerate() {
            out.offer(tree, row.id, (r, r + 1), (0, columns));
        }
        for group in structure.groups.iter().filter(|g| !g.rows.is_empty()) {
            out.offer(tree, group.id, (group.rows.start, group.rows.end), (0, columns));
        }
        for wants_group in [false, true] {
            for declared in structure.declared.iter().filter(|d| d.is_group == wants_group) {
                // Las del final en las que no hay celdas no existen, aunque tengan su `<col>`.
                let (start, end) = (declared.columns.start, declared.columns.end.min(columns));
                if start < end {
                    out.offer(tree, declared.id, (0, rows), (start, end));
                }
            }
        }
        out.offer(tree, table, (0, rows), (0, columns));
        Some(out)
    }

    /// Propone los cuatro bordes de una caja que ocupa unas filas y unas columnas.
    fn offer(&mut self, tree: &LayoutTree, id: BoxId, (top, bottom): (usize, usize), (start, end): (usize, usize)) {
        let style = &tree[id].style;
        let widths = sizing::style_border(style);
        let strip = |side: Side| {
            let (width, style) = match side {
                Side::Top => (widths.top, *style.border_top_style()),
                Side::Right => (widths.right, *style.border_right_style()),
                Side::Bottom => (widths.bottom, *style.border_bottom_style()),
                Side::Left => (widths.left, *style.border_left_style()),
            };
            Strip { width, style, owner: Some((id, side)) }
        };
        for column in start..end {
            self.horizontal[top * self.columns + column].offer(strip(Side::Top));
            self.horizontal[bottom * self.columns + column].offer(strip(Side::Bottom));
        }
        let (before, after) = if self.rtl { (Side::Right, Side::Left) } else { (Side::Left, Side::Right) };
        for row in top..bottom {
            self.vertical[row * (self.columns + 1) + start].offer(strip(before));
            self.vertical[row * (self.columns + 1) + end].offer(strip(after));
        }
    }

    fn block_inside(&mut self, rows: std::ops::Range<usize>, columns: std::ops::Range<usize>) {
        for row in rows.clone() {
            for column in columns.clone() {
                if column > columns.start {
                    self.vertical[row * (self.columns + 1) + column] = Strip::BLOCKED;
                }
                if row > rows.start {
                    self.horizontal[row * self.columns + column] = Strip::BLOCKED;
                }
            }
        }
    }

    /// Medio borde a cada lado de una zona: lo que le toca a una celda, o a la tabla entera.
    pub fn half(&self, rows: std::ops::Range<usize>, columns: std::ops::Range<usize>) -> Sides<Lu> {
        let widest_row = |row: usize| columns.clone().map(|c| self.horizontal[row * self.columns + c].width).max();
        let widest_column =
            |column: usize| rows.clone().map(|r| self.vertical[r * (self.columns + 1) + column].width).max();
        let half = |width: Option<Lu>| width.unwrap_or_default() / 2;
        let (start, end) = (half(widest_column(columns.start)), half(widest_column(columns.end)));
        let (left, right) = if self.rtl { (end, start) } else { (start, end) };
        Sides::new(half(widest_row(rows.start)), right, half(widest_row(rows.end)), left)
    }

    /// Lo mismo para toda la tabla.
    pub fn around(&self) -> Sides<Lu> {
        self.half(0..self.rows, 0..self.columns)
    }

    /// Las rayas que hay que dibujar, de la que menos manda a la que más. `xs` e `ys` dicen dónde cae cada línea de la cuadrícula: `xs` se
    /// cuenta desde la izquierda aunque la tabla vaya de derecha a izquierda.
    pub fn strips(&self, tree: &LayoutTree, xs: &[Lu], ys: &[Lu]) -> Vec<BorderStrip> {
        let mut out = Vec::new();
        for row in 0..=self.rows {
            let at = |column: usize| self.horizontal[row * self.columns + column];
            self.runs(
                tree,
                self.columns,
                at,
                |from, to, width| {
                    // Llega hasta el centro de los bordes que cruza. Lo que sobre lo tapan ellos si mandan más.
                    let (start, end) = (xs[from].min(xs[to]), xs[from].max(xs[to]));
                    let (left, right) = if self.rtl { (to, from) } else { (from, to) };
                    let (left, right) = (self.crossing_column(row, left), self.crossing_column(row, right));
                    (
                        Rect::from_edges(start - left, ys[row] - width / 2, end + right, ys[row] - width / 2 + width),
                        true,
                    )
                },
                &mut out,
            );
        }
        for column in 0..=self.columns {
            let at = |row: usize| self.vertical[row * (self.columns + 1) + column];
            self.runs(
                tree,
                self.rows,
                at,
                |from, to, width| {
                    let (top, bottom) = (self.crossing_row(from, column), self.crossing_row(to, column));
                    let left = xs[column] - width / 2;
                    (Rect::from_edges(left, ys[from] - top, left + width, ys[to] + bottom), false)
                },
                &mut out,
            );
        }
        out.sort_by_key(|s| (if s.horizontal { s.rect.height } else { s.rect.width }, s.style as u8));
        out
    }

    /// Mitad del borde vertical más ancho que toca el cruce de una línea horizontal con una vertical.
    fn crossing_column(&self, row: usize, column: usize) -> Lu {
        let at = |row: usize| self.vertical[row * (self.columns + 1) + column].width;
        let above = if row > 0 { at(row - 1) } else { Lu::ZERO };
        above.max(if row < self.rows { at(row) } else { Lu::ZERO }) / 2
    }

    fn crossing_row(&self, row: usize, column: usize) -> Lu {
        let at = |column: usize| self.horizontal[row * self.columns + column].width;
        let before = if column > 0 { at(column - 1) } else { Lu::ZERO };
        before.max(if column < self.columns { at(column) } else { Lu::ZERO }) / 2
    }

    /// Junta los tramos seguidos que se pintan igual, para que una línea de puntos no empiece de nuevo en cada celda.
    fn runs(
        &self,
        tree: &LayoutTree,
        count: usize,
        at: impl Fn(usize) -> Strip,
        rect: impl Fn(usize, usize, Lu) -> (Rect<Lu>, bool),
        out: &mut Vec<BorderStrip>,
    ) {
        let paint = |strip: &Strip| {
            let (id, side) = strip.owner.filter(|_| strip.width > Lu::ZERO && !strip.style.is_none())?;
            Some((id, color(tree, id, side)))
        };
        let mut from = 0;
        while from < count {
            let strip = at(from);
            let mut to = from + 1;
            let Some((owner, color)) = paint(&strip) else {
                from = to;
                continue;
            };
            let same = |next: &Strip| {
                next.width == strip.width
                    && next.style == strip.style
                    && paint(next).is_some_and(|(id, c)| {
                        c == color && (id == owner || tree[id].style.color() == tree[owner].style.color())
                    })
            };
            while to < count && same(&at(to)) {
                to += 1;
            }
            let (rect, horizontal) = rect(from, to, strip.width);
            out.push(BorderStrip { rect, horizontal, style: strip.style, color: color.clone(), owner });
            from = to;
        }
    }
}

fn color(tree: &LayoutTree, id: BoxId, side: Side) -> &Color {
    let style = &tree[id].style;
    match side {
        Side::Top => style.border_top_color(),
        Side::Right => style.border_right_color(),
        Side::Bottom => style.border_bottom_color(),
        Side::Left => style.border_left_color(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(width: i32, style: BorderStyle) -> Strip {
        Strip { width: Lu::px(width), style, owner: None }
    }

    #[test]
    fn gana_el_mas_ancho_luego_el_estilo_y_luego_el_primero() {
        let winner = |list: &[Strip]| {
            let mut won = Strip::NONE;
            list.iter().for_each(|s| won.offer(*s));
            won
        };
        let (solid, double, dotted) = (BorderStyle::Solid, BorderStyle::Double, BorderStyle::Dotted);
        assert_eq!(winner(&[strip(1, solid), strip(3, dotted)]), strip(3, dotted));
        assert_eq!(winner(&[strip(3, solid), strip(3, double), strip(3, dotted)]), strip(3, double));
        assert_eq!(winner(&[strip(9, solid), strip(0, BorderStyle::Hidden)]).width, Lu::ZERO, "hidden lo borra");
        assert_eq!(winner(&[strip(2, solid), strip(0, BorderStyle::None)]), strip(2, solid));
    }

    #[test]
    fn el_interior_de_una_celda_ancha_no_admite_bordes() {
        let mut table = Collapsed {
            rows: 1,
            columns: 2,
            vertical: vec![Strip::NONE; 3],
            horizontal: vec![Strip::NONE; 4],
            rtl: false,
        };
        table.block_inside(0..1, 0..2);
        table.vertical[1].offer(strip(5, BorderStyle::Solid));
        table.vertical[2].offer(strip(6, BorderStyle::Solid));
        table.horizontal[1].offer(strip(4, BorderStyle::Solid));
        assert_eq!(table.vertical[1].width, Lu::ZERO);
        let half = table.around();
        assert_eq!((half.left, half.right, half.top, half.bottom), (Lu::ZERO, Lu::px(3), Lu::px(2), Lu::ZERO));
    }
}
