//! Fondos, máscaras y bordes con imagen: dónde va cada copia de cada imagen (CSS Backgrounds 3 §3 y §6).

use std::sync::{Arc, OnceLock};

use faro_base::{Affine, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{
    Attachment, AutoOr, BackgroundClip, BackgroundOrigin, BackgroundSize, BorderImageFill, BorderImageOutset,
    BorderImageWidth, Image, ImageRendering, LengthOrPercentage, MaskClip, MaskComposite, MaskOrigin, NoneOr, Repeat,
    RepeatStyle,
};
use faro_gfx::{BlendMode, Canvas, Filter, Gradient, Layer, Sampling, Surface};
use faro_layout::{BoxId, NaturalSize};
use faro_svg::Effects;

use super::boxes::Frame;
use super::effects::{border_box, is_luminance};
use super::{Painter, Place, gradients};
use crate::list::{Draw, Drawing, Group, Paint, Picture, Radii, SQUARE, Shape, SpaceId, Tiles};
use crate::raster::draw_picture;

/// Hasta dónde llega por fuera de su caja una máscara que no se recorta, en píxeles. No puede depender de lo que se vea.
const FAR_AROUND: f32 = 8192.0;

/// Dónde se pinta un fondo, que no siempre es la caja a la que pertenece: el de `<html>` llena la ventana, y el de una fila va celda a celda.
#[derive(Clone, Copy)]
pub(super) struct Backdrop {
    /// La caja respecto a la que se coloca.
    pub origin: Frame,
    /// Si está, solo se pinta aquí, y no en la caja de `background-clip`.
    pub area: Option<Rect>,
}

/// Las copias de una imagen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tiling {
    /// Lo que mide cada una.
    tile: Size,
    /// Lo que hay del principio de una al de la siguiente.
    step: Size,
    /// La esquina de una de ellas.
    origin: Point,
    /// Donde se ven.
    area: Rect,
}

/// Una capa de fondo o de máscara.
struct ImageLayer<'s> {
    image: &'s Image,
    size: &'s BackgroundSize,
    position: (&'s LengthOrPercentage, &'s LengthOrPercentage),
    repeat: RepeatStyle,
    /// Respecto a qué se coloca.
    positioning: Rect,
    /// Dónde se ve.
    clip: (Rect, Radii),
}

