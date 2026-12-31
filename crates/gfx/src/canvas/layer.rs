//! Capas: dibujos aparte que se combinan con lo de debajo de una vez.

use faro_base::{FillRule, Path, Rect};

use super::{Canvas, Scope, State, Target, target};
use crate::blend::BlendMode;
use crate::clip::Clip;
use crate::composite::{Source, paint, paint_unbounded};
use crate::coverage::Cover;
use crate::filter::{Chain, Filter, Zone};
use crate::pixel::Pixel;
use crate::rect::area;
use crate::scratch::Scratch;
use crate::vector::{Matrix, up_to};

/// Cómo se combina una capa con lo que tiene debajo. Primero se aplican los filtros, en orden, y después la opacidad y la
/// mezcla, dentro del recorte que había al abrirla.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// Opacidad de la capa entera: donde dos figuras se solapan no se nota, al contrario que con la del lienzo.
    pub opacity: f32,
    /// Mezcla con lo de debajo.
    pub blend: BlendMode,
    /// Efectos.
    pub filters: Vec<Filter>,
}

impl Default for Layer {
    fn default() -> Self {
        Layer { opacity: 1.0, blend: BlendMode::SourceOver, filters: Vec::new() }
    }
}

impl Layer {
    /// Una capa translúcida.
    pub fn with_opacity(opacity: f32) -> Layer {
        Layer { opacity, ..Layer::default() }
    }

    /// Una capa que hace de máscara de lo que ya hay dibujado: solo queda lo que la máscara tapa, en la proporción en que
    /// lo tapa. Con `luminance` cuenta también lo claro que sea el color: el blanco deja ver y el negro oculta.
    ///
    /// Lo que se enmascara ha de estar en su propia capa; si no, se borraría también lo que hubiera debajo.
    ///
    /// ```
    /// use faro_base::{Color, Rect};
    /// use faro_gfx::{Canvas, Layer, Surface};
    /// let mut surface = Surface::new(20, 10);
    /// let mut canvas = Canvas::new(&mut surface);
    /// let all = Rect::new(0.0, 0.0, 20.0, 10.0);
    /// canvas.fill_rect(all, Color::WHITE);
    /// canvas.push_layer(&Layer::default());
    /// canvas.fill_rect(all, Color::BLACK);
    /// canvas.push_layer(&Layer::mask(false));
    /// canvas.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), Color::BLACK);
    /// canvas.pop_layer();
    /// canvas.pop_layer();
    /// assert_eq!(surface.pixel(5, 5), Some([0, 0, 0, 255]));
    /// assert_eq!(surface.pixel(15, 5), Some([255, 255, 255, 255]));
    /// ```
    pub fn mask(luminance: bool) -> Layer {
        let filters = if luminance { vec![Filter::Luminance] } else { Vec::new() };
        Layer { blend: BlendMode::DestinationIn, filters, ..Layer::default() }
    }
}

/// Píxeles que pueden ocupar entre todas las capas abiertas a la vez, si la superficie es pequeña: 64 MB. Si es grande,
/// [`MAX_COPIES`] veces los suyos.
const MAX_OPEN: u64 = 1 << 24;

/// Capas del tamaño de la superficie que se pueden tener abiertas a la vez.
const MAX_COPIES: u64 = 8;

/// Píxeles que pueden ocupar las capas que se abran sobre una superficie.
pub(super) fn room(surface: &Rect<i32>) -> u64 {
    (MAX_COPIES * area(surface)).max(MAX_OPEN)
}

/// Una capa a medio dibujar.
pub(super) struct OpenLayer {
    /// Dónde se dibuja, o `None` si no había sitio y se dibuja en la de debajo.
    sheet: Option<Sheet>,
    /// Lo que hay que devolver al cerrarla.
    outer: State,
    scope: Scope,
    saved: usize,
}

/// La superficie de una capa.
struct Sheet {
    pixels: Zone<4>,
    /// La parte en la que se ha dibujado algo.
    dirty: Rect<i32>,
    chain: Chain,
    /// Las zonas por las que pasa al aplicarle la cadena.
    route: Vec<Rect<i32>>,
    alpha: u8,
    blend: BlendMode,
    /// La zona de su último filtro, si está girada: el filtro la ha agrandado hasta un rectángulo derecho.
    crop: Option<Rect>,
}

impl OpenLayer {
    /// Los píxeles de la capa, que ha de tener superficie propia.
    pub fn target(&mut self) -> Target<'_> {
        let sheet = self.sheet.as_mut().expect("solo se dibuja en capas con superficie");
        let rect = sheet.pixels.rect();
        let stride = rect.width as usize;
        Target { pixels: sheet.pixels.pixels_mut(), stride, rect, dirty: Some(&mut sheet.dirty) }
    }

    /// Lo que se ve de la capa hasta ahora, sin filtros: su sitio, cuántos píxeles hay de una fila a la siguiente y todos ellos. Ha de tener superficie
    /// propia.
    pub fn drawn(&self) -> (Rect<i32>, usize, &[Pixel]) {
        let sheet = self.sheet.as_ref().expect("solo se dibuja en capas con superficie");
        let rect = sheet.pixels.rect();
        (rect, rect.width as usize, sheet.pixels.pixels())
    }

    /// Estados guardados antes de abrirla, que no se pueden recuperar mientras siga abierta.
    pub fn saved(&self) -> usize {
        self.saved
    }
}

