//! Texto (SVG 2 §11). Las letras se convierten en trazados: así se pueden rellenar con un degradado, seguir una curva o servir de recorte.

use std::sync::Arc;

use faro_base::{Affine, Color, Path, Point, Rect};
use faro_css::ComputedStyle;
use faro_css::values::{
    BaselineShift, Direction as CssDirection, Display, DominantBaseline, FontSmoothing, TextAnchor, TextDecorationLine,
    WhiteSpaceCollapse,
};
use faro_dom::{Document, Name, Namespace, NodeId, NodeKind, names};
use faro_font::{Direction, Font, GlyphId};
use faro_gfx::Layer;

use crate::build::{Builder, Scope, href};
use crate::drawing::{Glyph, Group, Ink, Item};
use crate::shapes::outline;
use crate::units::{Axis, fraction, length, lengths, percent_base};

/// Rayas que lleva un texto: por debajo, por encima y por el medio.
type Lines = [bool; 3];

/// Lo que un elemento recibe de los que lo contienen.
#[derive(Clone, Copy)]
struct Outer {
    lines: Lines,
    opacity: f32,
    curve: Option<usize>,
}

/// Una letra del texto, con lo que dicen de ella los atributos.
struct Letter {
    c: char,
    /// El trozo al que pertenece.
    piece: usize,
    x: Option<f32>,
    y: Option<f32>,
    dx: f32,
    dy: f32,
    rotate: Option<f32>,
}

/// Lo que comparten las letras de un mismo elemento.
struct Piece {
    node: NodeId,
    style: Arc<ComputedStyle>,
    lines: Lines,
    /// La de los elementos que hay entre el `<text>` y él.
    opacity: f32,
    /// La curva que sigue.
    curve: Option<usize>,
}

/// Una curva para escribir encima, partida en rectas.
struct Curve {
    /// Cada punto con lo que se lleva recorrido.
    points: Vec<(Point, f32)>,
    start: f32,
}

impl Curve {
    fn new(path: &Path, start: impl FnOnce(f32) -> f32) -> Curve {
        let mut points: Vec<(Point, f32)> = Vec::new();
        let mut total = 0.0;
        path.walk(0.02, |a, b| {
            if points.is_empty() {
                points.push((a, 0.0));
            }
            total += (b - a).length();
            points.push((b, total));
        });
        Curve { points, start: start(total) }
    }

    /// El punto que hay a esa distancia del principio y hacia dónde va la curva.
    fn at(&self, distance: f32) -> Option<(Point, f32)> {
        let last = self.points.last()?.1;
        if !(0.0..=last).contains(&distance) {
            return None;
        }
        let i = self.points.partition_point(|(_, d)| *d < distance).clamp(1, self.points.len() - 1);
        let ((a, from), (b, to)) = (self.points[i - 1], self.points[i]);
        let t = if to > from { (distance - from) / (to - from) } else { 0.0 };
        let way = b - a;
        Some((a + way * t, way.y.atan2(way.x)))
    }
}

/// Un glifo colocado.
struct Placed {
    piece: usize,
    font: Arc<Font>,
    glyph: GlyphId,
    /// Donde está el lápiz.
    at: Point,
    /// Dónde se dibuja respecto al lápiz.
    offset: Point,
    advance: f32,
    rotate: f32,
}

/// Letras que se mueven juntas al alinearlas.
struct Chunk {
    from: usize,
    start: f32,
    end: f32,
    anchor: TextAnchor,
    is_reversed: bool,
}

#[derive(Default)]
struct Gathered {
    letters: Vec<Letter>,
    pieces: Vec<Piece>,
    curves: Vec<Curve>,
}

