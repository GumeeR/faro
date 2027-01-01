//! De la lista de dibujo a los píxeles.

use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use faro_base::hash::HashMap;

use faro_base::{Affine, Color, FillRule, Point, Rect, Sides, Size};
use faro_font::GlyphId;
use faro_gfx::{BlendMode, Canvas, Filter, ImageOptions, Layer, Mask, Pattern, Surface, Tile};
use faro_svg::ColorGlyphs;

use crate::changes::same_inside;
use crate::depth::{self, Cut};
use crate::glass::{Glass, Glasses, visible};
use crate::glyphs::GlyphCache;
use crate::lens::{self, Plate, Plates, Slide, View};
use crate::list::{ClipId, DisplayList, Draw, Group, Item, Paint, Picture, Shape, SpaceId, Text, Tiles};
use faro_svg::smoothing::{smoothed, tone};

/// Los píxeles que tienen que tocarle a cada hilo para que compense. Abrir uno cuesta lo que dibujar unas decenas de miles, y al desplazarse o con algo
/// pequeño que se mueve se dibuja poco cada vez, pero muchas veces por segundo.
const SHARE: i32 = 1 << 17;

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
    plates: Mutex<Plates>,
    /// Lo primero que hace cada hilo que se abre para dibujar.
    start: Option<fn()>,
}

impl Rasterizer {
    /// Uno sin nada guardado.
    pub fn new() -> Rasterizer {
        Rasterizer::default()
    }

    /// Uno que llama a `start` al empezar en cada hilo que abra. Es para darles la prisa que tenga el suyo, que no se hereda.
    pub fn with_start(start: fn()) -> Rasterizer {
        Rasterizer { start: Some(start), ..Rasterizer::default() }
    }

