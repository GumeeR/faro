//! Una línea: a qué altura va cada cosa, en qué orden se ve y qué trozos quedan (CSS Inline 3 §4 y §5, CSS Writing Modes 4 §2).
//!
//! Primero se hace un borrador ([`Draft`]), que ya sabe la altura de la línea pero no dónde está. Con la altura se comprueba que los
//! flotantes de más abajo dejan sitio, y entonces se coloca todo.

use std::ops::Range;
use std::sync::Arc;

use faro_base::{Lu, Point, Size};
use faro_css::ComputedStyle;
use faro_css::values::{VerticalAlign, VerticalAlignKeyword};

use super::breaker::{Ending, Row};
use super::has_edge;
use super::paragraph::{Item, ItemKind, Paragraph};
use crate::engine::Engine;
use crate::floats::Band;
use crate::fonts::{TextStyle, normal_line_height, whole_extent};
use crate::sizing;
use crate::tree::{BoxId, GlyphRun, TextRole};

mod placed;

pub(crate) use self::placed::align_shift;
pub(super) use self::placed::used_align;

/// Lo que algo sube y baja desde su línea base.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Extent {
    pub ascent: Lu,
    pub descent: Lu,
}

impl Extent {
    pub fn height(self) -> Lu {
        self.ascent + self.descent
    }

    fn with(self, other: Extent) -> Extent {
        Extent { ascent: self.ascent.max(other.ascent), descent: self.descent.max(other.descent) }
    }

    /// Visto desde una línea base que está `by` por encima de la suya.
    fn lowered(self, by: Lu) -> Extent {
        Extent { ascent: self.ascent - by, descent: self.descent + by }
    }

    /// El de un texto con su altura de línea: lo que falta o sobra se reparte arriba y abajo.
    fn of(ascent: Lu, descent: Lu, line_height: Lu) -> Extent {
        let leading = line_height - ascent - descent;
        let above = Lu::px((leading / 2).floor());
        Extent { ascent: ascent + above, descent: descent + leading - above }
    }

    pub fn strut(style: &TextStyle) -> Extent {
        Extent::of(style.ascent, style.descent, style.line_height)
    }
}

/// Una caja atómica ya medida.
#[derive(Clone, Copy, Debug)]
pub(super) struct Atom {
    /// Caja de margen alrededor de su línea base.
    pub extent: Extent,
    /// Una viñeta dibujada, que en la línea ocupa lo que ocuparía el texto al que sustituye.
    pub is_glyph: bool,
}

/// Lo que hay que saber del bloque para colocar sus líneas.
pub(super) struct Setting<'a> {
    /// El bloque que contiene las líneas.
    pub block: BoxId,
    pub paragraph: &'a Paragraph,
    /// Uno por elemento; solo lo tienen las cajas atómicas.
    pub atoms: &'a [Option<Atom>],
    /// Esquina de la caja de borde del bloque en el contexto de formato.
    pub at: Point<Lu>,
    /// Los lados de su caja de contenido, también en él.
    pub within: Band,
    /// Base de los porcentajes.
    pub percent: Size<Option<Lu>>,
    /// Las cajas sin texto no dan altura a la línea: es uno de los modos de compatibilidad.
    pub quirks: bool,
}

/// Una caja que está en la línea, o la línea entera si es la primera.
struct Node {
    parent: usize,
    id: BoxId,
    style: usize,
    /// Aquí empieza, y aquí acaba.
    opens: bool,
    closes: bool,
    is_atomic: bool,
    has_leaf: bool,
    /// Lo que ocupa con todo lo que contiene y no va por libre. Falta si no da altura.
    extent: Option<Extent>,
    /// Su línea base está `lowered` por debajo de la de `anchor`.
    anchor: usize,
    lowered: Lu,
    /// Lo que además se mueve sin que la línea lo tenga en cuenta. Las que se pegan a un borde de la línea se mueven también con las cajas que las
    /// rodean, como en Chromium.
    drift: Lu,
}

