//! Los `<svg>` de la página: se resuelven cuando hacen falta, y contestan qué hay en un punto y dónde está cada una de sus partes.

use std::cell::Cell;
use std::sync::Arc;

use faro_base::{Affine, Point, Rect, Size};
use faro_dom::{Namespace, NodeId, names};
use faro_layout::NaturalSize;
use faro_svg::Figure;

use super::{Core, StyleHost};
use crate::vector::{Vector, VectorSource};

/// Dónde está una parte de un dibujo.
pub(crate) struct Place {
    /// Lo que ocupa en sus propias coordenadas, sin el trazo.
    pub own: Rect,
    /// De sus coordenadas a las del `<svg>` de fuera, en píxeles.
    pub to_drawing: Affine,
    /// De sus coordenadas a las de la ventana.
    pub to_view: Affine,
}

/// Lo que mide un elemento, lo giren o lo estiren lo que lo giren o lo estiren.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Sizes {
    /// La caja de contenido, desde la esquina de la de relleno.
    pub content: Rect,
    /// La de borde.
    pub border: Size,
    /// Sus líneas van de arriba abajo.
    pub is_vertical: bool,
}

impl Core {
    /// Lo que mide un elemento. Cero si no se dibuja o va en una línea, como el texto. Con `as_laid` es lo que medía al recolocar por última vez.
    pub fn sizes(&mut self, node: NodeId, as_laid: bool) -> Sizes {
        if self.is_part(node) {
            let border = self.place(node).map_or(Size::default(), |place| place.own.size());
            return Sizes { content: Rect::from_parts(Point::default(), border), border, is_vertical: false };
        }
        if !as_laid {
            self.update_layout();
        }
        let find = || {
            // Al quitarlo ya no mide nada, aunque su caja siga hasta que se recoloque.
            let tree = &self.view.as_ref().filter(|_| self.document.is_connected(node))?.tree;
            let b = &tree[tree.box_of(node)?];
            let content = b.content_box().translate(-b.padding_box().origin());
            let is_vertical = b.style.writing_mode().is_vertical();
            (!b.is_fragmented()).then(|| Sizes {
                content: content.to_f32(),
                border: b.rect.size().to_f32(),
                is_vertical,
            })
        };
        find().unwrap_or_default()
    }

    /// Lo que [`sizes`](Self::sizes), sin contar `zoom`: lo que se cuenta a la página.
    pub fn natural_sizes(&mut self, node: NodeId, as_laid: bool) -> Sizes {
        let all = self.sizes(node, as_laid);
        let tree = self.view.as_ref().map(|view| &view.tree);
        let zoom = tree.map_or(1.0, |tree| tree.zoom_of(node));
        if zoom == 1.0 || self.is_part(node) {
            return all;
        }
        let shrunk = |size: Size| Size::new(size.width / zoom, size.height / zoom);
        let origin = Point::new(all.content.x / zoom, all.content.y / zoom);
        Sizes { content: Rect::from_parts(origin, shrunk(all.content.size())), border: shrunk(all.border), ..all }
    }

    /// `currentCSSZoom`: cuánto está agrandado, contando a los de fuera. Lo de dentro de un `<svg>`, lo que el de fuera del todo.
    pub fn css_zoom(&mut self, node: NodeId) -> f32 {
        let is_drawing = |n: &NodeId| self.document.element(*n).is_some_and(|e| e.is_svg(&names::SVG));
        let outer = self.document.inclusive_ancestors(node).filter(is_drawing).last().unwrap_or(node);
        let is_there = self.document.is_connected(node);
        self.with_view(|_, view| view.tree.zoom_of(outer)).filter(|_| is_there).unwrap_or(1.0)
    }

    /// Los puntos de la pantalla que ocupa la caja de contenido de un elemento: los que tiene que tener un `<canvas>` para verse nítido.
    pub fn size_in_points(&mut self, node: NodeId, as_laid: bool) -> Size {
        let (size, scale) = (self.sizes(node, as_laid).content.size(), self.scale);
        let find = || {
            let tree = &self.view.as_ref()?.tree;
            let id = tree.box_of(node)?;
            let seen = *tree.to_viewport(id, tree[id].border_box(), &self.scroll.on_pixels(scale)).first()?;
            // Si algo lo gira o lo estira ya no cae en los puntos de la pantalla.
            (seen.size() == tree[id].rect.size().to_f32()).then(|| seen.origin())
        };
        let at = find().unwrap_or_default();
        Rect::new(at.x * scale, at.y * scale, size.width * scale, size.height * scale).snap().size()
    }

    /// Lo que ocupa un nodo en la ventana.
    pub fn bounding_rect(&mut self, node: NodeId) -> Rect {
        if self.is_part(node) {
            return self.place(node).map(|p| p.to_view.apply_rect(&p.own)).unwrap_or_default();
        }
        self.with_view(|core, view| view.tree.bounding_rect(node, &core.scroll)).unwrap_or_default()
    }

    /// Lo que se ve de algo que está en `rect` de la ventana y es de un nodo: lo que no tapan ni la ventana ni las cajas con barra en las que está.
    pub fn visible_part(&mut self, node: NodeId, rect: Rect) -> Option<Rect> {
        let window = self.styles.device().viewport;
        self.with_view(|core, view| {
            let window = Rect::new(0.0, 0.0, window.width, window.height);
            let ports = core.ports(&view.tree, view.tree.box_of(node)?).map(|(port, _)| port);
            ports.chain([window]).try_fold(rect, |rect, port| rect.intersect(&port))
        })?
    }

