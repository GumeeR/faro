//! De la lista de dibujo a los píxeles.

use std::sync::Mutex;
use std::sync::PoisonError;

use faro_base::{Affine, Color, FillRule, Point, Rect, Sides, Size};
use faro_font::GlyphId;
use faro_gfx::{BlendMode, Canvas, Filter, ImageOptions, Mask, Pattern, Surface, Tile};
use faro_svg::ColorGlyphs;

use crate::glass::{Glass, Glasses, visible};
use crate::glyphs::GlyphCache;
use crate::list::{ClipId, DisplayList, Draw, Group, Paint, Picture, Shape, SpaceId, Text, Tiles};
use faro_svg::smoothing::{smoothed, tone};

/// Píxeles por debajo de los que no compensa repartir el trabajo.
const SMALL: i32 = 256 * 256;

/// Filas de cada franja. Los hilos se reparten las franjas según van acabando.
pub(crate) const BAND: u32 = 64;

/// Alto a partir del cual una letra se dibuja como una figura cualquiera, sin guardar su máscara.
const LARGE_GLYPH: f32 = 256.0;

/// Copias de un dibujo repetido que se dibujan una a una. Si hay más, se hace una lámina con una y se repite la lámina.
const FEW_TILES: f32 = 64.0;

/// Dibuja listas. Guarda las letras de un dibujo para el siguiente, así que conviene tener uno solo.
#[derive(Default)]
pub struct Rasterizer {
    glyphs: GlyphCache,
    emoji: ColorGlyphs,
}

impl Rasterizer {
    /// Uno sin nada guardado.
    pub fn new() -> Rasterizer {
        Rasterizer::default()
    }

    /// Dibuja una lista encima de lo que haya en una superficie, con `scale` píxeles por unidad de la página.
    pub fn draw(&self, list: &DisplayList, surface: &mut Surface, scale: f32) {
        let whole = Size::new(surface.width() as i32, surface.height() as i32);
        // Los cristales esmerilados se preparan antes, enteros: lo que se ve por uno depende de más filas que las de una franja.
        let mut glasses = Glasses::default();
        for (index, filters, shape) in visible(list, whole, scale) {
            let glass = self.glass(list, (surface, whole), scale, &glasses, (index, filters, shape));
            glasses.insert(index, glass);
        }
        let is_small = whole.width.saturating_mul(whole.height) < SMALL;
        in_parallel(surface.bands(BAND).collect(), is_small, |band| {
            let area = band.rect();
            self.play(list, &mut Canvas::on(band), area, scale, &glasses, None);
        });
    }

    /// Vuelve a dibujar una zona, en píxeles, de una superficie que ya tenía otra lista. Lo que hubiera en ella desaparece, así que queda como si se
    /// hubiera dibujado todo en una superficie vacía, siempre que fuera de la zona no haya cambiado nada: ver [`DisplayList::changes_since`].
    pub fn draw_part(&self, list: &DisplayList, surface: &mut Surface, scale: f32, area: Rect<i32>) {
        self.draw_parts(list, surface, scale, &[area]);
    }

    /// Lo mismo con varias zonas, que no se tienen que solapar.
    pub fn draw_parts(&self, list: &DisplayList, surface: &mut Surface, scale: f32, areas: &[Rect<i32>]) {
        let whole = Size::new(surface.width() as i32, surface.height() as i32);
        let mut glasses = Glasses::default();
        let empty = Surface::new(1, 1);
        for (index, filters, shape) in visible(list, whole, scale) {
            let place = Affine::scale(scale, scale).apply_rect(&list.items[index].bounds);
            if areas.iter().any(|area| place.intersect(&area.to_f32()).is_some()) {
                let glass = self.glass(list, (&empty, whole), scale, &glasses, (index, filters, shape));
                glasses.insert(index, glass);
            }
        }
        let is_small =
            areas.iter().map(|area| area.width.saturating_mul(area.height).max(0)).fold(0, i32::saturating_add) < SMALL;
        let is_touched = |band: &Tile<'_>| areas.iter().any(|area| band.rect().intersect(area).is_some());
        in_parallel(surface.bands(BAND).filter(is_touched).collect(), is_small, |mut band| {
            for area in areas {
                let Some(mut part) = band.part(*area) else { continue };
                let rect = part.rect();
                if list.cover(rect.to_f32(), scale, None).is_none() {
                    part.clear();
                }
                self.play(list, &mut Canvas::on(part), rect, scale, &glasses, None);
            }
        });
    }

