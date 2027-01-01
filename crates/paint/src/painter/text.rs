//! Texto: letras, sombras, subrayados, marcas de énfasis y selección.

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::sync::Arc;

use faro_base::{Affine, Color, FillRule, Lu, Path, Point, Rect};
use faro_css::ComputedStyle;
use faro_css::values::{
    BorderStyle, EmphasisShape, FontSmoothing, NoneOr, NormalOr, PaintLayer, TextDecorationLine, TextDecorationSkipInk,
    TextDecorationStyle, TextDecorationThickness, TextEmphasisStyle,
};
use faro_font::{Direction, Font, FontMetrics, GlyphId};
use faro_gfx::{Filter, Layer, Stroke};
use faro_layout::{BoxKind, Source, TextFragment, TextRole, font_request};

use super::borders::{dashes, line_of};
use super::lines::InLine;
use super::{Painter, Place};
use crate::list::{ClipId, Draw, Group, Paint, Shape, Text};

/// Lo que se aparta un subrayado de una letra que lo cruza, como mucho.
const MAX_INK_GAP: f32 = 13.0;

/// El color de la selección mientras la ventana tiene el foco.
const HIGHLIGHT: Color = Color::rgba(0.0, 0.392, 0.882, 0.3);

/// Letras de una misma fuente, ya colocadas.
pub(super) struct Run {
    pub font: Arc<Font>,
    pub glyphs: Arc<[(GlyphId, Point)]>,
}

impl Run {
    /// Solo las que tienen colores propios, si hay alguna.
    fn colored(&self) -> Option<Run> {
        let is_colored = |(glyph, _): &&(GlyphId, Point)| self.font.color_glyph(*glyph, 1.0).is_some();
        let glyphs: Arc<[_]> = if self.font.has_color() {
            self.glyphs.iter().filter(is_colored).copied().collect()
        } else {
            Arc::default()
        };
        (!glyphs.is_empty()).then(|| Run { font: self.font.clone(), glyphs })
    }
}

/// Una línea de adorno que pone un antepasado del texto.
struct Decoration {
    lines: TextDecorationLine,
    style: TextDecorationStyle,
    color: Color,
    thickness: f32,
    /// Altura de la línea base de la caja que la pone.
    baseline: f32,
    metrics: FontMetrics,
    /// Del borde de arriba del subrayado a la línea base.
    underline: f32,
    skips_ink: bool,
}

