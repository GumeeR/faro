//! Tamaño del contenido que se dibuja por su cuenta: imágenes, lienzos, casillas (CSS 2 §10.3.2 y §10.4, CSS Images 3 §5).

use faro_base::{Lu, Sides, Size};
use faro_css::ComputedStyle;

use crate::engine::{Baselines, Engine, MinMax, Space};
use crate::inline;
use crate::input::NaturalSize;
use crate::sizing::{Edges, Ratio, Sizer, edges, is_intrinsic};
use crate::tree::{BoxId, BoxKind, LayoutBox, MarkerShape, ReplacedKind};

/// Tamaño que se da a lo que no tiene ninguno, si es de los que siempre ocupan sitio.
const DEFAULT: Size<Lu> = Size::new(Lu::px(300), Lu::px(150));

/// [`DEFAULT`], que no sale del estilo y crece con `zoom`.
fn default_size(style: &ComputedStyle) -> Size<Lu> {
    let zoom = style.effective_zoom();
    Size::new(Lu::from_f32(DEFAULT.width.to_f32() * zoom), Lu::from_f32(DEFAULT.height.to_f32() * zoom))
}

/// Lados de la caja de contenido, cuando los hay.
#[derive(Clone, Copy)]
struct Natural {
    width: Option<Lu>,
    height: Option<Lu>,
    ratio: Option<Ratio>,
    insets: Sides<Lu>,
}

impl Natural {
    /// Las medidas naturales, con la proporción que mande: la propia, salvo que `aspect-ratio` diga otra sin `auto`.
    fn new(size: NaturalSize, style: &ComputedStyle, insets: Sides<Lu>) -> Natural {
        let own = size.ratio.and_then(|ratio| Ratio::new(ratio, false));
        let specified = Ratio::of(style).filter(|_| own.is_none() || !style.aspect_ratio().auto);
        let width = size.width.map(Lu::from_f32);
        // La altura natural no pinta nada si la proporción es otra.
        let from_width = specified.zip(width).map(|(ratio, width)| ratio.height(width, insets));
        let height = from_width.or(size.height.map(Lu::from_f32));
        Natural { width, height, ratio: specified.or(own), insets }
    }

    fn width_for(&self, height: Lu) -> Option<Lu> {
        self.ratio.map(|ratio| ratio.width(height, self.insets))
    }

    fn height_for(&self, width: Lu) -> Option<Lu> {
        self.ratio.map(|ratio| ratio.height(width, self.insets))
    }
}

/// La proporción que guarda una caja reemplazada.
pub(crate) fn ratio(b: &LayoutBox, insets: Sides<Lu>) -> Option<Ratio> {
    let BoxKind::Replaced(replaced) = &b.kind else { return None };
    Natural::new(replaced.natural, &b.style, insets).ratio
}

/// Verdadero si solo tiene proporción, como un SVG con `viewBox` y sin medidas: llena el ancho que haya.
pub(crate) fn only_has_ratio(b: &LayoutBox) -> bool {
    let BoxKind::Replaced(replaced) = &b.kind else { return false };
    let natural = Natural::new(replaced.natural, &b.style, Sides::default());
    natural.ratio.is_some() && natural.width.is_none() && natural.height.is_none()
}

/// Tamaño de la caja de borde.
pub(crate) fn size(engine: &mut Engine<'_>, id: BoxId, space: &Space, edges: &Edges) -> Size<Lu> {
    let insets = edges.insets();
    let content = content_size(engine, id, space, edges);
    Size::new(content.width + insets.horizontal(), content.height + insets.vertical())
}