impl Builder<'_> {
    /// Las figuras de un `<text>`.
    pub fn text(&mut self, node: NodeId, style: &Arc<ComputedStyle>, scope: &Scope) -> Vec<Item> {
        let mut text = Gathered::default();
        let outer = Outer { lines: [false; 3], opacity: 1.0, curve: None };
        self.gather(node, style, scope, outer, &mut text);
        while text.letters.last().is_some_and(|l| l.c == ' ' && collapses(&text.pieces[l.piece].style)) {
            text.letters.pop();
        }
        let (mut placed, mut chunks) = self.place(&text);
        self.stretch(node, style, scope, &mut placed, &mut chunks);
        for (i, chunk) in chunks.iter().enumerate() {
            let width = chunk.end - chunk.start;
            let shift = match (chunk.anchor, chunk.is_reversed) {
                (TextAnchor::Start, false) | (TextAnchor::End, true) => continue,
                (TextAnchor::Middle, _) => width / 2.0,
                (TextAnchor::End, false) | (TextAnchor::Start, true) => width,
            };
            let to = chunks.get(i + 1).map_or(placed.len(), |next| next.from);
            placed[chunk.from..to].iter_mut().for_each(|p| p.at.x -= shift);
        }
        self.draw(&text, &placed, scope)
    }

    /// Reúne las letras de un elemento y de los que lleva dentro.
    fn gather(&mut self, node: NodeId, style: &Arc<ComputedStyle>, scope: &Scope, outer: Outer, out: &mut Gathered) {
        let document = self.document;
        let first = out.letters.len();
        let own = style.text_decoration_line();
        let flags = [TextDecorationLine::UNDERLINE, TextDecorationLine::OVERLINE, TextDecorationLine::LINE_THROUGH];
        let lines: Lines = std::array::from_fn(|i| outer.lines[i] || own.contains(flags[i]));
        let inner = scope.inside(style);
        for child in document.children(node) {
            match document.kind(child) {
                Some(NodeKind::Text(_)) => {
                    out.pieces.push(Piece {
                        node,
                        style: style.clone(),
                        lines,
                        opacity: outer.opacity,
                        curve: outer.curve,
                    });
                    push_text(document, node, document.text(child).unwrap_or(""), out);
                }
                Some(NodeKind::Element(element)) if *element.namespace() == Namespace::Svg => {
                    let name = element.local_name().as_str();
                    if !matches!(name, "tspan" | "textPath" | "a") {
                        continue;
                    }
                    let Some(style) = self.style(child, &inner).filter(|s| *s.display() != Display::None) else {
                        continue;
                    };
                    let mut path = outer.curve;
                    if name == "textPath" {
                        let Some(found) = self.curve(child, &style, scope) else { continue };
                        out.curves.push(found);
                        path = Some(out.curves.len() - 1);
                    }
                    let opacity = outer.opacity * style.opacity();
                    self.gather(child, &style, &inner, Outer { lines, opacity, curve: path }, out);
                }
                _ => {}
            }
        }
        // Lo que diga un elemento de una letra manda sobre lo que digan los de fuera, que llegan después.
        let list = |name: Name, axis: Axis| {
            let text = document.attr(node, &name).unwrap_or("");
            lengths(text, percent_base(axis, scope.viewport), style)
        };
        let letters = &mut out.letters[first..];
        for (letter, x) in letters.iter_mut().zip(list(names::X, Axis::X)) {
            letter.x = letter.x.or(Some(x));
        }
        for (letter, y) in letters.iter_mut().zip(list(names::Y, Axis::Y)) {
            letter.y = letter.y.or(Some(y));
        }
        for (letter, dx) in letters.iter_mut().zip(list(Name::from("dx"), Axis::X)) {
            letter.dx += dx;
        }
        for (letter, dy) in letters.iter_mut().zip(list(Name::from("dy"), Axis::Y)) {
            letter.dy += dy;
        }
        let turns = crate::units::numbers(document.attr(node, &Name::from("rotate")).unwrap_or(""));
        if let Some(last) = turns.last() {
            for (i, letter) in letters.iter_mut().enumerate() {
                letter.rotate = letter.rotate.or(Some(turns.get(i).unwrap_or(last).to_radians()));
            }
        }
    }

    /// La curva de un `<textPath>`.
    fn curve(&mut self, node: NodeId, style: &ComputedStyle, scope: &Scope) -> Option<Curve> {
        let document = self.document;
        let target = self.target(href(document.element(node)?)?.strip_prefix('#'))?;
        let target_style = self.source.style(target)?;
        let outline = outline(document.element(target)?, &target_style, scope.viewport)?;
        let own = crate::build::transform_of(&target_style, Rect::default(), scope.viewport);
        let offset = document.attr(node, &names::START_OFFSET).map(str::trim);
        Some(Curve::new(&outline.path.transform(&own), |total| match offset {
            Some(text) if text.ends_with('%') => fraction(Some(text)).unwrap_or(0.0) * total,
            _ => length(offset, total, style).unwrap_or(0.0),
        }))
    }

    /// Compone las letras y las pone una detrás de otra.
    fn place(&mut self, text: &Gathered) -> (Vec<Placed>, Vec<Chunk>) {
        let letters = &text.letters;
        let string: String = letters.iter().map(|l| l.c).collect();
        let starts: Vec<usize> = string.char_indices().map(|(i, _)| i).chain([string.len()]).collect();
        let (mut placed, mut chunks): (Vec<Placed>, Vec<Chunk>) = (Vec::new(), Vec::new());
        let mut pen = Point::default();
        let mut curve = None;
        let mut from = 0;
        while from < letters.len() {
            let first = &letters[from];
            let piece = &text.pieces[first.piece];
            let continues = |l: &Letter| {
                l.piece == first.piece
                    && l.x.is_none()
                    && l.y.is_none()
                    && l.dx == 0.0
                    && l.dy == 0.0
                    && l.rotate == first.rotate
            };
            let to = from + 1 + letters[from + 1..].iter().take_while(|l| continues(l)).count();
            let is_new_curve = piece.curve != curve;
            if is_new_curve {
                pen = match (piece.curve, curve) {
                    (Some(new), _) => Point::new(text.curves[new].start, 0.0),
                    // Al salir de una curva se sigue donde acaba.
                    (None, Some(old)) => text.curves[old].points.last().map_or(pen, |(p, _)| *p),
                    (None, None) => pen,
                };
                curve = piece.curve;
            }
            let is_new = chunks.is_empty() || first.x.is_some() || first.y.is_some() || is_new_curve;
            pen.x = first.x.filter(|_| piece.curve.is_none()).unwrap_or(pen.x) + first.dx;
            pen.y = first.y.filter(|_| piece.curve.is_none()).unwrap_or(pen.y) + first.dy;
            if is_new {
                chunks.push(Chunk {
                    from: placed.len(),
                    start: pen.x,
                    end: pen.x,
                    anchor: *piece.style.text_anchor(),
                    is_reversed: *piece.style.direction() == CssDirection::Rtl,
                });
            }
            let range = starts[from]..starts[to];
            let direction = direction(&string[range.clone()]);
            let request = self.source.font_request(&piece.style);
            let size = piece.style.font_size().px;
            let spacing = piece.style.letter_spacing().0.resolve(size);
            let word_spacing = piece.style.word_spacing().resolve(size);
            let runs = self.source.fonts().shape(&request, &string, range, direction);
            let rise = baseline(&piece.style, &self.source.fonts().primary(&request));
            for run in runs {
                for (i, glyph) in run.glyphs.iter().enumerate() {
                    let ends_cluster = run.glyphs.get(i + 1).is_none_or(|next| next.cluster != glyph.cluster);
                    let mut advance = glyph.advance;
                    if ends_cluster {
                        let is_space = string[glyph.cluster as usize..].starts_with([' ', '\u{a0}']);
                        advance += spacing + if is_space { word_spacing } else { 0.0 };
                    }
                    placed.push(Placed {
                        piece: first.piece,
                        font: run.font.clone(),
                        glyph: glyph.id,
                        at: pen,
                        offset: Point::new(glyph.x, glyph.y + rise),
                        advance,
                        rotate: first.rotate.unwrap_or(0.0),
                    });
                    pen.x += advance;
                }
            }
            if let Some(chunk) = chunks.last_mut() {
                chunk.end = pen.x;
            }
            from = to;
        }
        (placed, chunks)
    }

    /// `textLength`: separa las letras hasta que el texto mida eso.
    fn stretch(&self, node: NodeId, style: &ComputedStyle, scope: &Scope, placed: &mut [Placed], chunks: &mut [Chunk]) {
        let wanted = self.document.get_attribute(node, "textLength");
        let Some(wanted) = length(wanted, percent_base(Axis::X, scope.viewport), style) else { return };
        let [chunk] = chunks else { return };
        if placed.len() < 2 || wanted <= 0.0 {
            return;
        }
        let gap = (wanted - (chunk.end - chunk.start)) / (placed.len() - 1) as f32;
        for (i, p) in placed.iter_mut().enumerate() {
            p.at.x += gap * i as f32;
        }
        chunk.end = chunk.start + wanted;
    }

    fn draw(&mut self, text: &Gathered, placed: &[Placed], scope: &Scope) -> Vec<Item> {
        let mut paths: Vec<(Path, Option<Rect>)> = text.pieces.iter().map(|_| (Path::new(), None)).collect();
        // Las letras que no son del color del texto.
        let mut colored: Vec<(usize, Glyph)> = Vec::new();
        // El grosor de las rayas de cada trozo y lo que suben sus letras: son los de su primera fuente, aunque alguna letra sea de otra.
        let measure = |piece: &Piece| {
            let font = self.source.fonts().primary(&self.source.font_request(&piece.style));
            ((piece.style.font_size().px / 10.0).max(1.0), font.metrics().ascent)
        };
        let lines: Vec<(f32, f32)> = text.pieces.iter().map(measure).collect();
        for p in placed {
            let piece = &text.pieces[p.piece];
            let place = match piece.curve {
                None => Affine::translate(p.at.x, p.at.y).then_inner(&Affine::rotate(p.rotate)),
                Some(curve) => {
                    // La letra se apoya en la curva por su centro. La que no cabe no se dibuja.
                    let half = p.advance / 2.0;
                    let Some((at, angle)) = text.curves[curve].at(p.at.x + half) else { continue };
                    Affine::translate(at.x, at.y)
                        .then_inner(&Affine::rotate(angle + p.rotate))
                        .then_inner(&Affine::translate(-half, p.at.y))
                }
            };
            let (path, bounds) = &mut paths[p.piece];
            let to_glyph = place.then_inner(&Affine::translate(p.offset.x, p.offset.y));
            if p.font.has_color() && p.font.color_glyph(p.glyph, 1.0).is_some() {
                colored
                    .push((p.piece, Glyph { font: p.font.clone(), id: p.glyph, place: to_glyph, color: Color::BLACK }));
            } else {
                path.extend(&p.font.outline(p.glyph).transform(&to_glyph));
            }
            let mut line = |on: bool, top: f32, thickness: f32| {
                if on {
                    let bar = Rect::new(0.0, p.offset.y + top, p.advance, thickness);
                    path.extend(&Path::rect(bar).transform(&place));
                }
            };
            // Como los del texto de HTML, sin ajustarlos a píxeles enteros.
            let (thick, ascent) = lines[p.piece];
            line(piece.lines[0], thick / 2.0 + 0.8, thick);
            line(piece.lines[1], -ascent - thick, thick);
            line(piece.lines[2], -ascent / 3.0 - thick / 2.0, thick);
            let m = p.font.metrics();
            let cell = Rect::new(0.0, p.offset.y - m.ascent, p.advance, m.ascent + m.descent);
            let cell = place.apply_rect(&cell);
            *bounds = Some(bounds.map_or(cell, |b| b.union(&cell)));
        }
        // Un degradado se reparte por el texto entero, y no por cada trozo.
        let whole = paths.iter().filter_map(|(_, b)| *b).reduce(|a, b| a.union(&b)).unwrap_or_default();
        let mut items = Vec::new();
        let mut colored = colored.into_iter().peekable();
        for (i, (piece, (path, bounds))) in text.pieces.iter().zip(paths).enumerate() {
            if bounds.is_some() {
                let mut shape = self.dressed(piece.node, &piece.style, scope, path, whole);
                shape.bounds = bounds;
                let is_smooth =
                    matches!(piece.style.font_smoothing(), FontSmoothing::Auto | FontSmoothing::SubpixelAntialiased);
                shape.smooth_size = is_smooth.then(|| piece.style.font_size().px);
                let from = items.len();
                // Se dibujan con el relleno y otra vez con el trazo, si los hay.
                let inks = [shape.fill.as_ref(), shape.stroke.as_ref().map(|(_, ink)| ink)];
                let inks: Vec<Color> = inks.into_iter().flatten().map(Ink::flat).collect();
                items.push(Item::Shape(shape));
                while let Some((_, glyph)) = colored.next_if(|(of, _)| *of == i) {
                    let with = |color: &Color| Item::Glyph(Glyph { color: *color, ..glyph.clone() });
                    items.extend(inks.iter().map(with));
                }
                if piece.opacity < 1.0 && !scope.is_clip {
                    let layer = Layer::with_opacity(piece.opacity);
                    let items_of_piece = items.split_off(from);
                    items.push(Item::Group(Group { layer, items: items_of_piece, ..Group::default() }));
                }
            }
        }
        items
    }
}