impl Painter<'_> {
    /// Un trozo de texto con todos sus adornos.
    pub(super) fn text(&mut self, text: &TextFragment, around: &InLine<'_, '_>, place: &Place) {
        let tree = self.tree;
        let style = text.style.as_deref().unwrap_or(self.style(text.id));
        if !self.is_visible(text.id) {
            return;
        }
        let current = *style.color();
        // La línea base cae en píxeles enteros de CSS, también en pantallas con más de un píxel por cada uno.
        let start = Point::new((place.at.x + text.rect.x).to_f32(), super::round(place.at.y + text.baseline).to_f32());
        let mut pen = start.x;
        let mut runs = Vec::with_capacity(text.runs.len());
        for run in &text.runs {
            let mut glyphs = Vec::with_capacity(run.glyphs.len());
            for glyph in &run.glyphs {
                glyphs.push((glyph.id, Point::new(pen + glyph.x, start.y + glyph.y)));
                pen += glyph.advance;
            }
            runs.push(Run { font: run.font.clone(), glyphs: glyphs.into() });
        }
        let is_smooth = matches!(style.font_smoothing(), FontSmoothing::Auto | FontSmoothing::SubpixelAntialiased);
        if self.only_text {
            self.glyphs(&runs, Color::BLACK, is_smooth, place);
            return;
        }
        if let Source::Text(node) | Source::Generated(node) = tree[text.id].source
            && text.role == TextRole::Content
            && let Some(selected) = self.scene.source.selected(node)
            && let BoxKind::Text(data) = &tree[text.id].kind
        {
            let (from, to) = (data.offsets.to_shown(selected.start), data.offsets.to_shown(selected.end));
            let (from, to) = (from.max(text.range.start), to.min(text.range.end));
            if from < to {
                // La selección ocupa toda la altura de la línea, y no solo la de las letras.
                let part = text.part(from..to);
                let rect = Rect { y: around.line.rect.y, height: around.line.rect.height, ..part };
                let rect = self.snap(rect.translate(place.at));
                self.fill(place, Shape::Rect(rect), HIGHLIGHT);
            }
        }
        self.composing(text, around, place);
        let decorations = self.text_decorations(text, around, place);
        let width = text.rect.width.to_f32();
        let fill = style.text_fill_color().to_srgb(current);
        // La primera sombra de la lista va encima de las demás.
        for shadow in style.text_shadow().0.iter().rev() {
            let (offset, color) = (Point::new(shadow.x.0, shadow.y.0), shadow.color.to_srgb(current));
            if color.is_transparent() {
                continue;
            }
            let filter =
                Filter::Shadow(faro_gfx::Shadow { offset, sigma: shadow.blur.0 / 2.0, spread: 0.0, color, only: true });
            let layer = Layer { filters: vec![filter], ..Layer::default() };
            self.out.begin(place.space, place.clip, Group { layer, ..Group::default() });
            self.decoration_lines(&decorations, false, &runs, start.x, width, Some(Color::BLACK), place);
            self.glyphs(&runs, Color::BLACK, is_smooth, place);
            self.decoration_lines(&decorations, true, &runs, start.x, width, Some(Color::BLACK), place);
            self.out.end();
        }
        self.decoration_lines(&decorations, false, &runs, start.x, width, None, place);
        let stroke_width = style.text_stroke_width().0;
        let order = match style.paint_order() {
            NormalOr::Normal => [PaintLayer::Fill, PaintLayer::Stroke, PaintLayer::Markers],
            NormalOr::Value(order) => order.0,
        };
        for layer in order {
            match layer {
                PaintLayer::Fill => self.glyphs(&runs, fill, is_smooth, place),
                PaintLayer::Stroke if stroke_width > 0.0 => {
                    let color = style.text_stroke_color().to_srgb(current);
                    let path = outlines(&runs);
                    let draw = Draw::Stroke(Arc::new(path), Stroke::new(stroke_width), Paint::Color(color));
                    self.out.add(place.space, place.clip, draw);
                    // Un emoji no tiene contorno: con el trazo se dibuja otra vez.
                    let emoji: Vec<Run> = runs.iter().filter_map(Run::colored).collect();
                    self.glyphs(&emoji, color, is_smooth, place);
                }
                _ => {}
            }
        }
        if let NoneOr::Value(mark) = style.text_emphasis_style() {
            self.emphasis(style, mark, text, start, place);
        }
        self.decoration_lines(&decorations, true, &runs, start.x, width, None, place);
    }

    /// La raya que lleva debajo lo que se está componiendo: un acento que espera su letra.
    fn composing(&mut self, text: &TextFragment, around: &InLine<'_, '_>, place: &Place) {
        let b = &self.tree[text.id];
        let (Source::Text(node) | Source::Generated(node)) = b.source else { return };
        let BoxKind::Text(data) = &b.kind else { return };
        let Some(range) = self.scene.source.composing(node).filter(|_| text.role == TextRole::Content) else { return };
        let from = data.offsets.to_shown(range.start).max(text.range.start);
        let to = data.offsets.to_shown(range.end).min(text.range.end);
        if from < to {
            let part = text.part(from..to);
            let line = Rect { y: around.line.baseline + Lu::px(2), height: Lu::px(1), ..part };
            let line = self.snap(line.translate(place.at));
            self.fill(place, Shape::Rect(line), b.style.color().to_srgb());
        }
    }

    pub(super) fn glyphs(&mut self, runs: &[Run], color: Color, is_smooth: bool, place: &Place) {
        if color.is_transparent() {
            return;
        }
        for run in runs.iter().filter(|run| !run.glyphs.is_empty()) {
            let text = Text { font: run.font.clone(), glyphs: run.glyphs.clone(), color, is_smooth };
            self.out.add(place.space, place.clip, Draw::Text(text));
        }
    }

    /// Los subrayados y tachados que le tocan a un texto, del más exterior al más interior. No se heredan: los pone cada antepasado, con su color
    /// y su grosor, y llegan hasta lo que flota, lo que está fuera del flujo y las cajas atómicas (CSS Text Decoration 4 §2.1).
    fn text_decorations(&self, text: &TextFragment, around: &InLine<'_, '_>, place: &Place) -> Vec<Decoration> {
        let tree = self.tree;
        let mut out = Vec::new();
        for id in tree.flow_ancestors(text.id) {
            let b = &tree[id];
            let style = &*b.style;
            let lines = *style.text_decoration_line();
            if lines != TextDecorationLine::NONE && b.source != Source::Anonymous {
                let request = font_request(style);
                let metrics = *self.scene.fonts.primary(&request).metrics();
                let fragment = around.open.iter().find(|open| open.fragment.id == id).map(|open| open.fragment);
                let baseline = match fragment {
                    Some(fragment) => {
                        fragment.rect.y + b.border.top + b.padding.top + Lu::from_f32(metrics.ascent.round())
                    }
                    None => around.line.baseline,
                };
                let size = request.size;
                let automatic = (size / 10.0).max(1.0);
                let thickness = match style.text_decoration_thickness() {
                    TextDecorationThickness::Auto => automatic,
                    TextDecorationThickness::FromFont => metrics.underline_thickness.max(1.0),
                    TextDecorationThickness::Length(length) => length.resolve(size).round().max(1.0),
                };
                let position = style.text_underline_position();
                let offset = style.text_underline_offset().value().map(|offset| offset.resolve(size));
                let underline = if position.under {
                    metrics.descent.round() + offset.unwrap_or(0.0).round()
                } else if position.from_font {
                    -metrics.underline_position + offset.unwrap_or(0.0)
                } else {
                    // Cerca de la línea base, con un hueco que crece con el grosor. Con una distancia escrita, solo esa.
                    offset.map_or_else(|| (thickness / 2.0).ceil().max(1.0), f32::round)
                };
                out.push(Decoration {
                    lines,
                    style: *style.text_decoration_style(),
                    color: style.text_decoration_color().to_srgb(*style.color()),
                    thickness,
                    baseline: (place.at.y + baseline).to_f32(),
                    metrics,
                    underline,
                    skips_ink: *style.text_decoration_skip_ink() != TextDecorationSkipInk::None,
                });
            }
            if b.float.is_some() || b.is_out_of_flow() || (b.inline_level && !b.is_fragmented()) {
                break;
            }
        }
        out.reverse();
        out
    }

    /// Las líneas que van por debajo de las letras o, con `through`, las que las tachan.
    fn decoration_lines(
        &mut self,
        all: &[Decoration],
        through: bool,
        runs: &[Run],
        x: f32,
        width: f32,
        color: Option<Color>,
        place: &Place,
    ) {
        for d in all {
            let color = color.unwrap_or(d.color);
            // Los bordes de arriba, contados desde la línea base hacia abajo.
            let gap = d.thickness + 1.0;
            let ascent = d.metrics.ascent.round();
            let mut lines = Vec::new();
            if through {
                if d.lines.contains(TextDecorationLine::LINE_THROUGH) {
                    let gap = if d.style == TextDecorationStyle::Wavy { 0.0 } else { gap };
                    lines.push((-ascent + 2.0 * d.metrics.ascent / 3.0 - d.thickness / 2.0, gap, false));
                }
            } else {
                if d.lines.contains(TextDecorationLine::UNDERLINE) {
                    lines.push((d.underline, gap, d.skips_ink));
                }
                if d.lines.contains(TextDecorationLine::OVERLINE) {
                    // Se apoya en lo alto de las letras, por fuera.
                    let top = -ascent - d.thickness.floor().max(1.0);
                    lines.push((top, -gap, d.skips_ink));
                }
            }
            for (top, second, skips) in lines {
                let y = d.baseline + top;
                self.decoration_line(d, y, second, skips, runs, x, width, color, place);
            }
        }
    }

    fn decoration_line(
        &mut self,
        d: &Decoration,
        y: f32,
        second: f32,
        skips: bool,
        runs: &[Run],
        x: f32,
        width: f32,
        color: Color,
        place: &Place,
    ) {
        if width.max(0.0) == 0.0 || color.is_transparent() {
            return;
        }
        // Los puntos y los guiones son trazos y se redondean; lo demás son rectángulos.
        let is_dashed = matches!(d.style, TextDecorationStyle::Dotted | TextDecorationStyle::Dashed);
        let thick = if is_dashed { d.thickness.round() } else { d.thickness.floor() }.max(1.0);
        let is_double = d.style == TextDecorationStyle::Double;
        let is_wavy = d.style == TextDecorationStyle::Wavy;
        let (length, reach) = wave_size(d.thickness);
        // Donde está la onda, y no solo la línea sobre la que va: una cúbica se aparta √3/6 de lo que se apartan sus puntos de control.
        let axis = y + second + 0.5;
        let half = reach * 3.0f32.sqrt() / 6.0 + d.thickness / 2.0;
        let (top, height) = if is_wavy {
            (axis - half, 2.0 * half)
        } else if is_double {
            (y.min(y + second), d.thickness + second.abs())
        } else {
            (y, d.thickness)
        };
        // Los huecos que dejan las letras que cruzan la línea.
        let gaps = if skips { ink_gaps(runs, top, top + height, d.thickness.min(MAX_INK_GAP)) } else { Vec::new() };
        let clip = place.clip;
        match d.style {
            TextDecorationStyle::Wavy => {
                // La onda se aparta de las letras lo mismo que la segunda línea de un adorno doble.
                let wave = wave(x, axis, width, length, reach);
                let area = Rect::new(x, top - 1.0, width, height + 2.0);
                let clip = self.out.clip(clip, place.space, Shape::Rect(area));
                let clip = self.clip_out(clip, &gaps, area, place);
                let draw = Draw::Stroke(Arc::new(wave), line_of(d.thickness), Paint::Color(color));
                self.out.add(place.space, clip, draw);
            }
            TextDecorationStyle::Dotted | TextDecorationStyle::Dashed => {
                let style =
                    if d.style == TextDecorationStyle::Dotted { BorderStyle::Dotted } else { BorderStyle::Dashed };
                let middle = (y + (thick / 2.0).max(0.5)).floor() + if thick % 2.0 == 1.0 { 0.5 } else { 0.0 };
                let mut path = Path::new();
                // Los puntos redondos asoman medio grosor por cada extremo.
                let inner = if style == BorderStyle::Dotted && thick > 3.0 { thick / 2.0 } else { 0.0 };
                path.move_to(Point::new(x + inner, middle));
                path.line_to(Point::new((x + width - inner).max(x + inner + 1e-3), middle));
                let (dash, cap) = dashes(style, thick, width.round(), false).unwrap_or_default();
                let stroke = Stroke { dash, cap, ..line_of(thick) };
                let clip = self.clip_out(clip, &gaps, Rect::new(x, middle - thick, width, 2.0 * thick), place);
                self.out.add(place.space, clip, Draw::Stroke(Arc::new(path), stroke, Paint::Color(color)));
            }
            _ => {
                let mut rows = vec![(y + 0.5).floor()];
                if is_double {
                    rows.push((y + second + 0.5).floor());
                }
                for row in rows {
                    let mut from = x;
                    for (start, end) in gaps.iter().copied().chain([(x + width, x + width)]) {
                        let to = start.min(x + width);
                        if to > from {
                            let part = Rect::new(from, row, to - from, thick);
                            let draw = Draw::Fill(Shape::Rect(part), Paint::Color(color));
                            self.out.add(place.space, clip, draw);
                        }
                        from = from.max(end);
                    }
                }
            }
        }
    }

    /// Un recorte que deja fuera unos huecos de una franja.
    fn clip_out(&mut self, clip: ClipId, gaps: &[(f32, f32)], area: Rect, place: &Place) -> ClipId {
        if gaps.is_empty() {
            return clip;
        }
        let mut path = Path::rect(area);
        for (from, to) in gaps {
            path.add_rect(Rect::new(*from, area.y, to - from, area.height));
        }
        self.out.clip(clip, place.space, Shape::Path(Arc::new(path), FillRule::EvenOdd))
    }

    /// Las marcas que van encima o debajo de cada letra (`text-emphasis`).
    fn emphasis(
        &mut self,
        style: &ComputedStyle,
        mark: &TextEmphasisStyle,
        text: &TextFragment,
        start: Point,
        place: &Place,
    ) {
        let BoxKind::Text(data) = &self.tree[text.id].kind else { return };
        if text.role != TextRole::Content {
            return;
        }
        let mark = mark_text(mark);
        let mut request = font_request(style);
        let metrics = *self.scene.fonts.primary(&request).metrics();
        request.size /= 2.0;
        let shaped = self.scene.fonts.shape(&request, &mark, 0..mark.len(), Direction::LeftToRight);
        let Some(first) = shaped.first() else { return };
        let own = *first.font.metrics();
        let width: f32 = shaped.iter().flat_map(|run| &run.glyphs).map(|g| g.advance).sum();
        let position = style.text_emphasis_position();
        let y = if position.under {
            start.y + metrics.descent.round() + own.ascent.round()
        } else {
            start.y - metrics.ascent.round() - own.descent.round()
        };
        let color = style.text_emphasis_color().to_srgb(*style.color());
        let mut marks: Vec<Run> =
            shaped.iter().map(|run| Run { font: run.font.clone(), glyphs: Arc::from([]) }).collect();
        let mut placed: Vec<Vec<(GlyphId, Point)>> = vec![Vec::new(); marks.len()];
        let mut pen = start.x;
        for run in &text.runs {
            let mut i = 0;
            while i < run.glyphs.len() {
                // Un grupo de letras lleva una sola marca, centrada sobre todo él.
                let cluster = run.glyphs[i].cluster;
                let mut advance = 0.0;
                while i < run.glyphs.len() && run.glyphs[i].cluster == cluster {
                    advance += run.glyphs[i].advance;
                    i += 1;
                }
                let letter = data.text.get(cluster as usize..).and_then(|rest| rest.chars().next());
                if letter.is_some_and(takes_emphasis) {
                    let mut x = pen + (advance - width) / 2.0;
                    for (slot, run) in placed.iter_mut().zip(&shaped) {
                        for glyph in &run.glyphs {
                            slot.push((glyph.id, Point::new(x + glyph.x, y + glyph.y)));
                            x += glyph.advance;
                        }
                    }
                }
                pen += advance;
            }
        }
        for (run, glyphs) in marks.iter_mut().zip(placed) {
            run.glyphs = glyphs.into();
        }
        let is_smooth = matches!(style.font_smoothing(), FontSmoothing::Auto | FontSmoothing::SubpixelAntialiased);
        self.glyphs(&marks, color, is_smooth, place);
    }
}

