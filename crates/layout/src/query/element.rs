//! Las medidas enteras de los elementos: `offsetTop`, `clientWidth`, `scrollHeight`… (CSSOM View §6 y §7).

use faro_base::{Lu, Point, Rect, Size};
use faro_css::values::PositionScheme;
use faro_dom::{Document, NodeId, names};

use super::Until;
use crate::scroll::ScrollOffsets;
use crate::stacking::creates_stacking_context;
use crate::tree::{BoxId, BoxKind, LayoutTree};

impl LayoutTree {
    /// `offsetParent`: desde quién se miden [`offset_rect`](Self::offset_rect).
    pub fn offset_parent(&self, document: &Document, node: NodeId) -> Option<NodeId> {
        let id = self.box_of(node)?;
        if document.document_element(document.root()) == Some(node)
            || document.is_html(node, &names::BODY)
            || self.is_fixed_to_viewport(id)
        {
            return None;
        }
        let is_static = !self[id].is_positioned();
        let is_fixed = self[id].position() == PositionScheme::Fixed;
        let zoom = self[id].style.effective_zoom();
        // Se sube por el documento y no por las cajas: un bloque que parte una caja en línea ya no está dentro de ella.
        std::iter::successors(document.flat_parent(node), |n| document.flat_parent(*n)).find(|owner| {
            let Some(b) = self.box_of(*owner).map(|b| &self[b]) else { return false };
            let is_table = [names::TABLE, names::TD, names::TH].iter().any(|name| document.is_html(*owner, name));
            let contains = if is_fixed { b.contains_fixed() } else { b.contains_absolute() };
            // Donde cambia `zoom` se para también.
            contains
                || document.is_html(*owner, &names::BODY)
                || (is_static && is_table)
                || b.style.effective_zoom() != zoom
        })
    }

    /// Cuánto agranda `zoom` a la caja de un elemento: 1 si no tiene.
    pub fn zoom_of(&self, node: NodeId) -> f32 {
        self.box_of(node).map_or(1.0, |id| self[id].style.effective_zoom())
    }

    /// `offsetLeft`, `offsetTop`, `offsetWidth` y `offsetHeight`, al tamaño natural del elemento. No cuentan las transformaciones ni los
    /// desplazamientos.
    pub fn offset_rect(&self, document: &Document, node: NodeId, scroll: &ScrollOffsets) -> Rect<i32> {
        natural(self.zoomed_offset_rect(document, node, scroll), self.zoom_of(node))
    }

    /// Lo mismo, con lo que agranda `zoom`: de aquí salen `x` e `y` de una imagen.
    pub fn zoomed_offset_rect(&self, document: &Document, node: NodeId, scroll: &ScrollOffsets) -> Rect {
        let Some(own) =
            self.box_of(node).filter(|id| !matches!(self[*id].kind, BoxKind::LineBreak | BoxKind::WordBreak))
        else {
            return Rect::default();
        };
        let parent = self.offset_parent(document, node);
        // Con un `<body>` corriente se mide desde `<html>`.
        let from = parent.and_then(|p| self.box_of(p));
        let is_plain_body =
            parent.is_some_and(|p| document.is_html(p, &names::BODY)) && from.is_some_and(|b| !self[b].is_positioned());
        let origin = match from {
            Some(b) if self[b].is_fragmented() => self.whole_container(b).unwrap_or(self.root()),
            Some(b) if is_plain_body => self.container(b).unwrap_or(self.root()),
            Some(b) => b,
            None => self.root(),
        };
        let rects: Vec<Rect> = self
            .pieces(node, scroll)
            .into_iter()
            .flat_map(|(id, r)| self.raise(id, r, Until::Ancestor(origin, scroll)))
            .collect();
        // De una caja en línea que no pinta nada suyo no cuenta el espacio que se ha quedado al final de la línea anterior.
        let has_width = self.is_bare(own) && rects.iter().any(|r| r.width != 0.0);
        let Some(first) = rects.iter().find(|r| !has_width || r.width != 0.0) else { return Rect::default() };
        // Los que no miden nada en ninguna de las dos direcciones no cuentan.
        let sized = rects.iter().copied().filter(|r| r.width != 0.0 || (r.height != 0.0 && !has_width));
        let all = sized.reduce(|a, b| {
            Rect::from_edges(a.x.min(b.x), a.y.min(b.y), a.right().max(b.right()), a.bottom().max(b.bottom()))
        });
        let mut at = first.origin();
        if document.is_html(node, &names::BODY)
            || self[own].is_topmost() && parent.is_none() && document.parent_element(node).is_none()
        {
            at = Point::default();
        } else if let Some(b) = from {
            let edge = if self[b].is_fragmented() {
                let first =
                    self.fragments(b).into_iter().next().unwrap_or_default().translate(self.stuck_offset(b, scroll));
                self.container(b)
                    .and_then(|lines| {
                        self.raise(lines, vec![first], Until::Ancestor(origin, scroll)).first().map(Rect::origin)
                    })
                    .unwrap_or_default()
            } else {
                Point::new(self[b].border.left, self[b].border.top).to_f32()
            };
            at = at - edge;
        }
        Rect::from_parts(at, all.unwrap_or_default().size())
    }