fn content_size(engine: &mut Engine<'_>, id: BoxId, space: &Space, edges: &Edges) -> Size<Lu> {
    let (kind, natural) = match &engine.tree[id].kind {
        BoxKind::Marker(shape) => return marker_size(engine, id, *shape),
        BoxKind::Replaced(replaced) => (replaced.kind, replaced.natural),
        _ => return Size::default(),
    };
    let style = engine.tree[id].style.clone();
    let natural = Natural::new(natural, &style, edges.insets());
    // Una imagen que todavía no ha llegado no ocupa nada; un lienzo o un marco vacíos, sí.
    let default = if kind == ReplacedKind::Image { Size::default() } else { default_size(&style) };

    let sizer = Sizer { id, space, edges, ratio: None };
    let insets = edges.insets();
    let forced_width = space.forced.width.map(|w| (w - insets.horizontal()).non_negative());
    let forced_height = space.forced.height.map(|h| (h - insets.vertical()).non_negative());
    let (min_height, max_height) = sizer.height_limits(&style);
    let clamp_height = |h: Lu| h.min(max_height).max(min_height);
    let own_height = sizer.height(&style, style.height()).filter(|_| !space.ignores_height);
    let height = forced_height.or_else(|| own_height.map(clamp_height));

    let available =
        (space.width < Lu::MAX).then(|| (space.width - edges.margin.horizontal() - insets.horizontal()).non_negative());

    // Con proporción, lo que ocupa su contenido es lo que mediría sin límites de ancho.
    let own_width = natural.ratio.is_some().then(|| match height {
        Some(height) => natural.width_for(height).unwrap_or(default.width),
        None => {
            let free = free_size(&natural, default, available);
            limit(free, true, (Lu::ZERO, Lu::MAX), (min_height, max_height)).width
        }
    });
    let mut bound = |size| match own_width {
        Some(width) if is_intrinsic(size) => Some(width),
        _ => sizer.width(engine, size, height),
    };
    let min_width = bound(style.min_width()).unwrap_or(Lu::ZERO);
    let max_width = bound(style.max_width()).unwrap_or(Lu::MAX).max(min_width);
    let clamp_width = |w: Lu| w.min(max_width).max(min_width);
    // Lo que ocupa su contenido es lo mismo que mediría con `auto`.
    let wanted = Some(style.width()).filter(|w| !(natural.ratio.is_some() && is_intrinsic(w)));
    let width = forced_width.or_else(|| wanted.and_then(|w| sizer.width(engine, w, height)).map(clamp_width));
    match (width, height) {
        (Some(width), Some(height)) => Size::new(width, height),
        (Some(width), None) => {
            let height = natural.height_for(width).or(natural.height).unwrap_or(default.height);
            Size::new(width, clamp_height(height))
        }
        (None, Some(height)) => {
            let width = natural.width_for(height).or(natural.width).unwrap_or(default.width);
            Size::new(clamp_width(width), height)
        }
        (None, None) => {
            let free = free_size(&natural, default, available);
            limit(free, natural.ratio.is_some(), (min_width, max_width), (min_height, max_height))
        }
    }
}

/// Tamaño sin ninguna restricción, cuando `width` y `height` son `auto`.
fn free_size(natural: &Natural, default: Size<Lu>, available: Option<Lu>) -> Size<Lu> {
    match (natural.width, natural.height) {
        (Some(width), Some(height)) => Size::new(width, height),
        (Some(width), None) => Size::new(width, natural.height_for(width).unwrap_or(default.height)),
        (None, Some(height)) => Size::new(natural.width_for(height).unwrap_or(default.width), height),
        (None, None) => {
            // Un SVG que solo tiene `viewBox` llena el ancho que haya, como un bloque. Al medir a su contenedor no aporta nada: su ancho depende de él.
            let width = if natural.ratio.is_some() { available.unwrap_or_default() } else { default.width };
            Size::new(width, natural.height_for(width).unwrap_or(default.height))
        }
    }
}

/// Aplica los límites sin deformar el contenido mientras se pueda: la tabla de CSS 2 §10.4.
fn limit(size: Size<Lu>, keeps_ratio: bool, (min_w, max_w): (Lu, Lu), (min_h, max_h): (Lu, Lu)) -> Size<Lu> {
    let Size { width: w, height: h } = size;
    let clamped = Size::new(w.min(max_w).max(min_w), h.min(max_h).max(min_h));
    if !keeps_ratio || w <= Lu::ZERO || h <= Lu::ZERO {
        return clamped;
    }
    // Ancho que corresponde a una altura y al revés, según la proporción de lo que hay.
    let (width_at, height_at) = (|height: Lu| w.mul_div(height, h), |width: Lu| h.mul_div(width, w));
    // Compara max_w/w con max_h/h sin dividir.
    let ratio_is_less =
        |a: Lu, b: Lu| i64::from(a.raw()) * i64::from(h.raw()) <= i64::from(b.raw()) * i64::from(w.raw());
    match (w > max_w, w < min_w, h > max_h, h < min_h) {
        (true, _, false, false) => Size::new(max_w, height_at(max_w).max(min_h)),
        (_, true, false, false) => Size::new(min_w, height_at(min_w).min(max_h)),
        (false, false, true, _) => Size::new(width_at(max_h).max(min_w), max_h),
        (false, false, _, true) => Size::new(width_at(min_h).min(max_w), min_h),
        (true, _, true, _) if ratio_is_less(max_w, max_h) => Size::new(max_w, height_at(max_w).max(min_h)),
        (true, _, true, _) => Size::new(width_at(max_h).max(min_w), max_h),
        (_, true, _, true) if ratio_is_less(min_w, min_h) => Size::new(width_at(min_h).min(max_w), min_h),
        (_, true, _, true) => Size::new(min_w, height_at(min_w).min(max_h)),
        // Uno se pasa y el otro no llega, o no hay nada que limitar.
        _ => clamped,
    }
}