/// El carácter que dibuja una marca de énfasis.
fn mark_text(mark: &TextEmphasisStyle) -> String {
    let (open, shape) = match mark {
        TextEmphasisStyle::Text(text) => return text.to_string(),
        TextEmphasisStyle::Mark { open, shape } => (*open, *shape),
    };
    let [filled, hollow] = match shape {
        EmphasisShape::Dot => ['•', '◦'],
        EmphasisShape::Circle => ['●', '○'],
        EmphasisShape::DoubleCircle => ['◉', '◎'],
        EmphasisShape::Triangle => ['▲', '△'],
        EmphasisShape::Sesame => ['﹅', '﹆'],
    };
    String::from(if open { hollow } else { filled })
}

/// Verdadero si una letra lleva marca de énfasis: ni espacios ni signos (CSS Text Decoration 4 §3.3).
fn takes_emphasis(c: char) -> bool {
    !c.is_whitespace()
        && !c.is_control()
        && !c.is_ascii_punctuation()
        && !matches!(
            c,
            '、' | '。'
                | '，'
                | '．'
                | '！'
                | '？'
                | '…'
                | '—'
                | '·'
                | '¡'
                | '¿'
                | '«'
                | '»'
                | '“'
                | '”'
                | '‘'
                | '’'
        )
}