impl Canvas<'_> {
    /// Abre una capa. Todo lo que se dibuje hasta [`pop_layer`](Self::pop_layer) va a ella, con la misma transformación, sin
    /// recorte y con la opacidad y la mezcla iniciales. Una capa que no se llega a cerrar no se ve.
    ///
    /// Los filtros se miden en el espacio del usuario: con el lienzo ampliado al doble, un desenfoque de 5 abarca 10
    /// píxeles. Los de un canvas de JavaScript no crecen con él, así que hay que abrir la capa antes de poner la
    /// transformación.
    ///
    /// Cada capa ocupa lo que el recorte deja ver, más lo que necesiten sus filtros, así que conviene recortar antes de
    /// abrirla. Hay dos topes, los dos muy por encima de lo que pide una página normal:
    ///
    /// - Los márgenes de los filtros no hacen crecer la zona visible a más de cuatro veces la superficie, o a 4 millones de
    ///   píxeles. Un desenfoque que pida más se reduce, y una sombra que venga de más lejos desaparece, salvo que vaya sin
    ///   lo que la proyecta ([`Shadow::only`](crate::Shadow::only)): entonces la distancia no cuesta nada.
    /// - Todas las capas abiertas a la vez no pasan de ocho veces la superficie, o de 16 millones de píxeles. Las que no
    ///   quepan no se separan: cada figura se dibuja directamente debajo, con la opacidad y la mezcla de la capa y sin sus
    ///   filtros. Si es una máscara u otra mezcla que afecta a lo que no tapa, no se dibuja.
    pub fn push_layer(&mut self, layer: &Layer) {
        let State { transform, clip, opacity, .. } = &self.state;
        let mut scope = self.scope;
        let mut chain = Chain::new(&layer.filters, transform);
        chain.fit(&mut scope.margins);
        let (limits, route) = (chain.route(clip.whole())[0], chain.route(clip.bounds()));
        let fade = scope.fade * opacity * up_to(1.0, f64::from(layer.opacity)) as f32;
        let mut inner = State { transform: *transform, clip: clip.clone(), opacity: 1.0, blend: BlendMode::SourceOver };
        let crop = match layer.filters.last() {
            Some(Filter::Graph(graph)) if !Matrix::from(transform).is_axis_aligned() => Some(graph.region),
            _ => None,
        };
        let sheet = if area(&limits) <= scope.room {
            inner.clip = Clip::of_tile(route[0], limits);
            scope.room -= area(&limits);
            scope.limits = limits;
            scope.fade = 1.0;
            scope.sheet = Some(self.layers.len());
            Some(Sheet {
                pixels: Zone::new(route[0]),
                dirty: Rect::default(),
                chain,
                route,
                alpha: (fade * 255.0 + 0.5) as u8,
                blend: layer.blend,
                crop,
            })
        } else {
            if layer.blend.is_unbounded() {
                inner.clip = Clip::new(Rect::default());
            } else {
                inner.blend = layer.blend;
            }
            scope.fade = fade;
            scope.margins = self.scope.margins;
            None
        };
        let outer = std::mem::replace(&mut self.state, inner);
        let scope = std::mem::replace(&mut self.scope, scope);
        self.layers.push(OpenLayer { sheet, outer, scope, saved: self.saved.len() });
    }

    /// Cierra la última capa y la combina con lo que hay debajo. Recupera el estado que había al abrirla. Sin ninguna capa
    /// abierta no hace nada.
    pub fn pop_layer(&mut self) {
        let Some(open) = self.layers.pop() else { return };
        self.saved.truncate(open.saved);
        self.state = open.outer;
        self.scope = open.scope;
        let Some(Sheet { pixels, dirty, chain, route, alpha, blend, crop }) = open.sheet else { return };
        let whole = self.state.clip.clone();
        if let Some(crop) = crop {
            self.clip_path(&Path::rect(crop), FillRule::NonZero);
        }
        let clip = &self.state.clip;
        let (mut pixels, mut area) = if chain.is_empty() {
            (pixels, dirty)
        } else {
            let result = chain.run(pixels.moved_to(dirty), &route);
            let rect = result.rect();
            (result, rect)
        };
        if blend.is_unbounded() {
            area = clip.bounds();
            pixels = pixels.moved_to(area);
        }
        let drawn = pixels.part(area.intersect(&clip.bounds()).unwrap_or_default());
        let area = drawn.rect();
        let mut target = target(&mut self.base, &mut self.layers, &self.scope);
        target.touch(area);
        let Scratch { row, clipped, bytes, .. } = &mut *self.scratch;
        for y in area.y..area.bottom() {
            row.clear();
            row.push_solid(area.x, area.right(), 255);
            let visible = clip.visible(y, row, clipped);
            let line = drawn.row(y);
            for (start, end, cover) in visible.spans() {
                let source = Source::Pixels(&line[(start - area.x) as usize..(end - area.x) as usize]);
                let dst = target.span(y, start, end);
                if blend.is_unbounded() {
                    paint_unbounded(blend, dst, source, Cover::Solid(alpha), cover);
                } else {
                    paint(blend, dst, source, cover.dim(alpha, bytes));
                }
            }
        }
        self.state.clip = whole;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::Shadow;
    use crate::surface::Surface;
    use faro_base::{Color, Point};

    const SQUARE: Rect = Rect::new(10.0, 10.0, 20.0, 20.0);

    fn alpha(surface: &Surface, x: u32, y: u32) -> u8 {
        surface.pixel(x, y).expect("está en la superficie")[3]
    }

    /// Una sombra negra sin lo que la proyecta.
    fn shadow(x: f32, y: f32) -> Layer {
        let shadow = Shadow { offset: Point::new(x, y), sigma: 0.0, spread: 0.0, color: Color::BLACK, only: true };
        Layer { filters: vec![Filter::Shadow(shadow)], ..Layer::default() }
    }

    #[test]
    fn una_sombra_lejana_se_ve_sin_ocupar_memoria() {
        // Lo que se dibuja a diez mil píxeles, donde no se ve, proyecta su sombra en la superficie.
        let mut surface = Surface::new(40, 40);
        let mut canvas = Canvas::new(&mut surface);
        canvas.push_layer(&shadow(-10_000.0, 10_000.0));
        assert_eq!(canvas.scope.limits, Rect::new(10_000, -10_000, 40, 40));
        canvas.fill_rect(SQUARE.translate(Point::new(10_000.0, -10_000.0)), Color::BLACK);
        canvas.fill_rect(SQUARE, Color::WHITE);
        canvas.pop_layer();
        assert_eq!((alpha(&surface, 15, 15), alpha(&surface, 5, 5)), (255, 0));
    }

    #[test]
    fn cuando_no_quedan_pixeles_la_capa_se_dibuja_en_la_de_debajo() {
        let mut surface = Surface::new(40, 40);
        let mut canvas = Canvas::new(&mut surface);
        let wide = Layer { opacity: 0.5, filters: vec![Filter::Blur { x: 500.0, y: 500.0 }], ..Layer::default() };
        for _ in 0..8 {
            canvas.push_layer(&wide);
        }
        let sheets = canvas.layers.iter().filter(|layer| layer.sheet.is_some()).count();
        assert_eq!(sheets, 4, "caben cuatro capas de casi cuatro millones de píxeles");
        assert_eq!(canvas.scope.fade, 0.5f32.powi(8 - sheets as i32));
        // Una capa pequeña sigue cabiendo.
        canvas.clip_rect(SQUARE);
        canvas.push_layer(&Layer::default());
        assert!(canvas.layers[8].sheet.is_some());
        for _ in 0..9 {
            canvas.pop_layer();
        }
        assert_eq!((canvas.scope.fade, canvas.scope.sheet, canvas.scope.room), (1.0, None, MAX_OPEN));
    }

    #[test]
    fn sin_superficie_propia_se_conservan_la_opacidad_y_la_mezcla() {
        let mut surface = Surface::new(40, 40);
        let mut canvas = Canvas::new(&mut surface);
        canvas.scope.room = 0;
        canvas.set_opacity(0.5);
        canvas.push_layer(&Layer::with_opacity(0.5));
        canvas.fill_rect(SQUARE, Color::BLACK);
        canvas.pop_layer();
        canvas.set_opacity(1.0);
        canvas.push_layer(&Layer { blend: BlendMode::DestinationOut, ..Layer::default() });
        canvas.fill_rect(Rect::new(10.0, 10.0, 10.0, 20.0), Color::BLACK);
        canvas.pop_layer();
        // Una máscara dibujada tal cual taparía lo que ha de recortar.
        canvas.push_layer(&Layer::mask(false));
        canvas.fill_rect(SQUARE, Color::BLACK);
        canvas.pop_layer();
        assert_eq!((alpha(&surface, 25, 15), alpha(&surface, 15, 15)), (64, 0));
    }

    #[test]
    fn miles_de_capas_anidadas_no_agotan_la_memoria() {
        let mut surface = Surface::new(200, 200);
        let mut canvas = Canvas::new(&mut surface);
        for _ in 0..5000 {
            canvas.push_layer(&Layer::default());
            canvas.save();
        }
        canvas.fill_rect(SQUARE, Color::BLACK);
        for _ in 0..5000 {
            canvas.pop_layer();
        }
        assert_eq!(alpha(&surface, 15, 15), 255);
    }
}