    /// Dibuja una lista encima de lo que haya en una superficie, con `scale` píxeles por unidad de la página.
    pub fn draw(&self, list: &DisplayList, surface: &mut Surface, scale: f32) {
        let whole = Size::new(surface.width() as i32, surface.height() as i32);
        let stage = Stage::page(list, scale, whole);
        let ready = self.prepare_page(&stage, None, surface);
        in_parallel(surface.bands(BAND).collect(), whole.width.saturating_mul(whole.height), self.start, |band| {
            let area = band.rect();
            self.play(&stage, &mut Canvas::on(band), area, &ready, None);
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
        self.draw_tiles(list, surface.bands(BAND).collect(), whole, scale, areas);
    }

    /// Lo mismo en un dibujo que mide `whole` y está repartido en baldosas. Puede faltar alguna: lo que caiga en ella no se dibuja.
    pub fn draw_tiles(
        &self,
        list: &DisplayList,
        mut tiles: Vec<Tile<'_>>,
        whole: Size<i32>,
        scale: f32,
        areas: &[Rect<i32>],
    ) {
        let stage = Stage::page(list, scale, whole);
        let ready = self.prepare_page(&stage, Some(areas), &Surface::new(1, 1));
        let size = areas.iter().map(|area| area.width.saturating_mul(area.height).max(0)).fold(0, i32::saturating_add);
        tiles.retain(|tile| areas.iter().any(|area| tile.rect().intersect(area).is_some()));
        in_parallel(tiles, size, self.start, |mut band| {
            for area in areas {
                let Some(mut part) = band.part(*area) else { continue };
                let rect = part.rect();
                if list.cover(rect.to_f32(), scale, None).is_none() {
                    part.clear();
                }
                self.play(&stage, &mut Canvas::on(part), rect, &ready, None);
            }
        });
    }

    /// Prepara lo que no se puede dibujar por franjas, porque lo que se ve en una depende de lo que hay en más filas: los cristales esmerilados y lo que va
    /// inclinado. Con `areas`, solo lo que toca alguna. `surface` es lo que ya hubiera debajo.
    fn prepare_page(&self, stage: &Stage<'_>, areas: Option<&[Rect<i32>]>, surface: &Surface) -> Ready {
        let mut ready = Ready::default();
        if !stage.list.has_lenses {
            self.plates().clear();
            self.prepare_glasses(stage, &[], areas, surface, &mut ready);
            return ready;
        }
        self.plates().turn();
        let mut left = lens::room(stage.whole);
        self.prepare(stage, areas, surface, 0, &mut left, &mut ready);
        self.plates().trim();
        ready
    }

    fn plates(&self) -> std::sync::MutexGuard<'_, Plates> {
        self.plates.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lo mismo con lo que se dibuja en una superficie cualquiera. `depth` son las lentes que ya se han atravesado, y `left`, los píxeles que quedan para
    /// láminas.
    fn prepare(
        &self,
        stage: &Stage<'_>,
        areas: Option<&[Rect<i32>]>,
        surface: &Surface,
        depth: usize,
        left: &mut u64,
        ready: &mut Ready,
    ) {
        let list = stage.list;
        let lenses: Vec<(usize, usize)> = list.lenses_in(stage.range.clone()).collect();
        let (mut jobs, mut waiting): (Vec<Job>, Vec<(usize, View, usize)>) = (Vec::new(), Vec::new());
        for (index, end) in
            lenses.iter().copied().filter(|(index, _)| depth < lens::MAX_DEPTH && stage.touches(*index, areas))
        {
            let Some(view) = View::new(list, index, &stage.zoom, stage.whole, left) else { continue };
            let known = self.plates().find(list, index, &view.plate);
            if let Some((picture, plate)) = known {
                ready.slides.insert(index, Slide::new(picture, &plate, view));
                continue;
            }
            // Un plano que otro ha partido en dos sale dos veces.
            let is_same = |job: &Job| job.plate == view.plate && same_inside((list, job.index), (list, index));
            if let Some(job) = jobs.iter().position(is_same) {
                waiting.push((index, view, job));
                continue;
            }
            let plate = view.plate;
            let size = plate.size();
            let Some(picture) = Surface::try_new(size.width as u32, size.height as u32) else { continue };
            let inside = Stage { list, range: index + 1..end, zoom: plate.to_pixels(), whole: size, lens: Some(index) };
            self.prepare(&inside, None, &Surface::new(1, 1), depth + 1, left, ready);
            waiting.push((index, view, jobs.len()));
            jobs.push(Job { index, end, plate, picture });
        }
        let size = jobs.iter().map(|job| job.plate.size()).map(|size| size.width.saturating_mul(size.height));
        let size = size.fold(0, i32::saturating_add);
        let bands = jobs.iter_mut().flat_map(|Job { index, end, plate, picture }| {
            let stage = Stage {
                list,
                range: *index + 1..*end,
                zoom: plate.to_pixels(),
                whole: plate.size(),
                lens: Some(*index),
            };
            picture.bands(BAND).map(move |band| (stage.clone(), band)).collect::<Vec<_>>()
        });
        in_parallel(bands.collect(), size, self.start, |(stage, band)| {
            let area = band.rect();
            self.play(&stage, &mut Canvas::on(band), area, ready, None);
        });
        let done: Vec<(Arc<Surface>, Plate)> = jobs
            .into_iter()
            .map(|Job { index, plate, picture, .. }| {
                let picture = Arc::new(picture);
                self.plates().keep(list, index, plate, picture.clone());
                (picture, plate)
            })
            .collect();
        for (index, view, job) in waiting {
            let (picture, plate) = &done[job];
            ready.slides.insert(index, Slide::new(picture.clone(), plate, view));
        }
        self.prepare_glasses(stage, &lenses, areas, surface, ready);
    }

    fn prepare_glasses(
        &self,
        stage: &Stage<'_>,
        lenses: &[(usize, usize)],
        areas: Option<&[Rect<i32>]>,
        surface: &Surface,
        ready: &mut Ready,
    ) {
        for (index, filters, shape) in visible(stage.list, stage.range.clone(), lenses, stage.whole, &stage.zoom) {
            if stage.touches(index, areas) {
                let glass = self.glass(stage, surface, ready, (index, filters, shape));
                ready.glasses.insert(index, glass);
            }
        }
    }

    /// Prepara un cristal: dibuja lo que tiene detrás, encima de lo que ya hubiera en la superficie, y lo filtra.
    fn glass(
        &self,
        stage: &Stage<'_>,
        surface: &Surface,
        ready: &Ready,
        (index, filters, shape): (usize, &[Filter], &Shape),
    ) -> Option<Glass> {
        let (list, whole) = (stage.list, stage.whole);
        let to_device = stage.zoom.then_inner(&list.space(list.items[index].space));
        let bounds = to_device.apply_rect(&shape_bounds(shape)?).round_out();
        let bounds = bounds.intersect(&Rect::new(0, 0, whole.width, whole.height))?;
        let mut under = Surface::try_new(bounds.width as u32, bounds.height as u32)?;
        in_parallel(under.bands(BAND).collect(), bounds.width.saturating_mul(bounds.height), self.start, |mut band| {
            let own = band.rect();
            let area = Rect::new(bounds.x + own.x, bounds.y + own.y, own.width, own.height);
            let Some(mut behind) = Surface::try_new(area.width as u32, area.height as u32) else { return };
            behind.copy_from(surface, Point::new(-area.x, -area.y));
            let mut canvas = Canvas::on(behind.as_tile_of(Point::new(area.x, area.y), whole));
            self.play(stage, &mut canvas, area, ready, Some(index));
            if let Some(seen) = canvas.snapshot(area) {
                band.copy_from(&seen);
            }
        });
        Glass::new(under, Point::new(bounds.x, bounds.y), filters, to_device.mean_scale())
    }

    /// Dibuja en un lienzo lo que toca una zona, en píxeles. Con `stop`, solo lo que va antes de ese elemento, y deja abierta la capa en la que está.
    fn play(&self, stage: &Stage<'_>, canvas: &mut Canvas<'_>, area: Rect<i32>, ready: &Ready, stop: Option<usize>) {
        let (whole_area, area) = (area, area.to_f32());
        let Stage { list, zoom, .. } = *stage;
        let mut player = Player {
            glyphs: &self.glyphs,
            emoji: &self.emoji,
            list,
            zoom,
            frames: vec![Frame { base: ClipId::default(), clips: Vec::new(), is_cut: false }],
            path: Vec::new(),
            area: whole_area,
            leaves_holes: stop.is_none(),
        };
        let mut at = stage.range.start;
        if let Some((item, group, lens)) = stage.lens.and_then(|index| list.lens(index)) {
            // Lo que la recorta desde fuera se le aplica cuando ya está inclinada.
            player.frames[0].base = list.around(item.clip, group);
            if !group.layer.filters.is_empty() {
                canvas.set_transform(zoom.then_inner(&lens.inner));
                canvas.push_layer(&Layer { filters: group.layer.filters.clone(), ..Layer::default() });
            }
        } else {
            // Lo que está debajo de algo opaco que ocupa toda la zona no se va a ver.
            at = list.cover(area, zoom.a, stop).unwrap_or(at);
        }
        let end = stop.unwrap_or(stage.range.end);
        while let Some(item) = list.items.get(at).filter(|_| at < end) {
            at += 1;
            let is_near = zoom.apply_rect(&item.bounds).outset(Sides::all(1.0)).intersect(&area).is_some();
            match &item.draw {
                Draw::Begin(group) if group.lens.is_some() => {
                    if let Some(slide) = ready.slides.get(&(at - 1)).filter(|_| is_near) {
                        player.set_clip(canvas, item.clip);
                        player.slide(canvas, item, group, slide, ready.glasses.get(at - 1));
                    }
                    at = group.end + 1;
                }
                Draw::Begin(group) if is_near => {
                    player.set_clip(canvas, item.clip);
                    player.begin(canvas, item.space, item.clip, group, ready.glasses.get(at - 1));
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
        if stage.lens.is_some() && stop.is_none() {
            // La de sus filtros, si la hay.
            canvas.pop_layer();
        }
    }
}

/// Lo que se dibuja en una superficie: la página, o lo que se ve por una lente.
#[derive(Clone)]
struct Stage<'a> {
    list: &'a DisplayList,
    /// Qué elementos.
    range: Range<usize>,
    /// Lo que pasa las coordenadas en las que están sus límites a los píxeles.
    zoom: Affine,
    /// Lo que mide la superficie.
    whole: Size<i32>,
    /// El grupo de la lente.
    lens: Option<usize>,
}

impl<'a> Stage<'a> {
    fn page(list: &'a DisplayList, scale: f32, whole: Size<i32>) -> Stage<'a> {
        Stage { list, range: 0..list.items.len(), zoom: Affine::scale(scale, scale), whole, lens: None }
    }

    /// Verdadero si un elemento puede llegar a alguna de esas zonas, en píxeles.
    fn touches(&self, index: usize, areas: Option<&[Rect<i32>]>) -> bool {
        let place = self.zoom.apply_rect(&self.list.items[index].bounds);
        areas.is_none_or(|areas| areas.iter().any(|area| place.intersect(&area.to_f32()).is_some()))
    }
}

/// Lo que se prepara antes de repartir un dibujo entre los hilos.
#[derive(Default)]
struct Ready {
    glasses: Glasses,
    /// Lo que se ve por cada lente, por la posición en la lista de su grupo.
    slides: HashMap<usize, Slide>,
}

/// Una lámina que hay que dibujar.
struct Job {
    index: usize,
    end: usize,
    plate: Plate,
    picture: Surface,
}

/// Hace un trabajo con cada franja, repartiéndolas entre varios hilos si hay bastante que hacer. `size` son los píxeles que hay que dibujar entre todas,
/// y `start`, lo primero que hace cada hilo que se abra.
fn in_parallel<T: Send>(bands: Vec<T>, size: i32, start: Option<fn()>, work: impl Fn(T) + Sync) {
    let threads = (size / SHARE).clamp(1, 8) as usize;
    if threads < 2 || bands.len() < 2 {
        return bands.into_iter().for_each(work);
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(threads)).min(bands.len());
    let queue = Mutex::new(bands.into_iter());
    let share = || {
        loop {
            let band = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some(band) = band else { break };
            work(band);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(|| {
                start.inspect(|start| start());
                share();
            });
        }
        share();
    });
}

/// Los recortes que hay puestos dentro de un grupo.
struct Frame {
    /// El que recorta al grupo, que así ya recorta a todo lo que lleva dentro.
    base: ClipId,
    /// Los que se han añadido, de fuera adentro.
    clips: Vec<ClipId>,
    /// El grupo está cortado por otros planos.
    is_cut: bool,
}

struct Player<'a> {
    glyphs: &'a GlyphCache,
    emoji: &'a ColorGlyphs,
    list: &'a DisplayList,
    zoom: Affine,
    /// Uno por grupo abierto, y el de fuera de todos.
    frames: Vec<Frame>,
    path: Vec<ClipId>,
    /// Lo que se dibuja, en píxeles.
    area: Rect<i32>,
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
        if let Some(cuts) = &group.cuts {
            canvas.save();
            self.cut(canvas, space, cuts);
        }
        canvas.set_transform(self.to_device(space));
        canvas.push_layer(&group.layer);
        if let (Some(glass), Some((_, shape))) = (glass, &group.backdrop) {
            canvas.save();
            clip_to(canvas, shape);
            glass.draw(canvas);
            canvas.restore();
        }
        let is_cut = group.cuts.is_some();
        self.frames.push(Frame { base: self.list.around(clip, group), clips: Vec::new(), is_cut });
    }

    /// Deja que se vea solo lo que no queda detrás de otros planos.
    fn cut(&self, canvas: &mut Canvas<'_>, space: SpaceId, cuts: &[Cut]) {
        canvas.set_transform(Affine::IDENTITY);
        canvas.clip_path(&depth::pixels(cuts, &self.to_device(space), self.area), FillRule::NonZero);
    }

    /// Pone inclinado lo que se ve por una lente.
    fn slide(&self, canvas: &mut Canvas<'_>, item: &Item, group: &Group, slide: &Slide, glass: Option<&Glass>) {
        let Layer { opacity, blend, .. } = group.layer;
        canvas.save();
        if let Some(cuts) = &group.cuts {
            self.cut(canvas, item.space, cuts);
        }
        let put = |canvas: &mut Canvas<'_>| {
            canvas.set_transform(Affine::IDENTITY);
            canvas.fill_path(&slide.outline, FillRule::NonZero, slide.paint());
        };
        if let (Some(glass), Some((_, shape))) = (glass, &group.backdrop) {
            canvas.push_layer(&Layer { opacity, blend, filters: Vec::new() });
            canvas.save();
            canvas.set_transform(self.to_device(item.space));
            clip_to(canvas, shape);
            glass.draw(canvas);
            canvas.restore();
            put(canvas);
            canvas.pop_layer();
            return canvas.restore();
        }
        canvas.set_opacity(opacity);
        canvas.set_blend(blend);
        put(canvas);
        canvas.restore();
    }

    fn end(&mut self, canvas: &mut Canvas<'_>) {
        if self.frames.len() > 1 {
            // Al cerrar la capa se recupera el estado que había al abrirla, con sus recortes.
            canvas.pop_layer();
            if self.frames.pop().is_some_and(|frame| frame.is_cut) {
                canvas.restore();
            }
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

#[cfg(test)]
mod tests {
    use faro_base::{Color, Rng};

    use super::*;
    use crate::{Builder, ClipId, Paint, SpaceId};

    #[test]
    fn en_memoria_de_otro_sale_lo_mismo() {
        let (mut rng, mut builder) = (Rng::new(3), Builder::new());
        for _ in 0..60 {
            let [x, y, width, height] = [90, 300, 60, 80].map(|most| rng.below(most * 4) as f32 / 4.0);
            let [r, g, b, a] = [(); 4].map(|()| rng.below(256) as f32 / 255.0);
            let rect = Rect::new(x, y, width, height);
            builder.add(
                SpaceId::default(),
                ClipId::default(),
                Draw::Fill(Shape::Rect(rect), Paint::Color(Color::rgba(r, g, b, a))),
            );
        }
        let (list, rasterizer, whole) = (builder.finish(), Rasterizer::new(), Size::new(101, 300));
        let mut expected = Surface::new(101, 300);
        rasterizer.draw(&list, &mut expected, 1.0);
        // Con once píxeles de sobra al final de cada fila, y dibujado a trozos que no coinciden con las baldosas.
        const STRIDE: usize = 112;
        const JUNK: [u8; 4] = [9; 4];
        let mut pixels = vec![JUNK; STRIDE * 300];
        let areas = [Rect::new(0, 0, 60, 300), Rect::new(60, 0, 41, 111), Rect::new(60, 111, 41, 189)];
        let tiles = pixels.chunks_mut(STRIDE * 70).enumerate().map(|(at, part)| {
            let rect = Rect::new(0, at as i32 * 70, 101, (part.len() / STRIDE) as i32);
            Tile::over(part, STRIDE, rect, whole)
        });
        rasterizer.draw_tiles(&list, tiles.collect(), whole, 1.0, &areas);
        for (y, row) in pixels.chunks(STRIDE).enumerate() {
            assert!(row[..101] == *expected.row(y as u32), "la fila {y}");
            assert!(row[101..].iter().all(|pixel| *pixel == JUNK), "lo que sobra de la fila {y}");
        }
    }
}
