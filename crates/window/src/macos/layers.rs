//! Las capas de la ventana. Las junta el sistema, y solo hay que decirle qué ha cambiado.

use std::sync::Arc;

use super::objc::{CgPoint, CgRect, CgSize, Id, NIL, Owned, class, msg, ns_string};
use super::surface::Surface;
use super::{CFRelease, CGColorCreate, CGColorSpaceCreateWithName, kCGColorSpaceSRGB};
use crate::pane::{STRIP, Shown};
use crate::{Bar, Film, Level, Scene};

/// Todo lo que hay en la ventana.
#[derive(Debug)]
pub(super) struct Layers {
    /// La de la vista. Las demás van dentro.
    root: Owned,
    empty: Option<[u8; 3]>,
    /// Los vídeos, con lo que enseña cada uno.
    films: Vec<(Owned, Option<Film>)>,
    levels: [Placed; 2],
    /// El alto de la ventana, en píxeles, y los que hay por punto, cuando se colocó todo.
    place: (usize, f64),
}

/// Un lienzo ya colocado.
#[derive(Debug, Default)]
struct Placed {
    /// Sus franjas, con lo que enseña cada una.
    strips: Vec<(Owned, Option<Arc<Surface>>)>,
    size: (usize, usize),
    top: usize,
    bar: Option<(Owned, Bar)>,
}

/// Un rectángulo en píxeles, contado desde arriba, como lo quieren las capas: en puntos y contado desde abajo.
fn frame([x, y, width, height]: [f64; 4], (whole, scale): (usize, f64)) -> CgRect {
    let origin = CgPoint { x: x / scale, y: (whole as f64 - y - height) / scale };
    CgRect { origin, size: CgSize { width: width / scale, height: height / scale } }
}

/// Hace algo con un color, que es rojo, verde, azul y opacidad sin multiplicar.
fn with_color(color: [u8; 4], work: impl FnOnce(Id)) {
    let parts = color.map(|part| f64::from(part) / 255.0);
    // SAFETY: el color copia los cuatro números y se queda con su propia referencia del espacio. Los dos se sueltan una vez.
    unsafe {
        let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        let made = CGColorCreate(space, parts.as_ptr());
        work(made.cast_mut());
        [made, space].into_iter().filter(|object| !object.is_null()).for_each(|object| CFRelease(object));
    }
}

fn remove(layer: &Owned) {
    // SAFETY: es una capa nuestra; quitarla de la de fuera solo suelta la referencia que tenía ella.
    unsafe { msg![layer.id(), c"removeFromSuperlayer"; ()] };
}

impl Layers {
    pub fn new(root: Owned) -> Layers {
        Layers { root, empty: None, films: Vec::new(), levels: Default::default(), place: (0, 1.0) }
    }

    /// Una capa nueva a esa altura de la pila.
    fn add(root: &Owned, depth: f64) -> Owned {
        /// Que el sitio que sobre al agrandar la ventana quede por debajo.
        const MIN_Y_MARGIN: u32 = 8;
        // SAFETY: `new` nos da la propiedad de la capa, y la de fuera se queda con su propia referencia. Las demás son propiedades de CALayer.
        unsafe {
            let layer = Owned::from_new(msg![class(c"CALayer"), c"new"; Id]);
            msg![layer.id(), c"setAutoresizingMask:", MIN_Y_MARGIN => u32; ()];
            msg![layer.id(), c"setZPosition:", depth => f64; ()];
            msg![root.id(), c"addSublayer:", layer.id() => Id; ()];
            layer
        }
    }

    /// Enseña una escena en una ventana de ese alto. Tiene que ir en una transacción.
    pub fn show(&mut self, scene: &Scene<'_>, place: (usize, f64)) {
        let has_moved = std::mem::replace(&mut self.place, place) != place;
        if self.empty.replace(scene.empty) != Some(scene.empty) {
            let [r, g, b] = scene.empty;
            // SAFETY: es una propiedad de CALayer, que se queda con su propia referencia del color.
            with_color([r, g, b, 255], |color| unsafe {
                msg![self.root.id(), c"setBackgroundColor:", color => Id; ()];
            });
        }
        self.lay_films(scene.films, has_moved);
        for ((level, placed), depth) in scene.levels.iter().zip(&mut self.levels).zip([1.0, 3.0]) {
            placed.lay(level, &self.root, depth, place, has_moved);
        }
    }