/// Los contornos de todas las letras, en una sola figura.
fn outlines(runs: &[Run]) -> Path {
    let mut path = Path::new();
    for run in runs {
        for (glyph, at) in run.glyphs.iter() {
            path.extend(&run.font.outline(*glyph).transform(&Affine::translate(at.x, at.y)));
        }
    }
    path
}

/// Dónde hay que cortar un subrayado que ocupa de `top` a `bottom` para no tocar las letras que lo cruzan, de izquierda a derecha.
fn ink_gaps(runs: &[Run], top: f32, bottom: f32, margin: f32) -> Vec<(f32, f32)> {
    let mut gaps: Vec<(f32, f32)> = Vec::new();
    for run in runs {
        for (glyph, at) in run.glyphs.iter() {
            let reach = glyph_reach(&run.font, *glyph, top - at.y, bottom - at.y);
            if let Some((low, high)) = reach {
                // El hueco va por píxeles enteros: los que tienen el centro dentro.
                let edge = |v: f32| (v + 0.5).floor();
                let gap = (edge(at.x + low - margin), edge(at.x + high + margin));
                match gaps.last_mut() {
                    Some(last) if gap.0 <= last.1 => last.1 = last.1.max(gap.1),
                    _ => gaps.push(gap),
                }
            }
        }
    }
    gaps
}