/// Algo de la línea que no contiene nada, en el orden en que se lee.
struct Leaf {
    node: usize,
    /// Falta en lo que no tiene sentido propio: ver [`Draft::levels`].
    level: Option<u8>,
    width: Lu,
    kind: LeafKind,
}

enum LeafKind {
    Text(Text),
    /// Una caja atómica: su nodo y su elemento.
    Atomic(usize, usize),
    /// Una caja fuera del flujo, y si hay algo en la línea delante de ella.
    OutOfFlow {
        id: BoxId,
        item: usize,
        has_before: bool,
    },
    /// Una caja en línea sin nada dentro.
    Empty,
    /// Donde empieza o acaba un trozo aislado (`unicode-bidi: isolate`). No se ve, pero va en el sentido de lo que lo rodea y separa lo de dentro
    /// de lo de fuera al ordenar la línea.
    Isolate,
}

#[derive(Clone)]
struct Text {
    id: BoxId,
    /// En el texto del párrafo.
    range: Range<u32>,
    /// Donde empieza el texto de su caja.
    base: u32,
    rtl: bool,
    role: TextRole,
    /// Con los `cluster` contados en el texto de su caja.
    runs: Vec<GlyphRun>,
}

/// Una línea sin colocar.
pub(super) struct Draft {
    nodes: Vec<Node>,
    leaves: Vec<Leaf>,
    /// Hay algo que se ve o que ocupa. Si no, la línea no existe: no da altura.
    pub is_visible: bool,
}

/// Dónde se coloca una línea y cómo.
#[derive(Clone, Copy)]
pub(super) struct Place {
    /// En el contexto de formato.
    pub y: Lu,
    pub band: Band,
    /// Dónde habría empezado sin nada dentro, antes de bajar para esquivar los flotantes.
    pub start: (Lu, Band),
    /// Los elementos anteriores a este que no ocupan nada se han quedado allí.
    pub above: usize,
    pub indent: Lu,
    /// La línea se lee de derecha a izquierda.
    pub rtl: bool,
    /// Es la última antes de un salto o del final.
    pub is_last: bool,
    /// Si no cabe entera acaba en puntos suspensivos.
    pub ellipsis: bool,
    /// Acaba en puntos suspensivos aunque quepa: hay más líneas que no se ven.
    pub is_clamped: bool,
}

/// Cajas en línea que siguen abiertas de una línea a otra: el elemento con el que empieza cada una.
pub(super) type OpenBoxes = Vec<usize>;

