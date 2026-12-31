//! El lienzo: estado y operaciones de dibujo.

mod box_shadow;
mod layer;

use faro_base::{Affine, Color, FillRule, Path, PathCmd, Point, Rect};

pub use box_shadow::BoxShadow;
pub use layer::Layer;
use layer::OpenLayer;

use crate::blend::BlendMode;
use crate::clip::Clip;
use crate::composite::{CHUNK, Source, fill_mask, paint, paint_unbounded};
use crate::coverage::{Cover, RectShape, Row, Shape};
use crate::filter::Margins;
use crate::mask::{Mask, PlacedMask};
use crate::paint::{Paint, Shader};
use crate::pattern::{Extend, Pattern, Sampling};
use crate::pixel::{CLEAR, Pixel};
use crate::raster::{self, Scanner, Trace, View};
use crate::rect::{enclosing, shift};
use crate::scratch::{Loan, Scratch};
use crate::stroke::Stroke;
use crate::surface::{Surface, Tile};
use crate::vector::{Matrix, up_to};

/// Lo que se guarda con [`Canvas::save`].
#[derive(Debug, Clone)]
struct State {
    transform: Affine,
    clip: Clip,
    opacity: f32,
    blend: BlendMode,
}

/// Lo que no cambia mientras no se abra o se cierre una capa.
#[derive(Debug, Clone, Copy)]
struct Scope {
    /// La capa en la que se dibuja, o `None` si es el propio lienzo.
    sheet: Option<usize>,
    /// La zona cuyo contenido puede llegar a verse. Es la de la superficie entera aunque el lienzo sea una baldosa.
    limits: Rect<i32>,
    /// Lo que queda por conceder a los efectos.
    margins: Margins,
    /// Píxeles que pueden ocupar todavía las capas.
    room: u64,
    /// Opacidad de las capas que se dibujan directamente en la de debajo.
    fade: f32,
}

/// Dibuja sobre una [`Surface`] o sobre una de sus baldosas.
///
/// Tiene un estado (transformación, recorte, opacidad y mezcla) que afecta a todo lo que se dibuja después. Crear un lienzo
/// no cuesta nada, así que un `<canvas>` puede guardar su superficie y su estado, y abrir uno para cada operación.
///
/// Las coordenadas son del espacio del usuario salvo donde se dice «píxeles», y la y crece hacia abajo. Lo que lleve `NaN` o
/// infinitos no se dibuja.
pub struct Canvas<'a> {
    base: Tile<'a>,
    layers: Vec<OpenLayer>,
    state: State,
    saved: Vec<State>,
    scope: Scope,
    scratch: Loan,
}

/// Cómo se dibuja una imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImageOptions {
    /// Cómo se calculan los colores entre píxeles.
    pub sampling: Sampling,
    /// Si no se mira nada fuera del rectángulo de origen, ni para suavizar su borde. Hace falta para una casilla de una hoja
    /// de imágenes. En canvas no: ahí el vecino de fuera cuenta.
    pub strict: bool,
}

/// Los píxeles en los que cae lo que se dibuja: los del lienzo o los de la capa abierta.
struct Target<'t> {
    pixels: &'t mut [Pixel],
    stride: usize,
    rect: Rect<i32>,
    /// En una capa, la zona que ya no está vacía.
    dirty: Option<&'t mut Rect<i32>>,
}

impl Target<'_> {
    /// Los píxeles de una fila entre dos columnas.
    fn span(&mut self, y: i32, start: i32, end: i32) -> &mut [Pixel] {
        let line = (y - self.rect.y) as usize * self.stride;
        &mut self.pixels[line + (start - self.rect.x) as usize..line + (end - self.rect.x) as usize]
    }

    /// Apunta que se ha dibujado en una zona.
    fn touch(&mut self, area: Rect<i32>) {
        if let Some(dirty) = &mut self.dirty {
            **dirty = dirty.union(&area);
        }
    }
}