thread_local! {
    /// Lo que ya se ha preguntado a [`glyph_reach`]: leer el contorno de cada letra subrayada en cada fotograma se nota.
    static REACHES: RefCell<HashMap<(u32, GlyphId, [u32; 2]), Option<(f32, f32)>>> = RefCell::default();
}

/// Lo que ocupa a lo ancho la parte de una letra que está entre dos alturas, medidas desde su línea de base. `None` si no llega hasta ahí.
fn glyph_reach(font: &Font, glyph: GlyphId, from: f32, to: f32) -> Option<(f32, f32)> {
    let key = (font.id(), glyph, [from.to_bits(), to.to_bits()]);
    if let Some(known) = REACHES.with_borrow(|all| all.get(&key).copied()) {
        return known;
    }
    let reach = find_reach(font, glyph, from, to);
    REACHES.with_borrow_mut(|all| {
        // Con muchas fuentes y tamaños distintos vale más empezar otra vez que crecer sin fin.
        if all.len() >= 8192 {
            all.clear();
        }
        all.insert(key, reach);
    });
    reach
}

fn find_reach(font: &Font, glyph: GlyphId, from: f32, to: f32) -> Option<(f32, f32)> {
    let outline = font.outline(glyph);
    let bounds = outline.bounds()?;
    if bounds.bottom() <= from || bounds.y >= to {
        return None;
    }
    let mut reach: Option<(f32, f32)> = None;
    outline.flatten(0.1, |a, b| {
        let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
        if b.y < from || a.y > to {
            return;
        }
        let x_at = |y: f32| {
            if b.y > a.y { a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y)).clamp(0.0, 1.0) } else { a.x }
        };
        for x in [x_at(from.max(a.y)), x_at(to.min(b.y)), if a.y == b.y { b.x } else { x_at(to.min(b.y)) }] {
            let (low, high) = reach.unwrap_or((x, x));
            reach = Some((low.min(x), high.max(x)));
        }
    });
    reach
}

/// Lo que mide cada onda de un subrayado de ese grosor, y lo que se apartan del eje sus puntos de control. Son las proporciones de Blink.
fn wave_size(thickness: f32) -> (f32, f32) {
    (1.0 + 2.0 * (2.0 * thickness + 0.5).round(), 0.5 + (3.0 * thickness + 0.5).round())
}

/// La onda de un subrayado ondulado, algo más larga que el texto por los dos lados.
fn wave(x: f32, y: f32, width: f32, length: f32, reach: f32) -> Path {
    let mut path = Path::new();
    let mut at = x - length;
    path.move_to(Point::new(at, y));
    while at < x + width {
        let middle = at + length / 2.0;
        path.cubic_to(Point::new(middle, y + reach), Point::new(middle, y - reach), Point::new(at + length, y));
        at += length;
    }
    path
}