impl Draft {
    /// `open` son las cajas que vienen abiertas de la línea anterior.
    pub fn new(engine: &Engine<'_>, setting: &Setting<'_>, row: &Row, open: &OpenBoxes) -> Draft {
        let p = setting.paragraph;
        let strut = |style: usize, has_content: bool| {
            (!setting.quirks || has_content).then(|| Extent::strut(&p.styles[style].text))
        };
        let root = Node {
            parent: 0,
            id: engine.tree.root(),
            style: 0,
            opens: false,
            closes: false,
            is_atomic: false,
            has_leaf: false,
            extent: strut(0, false),
            anchor: 0,
            lowered: Lu::ZERO,
            drift: Lu::ZERO,
        };
        let mut draft = Draft { nodes: vec![root], leaves: Vec::with_capacity(row.pieces.len()), is_visible: false };
        let mut stack = vec![0];
        for item in open.iter() {
            draft.open(*item, p, &mut stack, false, strut(p.items[*item].style, false));
        }
        for piece in &row.pieces {
            let item = &p.items[piece.item];
            let node = *stack.last().unwrap_or(&0);
            let mut width = piece.width;
            let kind = match &item.kind {
                ItemKind::Open => {
                    draft.mark_isolate(node, item, p);
                    let extent = strut(item.style, piece.width != Lu::ZERO);
                    draft.open(piece.item, p, &mut stack, true, extent);
                    draft.is_visible |= has_edge(&engine.tree[p.id(item)], true);
                    continue;
                }
                ItemKind::Close => {
                    draft.is_visible |= has_edge(&engine.tree[p.id(item)], false);
                    if node != 0 && draft.nodes[node].extent.is_none() {
                        draft.nodes[node].extent = strut(item.style, piece.width != Lu::ZERO);
                    }
                    // Siempre quedan dos: la raíz no la cierra nadie.
                    if stack.len() > 1 {
                        stack.pop();
                        draft.nodes[node].closes = true;
                        if !draft.nodes[node].has_leaf {
                            draft.push(Leaf { node, level: None, width: Lu::ZERO, kind: LeafKind::Empty });
                        }
                        draft.mark_isolate(*stack.last().unwrap_or(&0), item, p);
                    }
                    continue;
                }
                ItemKind::Float => continue,
                ItemKind::OutOfFlow => {
                    let is_other = |leaf: &Leaf| !matches!(leaf.kind, LeafKind::OutOfFlow { .. } | LeafKind::Isolate);
                    let has_before = draft.is_visible || draft.leaves.iter().any(is_other);
                    LeafKind::OutOfFlow { id: p.id(item), item: piece.item, has_before }
                }
                ItemKind::Atomic => {
                    let atom = draft.nodes.len();
                    let measured = setting.atoms[piece.item];
                    let extent = match measured {
                        Some(a) if a.is_glyph => Some(Extent::strut(&p.styles[item.style].text)),
                        _ => measured.map(|a| a.extent),
                    };
                    draft.nodes.push(Node {
                        parent: node,
                        id: p.id(item),
                        style: item.style,
                        opens: true,
                        closes: true,
                        is_atomic: true,
                        has_leaf: false,
                        extent,
                        anchor: node,
                        lowered: Lu::ZERO,
                        drift: Lu::ZERO,
                    });
                    LeafKind::Atomic(atom, piece.item)
                }
                ItemKind::Text(shaped) => {
                    let shaped = piece.shaped.as_deref().unwrap_or(shaped);
                    draft.cover_fonts(node, p, item.style, shaped.runs_in(&piece.range));
                    let text = |range: Range<u32>| Text {
                        id: p.id(item),
                        base: item.base,
                        rtl: shaped.rtl,
                        role: TextRole::Content,
                        runs: shaped.slice(range.clone(), item.base),
                        range,
                    };
                    // Los espacios del final van en el sentido de la línea y no en el del texto que tienen delante (regla L1).
                    let visible = p.trimmed(item.style, piece.range.clone());
                    let is_last = std::ptr::eq(piece, row.pieces.last().unwrap_or(piece));
                    let is_apart = p.is_bidi || row.ending == Ending::Wrap;
                    if is_last && visible < piece.range.end && visible > piece.range.start && is_apart {
                        let kept = shaped.width(piece.range.start..visible);
                        width = if p.is_bidi { width - kept } else { shaped.width(visible..piece.range.end) };
                        draft.is_visible = true;
                        let kind = LeafKind::Text(text(piece.range.start..visible));
                        draft.push(Leaf { node, level: Some(item.level), width: kept, kind });
                        let kind = LeafKind::Text(text(visible..piece.range.end));
                        draft.push(Leaf { node, level: Some(p.base_level(visible)), width, kind });
                        continue;
                    }
                    LeafKind::Text(text(piece.range.clone()))
                }
                ItemKind::Tab | ItemKind::Break | ItemKind::WordBreak => {
                    // Sin `<!DOCTYPE>`, un `<br>` detrás de una imagen no hace la línea más alta que ella, y un `<wbr>` nunca.
                    let is_bare = match item.kind {
                        ItemKind::Break => node == 0 && draft.nodes[0].extent.is_none() && row.has_content,
                        ItemKind::WordBreak => true,
                        _ => false,
                    };
                    if !(setting.quirks && is_bare) {
                        draft.cover_fonts(node, p, item.style, &[]);
                    }
                    if matches!(item.kind, ItemKind::WordBreak) {
                        draft.is_visible = true;
                        continue;
                    }
                    let (id, base) = (p.id(item), item.base);
                    let range = piece.range.clone();
                    LeafKind::Text(Text { id, range, base, rtl: false, role: TextRole::Content, runs: Vec::new() })
                }
            };
            let level = match kind {
                LeafKind::OutOfFlow { .. } => None,
                _ => Some(item.level),
            };
            draft.is_visible |= level.is_some();
            draft.push(Leaf { node, level, width, kind });
        }
        // Un trozo aislado que empieza o acaba al final de la línea no la ordena: vuelve al sentido de la línea, como los espacios (regla L1).
        let base = p.base_level(row.pieces.last().map_or(0, |piece| piece.range.start));
        for leaf in draft.leaves.iter_mut().rev().take_while(|l| matches!(l.kind, LeafKind::Isolate | LeafKind::Empty))
        {
            if matches!(leaf.kind, LeafKind::Isolate) {
                leaf.level = Some(base);
            }
        }
        if row.is_hyphenated {
            draft.add_hyphen(p, engine);
        }
        draft.align(engine, setting);
        draft
    }