impl<'a> Canvas<'a> {
    /// Lienzo sobre una superficie entera.
    pub fn new(surface: &'a mut Surface) -> Canvas<'a> {
        Canvas::on(surface.as_tile())
    }

    /// Lienzo sobre una baldosa. Las coordenadas siguen siendo las de la superficie entera.
    pub fn on(tile: Tile<'a>) -> Canvas<'a> {
        let Tile { rect, whole, .. } = tile;
        let state = State {
            transform: Affine::IDENTITY,
            clip: Clip::of_tile(rect.intersect(&whole).unwrap_or_default(), whole),
            opacity: 1.0,
            blend: BlendMode::SourceOver,
        };
        let (margins, room) = (Margins::new(&whole), layer::room(&whole));
        let scope = Scope { sheet: None, limits: whole, margins, room, fade: 1.0 };
        Canvas { base: tile, layers: Vec::new(), state, saved: Vec::new(), scope, scratch: Loan::new() }
    }

    // ---------------------------------------------------------------------------------------------------------- estado

    /// Guarda la transformación, el recorte, la opacidad y la mezcla.
    pub fn save(&mut self) {
        self.saved.push(self.state.clone());
    }

    /// Recupera lo último que se guardó. Dentro de una capa, solo lo que se guardó en ella.
    pub fn restore(&mut self) {
        if self.saved.len() > self.layers.last().map_or(0, OpenLayer::saved)
            && let Some(state) = self.saved.pop()
        {
            self.state = state;
        }
    }

    /// La transformación del espacio del usuario a los píxeles.
    pub fn transform(&self) -> Affine {
        self.state.transform
    }

    /// Cambia la transformación.
    pub fn set_transform(&mut self, m: Affine) {
        self.state.transform = m;
    }

    /// Añade una transformación, que se aplicará antes que la que había: el `transform()` de canvas.
    pub fn concat(&mut self, m: &Affine) {
        self.state.transform = self.state.transform.then_inner(m);
    }

    /// Opacidad de lo que se dibuje, de 0 a 1.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.state.opacity = up_to(1.0, f64::from(opacity)) as f32;
    }

    /// Cómo se mezcla lo que se dibuje con lo que ya hay. Los operadores que afectan a lo que la figura no tapa
    /// (`SourceIn`, `SourceOut`, `DestinationIn`, `DestinationAtop`, `Copy` y `Clear`) actúan sobre todo el recorte.
    pub fn set_blend(&mut self, mode: BlendMode) {
        self.state.blend = mode;
    }

    /// El recorte, para guardarlo fuera del lienzo.
    pub fn clip(&self) -> Clip {
        self.state.clip.clone()
    }

    /// El rectángulo de píxeles fuera del cual no se dibuja nada ahora mismo.
    pub fn clip_bounds(&self) -> Rect<i32> {
        self.state.clip.bounds()
    }

    /// Pone un recorte que se guardó, sin salirse nunca de la superficie.
    pub fn set_clip(&mut self, clip: Clip) {
        let drawable = target(&mut self.base, &mut self.layers, &self.scope).rect;
        self.state.clip = clip;
        self.state.clip.confine(drawable, self.scope.limits);
    }

    /// Recorta a un rectángulo. Si no encaja en los píxeles, el borde queda suave.
    pub fn clip_rect(&mut self, rect: Rect) {
        let m = Matrix::from(&self.state.transform);
        if !m.is_axis_aligned() {
            return self.clip_path(&Path::rect(rect), FillRule::NonZero);
        }
        let edges = m.apply_rect(&rect);
        if edges.iter().all(|v| v.is_finite() && *v == v.trunc()) {
            self.state.clip.intersect_bounds(enclosing(edges));
        } else {
            self.state.clip.intersect_shape(&mut RectShape::new(edges), enclosing(edges));
        }
    }

    /// Recorta a un rectángulo con las esquinas redondeadas. Los radios van en el orden de CSS, cada uno con su parte
    /// horizontal y su parte vertical; si no caben, se reducen.
    pub fn clip_rounded_rect(&mut self, rect: Rect, radii: [(f32, f32); 4]) {
        if is_square(&radii) {
            self.clip_rect(rect);
        } else {
            self.clip_path(&Path::elliptical_rect(rect, radii), FillRule::NonZero);
        }
    }

    /// Recorta al interior de un trazado.
    pub fn clip_path(&mut self, path: &Path, rule: FillRule) {
        match as_rect(path) {
            Some(rect) if Matrix::from(&self.state.transform).is_axis_aligned() => self.clip_rect(rect),
            _ => self.clip_with(path, rule, false),
        }
    }

    /// Recorta al exterior de un trazado: lo de dentro deja de verse.
    pub fn clip_out(&mut self, path: &Path, rule: FillRule) {
        self.clip_with(path, rule, true);
    }

    fn clip_with(&mut self, path: &Path, rule: FillRule, outside: bool) {
        let (m, view) = (Matrix::from(&self.state.transform), self.view());
        let (scanner, clip) = (&mut self.scratch.scanner, &mut self.state.clip);
        let mut shape = Trace::new(scanner, raster::fill(path, &m, &view), rule, clip.bounds(), &view);
        if outside {
            clip.subtract_shape(&mut shape);
        } else {
            let extent = shape.extent();
            clip.intersect_shape(&mut shape, extent);
        }
    }

    // ---------------------------------------------------------------------------------------------------------- dibujo

    /// Rellena todo el recorte.
    pub fn fill<'p>(&mut self, paint: impl Into<Paint<'p>>) {
        let b = self.state.clip.bounds().to_f32();
        let edges = [b.x, b.y, b.right(), b.bottom()].map(f64::from);
        self.draw(&mut RectShape::new(edges), paint.into());
    }

