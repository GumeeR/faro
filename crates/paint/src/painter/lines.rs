//! Las líneas de un bloque: cajas en línea, texto y cajas atómicas, en el orden en que se ven.

use faro_base::hash::HashMap;

use faro_base::{Lu, Rect, Sides};
use faro_css::values::BackgroundClip;
use faro_layout::{BoxId, InlineFragment, LayoutTree, Line, LineItem, Source};

use super::backgrounds::Backdrop;
use super::boxes::Frame;
use super::decorations::is_bare;
use super::{Painter, Place};
use crate::list::SQUARE;

/// Una caja en línea en la que se está, y dónde acaba dentro de la línea.
#[derive(Clone, Copy)]
pub(super) struct Open<'t> {
    pub fragment: &'t InlineFragment,
    end: usize,
}

/// Dónde está un trozo dentro de su línea.
#[derive(Clone, Copy)]
pub(super) struct InLine<'l, 't> {
    /// La línea.
    pub line: &'t Line,
    /// Las cajas en línea en las que está, de fuera adentro.
    pub open: &'l [Open<'t>],
}

/// Lo que ocupan seguidos todos los trozos de una caja en línea.
pub(super) struct Strip {
    /// Lo que ocupan los que van delante de cada uno, que se busca por su esquina.
    before: HashMap<(Lu, Lu), Lu>,
    total: Lu,
}

impl Strip {
    fn new(tree: &LayoutTree, id: BoxId) -> Strip {
        let mut strip = Strip { before: HashMap::default(), total: Lu::ZERO };
        for rect in tree.fragments(id) {
            strip.before.entry((rect.y, rect.x)).or_insert(strip.total);
            strip.total += rect.width;
        }
        strip
    }
}

impl<'a> Painter<'a> {
    /// Las líneas de una caja o, con `only`, lo que hay en las de su contenedor dentro de esa caja en línea. El sitio es el de lo que contiene la
    /// caja: ya cuenta lo que se ha desplazado.
    pub(super) fn lines(&mut self, id: BoxId, place: &Place, only: Option<BoxId>) {
        let tree = self.tree;
        let Some(owner) = (if only.is_some() { tree.container(id) } else { Some(id) }) else { return };
        let Some(only) = only else {
            // Van de arriba abajo: en cada columna se empieza por la primera que le toca.
            let lines = &tree[owner].lines;
            let above = |line: &Line| place.column.as_ref().is_some_and(|c| line.rect.y + place.at.y < c.top);
            let below = |line: &Line| place.column.as_ref().is_some_and(|c| line.rect.y + place.at.y >= c.cut);
            for line in lines[lines.partition_point(above)..].iter().take_while(|line| !below(line)) {
                if self.is_line_here(line, place) {
                    self.line(owner, line, 0..line.items.len(), place, Vec::new());
                }
            }
            return;
        };
        // Se va derecho a sus trozos: con miles de cajas en capas propias no se puede recorrer la línea entera para cada una.
        for (n, item) in tree.places(only) {
            let line = &tree[owner].lines[n];
            let LineItem::Inline(fragment) = &line.items[item] else { continue };
            if self.is_line_here(line, place) {
                let around = tree.open_at(owner, n, item, only);
                let mut open: Vec<Open<'a>> =
                    around.into_iter().map(|(fragment, end)| Open { fragment, end }).collect();
                let inside = item + 1..item + 1 + fragment.inside as usize;
                self.inline_box(owner, line, fragment, inside.clone(), place);
                open.push(Open { fragment, end: inside.end });
                self.line(owner, line, inside, place, open);
            }
        }
    }

    /// Una línea va entera en la columna en la que empieza.
    fn is_line_here(&self, line: &Line, place: &Place) -> bool {
        let top = line.rect.y + place.at.y;
        place.column.as_ref().is_none_or(|column| column.top <= top && top < column.cut)
    }