    /// Pone al día la lista de cajas abiertas al pasar de una línea a la siguiente.
    pub fn advance(p: &Paragraph, row: &Row, open: &mut OpenBoxes) {
        for piece in &row.pieces {
            match p.items[piece.item].kind {
                ItemKind::Open => open.push(piece.item),
                ItemKind::Close => {
                    open.pop();
                }
                _ => {}
            }
        }
    }

    /// Altura de la línea y lo que sube desde su línea base.
    pub fn extent(&self) -> Extent {
        self.nodes[0].extent.filter(|_| self.is_visible).unwrap_or_default()
    }

    fn open(&mut self, item: usize, p: &Paragraph, stack: &mut Vec<usize>, opens: bool, extent: Option<Extent>) {
        let parent = *stack.last().unwrap_or(&0);
        let item = &p.items[item];
        stack.push(self.nodes.len());
        self.nodes.push(Node {
            parent,
            id: p.id(item),
            style: item.style,
            opens,
            closes: false,
            is_atomic: false,
            has_leaf: false,
            extent,
            anchor: parent,
            lowered: Lu::ZERO,
            drift: Lu::ZERO,
        });
    }

    /// Deja la marca de un trozo aislado que empieza o acaba en `item`, si lo hay.
    fn mark_isolate(&mut self, node: usize, item: &Item, p: &Paragraph) {
        let control = &p.text[item.range.start as usize..item.range.end as usize];
        if p.is_bidi && control.contains(['\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}']) {
            self.push(Leaf { node, level: Some(item.level), width: Lu::ZERO, kind: LeafKind::Isolate });
        }
    }

    fn push(&mut self, leaf: Leaf) {
        let mut node = leaf.node;
        while node != 0 && !std::mem::replace(&mut self.nodes[node].has_leaf, true) {
            node = self.nodes[node].parent;
        }
        self.leaves.push(leaf);
    }

    /// Un texto da a su caja la altura de su línea, y con `line-height: normal`, también la de las fuentes de repuesto que use.
    fn cover_fonts(&mut self, node: usize, p: &Paragraph, style: usize, runs: &[GlyphRun]) {
        let (style, is_apart) = (&p.styles[style].text, style != 0);
        let mut extent = Extent::strut(style);
        if style.is_normal_height {
            for run in runs.iter().filter(|run| !Arc::ptr_eq(&run.font, &style.font)) {
                let (ascent, descent) = whole_extent(&run.font);
                extent = extent.with(Extent::of(ascent, descent, normal_line_height(&run.font)));
            }
        }
        let own = &mut self.nodes[node].extent;
        if p.is_field && is_apart && own.is_some() {
            // El texto de ejemplo se apoya en la línea de su campo, pero no le da altura.
            return;
        }
        *own = Some(own.map_or(extent, |own| own.with(extent)));
    }