    /// Rellena un rectángulo. Admite medidas negativas.
    pub fn fill_rect<'p>(&mut self, rect: Rect, paint: impl Into<Paint<'p>>) {
        let m = Matrix::from(&self.state.transform);
        if !m.is_axis_aligned() {
            return self.fill_path(&Path::rect(rect), FillRule::NonZero, paint);
        }
        let edges = m.apply_rect(&rect);
        if edges.iter().all(|v| v.is_finite()) {
            self.draw(&mut RectShape::new(edges), paint.into());
        }
    }

    /// Rellena un rectángulo con las esquinas redondeadas. Los radios, como en [`clip_rounded_rect`](Self::clip_rounded_rect).
    pub fn fill_rounded_rect<'p>(&mut self, rect: Rect, radii: [(f32, f32); 4], paint: impl Into<Paint<'p>>) {
        if is_square(&radii) {
            self.fill_rect(rect, paint);
        } else {
            self.fill_path(&Path::elliptical_rect(rect, radii), FillRule::NonZero, paint);
        }
    }

    /// Rellena un trazado. Los subtrazados abiertos se cierran.
    pub fn fill_path<'p>(&mut self, path: &Path, rule: FillRule, paint: impl Into<Paint<'p>>) {
        let m = Matrix::from(&self.state.transform);
        if m.is_axis_aligned()
            && let Some(rect) = as_rect(path)
        {
            return self.fill_rect(rect, paint);
        }
        let view = self.view();
        self.trace(raster::fill(path, &m, &view), rule, paint.into());
    }

    /// Dibuja una línea a lo largo de un trazado.
    pub fn stroke_path<'p>(&mut self, path: &Path, stroke: &Stroke, paint: impl Into<Paint<'p>>) {
        let (m, view) = (Matrix::from(&self.state.transform), self.view());
        self.trace(raster::stroke(path, stroke, &m, &view), FillRule::NonZero, paint.into());
    }

    /// Dibuja una máscara con su origen en el píxel `at`. La transformación afecta a la pintura, pero no a la máscara: las
    /// letras se rasterizan ya a su tamaño y en su fracción de píxel.
    pub fn draw_mask<'p>(&mut self, mask: &Mask, at: Point<i32>, paint: impl Into<Paint<'p>>) {
        self.draw_masks([(mask, at)], paint);
    }

    /// Dibuja muchas máscaras con la misma pintura: una línea de texto. Es más rápido que ir de una en una.
    pub fn draw_masks<'m, 'p>(
        &mut self,
        masks: impl IntoIterator<Item = (&'m Mask, Point<i32>)>,
        paint: impl Into<Paint<'p>>,
    ) {
        let mode = self.state.blend;
        if mode.is_unbounded() {
            // Entre todas forman una sola figura: de una en una, cada letra borraría las anteriores.
            self.push_layer(&Layer { blend: mode, ..Layer::default() });
            self.draw_masks(masks, paint);
            return self.pop_layer();
        }
        let Some(shader) = self.shader(paint.into()) else { return };
        let mut target = target(&mut self.base, &mut self.layers, &self.scope);
        let bounds = self.state.clip.bounds();
        for (mask, at) in masks {
            let mut placed = PlacedMask { mask, at };
            match shader {
                Shader::Color(color) if mode == BlendMode::SourceOver && self.state.clip.is_rect() => {
                    let Some(area) = placed.area().intersect(&bounds) else { continue };
                    target.touch(area);
                    for y in area.y..area.bottom() {
                        fill_mask(target.span(y, area.x, area.right()), color, placed.line(y, area.x, area.right()));
                    }
                }
                _ => draw(&mut target, &self.state, &mut placed, &shader, &mut self.scratch),
            }
        }
    }

    /// Dibuja la parte `src` de una imagen, en sus píxeles, de modo que ocupe `dst`. Lo que `src` se salga de la imagen se
    /// recorta, y `dst` en la misma proporción.
    ///
    /// Con los lados paralelos a los de la superficie, los bordes se ajustan a píxeles enteros, como en Chromium: una imagen
    /// partida en trozos casa sin rendijas. Girada o con menos de un píxel de lado, los bordes son suaves.
    pub fn draw_image(&mut self, image: &Surface, src: Rect, dst: Rect, options: &ImageOptions) {
        let (src, dst) = (upright(src), upright(dst));
        let whole = image.rect().to_f32();
        let Some(part) = src.intersect(&whole).filter(|_| !dst.is_empty()) else { return };
        let (kx, ky) = (dst.width / src.width, dst.height / src.height);
        let place = Affine::new(kx, 0.0, 0.0, ky, dst.x - src.x * kx, dst.y - src.y * ky);
        let dst = place.apply_rect(&part);
        let pattern = Pattern {
            source: if options.strict { part } else { whole },
            transform: place,
            extend_x: Extend::Pad,
            extend_y: Extend::Pad,
            sampling: options.sampling,
            image,
        };
        let m = Matrix::from(&self.state.transform);
        if !m.is_axis_aligned() {
            return self.fill_path(&Path::rect(dst), FillRule::NonZero, pattern);
        }
        let edges = m.apply_rect(&dst);
        if edges.iter().all(|v| v.is_finite()) {
            let thin = edges[2] - edges[0] < 1.0 || edges[3] - edges[1] < 1.0;
            let edges = if thin { edges } else { edges.map(nearest) };
            self.draw(&mut RectShape::new(edges), pattern.into());
        }
    }

    /// Dibuja una imagen entera a su tamaño, con la esquina en `at`.
    pub fn draw_surface(&mut self, image: &Surface, at: Point) {
        let src = image.rect().to_f32();
        self.draw_image(image, src, src.translate(at), &ImageOptions::default());
    }

    /// Deja transparente un rectángulo, sin que influyan la opacidad ni la mezcla: el `clearRect()` de canvas.
    ///
    /// Con los lados paralelos a los de la superficie se ajusta a píxeles enteros, como en Chromium: borrar lo mismo que se
    /// rellenó no debe dejar un cerco. El recorte sí es suave.
    pub fn clear_rect(&mut self, rect: Rect) {
        let m = Matrix::from(&self.state.transform);
        let outer = State { opacity: 1.0, blend: BlendMode::DestinationOut, ..self.state.clone() };
        let outer = std::mem::replace(&mut self.state, outer);
        if m.is_axis_aligned() {
            let edges = m.apply_rect(&rect);
            if edges.iter().all(|v| v.is_finite()) {
                self.draw(&mut RectShape::new(edges.map(nearest)), Color::BLACK.into());
            }
        } else {
            self.fill_path(&Path::rect(rect), FillRule::NonZero, Color::BLACK);
        }
        self.state = outer;
    }

    /// Copia lo dibujado hasta ahora en una zona, en píxeles: de la capa abierta o, si no hay ninguna, del lienzo. Donde no
    /// llegan es transparente. `None` si la zona es demasiado grande para una [`Surface`].
    ///
    /// Con esto se hace `backdrop-filter`: se copia la zona con un margen de tres veces el desenfoque, se le aplica con
    /// [`Filter::apply`](crate::Filter::apply) y se vuelve a dibujar con [`draw_surface`](Self::draw_surface) recortada a la
    /// caja. Una baldosa no sabe lo que hay en la de al lado, así que ha de llevar ese mismo margen.
    ///
    /// ```
    /// use faro_base::{Color, Point, Rect};
    /// use faro_gfx::{Canvas, Filter, Surface};
    /// let mut surface = Surface::new(40, 40);
    /// let mut canvas = Canvas::new(&mut surface);
    /// canvas.fill_rect(Rect::new(0.0, 0.0, 20.0, 40.0), Color::BLACK);
    /// let mut glass = canvas.snapshot(Rect::new(4, 4, 32, 32)).expect("cabe");
    /// Filter::Blur { x: 2.0, y: 2.0 }.apply(&mut glass);
    /// canvas.clip_rect(Rect::new(10.0, 10.0, 20.0, 20.0));
    /// canvas.clear_rect(Rect::new(10.0, 10.0, 20.0, 20.0));
    /// canvas.draw_surface(&glass, Point::new(4.0, 4.0));
    /// assert!((1..255).contains(&surface.pixel(21, 20).unwrap()[3]), "se ve borroso a través del cristal");
    /// assert_eq!(surface.pixel(21, 5), Some([0; 4]), "y nítido fuera");
    /// ```
    pub fn snapshot(&self, area: Rect<i32>) -> Option<Surface> {
        let (width, height) = (area.width.max(0) as u32, area.height.max(0) as u32);
        let mut out = Surface::try_new(width, height)?;
        let (rect, stride, drawn) = match self.scope.sheet {
            Some(layer) => self.layers[layer].drawn(),
            None => (self.base.rect, self.base.stride, &*self.base.pixels),
        };
        let place = |r: &Rect<i32>, stride: usize, x: i32, y: i32| (y - r.y) as usize * stride + (x - r.x) as usize;
        // Un rectángulo en los confines de `i32` queda vacío al moverlo, aunque sea a donde estaba.
        if let Some(common) = shift(area, [0, 0]).intersect(&rect) {
            let pixels = out.pixels_mut();
            for y in common.y..common.bottom() {
                let from = &drawn[place(&rect, stride, common.x, y)..][..common.width as usize];
                pixels[place(&area, width as usize, common.x, y)..][..from.len()].copy_from_slice(from);
            }
        }
        Some(out)
    }

    // ---------------------------------------------------------------------------------------------------------- interior

    /// Filas en las que se puede dibujar.
    fn rows(&self) -> std::ops::Range<i32> {
        let bounds = self.state.clip.bounds();
        bounds.y..bounds.bottom()
    }

    /// La zona cuyas curvas hay que dibujar con detalle.
    fn view(&self) -> View {
        View::new(&self.scope.limits, 0.0)
    }

    /// `None` si con esa pintura no se vería nada.
    fn shader<'p>(&self, paint: Paint<'p>) -> Option<Shader<'p>> {
        Shader::new(paint, &Matrix::from(&self.state.transform), self.state.opacity * self.scope.fade)
    }

    fn draw(&mut self, shape: &mut dyn Shape, paint: Paint<'_>) {
        let Some(shader) = self.shader(paint) else { return };
        let mut target = target(&mut self.base, &mut self.layers, &self.scope);
        draw(&mut target, &self.state, shape, &shader, &mut self.scratch);
    }

    /// Dibuja lo que encierra un contorno.
    fn trace(&mut self, outline: impl Fn(&mut Scanner), rule: FillRule, paint: Paint<'_>) {
        let area = self.state.clip.bounds();
        if area.is_empty() {
            return;
        }
        let Some(shader) = self.shader(paint) else { return };
        let mut scanner = std::mem::take(&mut self.scratch.scanner);
        let mut shape = Trace::new(&mut scanner, outline, rule, area, &self.view());
        let mut target = target(&mut self.base, &mut self.layers, &self.scope);
        draw(&mut target, &self.state, &mut shape, &shader, &mut self.scratch);
        self.scratch.scanner = scanner;
    }
}