    /// Prepara un cristal: dibuja lo que tiene detrás, encima de lo que ya hubiera en la superficie, y lo filtra.
    fn glass(
        &self,
        list: &DisplayList,
        (surface, whole): (&Surface, Size<i32>),
        scale: f32,
        glasses: &Glasses,
        (index, filters, shape): (usize, &[Filter], &Shape),
    ) -> Option<Glass> {
        let to_device = Affine::scale(scale, scale).then_inner(&list.space(list.items[index].space));
        let bounds = to_device.apply_rect(&shape_bounds(shape)?).round_out();
        let bounds = bounds.intersect(&Rect::new(0, 0, whole.width, whole.height))?;
        let mut under = Surface::try_new(bounds.width as u32, bounds.height as u32)?;
        let is_small = bounds.width.saturating_mul(bounds.height) < SMALL;
        in_parallel(under.bands(BAND).collect(), is_small, |mut band| {
            let own = band.rect();
            let area = Rect::new(bounds.x + own.x, bounds.y + own.y, own.width, own.height);
            let Some(mut behind) = Surface::try_new(area.width as u32, area.height as u32) else { return };
            behind.copy_from(surface, Point::new(-area.x, -area.y));
            let mut canvas = Canvas::on(behind.as_tile_of(Point::new(area.x, area.y), whole));
            self.play(list, &mut canvas, area, scale, glasses, Some(index));
            if let Some(seen) = canvas.snapshot(area) {
                band.copy_from(&seen);
            }
        });
        Glass::new(under, Point::new(bounds.x, bounds.y), filters, to_device.mean_scale())
    }

    /// Dibuja en un lienzo lo que toca una zona, en píxeles. Con `stop`, solo lo que va antes de ese elemento, y deja abierta la capa en la que está.
    fn play(
        &self,
        list: &DisplayList,
        canvas: &mut Canvas<'_>,
        area: Rect<i32>,
        scale: f32,
        glasses: &Glasses,
        stop: Option<usize>,
    ) {
        let area = area.to_f32();
        let zoom = Affine::scale(scale, scale);
        let mut player = Player {
            glyphs: &self.glyphs,
            emoji: &self.emoji,
            list,
            zoom,
            frames: vec![Frame { base: ClipId::default(), clips: Vec::new() }],
            path: Vec::new(),
            leaves_holes: stop.is_none(),
        };
        // Lo que está debajo de algo opaco que ocupa toda la zona no se va a ver.
        let mut at = list.cover(area, scale, stop).unwrap_or(0);
        while let Some(item) = list.items.get(at).filter(|_| stop.is_none_or(|stop| at < stop)) {
            at += 1;
            let is_near = zoom.apply_rect(&item.bounds).outset(Sides::all(1.0)).intersect(&area).is_some();
            match &item.draw {
                Draw::Begin(group) if is_near => {
                    player.set_clip(canvas, item.clip);
                    player.begin(canvas, item.space, item.clip, group, glasses.get(at - 1));
                }
                Draw::Begin(group) => at = group.end + 1,
                Draw::End => player.end(canvas),
                _ if is_near => {
                    player.set_clip(canvas, item.clip);
                    let to_device = player.to_device(item.space);
                    canvas.set_transform(to_device);
                    player.draw(canvas, &item.draw, &to_device);
                }
                _ => {}
            }
        }
    }
}

/// Hace un trabajo con cada franja, repartiéndolas entre varios hilos si hay bastante que hacer.
fn in_parallel(bands: Vec<Tile<'_>>, is_small: bool, work: impl Fn(Tile<'_>) + Sync) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8)).min(bands.len());
    if threads < 2 || is_small {
        return bands.into_iter().for_each(work);
    }
    let queue = Mutex::new(bands.into_iter());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let band = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                    let Some(band) = band else { break };
                    work(band);
                }
            });
        }
    });
}