    /// El guion que se ve al partir una palabra, detrás del último texto.
    fn add_hyphen(&mut self, p: &Paragraph, engine: &Engine<'_>) {
        let Some(at) = self.leaves.iter().rposition(|l| matches!(l.kind, LeafKind::Text(_))) else { return };
        let (node, level) = (self.leaves[at].node, self.leaves[at].level);
        let LeafKind::Text(last) = &self.leaves[at].kind else { return };
        let (text, shaped) = p.styles[self.nodes[node].style].hyphen(engine.fonts);
        let len = text.len() as u32;
        let end = last.range.end;
        let hyphen = Text { range: end..end, role: TextRole::Hyphen, runs: shaped.slice(0..len, 0), ..last.clone() };
        self.leaves.insert(at + 1, Leaf { node, level, width: shaped.width(0..len), kind: LeafKind::Text(hyphen) });
    }

    /// Calcula a qué altura queda la línea base de cada caja respecto a la de otra que la contiene, y lo que ocupa la línea entera.
    ///
    /// Se va de dentro hacia fuera. Las que se alinean con los bordes de otra caja esperan a que se sepa lo que mide esa.
    fn align(&mut self, engine: &Engine<'_>, setting: &Setting<'_>) {
        use VerticalAlignKeyword as K;
        let styles = &setting.paragraph.styles;
        let mut waiting: Vec<Vec<(usize, K)>> = vec![Vec::new(); self.nodes.len()];
        for n in (0..self.nodes.len()).rev() {
            // Se han apuntado al revés de como están en el documento.
            let mut pending = std::mem::take(&mut waiting[n]);
            pending.reverse();
            self.settle(engine, setting, n, &pending);
            if n == 0 {
                break;
            }

            let node = &self.nodes[n];
            let (parent, own) = (node.parent, node.extent.unwrap_or_default());
            let around = &styles[self.nodes[parent].style].text;
            let size = Lu::from_f32_round(around.request.size);
            let lowered = match engine.tree[node.id].style.vertical_align() {
                VerticalAlign::Keyword(keyword) => match keyword {
                    K::Baseline => Lu::ZERO,
                    K::Sub => size / 5 + Lu::px(1),
                    K::Super => -(size / 3 + Lu::px(1)),
                    K::Middle => {
                        (own.ascent - own.descent) / 2 - Lu::from_f32_round(around.font.metrics().x_height / 2.0)
                    }
                    K::BaselineMiddle => (own.ascent - own.descent) / 2,
                    K::TextTop | K::TextBottom => {
                        waiting[parent].push((n, *keyword));
                        continue;
                    }
                    K::Top | K::Bottom => {
                        let mut anchor = parent;
                        while anchor != 0 && !is_edge_aligned(&engine.tree[self.nodes[anchor].id].style) {
                            anchor = self.nodes[anchor].parent;
                        }
                        waiting[anchor].push((n, *keyword));
                        continue;
                    }
                },
                VerticalAlign::Length(length) => {
                    let base = if !length.has_percentage() {
                        Lu::ZERO
                    } else if node.is_atomic {
                        TextStyle::new(engine.fonts, &engine.tree[node.id].style).line_height
                    } else {
                        styles[node.style].text.line_height
                    };
                    -sizing::length(length, Some(base))
                }
            };
            self.attach(n, parent, lowered);
        }
    }

    /// Cuelga una caja de otra que la contiene, y la hace crecer para que quepa.
    fn attach(&mut self, n: usize, anchor: usize, lowered: Lu) {
        (self.nodes[n].anchor, self.nodes[n].lowered) = (anchor, lowered);
        if let Some(extent) = self.nodes[n].extent {
            let extent = extent.lowered(lowered);
            let outer = &mut self.nodes[anchor].extent;
            *outer = Some(outer.map_or(extent, |outer| outer.with(extent)));
        }
    }