/// Los píxeles de la capa abierta o, si no hay ninguna, los del lienzo.
fn target<'t>(base: &'t mut Tile<'_>, layers: &'t mut [OpenLayer], scope: &Scope) -> Target<'t> {
    match scope.sheet {
        Some(layer) => layers[layer].target(),
        None => Target { pixels: base.pixels, stride: base.stride, rect: base.rect, dirty: None },
    }
}

/// Pinta una figura dentro del recorte.
fn draw(target: &mut Target<'_>, state: &State, shape: &mut dyn Shape, shader: &Shader<'_>, scratch: &mut Scratch) {
    if state.blend.is_unbounded() {
        return draw_everywhere(target, state, shape, shader, scratch);
    }
    let Scratch { row, clipped, .. } = scratch;
    let bounds = state.clip.bounds();
    let rows = shape.rows();
    let (mut left, mut right) = (i32::MAX, i32::MIN);
    let (top, bottom) = (rows.start.max(bounds.y), rows.end.min(bounds.bottom()));
    for y in top..bottom {
        row.clear();
        shape.row(y, bounds.x, bounds.right(), row);
        let visible = state.clip.visible(y, row, clipped);
        if let Some(extent) = visible.extent() {
            (left, right) = (left.min(extent.start), right.max(extent.end));
        }
        for (start, end, cover) in visible.spans() {
            let dst = target.span(y, start, end);
            if let Shader::Color(color) = shader {
                paint(state.blend, dst, Source::Color(*color), cover);
                continue;
            }
            let mut buffer = [CLEAR; CHUNK];
            for (n, dst) in dst.chunks_mut(CHUNK).enumerate() {
                let buffer = &mut buffer[..dst.len()];
                shader.shade(start + (n * CHUNK) as i32, y, buffer);
                paint(state.blend, dst, Source::Pixels(buffer), cover.slice(n * CHUNK, dst.len()));
            }
        }
    }
    if left < right {
        target.touch(Rect::from_edges(left, top, right, bottom));
    }
}

