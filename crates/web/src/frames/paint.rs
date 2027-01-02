//! Lo que mide y cómo se ve cada marco dentro del documento que lo contiene.

use faro_base::hash::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use faro_base::{Affine, Point, Rect, Size};
use faro_gfx::Surface;
use faro_layout::Sight;
use faro_paint::{DisplayList, Film, Picture, Roll};

use super::{Frame, Living, Tree};
use crate::core::{Core, Reach};
use crate::js;

/// Los píxeles que puede tener el dibujo de un marco. Uno más grande se dibuja con menos detalle: a 4 octetos por píxel, son 96 MB.
const MAX_PIXELS: f32 = 24.0 * 1024.0 * 1024.0;

/// Los que pueden tener entre todos los de la pestaña. Una página puede poner muchos marcos enormes unos encima de otros.
const MAX_ALL_PIXELS: f32 = 2.0 * MAX_PIXELS;

/// Cada cuánto se vuelve a dibujar, como mucho, un marco que ha cambiado pero que todavía no se ve.
const UNSEEN_PACE: Duration = Duration::from_secs(1);

/// Un marco ya dibujado.
pub(super) struct Shot {
    size: Size,
    scale: f32,
    list: DisplayList,
    surface: Arc<Surface>,
    films: Films,
    /// La hora de la pestaña a la que se dibujó.
    at: Duration,
}

/// Los vídeos que se ven por los huecos de un marco, contando como si midiera 1 × 1.
type Films = Arc<[(Arc<dyn Film>, Rect)]>;

impl Shot {
    fn picture(&self) -> Picture {
        Picture::Page { image: self.surface.clone(), films: self.films.clone() }
    }

    fn fits(&self, size: Size, scale: f32) -> bool {
        self.size == size && self.scale == scale
    }

    fn pixels(&self) -> f32 {
        self.surface.width() as f32 * self.surface.height() as f32
    }
}

impl Tree {
    /// Da a un documento las medidas de su `<iframe>`.
    pub fn fit(&self, frame: &Rc<Frame>) {
        let (Some(parent), Some(owner)) = (self.parent(frame), frame.owner.get()) else { return };
        self.fit(&parent);
        let Some(outer) = parent.living.borrow().clone() else { return };
        let (size, zoom, ratio) = {
            let Ok(mut core) = outer.world.core.try_borrow_mut() else { return };
            let found = core.with_view(|_, view| {
                let b = &view.tree[view.tree.box_of(owner)?];
                let (size, zoom) = (b.content_box().size().to_f32(), b.style.effective_zoom());
                Some((Size::new(size.width / zoom, size.height / zoom), zoom))
            });
            // Sin caja, por `display: none`, no mide nada.
            let (size, zoom) = found.flatten().unwrap_or((Size::default(), 1.0));
            (size, zoom, core.styles.device().device_pixel_ratio * zoom)
        };
        frame.size.set(size);
        frame.zoom.set(parent.zoom.get() * zoom);
        let is_first = !frame.is_fitted.replace(true);
        let Some(living) = frame.living.borrow().clone() else { return };
        let Ok(mut core) = living.world.core.try_borrow_mut() else { return };
        if core.styles.device().viewport == size && core.styles.device().device_pixel_ratio == ratio {
            return;
        }
        let mut device = core.styles.device().clone();
        (device.viewport, device.device_pixel_ratio) = (size, ratio);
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
            || core.is_image_due()
            || frame.children.borrow().iter().any(|child| self.is_outdated(&core, child))
    }

    /// Verdadero si el último rollo de la pestaña ya no vale.
    pub fn needs_roll(&self) -> bool {
        let top = self.top();
        let Some(living) = top.living.borrow().clone() else { return false };
        let core = living.world.core.borrow();
        let is_close =
            |child: &Frame| child.reach.get() == Reach::Far && is_owner(child, |node| core.is_frame_close(node));
        core.needs_roll()
            || top.children.borrow().iter().any(|child| is_close(child) || self.is_outdated(&core, child))
            || core.is_asked_elsewhere(&self.asked())
    }

    /// Un marco se ve, y lo que hay dibujado de él ya no vale o no se llegó a dibujar.
    fn is_outdated(&self, outer: &Core, child: &Frame) -> bool {
        let is_drawn = child.picture.borrow().is_some();
        // Si no se ha podido dibujar estando a la vista, no hay que insistir.
        let may_change = if is_drawn { self.needs_paint(child) } else { child.reach.get() == Reach::Near };
        may_change && is_owner(child, |node| outer.is_seen(node))
    }