impl Painter<'_> {
    /// El color y las imágenes de fondo de una caja.
    pub(super) fn background(&mut self, style: &ComputedStyle, frame: &Frame, place: &Place, at: &Backdrop) {
        self.background_on(style, frame, place, at, None);
    }

    /// El fondo de la página, que se coloca respecto a `origin`. El color y las imágenes fijas llenan la ventana, `window`, y no se mueven: si al
    /// desplazarla se acaba lo que hay escrito se sigue viendo ese color. Las demás van con la página y llenan todo lo que se puede recorrer.
    pub(super) fn canvas_background(&mut self, style: &ComputedStyle, origin: &Frame, window: &Place) {
        let tree = self.tree;
        let content = self.inside(tree.root(), window);
        let ((min, max), view) = (tree[tree.root()].scroll_range(), tree[tree.root()].border_box());
        let all = Rect::from_edges(min.x, min.y, max.x + view.right(), max.y + view.bottom()).translate(content.at);
        let backdrop = Backdrop { origin: *origin, area: Some(all.to_f32()) };
        self.background_on(style, origin, &content, &backdrop, Some(window));
    }

    /// Un fondo. Con `window`, lo que no se mueve con lo demás se pinta ahí y la llena.
    fn background_on(
        &mut self,
        style: &ComputedStyle,
        frame: &Frame,
        place: &Place,
        at: &Backdrop,
        window: Option<&Place>,
    ) {
        let color = style.background_color().to_srgb(*style.color());
        let images = style.background_image();
        let has_images = images.iter().any(|image| !matches!(image, NoneOr::None));
        if color.is_transparent() && !has_images {
            return;
        }
        let area_of = |clip: BackgroundClip| match (at.area, clip) {
            (Some(area), _) => (area, SQUARE),
            (_, BackgroundClip::PaddingBox) => frame.padding_box(),
            (_, BackgroundClip::ContentBox) => frame.content_box(),
            _ => frame.border_box(),
        };
        let blends = has_images && style.background_blend_mode().iter().any(|b| b.as_str() != "normal");
        if blends {
            self.out.begin(place.space, place.clip, Group::default());
        }
        let last = images.len().saturating_sub(1);
        let (rect, radii) = area_of(*style.background_clip().cycled(last));
        if let Some(window) = window {
            self.fill(window, Shape::Rect(self.viewport()), color);
        } else if rect.width > 0.0 && rect.height > 0.0 {
            self.fill(place, Shape::rounded(rect, radii), color);
        }
        for i in (0..images.len()).rev() {
            let NoneOr::Value(image) = &images[i] else { continue };
            let origin = match style.background_origin().cycled(i) {
                BackgroundOrigin::BorderBox => at.origin.rect,
                BackgroundOrigin::PaddingBox => at.origin.padding_box().0,
                BackgroundOrigin::ContentBox => at.origin.content_box().0,
            };
            let clip = area_of(*style.background_clip().cycled(i));
            // Dentro de algo transformado no hay nada fijo.
            let is_fixed =
                *style.background_attachment().cycled(i) == Attachment::Fixed && self.plane(place.space).is_upright;
            let layer = ImageLayer {
                image,
                size: style.background_size().cycled(i),
                position: (style.background_position_x().cycled(i), style.background_position_y().cycled(i)),
                repeat: *style.background_repeat().cycled(i),
                positioning: if is_fixed { self.viewport() } else { origin },
                clip: if is_fixed { (self.viewport(), SQUARE) } else { clip },
            };
            let blend = BlendMode::from_name(style.background_blend_mode().cycled(i).as_str()).unwrap_or_default();
            if blend != BlendMode::SourceOver {
                self.out.begin(
                    place.space,
                    place.clip,
                    Group { layer: Layer { blend, ..Layer::default() }, ..Group::default() },
                );
            }
            match window {
                _ if !is_fixed => self.image_layer(style, &layer, place),
                Some(window) => self.image_layer(style, &layer, window),
                None => {
                    // La imagen no se mueve de su sitio en la ventana. Lo que se mueve es la caja por la que se ve.
                    let (area, radii) = clip;
                    let clip = self.out.clip(self.cut_clip(place), place.space, Shape::rounded(area, radii));
                    let window = Place { space: SpaceId::default(), at: Point::default(), clip, column: None };
                    self.image_layer(style, &layer, &window);
                }
            }
            if blend != BlendMode::SourceOver {
                self.out.end();
            }
        }
        if blends {
            self.out.end();
        }
    }

    pub(super) fn viewport(&self) -> Rect {
        let tree = self.tree;
        tree[tree.root()].border_box().to_f32()
    }

    /// Las imágenes de `mask`, de abajo arriba, combinadas entre sí.
    pub(super) fn mask_layers(&mut self, id: BoxId, place: &Place, borrowed: Option<&(Arc<Effects>, SpaceId)>) {
        let tree = self.tree;
        let b = &tree[id];
        let style = &*b.style;
        let rect = border_box(tree, id);
        let rect = self.snap(self.stretched(rect.translate(place.at), place));
        let frame = Frame::new(rect, style, b.border.map(|v| v.to_f32()), b.padding.map(|v| v.to_f32()));
        let images = style.mask_image();
        for i in (0..images.len()).rev() {
            let NoneOr::Value(image) = &images[i] else { continue };
            let positioning = match style.mask_origin().cycled(i) {
                MaskOrigin::PaddingBox => frame.padding_box().0,
                MaskOrigin::ContentBox | MaskOrigin::FillBox => frame.content_box().0,
                _ => frame.rect,
            };
            let clip = match style.mask_clip().cycled(i) {
                MaskClip::PaddingBox => frame.padding_box(),
                MaskClip::ContentBox | MaskClip::FillBox => frame.content_box(),
                MaskClip::NoClip => (rect.outset(Sides::all(FAR_AROUND)), SQUARE),
                _ => frame.border_box(),
            };
            let layer = ImageLayer {
                image,
                size: style.mask_size().cycled(i),
                position: (style.mask_position_x().cycled(i), style.mask_position_y().cycled(i)),
                repeat: *style.mask_repeat().cycled(i),
                positioning,
                clip,
            };
            // La de abajo del todo no tiene con qué combinarse.
            let is_lowest = images[i + 1..].iter().all(|image| matches!(image, NoneOr::None));
            let blend = match style.mask_composite().cycled(i).operation() {
                _ if is_lowest => BlendMode::SourceOver,
                MaskComposite::Add => BlendMode::SourceOver,
                MaskComposite::Subtract => BlendMode::SourceOut,
                MaskComposite::Intersect => BlendMode::SourceIn,
                MaskComposite::Exclude => BlendMode::Xor,
            };
            // Un `<mask>` del documento se dibuja en su sitio, sin repetirse ni encajar en nada.
            let element = borrowed.filter(|(effects, _)| effects.mask(i).is_some());
            let is_own_luminance = element.and_then(|(effects, _)| effects.mask(i)).is_some_and(|(_, own)| own);
            let filters = if is_luminance(style, i, is_own_luminance) { vec![Filter::Luminance] } else { Vec::new() };
            let layer_group = Layer { blend, filters, ..Layer::default() };
            let is_mask = matches!(blend, BlendMode::SourceOut | BlendMode::SourceIn);
            self.out.begin(place.space, place.clip, Group { layer: layer_group, is_mask, ..Group::default() });
            match element {
                Some(element) => self.mask_element(element, i),
                None => self.image_layer(style, &layer, place),
            }
            self.out.end();
        }
    }

    // ------------------------------------------------------------------------------------------ imágenes

    /// Lo que mide una imagen por sí misma.
    pub(super) fn natural_size(&self, image: &Image) -> NaturalSize {
        let Some((image, density)) = image.select(self.scene.scale, is_supported) else {
            return NaturalSize::default();
        };
        match image {
            Image::Url(url) => match self.scene.source.image(url) {
                Some(Picture::Bitmap(bitmap)) => {
                    NaturalSize::new(Size::new(bitmap.width() as f32 / density, bitmap.height() as f32 / density))
                }
                Some(Picture::Drawing(drawing)) => drawing.natural_size(),
                _ => NaturalSize::default(),
            },
            Image::CrossFade(from, to, amount) => {
                let (a, b) = (self.natural_size(from), self.natural_size(to));
                let mix = |a: Option<f32>, b: Option<f32>| Some(a? + (b? - a?) * amount);
                let (width, height) = (mix(a.width, b.width), mix(a.height, b.height));
                NaturalSize { width, height, ratio: width.zip(height).map(|(w, h)| Size::new(w, h)) }
            }
            _ => NaturalSize::default(),
        }
    }

    /// Una imagen de la hoja de estilos, para dibujarla con ese tamaño. `None` si no hay nada que dibujar.
    pub(super) fn picture(&self, style: &ComputedStyle, image: &Image, size: Size) -> Option<Picture> {
        let (image, _) = image.select(self.scene.scale, is_supported)?;
        let solid = |color| Picture::Drawing(Arc::new(Solid(color)));
        Some(match image {
            Image::Url(url) => self.scene.source.image(url)?,
            Image::Gradient(gradient) => match gradients::convert(&gradient.resolve(size, *style.color())) {
                Ok(gradient) => Picture::Gradient(Arc::new(gradient)),
                Err(color) => solid(color),
            },
            Image::Solid(color) => solid(color.to_srgb(*style.color())),
            Image::CrossFade(from, to, amount) => Picture::Drawing(Arc::new(CrossFade {
                from: self.picture(style, from, size),
                to: self.picture(style, to, size),
                amount: *amount,
            })),
            Image::Set(_) => return None,
        })
    }

    /// Una capa de fondo con todas sus copias.
    fn image_layer(&mut self, style: &ComputedStyle, layer: &ImageLayer<'_>, place: &Place) {
        let natural = self.natural_size(layer.image).scaled(style.effective_zoom());
        let tiling = tile_size(layer.size, layer.positioning.size(), natural)
            .and_then(|tile| arrange(layer, tile, |v| self.snap_edge(v)));
        let Some(tiling) = tiling else { return };
        let Some(picture) = self.picture(style, layer.image, tiling.tile) else { return };
        let (clip_rect, radii) = layer.clip;
        let mut clip = self.cut_clip(place);
        // Las esquinas del fondo solo cuentan si la imagen llega hasta ellas.
        let shape = if radii == SQUARE || tiling.area == clip_rect {
            Shape::rounded(tiling.area, if tiling.area == clip_rect { radii } else { SQUARE })
        } else {
            clip = self.out.clip(clip, place.space, Shape::rounded(clip_rect, radii));
            Shape::Rect(tiling.area)
        };
        let sampling = sampling(style);
        let tile = Rect::from_parts(tiling.origin, tiling.tile);
        let is_single = tile.contains_rect(&tiling.area);
        if is_single {
            self.draw_picture(place, clip, picture, tile, shape, sampling);
            return;
        }
        let tiles = Tiles {
            picture,
            size: tiling.tile,
            step: tiling.step,
            origin: tiling.origin,
            sampling,
            drawn: OnceLock::new(),
        };
        self.out.add(place.space, clip, Draw::Fill(shape, Paint::Tiles(Arc::new(tiles))));
    }

    /// Dibuja una sola copia de una imagen en `target`, y de ella solo lo que cae dentro de `shape`.
    pub(super) fn draw_picture(
        &mut self,
        place: &Place,
        mut clip: crate::list::ClipId,
        picture: Picture,
        target: Rect,
        shape: Shape,
        sampling: Sampling,
    ) {
        if let Picture::Gradient(gradient) = picture {
            // Un degradado se calcula desde la esquina de su caja: se lleva hasta ella con coordenadas propias.
            let at = target.origin();
            let space = self.shifted(place.space, at);
            let shape = moved(&shape, Point::new(-at.x, -at.y));
            self.out.add(space, clip, Draw::Fill(shape, Paint::Gradient(gradient)));
            return;
        }
        if shape != Shape::Rect(target) {
            clip = self.out.clip(clip, place.space, shape);
        }
        let draw = match picture {
            Picture::Bitmap(image) => Draw::Image { source: image.rect().to_f32(), image, target, sampling },
            Picture::Drawing(drawing) => Draw::Drawing(drawing, target),
            Picture::Film(film) => Draw::Film { film, target, sampling, is_floating: false },
            Picture::Page { image, films } => {
                for (film, part) in films.iter() {
                    let target = Rect::new(
                        target.x + part.x * target.width,
                        target.y + part.y * target.height,
                        part.width * target.width,
                        part.height * target.height,
                    );
                    self.out.add(
                        place.space,
                        clip,
                        Draw::Film { film: film.clone(), target, sampling, is_floating: false },
                    );
                }
                Draw::Image { source: image.rect().to_f32(), image, target, sampling }
            }
            Picture::Gradient(_) => return,
        };
        self.out.add(place.space, clip, draw);
    }

    // ------------------------------------------------------------------------------------------ bordes con imagen

    /// `border-image`. Falso si la imagen no está, y entonces se pinta el borde de siempre.
    pub(super) fn border_image(&mut self, style: &ComputedStyle, image: &Image, frame: &Frame, place: &Place) -> bool {
        let border = [frame.border.top, frame.border.right, frame.border.bottom, frame.border.left];
        let outsets = &style.border_image_outset().0;
        let outset: [f32; 4] = std::array::from_fn(|i| match &outsets[i] {
            BorderImageOutset::Number(factor) => factor * border[i],
            BorderImageOutset::Length(length) => length.0,
        });
        let area = frame.rect.outset(Sides::new(outset[0], outset[1], outset[2], outset[3]));
        // Una imagen sin medidas propias toma las de la zona que ocupa.
        let size = natural_or(self.natural_size(image), area.size());
        let Some(picture) = self.picture(style, image, size) else { return false };
        let (sheet, zoom) = match &picture {
            // Se calcula en cada trozo: de un degradado del tamaño de la caja suele verse solo la orilla, y hacerlo entero cuesta cien veces más.
            Picture::Gradient(gradient) => (Sheet::Gradient(gradient.clone()), Point::new(1.0, 1.0)),
            _ => {
                let Some(bitmap) = self.as_bitmap(&picture, size) else { return false };
                let zoom = Point::new(bitmap.width() as f32 / size.width, bitmap.height() as f32 / size.height);
                (Sheet::Bitmap(bitmap), zoom)
            }
        };

        let slice = style.border_image_slice();
        let sides = [size.height, size.width, size.height, size.width];
        let cut: [f32; 4] = std::array::from_fn(|i| slice.edges.0[i].resolve(sides[i]).clamp(0.0, sides[i]));
        let widths = &style.border_image_width().0;
        let limits = [area.height, area.width, area.height, area.width];
        let mut width: [f32; 4] = std::array::from_fn(|i| match &widths[i] {
            // También con una imagen sin medidas propias, que según CSS tendría que tomar lo que mide el borde: Chromium no lo hace.
            BorderImageWidth::Auto => cut[i],
            BorderImageWidth::Number(factor) => factor * border[i],
            BorderImageWidth::Length(length) => length.resolve(limits[i]),
        });
        // Si los de dos lados opuestos no caben, menguan todos.
        let fit = (area.width / (width[1] + width[3])).min(area.height / (width[0] + width[2]));
        if fit < 1.0 {
            width.iter_mut().for_each(|w| *w *= fit);
        }
        let repeat = style.border_image_repeat();
        let snapped = |v: f32| self.snap_edge(v);
        let (x, y) = (
            [area.x, snapped(area.x + width[3]), snapped(area.right() - width[1]), area.right()],
            [area.y, snapped(area.y + width[0]), snapped(area.bottom() - width[2]), area.bottom()],
        );
        let (from_x, from_y) = (
            [0.0, cut[3], size.width - cut[1], size.width].map(|v| v * zoom.x),
            [0.0, cut[0], size.height - cut[2], size.height].map(|v| v * zoom.y),
        );
        let sampling = sampling(style);
        for row in 0..3 {
            for column in 0..3 {
                if (row, column) == (1, 1) && !slice.fill {
                    continue;
                }
                let source = Rect::from_edges(from_x[column], from_y[row], from_x[column + 1], from_y[row + 1]);
                let target = Rect::from_edges(x[column], y[row], x[column + 1], y[row + 1]);
                if !(source.width > 0.0 && source.height > 0.0 && target.width > 0.0 && target.height > 0.0) {
                    continue;
                }
                // Un lado se escala con el grosor del borde. El centro, con los de arriba y de la izquierda.
                let ratio = |to: f32, from: f32| if from > 0.0 && to > 0.0 { Some(to / from) } else { None };
                let across = match (row, column) {
                    (0 | 2, 1) => ratio(target.height, source.height),
                    (1, 1) => ratio(width[0], cut[0] * zoom.y).or(ratio(width[2], cut[2] * zoom.y)),
                    _ => None,
                };
                let down = match (row, column) {
                    (1, 0 | 2) => ratio(target.width, source.width),
                    (1, 1) => ratio(width[3], cut[3] * zoom.x).or(ratio(width[1], cut[1] * zoom.x)),
                    _ => None,
                };
                let horizontal = if column == 1 { repeat.first } else { BorderImageFill::Stretch };
                let vertical = if row == 1 { repeat.second } else { BorderImageFill::Stretch };
                let (w, first_x, step_x) =
                    spread(horizontal, source.width * across.unwrap_or(1.0 / zoom.x), target.width);
                let (h, first_y, step_y) =
                    spread(vertical, source.height * down.unwrap_or(1.0 / zoom.y), target.height);
                let clip = self.cut_clip(place);
                let clip = self.out.clip(clip, place.space, Shape::Rect(target));
                let count =
                    |first: f32, step: f32, length: f32| ((length - first) / step).ceil().clamp(0.0, 2000.0) as u32;
                for j in 0..count(first_y, step_y, target.height) {
                    for i in 0..count(first_x, step_x, target.width) {
                        let at = Point::new(first_x + i as f32 * step_x, first_y + j as f32 * step_y);
                        let copy = Rect::new(target.x + at.x, target.y + at.y, w, h);
                        self.out.add(place.space, clip, sheet.draw(source, copy, sampling));
                    }
                }
            }
        }
        true
    }

    /// Una imagen en píxeles, con la resolución de la pantalla si no los tiene de por sí. Un degradado no los necesita.
    fn as_bitmap(&self, picture: &Picture, size: Size) -> Option<Arc<Surface>> {
        let drawing = match picture {
            Picture::Bitmap(bitmap) | Picture::Page { image: bitmap, .. } => return Some(bitmap.clone()),
            Picture::Film(film) => return film.bitmap(),
            Picture::Gradient(_) => return None,
            Picture::Drawing(drawing) => drawing,
        };
        let side = |v: f32| (v * self.scene.scale).ceil().clamp(1.0, 4096.0) as u32;
        let mut sheet = Surface::try_new(side(size.width), side(size.height))?;
        let (w, h) = (sheet.width() as f32, sheet.height() as f32);
        let mut canvas = Canvas::new(&mut sheet);
        canvas.set_transform(Affine::scale(w / size.width.max(1e-3), h / size.height.max(1e-3)));
        drawing.draw(&mut canvas, size);
        drop(canvas);
        Some(Arc::new(sheet))
    }

    pub(super) fn snap_edge(&self, v: f32) -> f32 {
        (v * self.scene.scale + 0.5).floor() / self.scene.scale
    }
}