/// Anchos de la caja de borde según el contenido. Con `height` se respeta la proporción.
pub(crate) fn intrinsic(engine: &mut Engine<'_>, id: BoxId, height: Option<Lu>) -> MinMax {
    let insets = edges(&engine.tree[id], None).insets();
    let width = match &engine.tree[id].kind {
        BoxKind::Marker(shape) => marker_size(engine, id, *shape).width,
        BoxKind::Replaced(replaced) => {
            let natural = Natural::new(replaced.natural, &engine.tree[id].style, insets);
            let is_image = replaced.kind == ReplacedKind::Image;
            let default = if is_image { Lu::ZERO } else { default_size(&engine.tree[id].style).width };
            let from_height = height.and_then(|h| natural.width_for(h));
            from_height
                .or(natural.width)
                .unwrap_or_else(|| free_size(&natural, Size::new(default, Lu::ZERO), None).width)
        }
        _ => Lu::ZERO,
    };
    MinMax::both(width + insets.horizontal())
}

/// Lo que mide el lado del triángulo de un `<summary>`, en veces el tamaño de la letra.
const DISCLOSURE: f32 = 0.66;

/// Tamaño de una viñeta dibujada: sale de la altura de las letras, con las mismas cuentas enteras que Blink.
fn marker_size(engine: &Engine<'_>, id: BoxId, shape: MarkerShape) -> Size<Lu> {
    let ascent = inline::font_metrics(engine.fonts, &engine.tree[id].style).ascent.round();
    let height = Lu::px(inline::font_metrics(engine.fonts, &engine.tree[id].style).height().round());
    let width = match shape {
        MarkerShape::Disc | MarkerShape::Circle | MarkerShape::Square => Lu::px((ascent * 2 / 3 + 1) / 2 + 2),
        MarkerShape::DisclosureClosed | MarkerShape::DisclosureOpen => {
            Lu::from_f32(engine.tree[id].style.font_size().px * DISCLOSURE)
        }
    };
    Size::new(width, height)
}

/// Una viñeta dibujada se apoya en la línea como la letra a la que sustituye, y las casillas y los deslizadores, sin contar su margen. Las
/// imágenes no tienen línea base. `height` es el alto de la caja de borde.
pub(crate) fn baselines(engine: &Engine<'_>, id: BoxId, height: Lu, edges: &Edges) -> Baselines {
    let at = match &engine.tree[id].kind {
        BoxKind::Marker(_) => Lu::px(inline::font_metrics(engine.fonts, &engine.tree[id].style).ascent.round()),
        BoxKind::Replaced(replaced) => match replaced.kind {
            // La casilla que dibuja la página se apoya como una caja cualquiera.
            ReplacedKind::Checkbox | ReplacedKind::Radio
                if *engine.tree[id].style.appearance() == faro_css::values::Appearance::None =>
            {
                return Baselines::default();
            }
            ReplacedKind::Checkbox | ReplacedKind::Radio | ReplacedKind::Range => height,
            // La muestra de color deja cuatro píxeles por arriba y por abajo.
            ReplacedKind::ColorWell => {
                let around = Lu::from_f32(4.0 * engine.tree[id].style.effective_zoom());
                (height - edges.insets().bottom - around).non_negative()
            }
            _ => return Baselines::default(),
        },
        _ => return Baselines::default(),
    };
    Baselines { first: Some(at), last: Some(at) }
}