    /// Un marco y los que lo contienen están a la vista.
    pub(super) fn is_shown(&self, frame: &Frame) -> bool {
        let Some(parent) = self.parent(frame) else { return true };
        let Some(outer) = parent.living.borrow().clone() else { return false };
        let is_drawn = frame.picture.borrow().is_some();
        is_drawn && is_owner(frame, |node| outer.world.core.borrow().is_seen(node)) && self.is_shown(&parent)
    }

    /// Qué hay que dibujar de un documento, con sus marcos ya dibujados.
    pub fn paint(&self, frame: &Rc<Frame>) -> DisplayList {
        let Some(living) = self.shoot_children(frame, 0.0) else { return DisplayList::empty() };
        living.world.core.borrow_mut().paint()
    }

    /// Lo que se ve de la pestaña y lo de alrededor, con `margin` de más.
    pub fn roll(&self, margin: f32) -> Roll {
        let Some(living) = self.shoot_children(&self.top(), margin) else { return Roll::fixed(DisplayList::empty()) };
        let asked = self.asked();
        living.world.core.borrow_mut().roll(margin, asked)
    }

    /// Dibuja los marcos de un documento que hacen falta para dibujarlo a él con `margin` de más, y se los da.
    fn shoot_children(&self, frame: &Rc<Frame>, margin: f32) -> Option<Rc<Living>> {
        let living = frame.living.borrow().clone()?;
        let children = frame.children.borrow().clone();
        let (mut embeds, mut early) = (HashMap::default(), Vec::new());
        for child in children {
            self.fit(&child);
            let Some(owner) = child.owner.get() else { continue };
            let (reach, scale) = {
                let mut core = living.world.core.borrow_mut();
                core.update_layout();
                // Lo de dentro de un marco agrandado se dibuja con más puntos.
                (core.frame_reach(owner, margin), core.scale * (child.zoom.get() / frame.zoom.get()))
            };
            child.reach.set(reach);
            match reach {
                Reach::Seen => embeds.extend(self.shoot(&child, scale).map(|picture| (owner, picture))),
                Reach::Near => early.push((child, owner, scale)),
                Reach::Far => self.forget_pictures(&child),
            }
        }
        // Los que todavía no se ven van después: se conforman con la memoria que quede.
        for (child, owner, scale) in early {
            embeds.extend(self.shoot_early(&child, scale).map(|picture| (owner, picture)));
        }
        living.world.core.borrow_mut().embeds = embeds;
        Some(living)
    }

    /// Suelta lo dibujado de un marco y de los que lleva dentro.
    fn forget_pictures(&self, frame: &Frame) {
        frame.picture.take();
        frame.children.borrow().iter().for_each(|child| self.forget_pictures(child));
    }

    /// Los píxeles que ocupan todos los marcos dibujados de la pestaña.
    fn drawn_pixels(&self) -> f32 {
        self.all().iter().map(|frame| frame.picture.borrow().as_ref().map_or(0.0, Shot::pixels)).sum()
    }

    /// Dibuja un marco que todavía no se ve, si sobra sitio. Si ya tiene un dibujo sirve aunque se haya quedado un poco atrás: nadie lo está mirando, y en
    /// cuanto se vea se pone al día.
    fn shoot_early(&self, frame: &Rc<Frame>, scale: f32) -> Option<Picture> {
        let (size, mut own) = (frame.size.get(), 0.0);
        if let Some(shot) = &*frame.picture.borrow() {
            if shot.fits(size, scale) && self.now.get() < shot.at + UNSEEN_PACE {
                return Some(shot.picture());
            }
            own = shot.pixels();
        }
        if self.drawn_pixels() - own + size.width * size.height * scale * scale > MAX_PIXELS {
            self.forget_pictures(frame);
            return None;
        }
        self.shoot(frame, scale)
    }