/// De dónde salen los nueve trozos de `border-image`.
enum Sheet {
    Bitmap(Arc<Surface>),
    Gradient(Arc<Gradient>),
}

impl Sheet {
    /// Lo que hay en `source`, estirado hasta llenar `target`.
    fn draw(&self, source: Rect, target: Rect, sampling: Sampling) -> Draw {
        match self {
            Sheet::Bitmap(image) => Draw::Image { image: image.clone(), source, target, sampling },
            Sheet::Gradient(gradient) => {
                let stretch = Affine::scale(target.width / source.width, target.height / source.height);
                let through = Affine::translate(target.x, target.y)
                    .then_inner(&stretch)
                    .then_inner(&Affine::translate(-source.x, -source.y));
                let gradient = Gradient::clone(gradient).moved(&through);
                Draw::Fill(Shape::Rect(target), Paint::Gradient(Arc::new(gradient)))
            }
        }
    }
}

/// Reparte las copias de un lado de `border-image`: lo que mide cada una, dónde empieza la primera y cada cuánto va otra.
fn spread(fill: BorderImageFill, tile: f32, length: f32) -> (f32, f32, f32) {
    let tile = if tile > 0.0 { tile } else { length };
    match fill {
        BorderImageFill::Stretch => (length, 0.0, length),
        BorderImageFill::Repeat => {
            // Una copia queda centrada, y desde ella se repite hacia los dos lados.
            let middle = (length - tile) / 2.0;
            (tile, middle - (middle / tile).ceil() * tile, tile)
        }
        BorderImageFill::Round => {
            let tile = length / (length / tile).round().max(1.0);
            (tile, 0.0, tile)
        }
        BorderImageFill::Space => {
            let count = (length / tile + 1e-3).floor();
            if count < 1.0 {
                return (tile, length, length);
            }
            let gap = (length - count * tile) / (count + 1.0);
            (tile, gap, tile + gap)
        }
    }
}

