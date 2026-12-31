//! Lo que mide y cómo se ve cada marco dentro del documento que lo contiene.

use faro_base::hash::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use faro_base::{Point, Rect, Size};
use faro_gfx::Surface;
use faro_paint::{DisplayList, Film, Picture};

use super::{Frame, Tree};
use crate::js;

/// Los píxeles que puede tener el dibujo de un marco. Uno más grande se dibuja con menos detalle: a 4 octetos por píxel, son 96 MB.
const MAX_PIXELS: f32 = 24.0 * 1024.0 * 1024.0;

/// Los que pueden tener entre todos los de la pestaña. Una página puede poner muchos marcos enormes unos encima de otros.
const MAX_ALL_PIXELS: f32 = 2.0 * MAX_PIXELS;

/// Un marco ya dibujado.
pub(super) struct Shot {
    size: Size,
    scale: f32,
    list: DisplayList,
    surface: Arc<Surface>,
    films: Films,
}

/// Los vídeos que se ven por los huecos de un marco, contando como si midiera 1 × 1.
type Films = Arc<[(Arc<dyn Film>, Rect)]>;

impl Shot {
    fn picture(&self) -> Picture {
        Picture::Page { image: self.surface.clone(), films: self.films.clone() }
    }
}

impl Tree {
    /// Da a un documento las medidas de su `<iframe>`.
    pub fn fit(&self, frame: &Rc<Frame>) {
        let (Some(parent), Some(owner)) = (self.parent(frame), frame.owner.get()) else { return };
        self.fit(&parent);
        let Some(outer) = parent.living.borrow().clone() else { return };
        let size = {
            let Ok(mut core) = outer.world.core.try_borrow_mut() else { return };
            let size =
                core.with_view(|_, view| view.tree.box_of(owner).map(|id| view.tree[id].content_box().size().to_f32()));
            // Sin caja, por `display: none`, no mide nada.
            size.flatten().unwrap_or_default()
        };
        frame.size.set(size);
        let is_first = !frame.is_fitted.replace(true);
        let Some(living) = frame.living.borrow().clone() else { return };
        let Ok(mut core) = living.world.core.try_borrow_mut() else { return };
        if core.styles.device().viewport == size {
            return;
        }
        let mut device = core.styles.device().clone();
        device.viewport = size;
        core.set_device(device);
        if !is_first {
            living.world.queue(|ctx| js::world(ctx).hook(ctx, "resized", &[]).map(drop));
        }
    }

    /// Verdadero si lo dibujado de un marco, o de los que se ven dentro de él, ya no vale.
    pub fn needs_paint(&self, frame: &Frame) -> bool {
        let Some(living) = frame.living.borrow().clone() else { return false };
        let core = living.world.core.borrow();
        core.needs_update()
            || core.images.next_change().is_some_and(|at| at <= core.images.now)
            || frame.children.borrow().iter().any(|child| child.picture.borrow().is_some() && self.needs_paint(child))
    }

    /// Qué hay que dibujar de un documento, con sus marcos ya dibujados.
    pub fn paint(&self, frame: &Rc<Frame>) -> DisplayList {
        let Some(living) = frame.living.borrow().clone() else { return DisplayList::empty() };
        let children = frame.children.borrow().clone();
        let mut embeds = HashMap::default();
        for child in children {
            self.fit(&child);
            let Some(owner) = child.owner.get() else { continue };
            let (is_seen, scale) = {
                let mut core = living.world.core.borrow_mut();
                let window = core.styles.device().viewport;
                let window = Rect::new(0.0, 0.0, window.width, window.height);
                let place = core.with_view(|core, view| {
                    let id = view.tree.box_of(owner)?;
                    view.tree.to_viewport(id, view.tree[id].content_box(), &core.scroll).first().copied()
                });
                (place.flatten().is_some_and(|place| place.intersect(&window).is_some()), core.scale)
            };
            if !is_seen {
                child.picture.take();
            } else if let Some(picture) = self.shoot(&child, scale) {
                embeds.insert(owner, picture);
            }
        }
        let mut core = living.world.core.borrow_mut();
        core.embeds = embeds;
        core.paint()
    }