/// Cuánto baja un texto para apoyarse en otra línea que no sea la suya.
fn baseline(style: &ComputedStyle, font: &Font) -> f32 {
    let m = font.metrics();
    let line = match style.dominant_baseline() {
        DominantBaseline::Middle => m.x_height / 2.0,
        DominantBaseline::Central => (m.ascent - m.descent) / 2.0,
        DominantBaseline::Hanging => m.ascent * 0.8,
        DominantBaseline::Mathematical => m.ascent / 2.0,
        DominantBaseline::TextBeforeEdge => m.ascent,
        DominantBaseline::TextAfterEdge | DominantBaseline::Ideographic => -m.descent,
        _ => 0.0,
    };
    let shift = match style.baseline_shift() {
        BaselineShift::Sub => -(m.ascent + m.descent) / 2.0,
        BaselineShift::Super => (m.ascent + m.descent) / 2.0,
        BaselineShift::Length(length) => length.resolve(style.font_size().px),
    };
    line - shift
}

fn collapses(style: &ComputedStyle) -> bool {
    matches!(style.white_space_collapse(), WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks)
}

/// Añade un texto, con los espacios como manden su estilo o `xml:space`.
fn push_text(document: &Document, node: NodeId, text: &str, out: &mut Gathered) {
    let piece = out.pieces.len() - 1;
    let space = document.inclusive_ancestors(node).find_map(|n| document.attr_ns(n, &Namespace::Xml, "space"));
    let collapses = collapses(&out.pieces[piece].style) && space != Some("preserve");
    for c in text.chars() {
        let c = if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c };
        // Al principio también sobran.
        if c == ' ' && collapses && out.letters.last().is_none_or(|l| l.c == ' ') {
            continue;
        }
        out.letters.push(Letter { c, piece, x: None, y: None, dx: 0.0, dy: 0.0, rotate: None });
    }
}

/// El sentido de un trozo: el de su primera letra que tenga uno.
fn direction(text: &str) -> Direction {
    for c in text.chars() {
        match c {
            '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' => return Direction::RightToLeft,
            c if c.is_alphabetic() => return Direction::LeftToRight,
            _ => {}
        }
    }
    Direction::LeftToRight
}