/// Pinta una figura en uno de los modos que cambian también lo que ella no tapa.
fn draw_everywhere(
    target: &mut Target<'_>,
    state: &State,
    shape: &mut dyn Shape,
    shader: &Shader<'_>,
    scratch: &mut Scratch,
) {
    let Scratch { row, clipped, bytes, .. } = scratch;
    let bounds = state.clip.bounds();
    let rows = shape.rows();
    target.touch(bounds);
    let mut whole = Row::default();
    whole.push_solid(bounds.x, bounds.right(), 255);
    for y in bounds.y..bounds.bottom() {
        row.clear();
        if rows.contains(&y) {
            shape.row(y, bounds.x, bounds.right(), row);
        }
        for (start, end, clip) in state.clip.visible(y, &whole, clipped).spans() {
            row.view().expand(start, end, bytes);
            let dst = target.span(y, start, end);
            let mut buffer = [CLEAR; CHUNK];
            for (n, dst) in dst.chunks_mut(CHUNK).enumerate() {
                let (at, len) = (n * CHUNK, dst.len());
                shader.shade(start + at as i32, y, &mut buffer[..len]);
                let cover = Cover::Bytes(&bytes[at..at + len]);
                paint_unbounded(state.blend, dst, Source::Pixels(&buffer[..len]), cover, clip.slice(at, len));
            }
        }
    }
}