    fn shoot(&self, frame: &Rc<Frame>, scale: f32) -> Option<Picture> {
        let size = frame.size.get();
        frame.living.borrow().as_ref()?;
        if let Some(shot) = &*frame.picture.borrow()
            && shot.size == size
            && shot.scale == scale
            && !self.needs_paint(frame)
        {
            return Some(shot.picture());
        }
        // Primero los de dentro, que también ocupan. Y el viejo se suelta antes de reservar el nuevo, para no tener los dos a la vez.
        let mut list = self.paint(frame);
        list.float();
        let part =
            |r: Rect| Rect::new(r.x / size.width, r.y / size.height, r.width / size.width, r.height / size.height);
        let films: Films = list.floating().map(|(film, rect)| (film.clone(), part(rect))).collect();
        if let Some(shot) = &mut *frame.picture.borrow_mut()
            && shot.size == size
            && shot.scale == scale
            && list.changes_since(&shot.list).is_none()
        {
            // Solo ha avanzado algún vídeo.
            (shot.list, shot.films) = (list, films);
            return Some(shot.picture());
        }
        frame.picture.take();
        let area = |frame: &Rc<Frame>| {
            frame.picture.borrow().as_ref().map_or(0.0, |s| s.surface.width() as f32 * s.surface.height() as f32)
        };
        let others: f32 = self.all().iter().map(area).sum();
        let budget = (MAX_ALL_PIXELS - others).clamp(0.0, MAX_PIXELS);
        let pixels = size.width * size.height * scale * scale;
        let zoom = if pixels > budget { scale * (budget / pixels).sqrt() } else { scale };
        let (width, height) = ((size.width * zoom).round(), (size.height * zoom).round());
        if !(width >= 1.0 && height >= 1.0) {
            return None;
        }
        let mut surface = Surface::try_new(width as u32, height as u32)?;
        self.rasterizer.draw(&list, &mut surface, zoom);
        let shot = Shot { size, scale, list, surface: Arc::new(surface), films };
        let picture = shot.picture();
        *frame.picture.borrow_mut() = Some(shot);
        Some(picture)
    }

    // ------------------------------------------------------------------ coordenadas

    /// Un punto de la ventana del documento de fuera, en las coordenadas de un marco suyo.
    pub(super) fn inside(&self, child: &Frame, at: Point) -> Option<Point> {
        let outer = self.parent(child)?.living.borrow().clone()?;
        let owner = child.owner.get()?;
        let mut core = outer.world.core.borrow_mut();
        core.with_view(|core, view| {
            let id = view.tree.box_of(owner)?;
            let local = view.tree.from_viewport(id, at, &core.scroll)?;
            let inner = view.tree[id].content_box().to_f32();
            Some(Point::new(local.x - inner.x, local.y - inner.y))
        })
        .flatten()
    }

    /// Un punto de la pestaña, en las coordenadas de un marco.
    pub(super) fn local(&self, frame: &Rc<Frame>, at: Point) -> Point {
        let chain = self.lineage(frame);
        chain.iter().rev().skip(1).fold(at, |at, child| self.inside(child, at).unwrap_or(at))
    }

    /// Un rectángulo de la ventana de un marco, en las coordenadas de la pestaña.
    pub fn global(&self, frame: &Rc<Frame>, rect: Rect) -> Rect {
        let chain = self.lineage(frame);
        chain[..chain.len() - 1].iter().fold(rect, |rect, child| self.outside(child, rect).unwrap_or(rect))
    }

    /// Lo mismo, recortado a lo que de verdad se ve: ni se sale de un marco ni de la ventana. `None` si no se ve nada.
    pub fn global_visible(&self, frame: &Rc<Frame>, rect: Rect) -> Option<Rect> {
        let chain = self.lineage(frame);
        chain[..chain.len() - 1].iter().try_fold(rect, |rect, child| {
            let rect = self.outside(child, rect)?;
            let outer = self.parent(child)?.living.borrow().clone()?;
            outer.world.core.borrow_mut().visible_part(child.owner.get()?, rect)
        })
    }

    /// Un rectángulo de un marco, visto desde el que lo contiene.
    fn outside(&self, child: &Rc<Frame>, rect: Rect) -> Option<Rect> {
        let outer = self.parent(child)?.living.borrow().clone()?;
        let owner = child.owner.get()?;
        let mut core = outer.world.core.borrow_mut();
        core.with_view(|core, view| {
            let id = view.tree.box_of(owner)?;
            let inner = view.tree[id].content_box();
            let place = view.tree.to_viewport(id, inner, &core.scroll).first().copied()?;
            let size = inner.size().to_f32();
            let (sx, sy) = (place.width / size.width.max(1.0), place.height / size.height.max(1.0));
            Some(Rect::new(place.x + rect.x * sx, place.y + rect.y * sy, rect.width * sx, rect.height * sy))
        })
        .flatten()
    }
}