    fn lay_films(&mut self, films: &[Film], has_moved: bool) {
        self.films.drain(films.len().min(self.films.len())..).for_each(|(layer, _)| remove(&layer));
        while self.films.len() < films.len() {
            self.films.push((Layers::add(&self.root, 0.0), None));
        }
        for ((layer, shown), film) in self.films.iter_mut().zip(films) {
            let is_same_place = shown.as_ref().is_some_and(|old| old.rect == film.rect);
            let is_same_frame = shown.as_ref().is_some_and(|old| Arc::ptr_eq(&old.frame, &film.frame));
            // SAFETY: son propiedades de CALayer. Lo que se pone como contenido está vivo mientras lo esté el fotograma, que se guarda aquí al lado,
            // y la capa se queda con su propia referencia.
            unsafe {
                if !is_same_place || has_moved {
                    msg![layer.id(), c"setFrame:", frame(film.rect, self.place) => CgRect; ()];
                }
                if !is_same_frame {
                    msg![layer.id(), c"setContents:", film.frame.layer_contents().cast_mut() => Id; ()];
                }
            }
            *shown = Some(film.clone());
        }
    }

    /// Lo que se le ha dado al sistema, juntado punto por punto: RGBA, por filas.
    pub fn picture(&self, size: (usize, usize)) -> Vec<u8> {
        let shown = self.levels.each_ref().map(Placed::shown);
        let films: Vec<Film> = self.films.iter().filter_map(|(_, film)| film.clone()).collect();
        let level = |at: usize| {
            let placed = &self.levels[at];
            Level { shown: Some(&shown[at]), top: placed.top, bar: placed.bar.as_ref().map(|(_, bar)| *bar) }
        };
        Scene { empty: self.empty.unwrap_or_default(), films: &films, levels: [level(0), level(1)] }.draw(size)
    }
}

impl Placed {
    fn shown(&self) -> Shown {
        Shown::new(self.size, self.strips.iter().map(|(_, surface)| surface.clone()).collect())
    }

    fn lay(&mut self, level: &Level<'_>, root: &Owned, depth: f64, place: (usize, f64), has_moved: bool) {
        let (size, strips) = level.shown.map_or(((0, 0), &[][..]), |shown| (shown.size(), shown.strips()));
        let is_new = self.strips.len() != strips.len() || (self.size, self.top) != (size, level.top) || has_moved;
        (self.size, self.top) = (size, level.top);
        self.strips.drain(strips.len().min(self.strips.len())..).for_each(|(layer, _)| remove(&layer));
        while self.strips.len() < strips.len() {
            let layer = Layers::add(root, depth);
            // Al cambiar de tamaño se ve la imagen anterior sin deformar hasta que llega la nueva.
            // SAFETY: es una propiedad de CALayer, que copia el texto.
            unsafe { msg![layer.id(), c"setContentsGravity:", ns_string("topLeft").id() => Id; ()] };
            self.strips.push((layer, None));
        }
        for (at, ((layer, shown), surface)) in self.strips.iter_mut().zip(strips).enumerate() {
            let rows = STRIP.min(size.1 - at * STRIP);
            let rect = [0.0, (level.top + at * STRIP) as f64, size.0 as f64, rows as f64];
            let is_same = shown.as_ref().map(Arc::as_ptr) == surface.as_ref().map(Arc::as_ptr);
            // SAFETY: son propiedades de CALayer, con un CGRect, un CGFloat y un objeto. `contents` admite una `IOSurface`, y la capa se queda con su
            // propia referencia.
            unsafe {
                if is_new {
                    msg![layer.id(), c"setFrame:", frame(rect, place) => CgRect; ()];
                    msg![layer.id(), c"setContentsScale:", place.1 => f64; ()];
                }
                if !is_same {
                    msg![layer.id(), c"setContents:", surface.as_ref().map_or(NIL, |surface| surface.contents()) => Id; ()];
                }
            }
            shown.clone_from(surface);
        }
        self.lay_bar(level.bar, root, depth + 1.0, place, has_moved);
    }

    fn lay_bar(&mut self, bar: Option<Bar>, root: &Owned, depth: f64, place: (usize, f64), has_moved: bool) {
        let Some(bar) = bar else {
            if let Some((layer, _)) = self.bar.take() {
                remove(&layer);
            }
            return;
        };
        let (layer, old) = match self.bar.take() {
            Some((layer, old)) => (layer, Some(old)),
            None => (Layers::add(root, depth), None),
        };
        // SAFETY: son propiedades de CALayer, que se queda con su propia referencia del color.
        unsafe {
            if old.is_none_or(|old| old.rect != bar.rect) || has_moved {
                msg![layer.id(), c"setFrame:", frame(bar.rect, place) => CgRect; ()];
            }
            if old.is_none_or(|old| old.radius != bar.radius) || has_moved {
                msg![layer.id(), c"setCornerRadius:", bar.radius / place.1 => f64; ()];
            }
            if old.is_none_or(|old| old.color != bar.color) {
                with_color(bar.color, |color| msg![layer.id(), c"setBackgroundColor:", color => Id; ()]);
            }
        }
        self.bar = Some((layer, bar));
    }
}