    /// Cada trozo de un nodo en la ventana.
    pub fn client_rects(&mut self, node: NodeId) -> Vec<Rect> {
        if self.is_part(node) {
            return self.place(node).map(|p| p.to_view.apply_rect(&p.own)).into_iter().collect();
        }
        self.with_view(|core, view| view.tree.client_rects(node, &core.scroll)).unwrap_or_default()
    }

    /// Es una parte de un `<svg>`, y no su caja.
    pub(super) fn is_part(&self, node: NodeId) -> bool {
        let is_svg = |n: NodeId| self.document.element(n).is_some_and(|e| *e.namespace() == Namespace::Svg);
        is_svg(node) && self.document.parent(node).is_some_and(is_svg)
    }

    /// El `<svg>` de fuera del todo.
    fn drawing_of(&self, node: NodeId) -> Option<NodeId> {
        let document = &self.document;
        let around = document.inclusive_ancestors(node);
        around.take_while(|n| document.element(*n).is_some_and(|e| *e.namespace() == Namespace::Svg)).last()
    }

    /// Dónde está una parte de un dibujo, o el dibujo entero. `None` si no se dibuja.
    pub fn place(&mut self, node: NodeId) -> Option<Place> {
        let outer = self.drawing_of(node)?;
        self.update_layout();
        self.compile_vectors();
        let (size, vector) = self.vectors.get(&outer)?;
        let (own, to_drawing) = vector.drawing.bounds(node, *size)?;
        let view = self.view.as_ref()?;
        let id = view.tree.box_of(outer)?;
        // Sus coordenadas, sin `zoom`: solo lo cuentan las de la ventana.
        let shrink = view.tree[id].style.effective_zoom().recip();
        let seen = *view.tree.to_viewport(id, view.tree[id].content_box(), &self.scroll).first()?;
        let ratio = |seen: f32, own: f32| if own > 0.0 { seen / own } else { 1.0 };
        let scale = Affine::scale(ratio(seen.width, size.width), ratio(seen.height, size.height));
        let to_view = Affine::translate(seen.x, seen.y).then_inner(&scale).then_inner(&to_drawing);
        let to_drawing = Affine::scale(shrink, shrink).then_inner(&to_drawing);
        Some(Place { own, to_drawing, to_view })
    }

    /// El trazado de una figura, esté o no en el documento.
    pub fn figure(&mut self, node: NodeId) -> Option<Figure> {
        self.note_changes();
        self.update_styles();
        let size = self.drawing_of(node).and_then(|outer| self.vectors.get(&outer)).map(|(size, _)| *size);
        let host = StyleHost {
            fonts: &self.fonts,
            containers: Some(&self.containers),
            fields: Some(&self.fields),
            states: Some(&self.states),
        };
        let style = self.styles.compute_for(&self.document, &host, node, None)?;
        Figure::new(&self.document, node, &style, size.unwrap_or(self.styles.device().viewport))
    }

    /// Resuelve los `<svg>` que hayan cambiado.
    pub(super) fn compile_vectors(&mut self) {
        let Some(view) = &self.view else { return };
        let mut wanted = Vec::new();
        for id in view.vectors() {
            let b = &view.tree[*id];
            if let faro_layout::Source::Element(node) = b.source {
                let size = b.content_box().size().to_f32();
                if self.vectors.get(&node).is_none_or(|(known, _)| *known != size) {
                    wanted.push((node, size, b.style.effective_zoom()));
                }
            }
        }
        let borrowers = if self.effects.is_none() { view.borrowers() } else { &[] };
        let mut effects = self.effects.take().unwrap_or_default();
        if wanted.is_empty() && borrowers.is_empty() {
            self.effects = Some(effects);
            return;
        }
        let viewport = self.styles.device().viewport;
        let base = self.base();
        let host = StyleHost {
            fonts: &self.fonts,
            containers: Some(&self.containers),
            fields: Some(&self.fields),
            states: Some(&self.states),
        };
        let find = |href: &str| self.images.still(&base.join(href).ok()?.href());
        // El dibujo que se está haciendo, si no es un efecto.
        let drawn = Cell::new(None);
        let elsewhere =
            |user, href: &str| self.sprites.pointed((&self.url, &base), &self.fonts, (user, href), drawn.get());
        let mut source = VectorSource {
            document: &self.document,
            styles: &mut self.styles,
            host: &host,
            fonts: &self.fonts,
            find: &find,
            elsewhere: &elsewhere,
        };
        if !wanted.is_empty() {
            self.look = None;
        }
        for (node, size, zoom) in wanted {
            drawn.set(Some(node));
            // Con `zoom` se resuelve a su tamaño natural y se estira, que sin `viewBox` no lo haría.
            let natural = Size::new(size.width / zoom, size.height / zoom);
            if let Some(drawing) = faro_svg::compile(&self.document, node, natural, &mut source) {
                let drawing = if zoom == 1.0 { drawing } else { drawing.stretching() };
                let vector = Vector { drawing: Arc::new(drawing), natural: NaturalSize::default() };
                self.vectors.insert(node, (size, vector));
            }
        }
        drawn.set(None);
        for id in borrowers {
            let resolved = faro_paint::resolve_effects(&self.document, &view.tree, *id, viewport, &mut source);
            effects.extend(resolved.map(|(node, found)| (node, Arc::new(found))));
        }
        self.effects = Some(effects);
        self.request_sprites();
    }
}