    /// Una parte de una línea. `open` son las cajas en línea en las que está.
    fn line(
        &mut self,
        owner: BoxId,
        line: &'a Line,
        range: std::ops::Range<usize>,
        place: &Place,
        mut open: Vec<Open<'a>>,
    ) {
        let stacking = self.scene.stacking;
        // De una línea que no se ve solo pueden asomar las cajas que lleva dentro.
        let is_hidden = self.is_text_out_of_sight(line.rect.translate(place.at), place);
        let mut i = range.start;
        while i < range.end {
            let item = &line.items[i];
            open.retain(|o| i < o.end);
            i += 1;
            match item {
                LineItem::Inline(fragment) => {
                    let end = i + fragment.inside as usize;
                    if stacking.layer_at(fragment.id).is_some() {
                        // Se pinta en su capa.
                        i = end;
                        continue;
                    }
                    if !(is_hidden && self.is_fragment_out_of_sight(fragment, place)) {
                        self.inline_box(owner, line, fragment, i..end, place);
                    }
                    open.push(Open { fragment, end });
                }
                // El estilo de una primera línea no es el de ninguna caja, y no se sabe cuánto puede sobresalir.
                LineItem::Text(text)
                    if is_hidden
                        && text.style.is_none()
                        && self.is_text_out_of_sight(text.rect.translate(place.at), place) => {}
                LineItem::Text(text) => {
                    let around = InLine { line, open: &open };
                    self.text(text, &around, place);
                }
                LineItem::Atomic(id) => {
                    if stacking.layer_at(*id).is_none() && !self.only_text {
                        let shift = self.tree[*id].rect.origin();
                        self.whole(*id, &Place { at: place.at + shift, ..*place });
                    }
                }
            }
        }
    }

    fn is_fragment_out_of_sight(&self, fragment: &InlineFragment, place: &Place) -> bool {
        let style = self.style(fragment.id);
        !style.background_clip().contains(&BackgroundClip::Text)
            && self.is_box_out_of_sight(style, fragment.rect.translate(place.at), place)
    }

    /// El fondo y el borde del trozo de una caja en línea que cae en una línea. `inside` es lo que lleva dentro.
    fn inline_box(
        &mut self,
        owner: BoxId,
        line: &'a Line,
        fragment: &InlineFragment,
        inside: std::ops::Range<usize>,
        place: &Place,
    ) {
        if !self.is_visible(fragment.id) || self.only_text {
            return;
        }
        let tree = self.tree;
        let b = &tree[fragment.id];
        if is_bare(b) && !matches!(b.source, Source::Pseudo(..)) {
            return;
        }
        let style = &*b.style;
        let rect = self.snap(fragment.rect.translate(place.at));
        let cut = |sides: Sides<Lu>| Sides {
            left: if fragment.has_left { sides.left } else { Lu::ZERO },
            right: if fragment.has_right { sides.right } else { Lu::ZERO },
            ..sides
        };
        let (border, padding) = (cut(b.border).map(Lu::to_f32), cut(b.padding).map(Lu::to_f32));
        let mut frame = Frame::new(rect, style, border, padding);
        let is_whole = fragment.has_left && fragment.has_right;
        if !is_whole {
            // Las esquinas del lado por el que sigue en otra línea son rectas.
            let [tl, tr, br, bl] = frame.radii;
            let none = (0.0, 0.0);
            let (left, right) = (fragment.has_left, fragment.has_right);
            frame.radii = [
                if left { tl } else { none },
                if right { tr } else { none },
                if right { br } else { none },
                if left { bl } else { none },
            ];
        }
        let origin = if is_whole { frame } else { self.whole_strip(fragment, &frame, b.border, b.padding) };
        self.outer_shadows(style, &frame, place);
        let clips_to_text = style.background_clip().contains(&BackgroundClip::Text);
        if clips_to_text {
            let backdrop = Backdrop { origin, area: None };
            self.clipped_to_text(
                place,
                |painter| painter.background(style, &frame, place, &backdrop),
                |painter| painter.line(owner, line, inside, place, Vec::new()),
            );
        } else {
            self.background(style, &frame, place, &Backdrop { origin, area: None });
        }
        self.focused_piece(fragment.id, rect, place);
        self.inner_shadows(style, &frame, place);
        self.border(style, &frame, place);
    }

    /// El marco que tendría una caja en línea si todos sus trozos fueran seguidos en una sola línea: es respecto a lo que se coloca su fondo
    /// (`box-decoration-break: slice`).
    fn whole_strip(
        &mut self,
        fragment: &InlineFragment,
        frame: &Frame,
        border: Sides<Lu>,
        padding: Sides<Lu>,
    ) -> Frame {
        // Una caja con miles de líneas pregunta lo mismo en cada una.
        let tree = self.tree;
        let strip = self.strips.entry(fragment.id).or_insert_with(|| Strip::new(tree, fragment.id));
        let before = strip.before.get(&(fragment.rect.y, fragment.rect.x)).copied().unwrap_or(strip.total);
        let total = strip.total;
        let rect = Rect { x: frame.rect.x - before.to_f32(), width: total.to_f32(), ..frame.rect };
        Frame { rect, radii: SQUARE, border: border.map(Lu::to_f32), padding: padding.map(Lu::to_f32) }
    }
}