/// `image-rendering`.
pub(super) fn sampling(style: &ComputedStyle) -> Sampling {
    match style.image_rendering() {
        ImageRendering::Pixelated | ImageRendering::CrispEdges => Sampling::Nearest,
        _ => Sampling::Smooth,
    }
}

/// Los formatos que se saben leer.
fn is_supported(mime: &str) -> bool {
    ["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp", "image/svg+xml", "image/x-icon"].contains(&mime)
}

fn moved(shape: &Shape, by: Point) -> Shape {
    match shape {
        Shape::Rect(r) => Shape::Rect(r.translate(by)),
        Shape::Rounded(r, radii) => Shape::Rounded(r.translate(by), *radii),
        Shape::Path(path, rule) => {
            Shape::Path(Arc::new(path.transform(&faro_base::Affine::translate(by.x, by.y))), *rule)
        }
    }
}

/// Las medidas naturales, y donde falten, las que salen de la proporción o las de la caja (CSS Images 3 §5.3).
fn natural_or(natural: NaturalSize, area: Size) -> Size {
    match (natural.width, natural.height, natural.aspect()) {
        (Some(w), Some(h), _) => Size::new(w, h),
        (Some(w), None, Some(ratio)) => Size::new(w, w / ratio),
        (None, Some(h), Some(ratio)) => Size::new(h * ratio, h),
        (Some(w), None, None) => Size::new(w, area.height),
        (None, Some(h), None) => Size::new(area.width, h),
        (None, None, Some(ratio)) => {
            let w = area.width.min(area.height * ratio);
            Size::new(w, w / ratio)
        }
        (None, None, None) => area,
    }
}

