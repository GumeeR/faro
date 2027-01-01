//! Lo que se pinta de una caja aparte de su contenido: sombras, fondo y borde.

use std::sync::Arc;

use faro_base::{FillRule, Lu, Path, Point, Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::{Appearance, BackgroundClip, BorderCollapse, Direction, EmptyCells, NoneOr, Resize, Shadow};
use faro_dom::names;
use faro_gfx::BoxShadow;
use faro_layout::{BoxId, BoxKind, LayoutBox, Source};

use super::backgrounds::Backdrop;
use super::borders::Side;
use super::boxes::Frame;
use super::{Painter, Place};
use crate::list::{Draw, Shape};

/// Verdadero si el estilo de una caja no le pide que pinte nada aparte de lo que lleva dentro: ni fondo, ni borde, ni sombras. Casi todas son así.
pub(super) fn is_bare(b: &LayoutBox) -> bool {
    b.border == Sides::default() && !b.style.has_decorations() && matches!(b.style.border_image_source(), NoneOr::None)
}

impl Painter<'_> {
    /// Las sombras, el fondo y el borde de un bloque.
    pub(super) fn decorations(&mut self, id: BoxId, place: &Place) {
        let tree = self.tree;
        let b = &tree[id];
        if b.is_fragmented() || !self.is_visible(id) || id == tree.root() || self.only_text {
            return;
        }
        let style = &*b.style;
        if matches!(
            b.kind,
            BoxKind::TableRow | BoxKind::TableRowGroup | BoxKind::TableColumn | BoxKind::TableColumnGroup
        ) {
            // Su fondo se pinta en las celdas, que pueden salirse de ella y verse cuando ella no se ve.
            self.table_part(id, place);
            return;
        }
        if self.is_box_out_of_sight(style, b.decorated_box().translate(place.at), place)
            && !style.background_clip().contains(&BackgroundClip::Text)
        {
            return;
        }
        if b.can_scroll() {
            // Aunque ahora mismo no se vea nada de lo que lleva dentro, es la que se mueve en este sitio.
            self.inside(id, place);
        }
        if matches!(b.kind, BoxKind::TableCell(_))
            && *style.empty_cells() == EmptyCells::Hide
            && *style.border_collapse() == BorderCollapse::Separate
            && b.children().is_empty()
        {
            return;
        }
        let area = b.decorated_box().translate(place.at);
        if !self.is_in_column(area, place) || (is_bare(b) && !self.has_extras(id)) {
            return;
        }
        let is_collapsed = b.collapsed_border.is_some();
        let mut area = self.stretched(area, place);
        let mut border = b.border;
        // El borde de un `<fieldset>` pasa por el medio de su leyenda, que lo tapa.
        let children = if b.is_fieldset() { b.children() } else { &[] };
        let legend = children.iter().copied().find(|c| tree[*c].is_legend);
        if let Some(legend) = legend {
            let line = b.border.top - b.legend_excess();
            let lowered = ((tree[legend].rect.height - line) / 2).non_negative();
            (area.y, area.height) = (area.y + lowered, area.height - lowered);
            border.top = line;
        }
        let rect = self.snap(area);
        let mut frame = Frame::new(rect, style, border.map(Lu::to_f32), b.padding.map(Lu::to_f32));
        if is_collapsed && matches!(b.kind, BoxKind::Table(_)) {
            frame.radii = crate::list::SQUARE;
        }
        let has_theme = self.is_themed(id);
        self.outer_shadows(style, &frame, place);
        if has_theme {
            self.control_box(id, &frame, place);
        } else if self.canvas != Some(id) {
            let backdrop = Backdrop { origin: frame, area: None };
            if style.background_clip().contains(&BackgroundClip::Text) {
                self.clipped_to_text(
                    place,
                    |painter| painter.background(style, &frame, place, &backdrop),
                    |painter| painter.contents(id, &[(id, *place)]),
                );
            } else {
                self.background(style, &frame, place, &backdrop);
            }
        }
        self.inner_shadows(style, &frame, place);
        if !is_collapsed && !has_theme {
            match legend {
                Some(legend) => {
                    let legend = self.snap(tree[legend].rect.translate(place.at));
                    let gap = Rect { y: rect.y, height: frame.border.top, ..legend };
                    let mut path = Path::rect(rect);
                    path.extend(&Path::rect(gap));
                    let clip = self.cut_clip(place);
                    let clip = self.out.clip(clip, place.space, Shape::Path(Arc::new(path), FillRule::EvenOdd));
                    self.border(style, &frame, &Place { clip, column: None, ..*place });
                }
                None => self.border(style, &frame, place),
            }
        }
        if !has_theme && self.is_native_select(id) {
            self.select_arrow(frame.rect, style, place);
        }
        self.list_arrow(id, place);
        self.column_rules(id, place);
        if *style.resize() != Resize::None && b.is_scroll_container() {
            self.resize_grip(&frame, *style.direction() == Direction::Rtl, place);
        }
    }

    /// Verdadero si una caja puede llevar algo que no pide su estilo: lo que dibuja el navegador en un control, o las rayas entre columnas.
    fn has_extras(&self, id: BoxId) -> bool {
        let b = &self.tree[id];
        let is_input = || matches!(b.source, Source::Element(node) if self.scene.document.is_html(node, &names::INPUT));
        b.columns.is_some()
            || *b.style.resize() != Resize::None
            || *b.style.appearance() != Appearance::None
            || is_input()
    }

    /// El borde de una caja, liso o con imagen.
    pub(super) fn border(&mut self, style: &ComputedStyle, frame: &Frame, place: &Place) {
        if let NoneOr::Value(image) = style.border_image_source()
            && self.border_image(style, image, frame, place)
        {
            return;
        }
        if frame.border != Sides::default() {
            self.border_lines(frame, &Side::all(style, frame.border), place);
        }
    }

    /// Las sombras que caen fuera de la caja. La primera de la lista va encima.
    pub(super) fn outer_shadows(&mut self, style: &ComputedStyle, frame: &Frame, place: &Place) {
        let shadows = style.box_shadow();
        if shadows.is_empty() {
            return;
        }
        let background = style.background_color().to_srgb(*style.color());
        let covered = background.is_opaque()
            && style.background_clip().iter().last().is_none_or(|clip| *clip == BackgroundClip::BorderBox);
        for shadow in shadows.iter().rev().filter(|shadow| !shadow.inset) {
            let shadow = self.box_shadow(style, shadow, covered);
            self.shadow(frame.rect, frame.radii, shadow, place);
        }
    }

    /// Las que caen dentro, entre el fondo y el borde.
    pub(super) fn inner_shadows(&mut self, style: &ComputedStyle, frame: &Frame, place: &Place) {
        let (rect, radii) = frame.padding_box();
        for shadow in style.box_shadow().iter().rev().filter(|shadow| shadow.inset) {
            let shadow = self.box_shadow(style, shadow, false);
            self.shadow(rect, radii, shadow, place);
        }
    }

    fn box_shadow(&self, style: &ComputedStyle, shadow: &Shadow, covered: bool) -> BoxShadow {
        BoxShadow {
            offset: Point::new(shadow.x.0, shadow.y.0),
            sigma: shadow.blur.0 / 2.0,
            spread: shadow.spread.0,
            color: shadow.color.to_srgb(*style.color()),
            inset: shadow.inset,
            covered,
        }
    }

    fn shadow(&mut self, rect: Rect, radii: crate::list::Radii, shadow: BoxShadow, place: &Place) {
        if shadow.color.is_transparent() || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        self.out.add(place.space, self.cut_clip(place), Draw::Shadow(rect, radii, shadow));
    }

    /// Las rayas que separan las columnas.
    fn column_rules(&mut self, id: BoxId, place: &Place) {
        let tree = self.tree;
        let Some(columns) = &tree[id].columns else { return };
        let style = &*tree[id].style;
        let line = Side {
            width: style.column_rule_width().0,
            style: *style.column_rule_style(),
            color: style.column_rule_color().to_srgb(*style.color()),
        };
        for rule in &columns.rules {
            let rect = self.snap(rule.translate(place.at));
            self.straight_line(rect, false, true, line, place);
        }
    }
}