    /// Coloca las cajas que esperaban a saber lo que mide `n`.
    fn settle(
        &mut self,
        engine: &Engine<'_>,
        setting: &Setting<'_>,
        n: usize,
        pending: &[(usize, VerticalAlignKeyword)],
    ) {
        use VerticalAlignKeyword as K;
        let styles = &setting.paragraph.styles;
        let style = &styles[self.nodes[n].style].text;
        for (child, keyword) in pending {
            let own = *self.nodes[*child].extent.get_or_insert_default();
            match keyword {
                K::TextTop => self.attach(*child, n, own.ascent - style.ascent),
                K::TextBottom => self.attach(*child, n, style.descent - own.descent),
                _ => {}
            }
        }
        // `top` y `bottom` van después: se pegan a los bordes de lo que ocupa todo lo demás. Si alguna es más alta, crece por el otro lado.
        let edges = || pending.iter().filter(|(_, k)| matches!(k, K::Top | K::Bottom));
        if edges().next().is_none() {
            return;
        }
        // En «todo lo demás» entran también las cajas en línea que pintan algo y no están vacías, aunque estén dentro de una de estas: como si aún no se
        // hubiera movido.
        let mut around = self.nodes[n].extent.unwrap_or_default();
        let mut has_content = vec![false; self.nodes.len()];
        for leaf in self.leaves.iter().filter(|leaf| matches!(leaf.kind, LeafKind::Text(_) | LeafKind::Atomic(..))) {
            let mut m = leaf.node;
            while !std::mem::replace(&mut has_content[m], true) {
                m = self.nodes[m].parent;
            }
        }
        for m in n + 1..self.nodes.len() {
            let node = &self.nodes[m];
            let is_pending = pending.iter().any(|(child, _)| *child == m);
            if node.is_atomic || is_pending || !has_content[m] || engine.tree.is_bare(node.id) {
                continue;
            }
            if let Some(lowered) = self.distance(m, n) {
                around = around.with(Extent::strut(&styles[node.style].text).lowered(lowered));
            }
        }
        let mut whole = around;
        for (child, keyword) in edges() {
            let height = self.nodes[*child].extent.unwrap_or_default().height();
            if height > whole.height() {
                whole = if *keyword == K::Top {
                    Extent { ascent: around.ascent, descent: height - around.ascent }
                } else {
                    Extent { ascent: height - around.descent, descent: around.descent }
                };
            }
        }
        for (child, keyword) in edges() {
            let own = self.nodes[*child].extent.unwrap_or_default();
            let lowered = if *keyword == K::Top { own.ascent - whole.ascent } else { whole.descent - own.descent };
            let parent = self.nodes[*child].parent;
            self.nodes[*child].drift = self.distance(parent, n).unwrap_or_default();
            self.attach(*child, n, lowered);
        }
    }

    /// En qué sentido va cada hoja. Una caja vacía va con lo que la sigue, y una que está fuera del flujo hace de signo neutro: si lo que tiene a
    /// los dos lados va en un sentido, va en él, y si no, en el de la línea.
    fn levels(&self, base: u8) -> Vec<u8> {
        let mut levels = vec![base; self.leaves.len()];
        let mut next = base;
        for (i, leaf) in self.leaves.iter().enumerate().rev() {
            levels[i] = match (&leaf.kind, leaf.level) {
                (_, Some(own)) => {
                    next = own;
                    own
                }
                (LeafKind::OutOfFlow { .. }, None) => {
                    let before = self.leaves[..i].iter().rev().find_map(|l| l.level);
                    if before == Some(next) { next } else { base }
                }
                _ => next,
            };
        }
        levels
    }

    /// Cuánto queda la línea base de `m` por debajo de la de `n`, sumando lo que se ha movido cada caja que hay entre las dos. `None` si no está
    /// dentro.
    fn distance(&self, mut m: usize, n: usize) -> Option<Lu> {
        let mut sum = Lu::ZERO;
        while m > n {
            sum += self.nodes[m].lowered;
            m = self.nodes[m].parent;
        }
        (m == n).then_some(sum)
    }
}

fn is_edge_aligned(style: &ComputedStyle) -> bool {
    use VerticalAlignKeyword::{Bottom, Top};
    matches!(style.vertical_align(), VerticalAlign::Keyword(Top | Bottom))
}