/// Lo que mide cada copia. `None` si no se ve.
fn tile_size(size: &BackgroundSize, area: Size, natural: NaturalSize) -> Option<Size> {
    let tile = match size {
        BackgroundSize::Size(AutoOr::Auto, AutoOr::Auto) => natural_or(natural, area),
        BackgroundSize::Size(width, height) => {
            let width = width.value().map(|w| w.resolve(area.width).max(0.0));
            let height = height.value().map(|h| h.resolve(area.height).max(0.0));
            match (width, height) {
                (Some(w), Some(h)) => Size::new(w, h),
                (Some(w), None) => {
                    let h = natural.aspect().map(|ratio| w / ratio).or(natural.height).unwrap_or(area.height);
                    Size::new(w, h)
                }
                (None, Some(h)) => {
                    let w = natural.aspect().map(|ratio| h * ratio).or(natural.width).unwrap_or(area.width);
                    Size::new(w, h)
                }
                (None, None) => area,
            }
        }
        BackgroundSize::Cover | BackgroundSize::Contain => match natural.aspect() {
            None => area,
            Some(ratio) => {
                let by_width = area.width / ratio;
                let fits = by_width <= area.height;
                if fits == matches!(size, BackgroundSize::Contain) {
                    // El lado que no manda se redondea al contener: así no queda un borde medio transparente.
                    let h = if matches!(size, BackgroundSize::Contain) { by_width.round().max(1.0) } else { by_width };
                    Size::new(area.width, h)
                } else {
                    let w = area.height * ratio;
                    let w = if matches!(size, BackgroundSize::Contain) { w.round().max(1.0) } else { w };
                    Size::new(w, area.height)
                }
            }
        },
    };
    (tile.width > 0.0 && tile.height > 0.0).then_some(tile)
}