/// Los recortes que hay puestos dentro de un grupo.
struct Frame {
    /// El que recorta al grupo, que así ya recorta a todo lo que lleva dentro.
    base: ClipId,
    /// Los que se han añadido, de fuera adentro.
    clips: Vec<ClipId>,
}

struct Player<'a> {
    glyphs: &'a GlyphCache,
    emoji: &'a ColorGlyphs,
    list: &'a DisplayList,
    zoom: Affine,
    /// Uno por grupo abierto, y el de fuera de todos.
    frames: Vec<Frame>,
    path: Vec<ClipId>,
    /// Falso para lo que se ve a través de un cristal: ahí los vídeos que flotan también se dibujan.
    leaves_holes: bool,
}

impl Player<'_> {
    fn to_device(&self, space: SpaceId) -> Affine {
        self.zoom.then_inner(&self.list.space(space))
    }

    /// Deja puestos justo los recortes de un elemento, reutilizando los que comparte con el anterior.
    fn set_clip(&mut self, canvas: &mut Canvas<'_>, wanted: ClipId) {
        let Some(frame) = self.frames.last() else { return };
        self.list.clips_between(frame.base, wanted, &mut self.path);
        let same = frame.clips.iter().zip(&self.path).take_while(|(a, b)| a == b).count();
        let (excess, missing) = (frame.clips.len() - same, self.path.split_off(same));
        (0..excess).for_each(|_| canvas.restore());
        for id in &missing {
            let node = self.list.clip(*id);
            canvas.save();
            canvas.set_transform(self.to_device(node.space));
            clip_to(canvas, &node.shape);
        }
        if let Some(frame) = self.frames.last_mut() {
            frame.clips.truncate(same);
            frame.clips.extend(missing);
        }
    }

    fn begin(&mut self, canvas: &mut Canvas<'_>, space: SpaceId, clip: ClipId, group: &Group, glass: Option<&Glass>) {
        canvas.set_transform(self.to_device(space));
        canvas.push_layer(&group.layer);
        if let (Some(glass), Some((_, shape))) = (glass, &group.backdrop) {
            canvas.save();
            clip_to(canvas, shape);
            glass.draw(canvas);
            canvas.restore();
        }
        self.frames.push(Frame { base: self.list.around(clip, group), clips: Vec::new() });
    }

    fn end(&mut self, canvas: &mut Canvas<'_>) {
        if self.frames.len() > 1 {
            // Al cerrar la capa se recupera el estado que había al abrirla, con sus recortes.
            canvas.pop_layer();
            self.frames.pop();
        }
    }

    fn draw(&self, canvas: &mut Canvas<'_>, draw: &Draw, to_device: &Affine) {
        match draw {
            Draw::Fill(shape, paint) => match paint {
                Paint::Color(color) => fill(canvas, shape, *color),
                Paint::Gradient(gradient) => fill(canvas, shape, &**gradient),
                Paint::Tiles(tiles) => self.tiles(canvas, shape, tiles, to_device),
            },
            Draw::Stroke(path, stroke, paint) => match paint {
                Paint::Color(color) => canvas.stroke_path(path, stroke, *color),
                Paint::Gradient(gradient) => canvas.stroke_path(path, stroke, &**gradient),
                // Nadie dibuja líneas con azulejos.
                Paint::Tiles(_) => {}
            },
            Draw::Image { image, source, target, sampling } => {
                canvas.draw_image(image, *source, *target, &ImageOptions { sampling: *sampling, strict: true });
            }
            Draw::Film { target, is_floating: true, .. } if self.leaves_holes => {
                canvas.save();
                canvas.set_blend(BlendMode::DestinationOut);
                canvas.fill_rect(*target, Color::BLACK);
                canvas.restore();
            }
            Draw::Film { film, target, sampling, .. } => {
                if let Some(image) = film.bitmap() {
                    let options = ImageOptions { sampling: *sampling, strict: true };
                    canvas.draw_image(&image, image.rect().to_f32(), *target, &options);
                }
            }
            Draw::Drawing(drawing, target) => {
                canvas.save();
                canvas.clip_rect(*target);
                canvas.concat(&Affine::translate(target.x, target.y));
                drawing.draw(canvas, target.size());
                canvas.restore();
            }
            Draw::Shadow(rect, radii, shadow) => canvas.draw_box_shadow(*rect, *radii, shadow),
            Draw::Text(text) => self.text(canvas, text, to_device),
            Draw::Begin(_) | Draw::End => {}
        }
    }

    fn text(&self, canvas: &mut Canvas<'_>, text: &Text, to_device: &Affine) {
        // Una fuente en color puede tener también letras corrientes. Entre unas y otras no importa el orden: apenas se solapan.
        let plain: Vec<(GlyphId, Point)>;
        let glyphs = if text.font.has_color() {
            let is_plain =
                |(glyph, at): &&(GlyphId, Point)| !self.emoji.draw(canvas, &text.font, *glyph, *at, text.color);
            plain = text.glyphs.iter().filter(is_plain).copied().collect();
            &plain[..]
        } else {
            &text.glyphs[..]
        };
        if glyphs.is_empty() {
            return;
        }
        let scale = to_device.mean_scale();
        let size = text.font.size() * scale;
        // Con una transformación que estira o tuerce mucho, la escala media es pequeña y las máscaras ocuparían cientos de megas.
        let stretch = to_device.a.hypot(to_device.b).max(to_device.c.hypot(to_device.d));
        if size.max(text.font.size() * stretch) > LARGE_GLYPH {
            for (glyph, at) in glyphs {
                let outline = text.font.outline(*glyph);
                let place = Affine::translate(at.x, at.y);
                let path = if text.is_smooth {
                    smoothed(&outline, size, scale).transform(&place)
                } else {
                    outline.transform(&place)
                };
                canvas.fill_path(&path, FillRule::NonZero, text.color);
            }
            return;
        }
        let tone = text.is_smooth.then(|| tone(text.color));
        // De una línea larga puede hacer falta solo un trozo.
        let reach = 2.0 * size.max(text.font.size() * stretch);
        let seen = canvas.clip_bounds().to_f32().outset(Sides::all(reach));
        let near = glyphs.iter().filter(|(_, at)| seen.contains(to_device.apply(*at)));
        let masks: Vec<_> = near.map(|(glyph, at)| self.glyphs.get(&text.font, *glyph, *at, to_device, tone)).collect();
        canvas.draw_masks(masks.iter().map(|(mask, at)| (&**mask, *at) as (&Mask, _)), text.color);
    }

    /// Llena una figura con copias de un dibujo.
    fn tiles(&self, canvas: &mut Canvas<'_>, shape: &Shape, tiles: &Tiles, to_device: &Affine) {
        let (size, step) = (tiles.size, tiles.step);
        if !(size.width > 0.0 && size.height > 0.0 && step.width > 0.0 && step.height > 0.0) {
            return;
        }
        let options = ImageOptions { sampling: tiles.sampling, strict: true };
        if let Picture::Bitmap(image) = &tiles.picture
            && size == step
        {
            let scale = Affine::scale(size.width / image.width() as f32, size.height / image.height() as f32);
            let transform = Affine::translate(tiles.origin.x, tiles.origin.y).then_inner(&scale);
            fill(canvas, shape, Pattern { transform, sampling: tiles.sampling, ..Pattern::new(image) });
            return;
        }
        // Lo que se ve de la figura, en sus coordenadas: fuera no hace falta poner ninguna copia.
        let Some(inverse) = to_device.invert() else { return };
        let visible = inverse.apply_rect(&canvas.clip_bounds().to_f32()).outset(Sides::all(1.0));
        let Some(area) = shape_bounds(shape).and_then(|r| r.intersect(&visible)) else { return };
        let first = |from: f32, origin: f32, step: f32, size: f32| ((from - origin - size) / step).floor() + 1.0;
        let last = |to: f32, origin: f32, step: f32| ((to - origin) / step).ceil() - 1.0;
        let (x0, x1) =
            (first(area.x, tiles.origin.x, step.width, size.width), last(area.right(), tiles.origin.x, step.width));
        let (y0, y1) =
            (first(area.y, tiles.origin.y, step.height, size.height), last(area.bottom(), tiles.origin.y, step.height));
        if (x1 - x0 + 1.0).max(0.0) * (y1 - y0 + 1.0).max(0.0) <= FEW_TILES {
            canvas.save();
            clip_to(canvas, shape);
            let base = *to_device;
            for y in y0 as i64..=y1 as i64 {
                for x in x0 as i64..=x1 as i64 {
                    let at = tiles.origin + Point::new(x as f32 * step.width, y as f32 * step.height);
                    canvas.set_transform(base.then_inner(&Affine::translate(at.x, at.y)));
                    draw_picture(canvas, &tiles.picture, size, &options);
                }
            }
            canvas.restore();
            return;
        }
        // Muchas: se dibuja una con la resolución de la pantalla y se repite.
        let scale = Size::new(to_device.a.hypot(to_device.b), to_device.c.hypot(to_device.d));
        let make = || {
            let side = |v: f32| (v.ceil().clamp(1.0, 4096.0)) as u32;
            let (width, height) = (side(step.width * scale.width), side(step.height * scale.height));
            let mut sheet = Surface::try_new(width, height)?;
            let mut canvas = Canvas::new(&mut sheet);
            canvas.set_transform(Affine::scale(width as f32 / step.width, height as f32 / step.height));
            draw_picture(&mut canvas, &tiles.picture, size, &options);
            drop(canvas);
            Some(sheet)
        };
        let (made_for, sheet) = tiles.drawn.get_or_init(|| (scale, make()));
        let other = if *made_for == scale { None } else { make() };
        let Some(sheet) = other.as_ref().or(sheet.as_ref()) else { return };
        let zoom = Affine::scale(step.width / sheet.width() as f32, step.height / sheet.height() as f32);
        let transform = Affine::translate(tiles.origin.x, tiles.origin.y).then_inner(&zoom);
        fill(canvas, shape, Pattern { transform, sampling: tiles.sampling, ..Pattern::new(sheet) });
    }
}

