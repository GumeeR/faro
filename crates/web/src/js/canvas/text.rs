//! El texto: medirlo y dibujarlo.

use super::*;
use faro_font::{Caps, Feature, FontRequest};

/// Las anchuras de `fontStretch`, en tanto por ciento.
const STRETCHES: [(&str, f32); 9] = [
    ("ultra-condensed", 50.0),
    ("extra-condensed", 62.5),
    ("condensed", 75.0),
    ("semi-condensed", 87.5),
    ("normal", 100.0),
    ("semi-expanded", 112.5),
    ("expanded", 125.0),
    ("extra-expanded", 150.0),
    ("ultra-expanded", 200.0),
];
const CAPS: [(&str, Caps); 7] = [
    ("normal", Caps::Normal),
    ("small-caps", Caps::Small),
    ("all-small-caps", Caps::AllSmall),
    ("petite-caps", Caps::Petite),
    ("all-petite-caps", Caps::AllPetite),
    ("unicase", Caps::Unicase),
    ("titling-caps", Caps::Titling),
];

/// Lo que `fontStretch` y `fontVariantCaps` pasan a valer al poner una fuente.
pub(super) fn variants(request: &FontRequest) -> (&'static str, &'static str) {
    let stretch = STRETCHES.iter().find(|(_, percent)| *percent == request.stretch);
    let caps = CAPS.iter().find(|(_, caps)| *caps == request.caps);
    (stretch.map_or("normal", |found| found.0), caps.map_or("normal", |found| found.0))
}

/// La fuente con la que se escribe: la de `font`, con lo que digan las demás propiedades del texto.
fn request(context: &Context2D, world: &World, core: &Core, font: &FontRequest) -> FontRequest {
    let state = context.state.borrow();
    let mut request = font.clone();
    if let Some((_, percent)) = STRETCHES.iter().find(|(name, _)| *name == state.stretch) {
        request.stretch = *percent;
    }
    if let Some((_, caps)) = CAPS.iter().find(|(name, _)| *name == state.caps) {
        request.caps = *caps;
    }
    if state.kerning == "none" {
        request.features = request.features.iter().copied().chain([Feature::new(b"kern", 0)]).collect();
    }
    let lang: Option<Arc<str>> = match &*state.lang {
        // El del lienzo: el `lang` más cercano.
        "inherit" => context.element.node_in(world).and_then(|node| {
            let mut next = Some(node);
            while let Some(node) = next {
                if let Some(own) = core.document.attr(node, &names::LANG) {
                    return Some(own.into());
                }
                next = core.document.parent(node);
            }
            None
        }),
        own => Some(own.into()),
    };
    if let Some(lang) = lang {
        request.language = (!lang.is_empty()).then_some(lang);
    }
    request
}

/// Un texto ya compuesto, con el lápiz en su origen.
pub(super) struct Line {
    pub(super) path: Path,
    pub(super) width: f32,
    /// Cuánto hay que bajarlo para que quede con la alineación vertical que se pide.
    pub(super) drop: f32,
    pub(super) ascent: f32,
    pub(super) descent: f32,
    pub(super) is_rtl: bool,
}