    fn shoot(&self, frame: &Rc<Frame>, scale: f32) -> Option<Picture> {
        let size = frame.size.get();
        frame.living.borrow().as_ref()?;
        if let Some(shot) = &*frame.picture.borrow()
            && shot.fits(size, scale)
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
        let at = self.now.get();
        if let Some(shot) = &mut *frame.picture.borrow_mut()
            && shot.fits(size, scale)
            && list.changes_since(&shot.list).is_none()
        {
            // Solo ha avanzado algún vídeo.
            (shot.list, shot.films, shot.at) = (list, films, at);
            return Some(shot.picture());
        }
        frame.picture.take();
        let pixels = size.width * size.height * scale * scale;
        let free = || MAX_ALL_PIXELS - self.drawn_pixels();
        if pixels.min(MAX_PIXELS) > free() {
            // Los que no se ven dejan sitio a los que sí.
            let unseen = self.all().into_iter().filter(|other| other.reach.get() == Reach::Near);
            unseen.for_each(|other| self.forget_pictures(&other));
        }
        let budget = free().clamp(0.0, MAX_PIXELS);
        let zoom = if pixels > budget { scale * (budget / pixels).sqrt() } else { scale };
        let (width, height) = ((size.width * zoom).round(), (size.height * zoom).round());
        if !(width >= 1.0 && height >= 1.0) {
            return None;
        }
        let mut surface = Surface::try_new(width as u32, height as u32)?;
        self.rasterizer.draw(&list, &mut surface, zoom);
        let shot = Shot { size, scale, list, surface: Arc::new(surface), films, at };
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
            let (inner, zoom) = (view.tree[id].content_box().to_f32(), view.tree[id].style.effective_zoom());
            Some(Point::new((local.x - inner.x) / zoom, (local.y - inner.y) / zoom))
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

    /// Lo que se ve de verdad de algo que está en `rect` de la ventana de un marco y dejan ver las cajas de su documento: falta lo que tapen los marcos en los
    /// que está y lo que quede fuera de `port`, que es de la pestaña. En las coordenadas de su marco.
    pub fn sight(&self, frame: &Rc<Frame>, sight: Sight, port: &Rect) -> Sight {
        if sight == Sight::Outside {
            return sight;
        }
        let (mut sight, mut ways) = (sight, Vec::new());
        let chain = self.lineage(frame);
        for pair in chain.windows(2) {
            let (child, outer) = (&pair[0], &pair[1]);
            let living = |frame: &Rc<Frame>| frame.living.borrow().clone();
            let (Some(inside), Some(outside), Some(owner)) = (living(child), living(outer), child.owner.get()) else {
                return Sight::Hidden;
            };
            let window = inside.world.core.borrow().window();
            let (Sight::Seen(part), Some(way)) = (sight.through(&window), self.way_out(child)) else {
                return Sight::Hidden;
            };
            sight = outside.world.core.borrow_mut().sight(owner, way.apply_rect(&part), true, None);
            ways.push(way);
        }
        let Sight::Seen(part) = sight.through(port) else { return Sight::Hidden };
        let back = ways.iter().rev().try_fold(part, |part, way| Some(way.invert()?.apply_rect(&part)));
        back.map_or(Sight::Hidden, Sight::Seen)
    }

    /// Un rectángulo de un marco, visto desde el que lo contiene.
    fn outside(&self, child: &Rc<Frame>, rect: Rect) -> Option<Rect> {
        self.way_out(child).map(|way| way.apply_rect(&rect))
    }

    /// De las coordenadas de la ventana de un marco a las del que lo contiene. Si está girado, a lo que ocupa.
    fn way_out(&self, child: &Rc<Frame>) -> Option<Affine> {
        let outer = self.parent(child)?.living.borrow().clone()?;
        let owner = child.owner.get()?;
        let mut core = outer.world.core.borrow_mut();
        core.with_view(|core, view| {
            let id = view.tree.box_of(owner)?;
            let inner = view.tree[id].content_box();
            let place = view.tree.to_viewport(id, inner, &core.scroll).first().copied()?;
            let (size, zoom) = (inner.size().to_f32(), view.tree[id].style.effective_zoom());
            let size = Size::new(size.width / zoom, size.height / zoom);
            let (sx, sy) = (place.width / size.width.max(1.0), place.height / size.height.max(1.0));
            Some(Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: place.x, f: place.y })
        })
        .flatten()
    }
}

/// Pregunta algo sobre el `<iframe>` de un marco.
fn is_owner(frame: &Frame, ask: impl FnOnce(faro_dom::NodeId) -> bool) -> bool {
    frame.owner.get().is_some_and(ask)
}