/// Coloca las copias. `None` si ninguna cae en la zona que se pinta.
fn arrange(layer: &ImageLayer<'_>, mut tile: Size, snap: impl Fn(f32) -> f32) -> Option<Tiling> {
    let (area, clip) = (layer.positioning, layer.clip.0);
    let (mut repeat_x, mut repeat_y) = (layer.repeat.x, layer.repeat.y);
    let is_auto = |side: usize| match layer.size {
        BackgroundSize::Size(w, h) => [w, h][side].is_keyword(),
        _ => false,
    };
    let ratio = tile.width / tile.height;
    if repeat_x == Repeat::Round && area.width > 0.0 {
        tile.width = area.width / (area.width / tile.width).round().max(1.0);
        if is_auto(1) && repeat_y != Repeat::Round {
            tile.height = tile.width / ratio;
        }
    }
    if repeat_y == Repeat::Round && area.height > 0.0 {
        tile.height = area.height / (area.height / tile.height).round().max(1.0);
        if is_auto(0) && repeat_x != Repeat::Round {
            tile.width = tile.height * ratio;
        }
    }
    let mut gap = Size::new(0.0, 0.0);
    let space = |repeat: &mut Repeat, length: f32, tile: f32| {
        if *repeat != Repeat::Space {
            return None;
        }
        let count = (length / tile + 1e-4).floor();
        if count < 2.0 {
            *repeat = Repeat::NoRepeat;
            return None;
        }
        Some((length - count * tile) / (count - 1.0))
    };
    let (space_x, space_y) =
        (space(&mut repeat_x, area.width, tile.width), space(&mut repeat_y, area.height, tile.height));
    let mut at = Point::new(
        layer.position.0.resolve(area.width - tile.width),
        layer.position.1.resolve(area.height - tile.height),
    );
    if let Some(space) = space_x {
        (gap.width, at.x) = (space, 0.0);
    }
    if let Some(space) = space_y {
        (gap.height, at.y) = (space, 0.0);
    }
    let mut origin = area.origin() + at;
    let mut shown = clip;
    if repeat_x == Repeat::NoRepeat {
        let (left, right) = (snap(origin.x), snap(origin.x + tile.width));
        (origin.x, tile.width) = (left, if right > left { right - left } else { tile.width });
        shown = shown.intersect(&Rect::new(left, shown.y, tile.width, shown.height))?;
    }
    if repeat_y == Repeat::NoRepeat {
        let (top, bottom) = (snap(origin.y), snap(origin.y + tile.height));
        (origin.y, tile.height) = (top, if bottom > top { bottom - top } else { tile.height });
        shown = shown.intersect(&Rect::new(shown.x, top, shown.width, tile.height))?;
    }
    if shown.is_empty() {
        return None;
    }
    // La copia que cubre la esquina de lo que se ve: con ella se sabe si basta con dibujar una.
    let step = Size::new(tile.width + gap.width, tile.height + gap.height);
    if repeat_x != Repeat::NoRepeat {
        origin.x += ((shown.x - origin.x) / step.width).floor() * step.width;
    }
    if repeat_y != Repeat::NoRepeat {
        origin.y += ((shown.y - origin.y) / step.height).floor() * step.height;
    }
    Some(Tiling { tile, step, origin, area: shown })
}

