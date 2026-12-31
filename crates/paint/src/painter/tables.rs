//! Lo que tienen de especial las tablas: las filas y las columnas se pintan celda a celda, y los bordes compartidos van aparte.

use faro_base::{Lu, Point, Rect};
use faro_css::values::{BorderStyle, NoneOr};
use faro_layout::{BoxId, BoxKind};

use super::backgrounds::Backdrop;
use super::borders::Side;
use super::boxes::Frame;
use super::{Painter, Place};

impl Painter<'_> {
    /// El fondo de una fila, de un grupo de filas o de una columna. Va detrás de sus celdas y solo donde hay alguna: entre una y otra se ve la
    /// tabla. La imagen se coloca respecto a la fila entera (CSS Tables 3 §3.7).
    pub(super) fn table_part(&mut self, id: BoxId, place: &Place) {
        let tree = self.tree;
        let b = &tree[id];
        let style = &*b.style;
        let own = b.border_box().translate(place.at);
        let frame = Frame::new(self.snap(own), style, Default::default(), Default::default());
        let has_shadow = !style.box_shadow().is_empty();
        if has_shadow {
            self.outer_shadows(style, &frame, place);
        }
        let has_images = style.background_image().iter().any(|image| !matches!(image, NoneOr::None));
        if has_images || !style.background_color().to_srgb(*style.color()).is_transparent() {
            for cell in self.cells_of(id) {
                let area = cell.translate(place.at);
                if self.is_in_column(area, place) && !self.is_box_out_of_sight(style, area, place) {
                    let area = self.snap(self.stretched(area, place));
                    self.background(style, &frame, place, &Backdrop { origin: frame, area: Some(area) });
                }
            }
        }
        if has_shadow {
            self.inner_shadows(style, &frame, place);
        }
    }

    /// Lo que ocupan las celdas de una parte de una tabla, en las coordenadas de esa parte.
    fn cells_of(&self, id: BoxId) -> Vec<Rect<Lu>> {
        let tree = self.tree;
        let cells_in = |row: BoxId, at: Point<Lu>| {
            let cells = tree[row].children().iter().filter(|c| matches!(tree[**c].kind, BoxKind::TableCell(_)));
            cells.map(move |cell| tree[*cell].rect.translate(at)).collect::<Vec<_>>()
        };
        let rows_in = |group: BoxId, at: Point<Lu>| {
            let rows = tree[group].children().iter().filter(|r| matches!(tree[**r].kind, BoxKind::TableRow));
            rows.flat_map(move |row| cells_in(*row, at + tree[*row].rect.origin())).collect::<Vec<_>>()
        };
        match tree[id].kind {
            BoxKind::TableRow => cells_in(id, Point::default()),
            BoxKind::TableRowGroup => rows_in(id, Point::default()),
            _ => {
                let Some(table) = tree.ancestors(id).find(|a| matches!(tree[*a].kind, BoxKind::Table(_))) else {
                    return Vec::new();
                };
                let own = tree[id].rect.translate(tree.position_in(id, table) - tree[id].rect.origin());
                let is_rtl = tree[table].style.direction().as_str() == "rtl";
                let groups = tree[table].children().iter().filter(|g| matches!(tree[**g].kind, BoxKind::TableRowGroup));
                groups
                    .flat_map(|group| rows_in(*group, tree[*group].rect.origin()))
                    // Una celda es de la columna en la que empieza, aunque ocupe varias.
                    .filter(|cell| {
                        let edge = if is_rtl { cell.right() - Lu::EPSILON } else { cell.x };
                        own.x <= edge && edge < own.right()
                    })
                    .map(|cell| cell.translate(-own.origin()))
                    .collect()
            }
        }
    }

    /// Los bordes de una tabla con `border-collapse: collapse`.
    pub(super) fn collapsed_borders(&mut self, id: BoxId, place: &Place) {
        let tree = self.tree;
        let BoxKind::Table(table) = &tree[id].kind else { return };
        if self.only_text || !self.is_visible(id) {
            return;
        }
        for strip in &table.collapsed {
            let area = strip.rect.translate(place.at);
            if !self.is_in_column(area, place) {
                continue;
            }
            let style = match strip.style {
                // Compartido, un borde hundido se ve como una arista y uno saliente, como un surco (CSS 2 §17.6.3).
                BorderStyle::Inset => BorderStyle::Ridge,
                BorderStyle::Outset => BorderStyle::Groove,
                other => other,
            };
            let color = strip.color.to_srgb(*self.style(strip.owner).color());
            let rect = self.snap(area);
            self.straight_line(rect, strip.horizontal, true, Side { width: 0.0, style, color }, place);
        }
    }
}