/// El rectángulo que dibuja un trazado, si es solo eso.
fn as_rect(path: &Path) -> Option<Rect> {
    let mut corners = [Point::default(); 4];
    let cmds = path.cmds();
    let (first, rest) = cmds.split_first()?;
    let PathCmd::MoveTo(start) = *first else { return None };
    corners[0] = start;
    let sides = rest.strip_suffix(&[PathCmd::Close]).unwrap_or(rest);
    let sides = sides.strip_suffix(&[PathCmd::LineTo(start)]).filter(|s| s.len() == 3).unwrap_or(sides);
    if sides.len() != 3 {
        return None;
    }
    for (corner, side) in corners[1..].iter_mut().zip(sides) {
        let PathCmd::LineTo(p) = *side else { return None };
        *corner = p;
    }
    let [a, b, c, d] = corners;
    let across = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
    let down = a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y;
    (across || down).then(|| Rect::from_edges(a.x.min(c.x), a.y.min(c.y), a.x.max(c.x), a.y.max(c.y)))
}

/// Verdadero si ninguna esquina es redonda: basta con que lo sea en un sentido para que sea recta.
fn is_square(radii: &[(f32, f32); 4]) -> bool {
    radii.iter().all(|(x, y)| !(*x > 0.0 && *y > 0.0))
}