/// Un color liso.
struct Solid(faro_base::Color);

impl Drawing for Solid {
    fn draw(&self, canvas: &mut Canvas<'_>, size: Size) {
        canvas.fill_rect(Rect::new(0.0, 0.0, size.width, size.height), self.0);
    }
}

/// Una imagen a medio camino de convertirse en otra.
struct CrossFade {
    from: Option<Picture>,
    to: Option<Picture>,
    amount: f32,
}

impl Drawing for CrossFade {
    fn draw(&self, canvas: &mut Canvas<'_>, size: Size) {
        canvas.push_layer(&Layer::default());
        for (picture, weight) in [(&self.from, 1.0 - self.amount), (&self.to, self.amount)] {
            let Some(picture) = picture else { continue };
            // Los pesos se suman: donde las dos son opacas, la mezcla también lo es.
            canvas.push_layer(&Layer { opacity: weight, blend: BlendMode::Plus, ..Layer::default() });
            draw_picture(canvas, picture, size, &faro_gfx::ImageOptions::default());
            canvas.pop_layer();
        }
        canvas.pop_layer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERCENT: fn(f32) -> LengthOrPercentage = LengthOrPercentage::Percentage;

    fn run(size: BackgroundSize, at: [LengthOrPercentage; 2], repeat: Repeat, natural: NaturalSize) -> Tiling {
        let image = Image::Solid(faro_css::values::Color::CurrentColor);
        let layer = ImageLayer {
            image: &image,
            size: &size,
            position: (&at[0], &at[1]),
            repeat: RepeatStyle { x: repeat, y: repeat },
            positioning: Rect::new(10.0, 20.0, 100.0, 50.0),
            clip: (Rect::new(0.0, 10.0, 120.0, 70.0), SQUARE),
        };
        let tile = tile_size(&size, layer.positioning.size(), natural).unwrap();
        arrange(&layer, tile, |v| (v + 0.5).floor()).unwrap()
    }

    fn natural(w: f32, h: f32) -> NaturalSize {
        NaturalSize::new(Size::new(w, h))
    }

    #[test]
    fn sin_repetir_la_posicion_reparte_lo_que_sobra() {
        let t = run(BackgroundSize::AUTO, [PERCENT(50.0), PERCENT(100.0)], Repeat::NoRepeat, natural(20.0, 10.0));
        assert_eq!(t.area, Rect::new(50.0, 60.0, 20.0, 10.0));
    }

    #[test]
    fn repetida_llena_la_zona_y_conserva_la_fase() {
        let t = run(BackgroundSize::AUTO, [PERCENT(0.0), PERCENT(0.0)], Repeat::Repeat, natural(30.0, 30.0));
        assert_eq!(t.area, Rect::new(0.0, 10.0, 120.0, 70.0));
        assert_eq!(t.origin, Point::new(-20.0, -10.0), "una copia empieza en 10, 20 y las demás van detrás");
    }

    #[test]
    fn redondear_y_espaciar_caben_un_numero_entero_de_veces() {
        let t = run(BackgroundSize::AUTO, [PERCENT(0.0), PERCENT(0.0)], Repeat::Round, natural(30.0, 20.0));
        assert!((t.tile.width - 100.0 / 3.0).abs() < 1e-3 && t.tile.height == 25.0 || t.tile.height == 50.0 / 3.0);
        let t = run(BackgroundSize::AUTO, [PERCENT(0.0), PERCENT(0.0)], Repeat::Space, natural(30.0, 20.0));
        assert_eq!((t.step.width, t.step.height), (35.0, 30.0));
    }

    #[test]
    fn cubrir_y_contener_guardan_la_proporcion() {
        let zero = || [PERCENT(0.0), PERCENT(0.0)];
        let t = run(BackgroundSize::Cover, zero(), Repeat::NoRepeat, natural(10.0, 10.0));
        assert_eq!(t.tile, Size::new(100.0, 100.0));
        let t = run(BackgroundSize::Contain, zero(), Repeat::NoRepeat, natural(10.0, 10.0));
        assert_eq!(t.tile, Size::new(50.0, 50.0));
    }

    #[test]
    fn los_lados_de_un_borde_con_imagen() {
        assert_eq!(spread(BorderImageFill::Stretch, 10.0, 100.0), (100.0, 0.0, 100.0));
        assert_eq!(spread(BorderImageFill::Repeat, 30.0, 100.0), (30.0, -25.0, 30.0));
        assert_eq!(spread(BorderImageFill::Round, 30.0, 100.0), (100.0 / 3.0, 0.0, 100.0 / 3.0));
        assert_eq!(spread(BorderImageFill::Space, 30.0, 100.0), (30.0, 2.5, 32.5));
    }
}