/// Dibuja un contenido en un rectángulo de ese tamaño con la esquina en el origen.
pub(crate) fn draw_picture(canvas: &mut Canvas<'_>, picture: &Picture, size: Size, options: &ImageOptions) {
    let target = Rect::new(0.0, 0.0, size.width, size.height);
    match picture {
        Picture::Bitmap(image) | Picture::Page { image, .. } => {
            canvas.draw_image(image, image.rect().to_f32(), target, options);
        }
        Picture::Gradient(gradient) => canvas.fill_rect(target, &**gradient),
        Picture::Drawing(drawing) => drawing.draw(canvas, size),
        Picture::Film(film) => {
            if let Some(image) = film.bitmap() {
                canvas.draw_image(&image, image.rect().to_f32(), target, options);
            }
        }
    }
}

pub(crate) fn shape_bounds(shape: &Shape) -> Option<Rect> {
    match shape {
        Shape::Rect(r) | Shape::Rounded(r, _) => Some(*r),
        Shape::Path(path, _) => path.bounds(),
    }
}

fn clip_to(canvas: &mut Canvas<'_>, shape: &Shape) {
    match shape {
        Shape::Rect(r) => canvas.clip_rect(*r),
        Shape::Rounded(r, radii) => canvas.clip_rounded_rect(*r, *radii),
        Shape::Path(path, rule) => canvas.clip_path(path, *rule),
    }
}

fn fill<'p>(canvas: &mut Canvas<'_>, shape: &Shape, paint: impl Into<faro_gfx::Paint<'p>>) {
    match shape {
        Shape::Rect(r) => canvas.fill_rect(*r, paint),
        Shape::Rounded(r, radii) => canvas.fill_rounded_rect(*r, *radii, paint),
        Shape::Path(path, rule) => canvas.fill_path(path, *rule, paint),
    }
}
