//! Lo que un elemento cualquiera, también de HTML, toma prestado de un SVG: `clip-path`, `mask` y `filter` con `url(#…)`.

use std::sync::Arc;

use faro_base::{FillRule, Path, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{ClipPath, Filter as CssFilter, Image, NoneOr};
use faro_dom::Document;
use faro_gfx::{Canvas, Filter};

use crate::build::{Builder, Scope, Source};
use crate::drawing::{Clip, Mask, Painter};
use crate::glyphs::ColorGlyphs;

/// Los efectos de una caja, en unas coordenadas que empiezan en su esquina.
pub struct Effects {
    filters: Option<Vec<Filter>>,
    clip: Option<Clip>,
    masks: Vec<Option<Mask>>,
    glyphs: ColorGlyphs,
}

/// La dirección de una capa de `mask-image` si apunta dentro del documento.
fn local_mask(image: &NoneOr<Image>) -> Option<&str> {
    match image {
        NoneOr::Value(Image::Url(url)) => url.local_fragment(),
        _ => None,
    }
}

impl Effects {
    /// Verdadero si un estilo apunta a algún elemento del documento.
    pub fn are_needed(style: &ComputedStyle) -> bool {
        matches!(style.clip_path(), ClipPath::Url(_))
            || style.filter().iter().any(|filter| matches!(filter, CssFilter::Url(_)))
            || style.mask_image().iter().any(|image| local_mask(image).is_some())
    }

    /// Los de una caja de ese tamaño, con el borde. `viewport` es a lo que se refieren los tantos por ciento. `None` si el estilo no apunta a
    /// ningún elemento.
    pub fn new(
        document: &Document,
        style: &ComputedStyle,
        size: Size,
        viewport: Size,
        source: &mut dyn Source,
    ) -> Option<Effects> {
        if !Effects::are_needed(style) {
            return None;
        }
        let bounds = Rect::new(0.0, 0.0, size.width, size.height);
        let scope = Scope { viewport, copied_from: None, is_clip: false, context: None };
        let mut builder = Builder::new(document, source);
        let has_url = style.filter().iter().any(|filter| matches!(filter, CssFilter::Url(_)));
        let clip = match style.clip_path() {
            ClipPath::Url(_) => builder.clip(style.clip_path(), bounds, &scope),
            _ => None,
        };
        let mut masks = Vec::new();
        for image in style.mask_image().iter() {
            let node = builder.target(local_mask(image));
            masks.push(node.and_then(|n| builder.enter(n, |b| b.mask(n, bounds, &scope))));
        }
        Some(Effects {
            filters: has_url.then(|| builder.filters(style, bounds, &scope)),
            clip,
            masks,
            glyphs: ColorGlyphs::default(),
        })
    }

    /// Todos los de `filter`, también los que no son `url()`. `None` si no hay ninguno que lo sea.
    pub fn filters(&self) -> Option<&[Filter]> {
        self.filters.as_deref()
    }

    /// El recorte, si es una sola figura.
    pub fn clip_path(&self) -> Option<(&Path, FillRule)> {
        match &self.clip {
            Some(Clip::Path(path, rule)) => Some((path, *rule)),
            _ => None,
        }
    }

    /// Lo que ocupa el recorte, si son varias figuras y hay que dibujarlas con [`draw_clip`](Self::draw_clip).
    pub fn cover(&self) -> Option<Rect> {
        let Some(Clip::Cover(cover)) = &self.clip else { return None };
        let r = cover.bounds().map(|r| cover.transform.apply_rect(&r)).unwrap_or_default();
        // Las letras pueden salirse un poco de su celda.
        Some(r.outset(Sides::all(4.0 + r.width.max(r.height) / 4.0)))
    }

    /// Dibuja lo que deja ver el recorte: lo que quede opaco.
    pub fn draw_clip(&self, canvas: &mut Canvas<'_>) {
        if let Some(Clip::Cover(cover)) = &self.clip {
            Painter::new(canvas, &self.glyphs).group(canvas, cover);
        }
    }

    /// La zona de una capa de `mask-image` y si cuenta por su luz. `None` si no apunta a un `<mask>`.
    pub fn mask(&self, layer: usize) -> Option<(Rect, bool)> {
        self.masks.get(layer)?.as_ref().map(|mask| (mask.area, mask.is_luminance))
    }

    /// Dibuja una capa de `mask-image`.
    pub fn draw_mask(&self, layer: usize, canvas: &mut Canvas<'_>) {
        if let Some(Some(mask)) = self.masks.get(layer) {
            canvas.save();
            canvas.clip_rect(mask.area);
            Painter::new(canvas, &self.glyphs).group(canvas, &mask.content);
            canvas.restore();
        }
    }
}

/// Se puede dibujar en cualquier hilo.
const _: fn(Arc<Effects>) -> Arc<dyn Send + Sync> = |effects| effects;