/// Hueco entre una viñeta que cuelga fuera y el texto.
pub(crate) fn marker_gap(engine: &Engine<'_>, id: BoxId) -> Lu {
    match engine.tree[id].kind {
        BoxKind::Marker(MarkerShape::DisclosureClosed | MarkerShape::DisclosureOpen) => Lu::px(8),
        BoxKind::Marker(shape) => {
            // Blink reserva dos tercios de la altura de las letras y ocho píxeles para la viñeta con su hueco.
            let ascent = inline::font_metrics(engine.fonts, &engine.tree[id].style).ascent.round();
            Lu::px(ascent * 2 / 3 + 8) - marker_size(engine, id, shape).width
        }
        BoxKind::Replaced(_) => Lu::px(7),
        // Las que son texto llevan el hueco dentro: «1. ».
        _ => Lu::ZERO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(w: i32, h: i32) -> Size<Lu> {
        Size::new(Lu::px(w), Lu::px(h))
    }

    /// Los diez casos de la tabla de CSS 2 §10.4, con una imagen de 200×100.
    #[test]
    fn los_limites_conservan_la_proporcion_mientras_se_puede() {
        const NONE: i32 = 1_000_000;
        let run = |min_w, max_w, min_h, max_h| {
            limit(px(200, 100), true, (Lu::px(min_w), Lu::px(max_w)), (Lu::px(min_h), Lu::px(max_h)))
        };
        assert_eq!(run(0, NONE, 0, NONE), px(200, 100), "sin límites");
        assert_eq!(run(0, 100, 0, NONE), px(100, 50), "ancho máximo");
        assert_eq!(run(0, 100, 80, NONE), px(100, 80), "ancho máximo que choca con el alto mínimo");
        assert_eq!(run(400, NONE, 0, NONE), px(400, 200), "ancho mínimo");
        assert_eq!(run(400, NONE, 0, 120), px(400, 120), "ancho mínimo que choca con el alto máximo");
        assert_eq!(run(0, NONE, 0, 50), px(100, 50), "alto máximo");
        assert_eq!(run(150, NONE, 0, 50), px(150, 50), "alto máximo que choca con el ancho mínimo");
        assert_eq!(run(0, NONE, 200, NONE), px(400, 200), "alto mínimo");
        assert_eq!(run(0, 300, 200, NONE), px(300, 200), "alto mínimo que choca con el ancho máximo");
        assert_eq!(run(0, 100, 0, 80), px(100, 50), "los dos máximos: manda el ancho");
        assert_eq!(run(0, 180, 0, 50), px(100, 50), "los dos máximos: manda el alto");
        assert_eq!(run(300, NONE, 400, NONE), px(800, 400), "los dos mínimos: manda el alto");
        assert_eq!(run(600, NONE, 120, NONE), px(600, 300), "los dos mínimos: manda el ancho");
        assert_eq!(run(300, NONE, 0, 50), px(300, 50), "ancho mínimo y alto máximo: se deforma");
        assert_eq!(run(0, 100, 200, NONE), px(100, 200), "ancho máximo y alto mínimo: se deforma");
    }

    #[test]
    fn sin_proporcion_cada_lado_va_por_su_cuenta() {
        let no_limit = (Lu::ZERO, Lu::MAX);
        assert_eq!(limit(px(200, 100), false, (Lu::ZERO, Lu::px(50)), no_limit), px(50, 100));
        assert_eq!(
            limit(px(0, 100), true, (Lu::px(10), Lu::MAX), no_limit),
            px(10, 100),
            "una imagen sin ancho no tiene proporción"
        );
    }

    #[test]
    fn un_svg_que_solo_tiene_proporcion_llena_el_ancho() {
        let two = Ratio::new(Size::new(2.0, 1.0), false);
        let natural = Natural { width: None, height: None, ratio: two, insets: Sides::default() };
        assert_eq!(free_size(&natural, DEFAULT, Some(Lu::px(800))), px(800, 400));
        assert_eq!(free_size(&natural, DEFAULT, None), px(0, 0), "sin ancho que llenar, nada");
        let nothing = Natural { width: None, height: None, ratio: None, insets: Sides::default() };
        assert_eq!(free_size(&nothing, DEFAULT, Some(Lu::px(800))), px(300, 150));
    }
}