    /// `clientLeft`, `clientTop`, `clientWidth` y `clientHeight`: la caja de relleno. En el elemento que hace de página, la ventana.
    pub fn client_area(&self, document: &Document, node: NodeId) -> Rect<i32> {
        let Some(id) = self.box_of(node).filter(|id| !self[*id].is_fragmented()) else { return Rect::default() };
        let view = self[self.root()].rect;
        if is_page(document, node) {
            return Rect::new(0, 0, view.width.round(), view.height.round());
        }
        let b = &self[id];
        // Lo que mide una tabla incluye sus bordes.
        let mut size = if matches!(b.kind, BoxKind::Table(_)) { b.rect.size() } else { b.padding_box().size() };
        size.height += self.stretch(id);
        let (mut left, mut width) = (b.border.left, size.width);
        if document.is_html(node, &names::INPUT) && b.auto_size.width.is_some() {
            // En los campos de una línea, el relleno de los lados tampoco cuenta.
            left += b.padding.left;
            width -= b.padding.horizontal();
        }
        // La leyenda de un `<fieldset>` no cuenta como borde.
        let excess = b.legend_excess;
        let all = Rect::new(left, b.border.top - excess, width, size.height + excess);
        natural(all.to_f32(), b.style.effective_zoom())
    }

    /// `scrollWidth` y `scrollHeight`.
    pub fn scroll_size(&self, document: &Document, node: NodeId) -> Size<i32> {
        let Some(id) = self.box_of(node).filter(|id| !self[*id].is_fragmented()) else { return Size::default() };
        // El que hace de página da lo que se puede recorrer en la ventana, sin dividir.
        let (id, zoom) =
            if is_page(document, node) { (self.root(), 1.0) } else { (id, self[id].style.effective_zoom()) };
        let b = &self[id];
        if document.is_html(node, &names::SELECT) && !b.is_scroll_container() {
            // Lo elegido va en una caja que no deja salir nada.
            let own = b.padding_box();
            return natural_size(own.size(), zoom);
        }
        let mut size = b.scrollable.size();
        size.height += self.stretch(id);
        if document.is_html(node, &names::INPUT) && b.auto_size.width.is_some() {
            // Tampoco aquí cuenta el relleno, y a lo alto un campo no se desplaza.
            size = Size::new(size.width - b.padding.horizontal(), b.padding_box().height);
        }
        natural_size(size, zoom)
    }

    /// Desde dónde cuentan en la ventana `offsetX` y `layerX` de un suceso sobre un elemento: el borde de relleno de su caja, y la esquina de la de
    /// fuera de la primera, él o de las que lo contienen, que está colocada o tiene capa propia. `None` si no hay ninguna.
    /// `own` es la esquina de lo que ocupa el elemento.
    pub fn event_origins(
        &self,
        document: &Document,
        node: NodeId,
        own: Point,
        scroll: &ScrollOffsets,
    ) -> (Point, Option<Point>) {
        let mut inner = own;
        if let Some(id) = self.box_of(node).filter(|_| !is_page(document, node)) {
            let b = &self[id];
            inner.x += b.border.left.to_f32();
            inner.y += (b.border.top - b.legend_excess).to_f32();
        }
        let layer = std::iter::successors(Some(node), |n| document.flat_parent(*n)).find(|owner| {
            let has_layer =
                |id| self[id].is_positioned() || !self[id].is_topmost() && creates_stacking_context(self, id);
            self.box_of(*owner).is_some_and(has_layer)
        });
        (inner, layer.map(|owner| self.bounding_rect(owner, scroll).origin()))
    }

    /// La caja que se desplaza cuando a un elemento se le cambia `scrollTop`: la suya, o la ventana si es el que hace de página.
    pub fn scroll_box(&self, document: &Document, node: NodeId) -> Option<BoxId> {
        if is_page(document, node) {
            return Some(self.root());
        }
        self.box_of(node).filter(|id| self[*id].can_scroll())
    }
}

/// El elemento que representa a toda la página: `<html>`, o `<body>` en el modo de compatibilidad.
fn is_page(document: &Document, node: NodeId) -> bool {
    let root = document.root();
    if document.quirks() == faro_dom::QuirksMode::Quirks {
        document.body(root) == Some(node)
    } else {
        document.document_element(root) == Some(node)
    }
}

/// Medidas que llevan puesto `zoom`, al tamaño natural de quien las pregunta y en píxeles enteros.
fn natural(r: Rect, zoom: f32) -> Rect<i32> {
    Rect::new(round(r.x / zoom), round(r.y / zoom), round(r.width / zoom), round(r.height / zoom))
}

fn natural_size(size: Size<Lu>, zoom: f32) -> Size<i32> {
    let size = size.to_f32();
    Size::new(round(size.width / zoom), round(size.height / zoom))
}

/// Como lo hace Chromium: la mitad, hacia arriba.
fn round(v: f32) -> i32 {
    Lu::from_f32(v).round()
}