pub(super) fn compose(context: &Context2D, world: &World, core: &mut Core, text: &str) -> Line {
    context.fresh();
    let font = context.font(core);
    let state = context.state.borrow();
    let text: String =
        text.chars().map(|c| if matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r') { ' ' } else { c }).collect();
    let is_rtl = match state.direction {
        "rtl" => true,
        "ltr" => false,
        _ => context.element.node_in(world).is_some_and(|node| core.is_rtl(node)),
    };
    let own = request(context, world, core, &font.request);
    let metrics = *core.fonts.primary(&own).metrics();
    let (mut path, mut pen) = (Path::new(), 0.0);
    for (range, direction) in bidi_runs(&text, is_rtl) {
        for run in core.fonts.shape(&own, &text, range, direction) {
            for (i, glyph) in run.glyphs.iter().enumerate() {
                path.extend(&run.font.outline(glyph.id).transform(&Affine::translate(pen + glyph.x, glyph.y)));
                pen += glyph.advance;
                if run.glyphs.get(i + 1).is_none_or(|next| next.cluster != glyph.cluster) {
                    pen += state.letter_spacing.0;
                    if text[glyph.cluster as usize..].starts_with([' ', '\u{a0}']) {
                        pen += state.word_spacing.0;
                    }
                }
            }
        }
    }
    let (ascent, descent) = (metrics.ascent, metrics.descent);
    let em = ascent + descent;
    let drop = match state.baseline {
        "top" => ascent * font.request.size / em,
        "hanging" => ascent * 0.8,
        "middle" => (ascent - descent) / 2.0 * font.request.size / em,
        "ideographic" => -descent,
        "bottom" => -descent * font.request.size / em,
        _ => 0.0,
    };
    Line { path, width: pen, drop, ascent, descent, is_rtl }
}

/// Los tramos de un texto que van en un mismo sentido, tal como se ven de izquierda a derecha.
pub(super) fn bidi_runs(text: &str, is_rtl: bool) -> Vec<(std::ops::Range<usize>, Direction)> {
    let base = if is_rtl { BaseDirection::RightToLeft } else { BaseDirection::LeftToRight };
    let levels = bidi_levels(text, base);
    let mut runs: Vec<(std::ops::Range<usize>, u8)> = Vec::new();
    for (at, c) in text.char_indices() {
        let (end, level) = (at + c.len_utf8(), levels[at]);
        match runs.last_mut() {
            Some((range, last)) if *last == level => range.end = end,
            _ => runs.push((at..end, level)),
        }
    }
    let levels: Vec<u8> = runs.iter().map(|(_, level)| *level).collect();
    let direction = |level: u8| if level % 2 == 1 { Direction::RightToLeft } else { Direction::LeftToRight };
    visual_order(&levels).into_iter().map(|i| (runs[i].0.clone(), direction(runs[i].1))).collect()
}

/// Cuánto hay que mover un texto hacia la izquierda según su alineación.
pub(super) fn shift(align: &str, line: &Line) -> f32 {
    match align {
        "center" => line.width / 2.0,
        "right" => line.width,
        "end" if !line.is_rtl => line.width,
        "start" if line.is_rtl => line.width,
        _ => 0.0,
    }
}

pub(super) fn draw_text(ctx: &mut Context, this: &Value, args: &[Value], is_stroke: bool) -> JsResult {
    need(ctx, args, 3, Context2D::NAME, if is_stroke { "strokeText" } else { "fillText" })?;
    let text = args.arg(0).to_std_string(ctx)?;
    let Some([x, y]) = finite(ctx, &args[1..])? else { return Ok(Value::Undefined) };
    let limit = if args.arg(3).is_undefined() { f32::INFINITY } else { args.arg(3).to_number(ctx)? as f32 };
    if limit.is_nan() || limit <= 0.0 {
        return Ok(Value::Undefined);
    }
    let world = world(ctx);
    let context = ctx.receiver::<Context2D>(this)?;
    let line = compose(&context, &world, &mut world.core.borrow_mut(), &text);
    context.draw(ctx, |canvas, state| {
        let squeeze = if line.width > limit { limit / line.width } else { 1.0 };
        let place = Affine::translate(x - shift(state.align, &line) * squeeze, y + line.drop);
        let path = line.path.transform(&place.then_inner(&Affine::scale(squeeze, 1.0)));
        if is_stroke {
            state.stroke.with(state.sampling(), |paint| canvas.stroke_path(&path, &state.line, paint));
        } else {
            state.fill.with(state.sampling(), |paint| canvas.fill_path(&path, FillRule::NonZero, paint));
        }
    });
    Ok(Value::Undefined)
}