/// La junta entre píxeles más cercana.
fn nearest(edge: f64) -> f64 {
    (edge + 0.5).floor()
}

/// El mismo rectángulo con medidas positivas.
fn upright(r: Rect) -> Rect {
    Rect::new(r.x.min(r.right()), r.y.min(r.bottom()), r.width.abs(), r.height.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(points: &[(f32, f32)], closed: bool) -> Path {
        let mut path = Path::new();
        for (i, (x, y)) in points.iter().enumerate() {
            let p = Point::new(*x, *y);
            if i == 0 { path.move_to(p) } else { path.line_to(p) }
        }
        if closed {
            path.close();
        }
        path
    }

    #[test]
    fn se_reconoce_un_rectangulo_se_escriba_como_se_escriba() {
        let (a, b, c, d) = ((1.0, 2.0), (6.0, 2.0), (6.0, 9.0), (1.0, 9.0));
        let expected = Some(Rect::new(1.0, 2.0, 5.0, 7.0));
        for corners in [[a, b, c, d], [d, c, b, a], [c, d, a, b], [b, c, d, a]] {
            let [w, x, y, z] = corners;
            assert_eq!(as_rect(&path(&corners, true)), expected);
            assert_eq!(as_rect(&path(&corners, false)), expected);
            assert_eq!(as_rect(&path(&[w, x, y, z, w], true)), expected);
        }
        assert_eq!(as_rect(&Path::rect(Rect::new(1.0, 2.0, 5.0, 7.0))), expected);
    }

    #[test]
    fn lo_que_no_es_un_rectangulo_no_lo_parece() {
        let (a, b, c, d) = ((1.0, 2.0), (6.0, 2.0), (6.0, 9.0), (1.0, 9.0));
        for points in [
            &[a, b, c][..],
            &[a, b, c, d, b],
            &[a, b, c, d, a, b],
            // Una pajarita, un trapecio y un rectángulo torcido.
            &[a, b, d, c],
            &[a, b, c, (2.0, 9.0)],
            &[a, (6.0, 2.1), c, d],
        ] {
            assert_eq!(as_rect(&path(points, true)), None, "{points:?}");
        }
        let mut two = Path::rect(Rect::new(0.0, 0.0, 5.0, 5.0));
        two.add_rect(Rect::new(1.0, 1.0, 2.0, 2.0));
        assert_eq!(as_rect(&two), None);
        assert_eq!(as_rect(&Path::new()), None);
    }

    #[test]
    fn una_imagen_partida_en_dos_casa_sin_rendijas() {
        // Con la junta en mitad de un píxel, dos bordes suaves dejarían ver el fondo.
        let mut image = Surface::new(10, 4);
        image.fill(Color::BLACK);
        let mut surface = Surface::new(20, 8);
        let mut canvas = Canvas::new(&mut surface);
        for (src, dst) in [((0.0, 5.0), (1.0, 6.4)), ((5.0, 5.0), (7.4, 6.4))] {
            let (src, dst) = (Rect::new(src.0, 0.0, src.1, 4.0), Rect::new(dst.0, 1.0, dst.1, 6.0));
            canvas.draw_image(&image, src, dst, &ImageOptions::default());
        }
        let row = surface.row(4).iter().map(|p| p[3]).collect::<Vec<_>>();
        assert!(row[1..14].iter().all(|a| *a == 255) && row[0] == 0 && row[14] == 0, "{row:?}");
    }

    #[test]
    fn se_copia_lo_dibujado_en_la_capa_abierta() {
        let mut surface = Surface::new(20, 20);
        let mut canvas = Canvas::new(&mut surface);
        canvas.fill_rect(Rect::new(0.0, 0.0, 20.0, 20.0), Color::WHITE);
        canvas.clip_rect(Rect::new(5.0, 5.0, 10.0, 10.0));
        canvas.push_layer(&Layer::default());
        canvas.fill_rect(Rect::new(0.0, 0.0, 8.0, 20.0), Color::BLACK);
        let copy = canvas.snapshot(Rect::new(3, 4, 6, 2)).expect("cabe");
        let (clear, black) = (CLEAR, [0, 0, 0, 255]);
        assert_eq!(copy.row(0), [clear; 6], "por encima del recorte no hay capa");
        assert_eq!(copy.row(1), [clear, clear, black, black, black, clear]);
        canvas.pop_layer();
        assert_eq!(canvas.snapshot(Rect::new(3, 5, 3, 1)).unwrap().row(0), [[255; 4], [255; 4], black]);
        assert!(canvas.snapshot(Rect::new(0, 0, i32::MAX, i32::MAX)).is_none());
        let far = canvas.snapshot(Rect::new(i32::MAX - 1, i32::MIN, 2, 2)).expect("cabe");
        assert_eq!(far.pixels(), [clear; 4]);
    }

    #[test]
    fn borrar_no_mira_la_opacidad_ni_la_mezcla() {
        let mut surface = Surface::new(10, 10);
        surface.fill(Color::WHITE);
        let mut canvas = Canvas::new(&mut surface);
        canvas.set_opacity(0.0);
        canvas.set_blend(BlendMode::Multiply);
        canvas.clear_rect(Rect::new(2.4, 2.0, 5.2, 3.0));
        assert_eq!((canvas.state.opacity, canvas.state.blend), (0.0, BlendMode::Multiply));
        let row = surface.row(3).iter().map(|p| p[3]).collect::<Vec<_>>();
        assert_eq!(row, [255, 255, 0, 0, 0, 0, 0, 0, 255, 255], "se ajusta a píxeles enteros");
    }
}
