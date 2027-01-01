//! De nodos con estilo a cajas.
//!
//! El documento y el árbol de cajas no tienen la misma forma. `display: none` quita ramas, `::before` las añade, un `<li>` lleva una viñeta,
//! una celda suelta necesita una tabla alrededor, y un `<div>` dentro de un `<span>` lo parte en dos. Aquí se decide todo eso, de modo
//! que los algoritmos de maquetación encuentran siempre lo que esperan:
//!
//! - Un bloque contiene o bloques o líneas, nunca las dos cosas: lo que no encaja va en bloques anónimos. Los flotantes y lo que está fuera
//!   del flujo pueden aparecer entre unos y otros.
//! - Dentro de una caja en línea no hay ningún bloque en el flujo.
//! - Los hijos de una tabla son títulos, columnas y grupos de filas; los de un grupo, filas; los de una fila, celdas.
//! - Los hijos de `flex` y de `grid` son todos cajas: el texto suelto va en bloques anónimos.
//! - El texto ya está como se va a ver: sin espacios de más y con las mayúsculas que toquen.
//!
//! Primero sale un árbol provisional ([`Proto`]), que se puede reordenar, y al final se copia a la arena.

mod controls;
mod counters;
mod number;
mod replaced;
mod table;
mod text;

pub use controls::list_rows;

use std::sync::Arc;

use faro_base::{Lu, Size};
use faro_css::ComputedStyle;
use faro_css::values::{
    AlignKeyword, BoxOrient, Content, ContentItem, ContentQuote, ContentVisibility, Direction, Display, DisplayInside,
    DisplayInternal, DisplayOutside, Float, HorizontalSide, Image, ListStylePosition, ListStyleType, NoneOr, Overflow,
    WhiteSpaceCollapse,
};
use faro_dom::{Document, NodeId, NodeKind, names};
use faro_font::FontContext;

use crate::block::goes_on;
use crate::engine::Edge;
use crate::input::{ContentSource, StyleSource};
use crate::offsets::TextOffsets;
use crate::tree::{
    BoxId, BoxKind, CellSpan, LayoutBox, LayoutTree, MarkerShape, Pseudo, Replaced, ReplacedKind, Source, TextData,
};
use counters::Counters;

/// Las filas y las columnas que pide una celda, sin recortar.
pub(crate) fn cell_span(document: &Document, source: Source) -> CellSpan {
    match source {
        Source::Element(node) if matches!(document.html_name(node), Some(&names::TD | &names::TH)) => {
            table::spans(document, node)
        }
        _ => CellSpan { row: 0, column: 0, rows: 1, columns: 1 },
    }
}

/// Niveles que se dibujan. El analizador de HTML no pasa de 512, pero un guion puede crear los que quiera y todo lo que viene después es
/// recursivo.
const MAX_DEPTH: usize = 4096;

/// Lo que hace falta para construir el árbol.
pub(crate) struct Builder<'a> {
    pub document: &'a Document,
    pub styles: &'a dyn StyleSource,
    pub content: &'a dyn ContentSource,
    pub fonts: &'a FontContext,
    counters: Counters,
    /// Comillas abiertas.
    quotes: usize,
    depth: usize,
    /// Un elemento sin caja propia ha cambiado algún contador.
    has_loose_counts: bool,
    /// Hay algún elemento sin caja propia que deja las de lo que lleva dentro.
    has_contents: bool,
    /// Al rehacer una sola caja, su elemento.
    top: Option<NodeId>,
    /// La viñeta que ya tenía, que puede llevar un número que solo se sabe contando desde el principio.
    marker: Option<Proto>,
}

/// Una caja que todavía no está en la arena.
pub(crate) struct Proto {
    pub b: LayoutBox,
    pub children: Vec<Proto>,
    /// Es una caja en línea y lleva dentro algún bloque que habrá que sacar.
    has_block: bool,
}

impl Proto {
    /// Una rama que ya está en un árbol, como recién hecha.
    fn again(tree: &LayoutTree, id: BoxId) -> Proto {
        let children = tree[id].children().iter().map(|c| Proto::again(tree, *c)).collect();
        Proto { b: tree[id].unplaced(), children, has_block: false }
    }

    fn new(source: Source, kind: BoxKind, style: Arc<ComputedStyle>) -> Proto {
        Proto { b: LayoutBox::new(source, kind, style), children: Vec::new(), has_block: false }
    }

    fn inline(source: Source, kind: BoxKind, style: Arc<ComputedStyle>) -> Proto {
        let mut proto = Proto::new(source, kind, style);
        proto.b.inline_level = true;
        proto
    }

    fn text(source: Source, text: &str, style: Arc<ComputedStyle>) -> Proto {
        let mut offsets = TextOffsets::default();
        offsets.push(text.len() as u32, text.len() as u32);
        let data = TextData { text: text.into(), offsets, starts_with_break: false };
        Proto::inline(source, BoxKind::Text(Box::new(data)), style)
    }

    /// Un bloque que participa en el flujo.
    fn is_block_in_flow(&self) -> bool {
        !self.b.inline_level && !self.is_displaced()
    }

    /// Flotante o fuera del flujo: puede ir entre bloques y entre texto.
    fn is_displaced(&self) -> bool {
        self.b.float.is_some() || self.b.is_out_of_flow()
    }

    /// Texto que desaparece si no tiene nada al lado.
    fn is_blank(&self) -> bool {
        let BoxKind::Text(data) = &self.b.kind else { return false };
        let is_space = |c: char| match self.b.style.white_space_collapse() {
            WhiteSpaceCollapse::Collapse => matches!(c, ' ' | '\t' | '\n' | '\r'),
            WhiteSpaceCollapse::PreserveBreaks => matches!(c, ' ' | '\t'),
            _ => false,
        };
        data.text.chars().all(is_space)
    }
}

/// Construye el árbol de cajas de un documento. Todas las medidas y posiciones quedan a cero.
pub(crate) fn build(
    document: &Document,
    styles: &dyn StyleSource,
    content: &dyn ContentSource,
    fonts: &FontContext,
    viewport: Size<Lu>,
) -> LayoutTree {
    let mut builder = Builder::new(document, styles, content, fonts);
    let root = document.document_element(document.root());
    let root_style = root.and_then(|r| styles.style(r)).cloned();
    // La ventana hereda el sentido del texto del elemento raíz: decide hacia dónde se desplaza la página.
    let style = root_style.as_deref().map_or_else(|| ComputedStyle::initial().clone(), ComputedStyle::inheriting);
    let mut tree = LayoutTree::new(document.root(), viewport, Arc::new(style));

    let mut tops = Vec::new();
    if let Some(root) = root {
        builder.element(root, &mut tops);
    }
    for &node in content.top_layer() {
        builder.top_layer_element(node, &mut tops);
    }
    let top = tree.root();
    if let Some(overflow) = viewport_overflow(document, styles, root) {
        tree[top].overflow = overflow;
    }
    for proto in tops {
        emit(&mut tree, top, proto);
    }
    tree.is_numbered = builder.counters.was_read.get();
    tree.has_loose_counts = builder.has_loose_counts;
    tree.has_contents = builder.has_contents;
    tree
}

/// Vuelve a hacer la caja de un elemento con lo que lleva dentro, para ponerla en el sitio de la que tiene en `tree`. `None` si no puede ser una por
/// otra, o si cambia lo que se ha contado para el resto de la página. `is_itself`, si ha cambiado algo suyo y no solo lo que lleva dentro.
pub(crate) fn rebuild(
    tree: &LayoutTree,
    id: BoxId,
    is_itself: bool,
    document: &Document,
    styles: &dyn StyleSource,
    content: &dyn ContentSource,
    fonts: &FontContext,
) -> Option<LayoutTree> {
    let old = &tree[id];
    let Source::Element(node) = old.source else { return None };
    let mut builder = Builder::new(document, styles, content, fonts);
    if !is_itself {
        builder.top = Some(node);
        let marker = old.children().first().filter(|c| tree[**c].is_marker);
        builder.marker = marker.map(|c| Proto::again(tree, *c));
    }
    let mut out = Vec::new();
    builder.element(node, &mut out);
    let changes_counts = || {
        builder.counters.changes > 0
            || tree.has_loose_counts
            || tree.branch(id).skip(usize::from(!is_itself)).any(|i| tree[tree.id_at(i)].counts)
    };
    if builder.counters.was_read.get() || builder.has_loose_counts || tree.is_numbered && changes_counts() {
        return None;
    }
    let mut proto = out.pop().filter(|_| out.is_empty())?;
    if std::mem::discriminant(&proto.b.kind) != std::mem::discriminant(&old.kind) || proto.b.is_fieldset {
        return None;
    }
    if is_itself {
        in_container(&mut proto.b, tree, old.parent()?);
        let way = |b: &LayoutBox| (b.inline_level, b.was_inline, b.float, b.is_out_of_flow());
        if way(&proto.b) != way(old) {
            return None;
        }
    }
    let mut b = proto.b.in_place_of(old);
    if is_itself {
        // Quien la contiene lo tiene que decidir otra vez.
        (b.is_collapsed, b.pushed) = (false, Lu::ZERO);
    }
    let mut fresh = LayoutTree::of(b);
    let top = fresh.root();
    for child in proto.children {
        emit(&mut fresh, top, child);
    }
    fresh.has_contents = builder.has_contents;
    Some(fresh)
}

/// Ajusta una caja a las reglas de quien la contiene.
fn in_container(b: &mut LayoutBox, tree: &LayoutTree, container: BoxId) {
    if matches!(tree[container].kind, BoxKind::Flex | BoxKind::Grid) {
        // En estos contenedores no se flota ni se está en línea (CSS Flexbox 1 §3).
        b.float = None;
        b.inline_level = false;
    }
}

/// La caja de un elemento que va suelta entre las demás de `container`, para meterla ahí. `None` si hay que mirar a sus hermanos, o si cambia lo que se
/// ha contado para el resto de la página; `Some(None)`, si no tiene.
pub(crate) fn raise(
    tree: &LayoutTree,
    container: BoxId,
    node: NodeId,
    document: &Document,
    styles: &dyn StyleSource,
    content: &dyn ContentSource,
    fonts: &FontContext,
) -> Option<Option<LayoutTree>> {
    let mut builder = Builder::new(document, styles, content, fonts);
    let mut out = Vec::new();
    builder.element(node, &mut out);
    let changes_counts = builder.counters.changes > 0 || tree.has_loose_counts;
    if builder.counters.was_read.get() || builder.has_loose_counts || tree.is_numbered && changes_counts {
        return None;
    }
    let Some(mut proto) = out.pop() else { return Some(None) };
    in_container(&mut proto.b, tree, container);
    let is_box = matches!(
        proto.b.kind,
        BoxKind::Block | BoxKind::Flex | BoxKind::Grid | BoxKind::Table(_) | BoxKind::Replaced(_)
    );
    let is_alone = out.is_empty() && proto.b.source == Source::Element(node);
    if !is_alone || !is_box || proto.b.inline_level || proto.b.is_fieldset {
        return None;
    }
    let mut fresh = LayoutTree::of(proto.b);
    let top = fresh.root();
    for child in proto.children {
        emit(&mut fresh, top, child);
    }
    fresh.has_contents = builder.has_contents;
    Some(Some(fresh))
}

/// Copia un árbol provisional a la arena, los padres delante.
fn emit(tree: &mut LayoutTree, parent: BoxId, proto: Proto) {
    let mut pending = vec![(parent, proto)];
    while let Some((parent, proto)) = pending.pop() {
        let id = tree.push(parent, proto.b);
        if tree[id].splits_inline {
            tree[id].enclosing = split_by(tree, parent);
        }
        pending.extend(proto.children.into_iter().rev().map(|child| (id, child)));
    }
}

/// La caja en línea que parte el último hijo de `parent`: la de más adentro que sigue abierta en el trozo que tiene delante.
fn split_by(tree: &LayoutTree, parent: BoxId) -> Option<BoxId> {
    let mut found = *tree[parent].children().iter().rev().find(|c| goes_on(tree, **c))?;
    while let Some(inner) = tree[found].children().last().filter(|c| tree[**c].continues.1) {
        found = *inner;
    }
    Some(found)
}

/// `overflow` que usa la ventana: el del elemento raíz o, si es `visible`, el de `<body>` (CSS Overflow 3 §3.3).
fn viewport_overflow(document: &Document, styles: &dyn StyleSource, root: Option<NodeId>) -> Option<[Overflow; 2]> {
    let source = overflow_source(document, styles, root?)?;
    let style = styles.style(source)?;
    // La ventana nunca deja de recortar: `visible` se comporta como `auto` y `clip` como `hidden`.
    let used = |o: &Overflow| match o {
        Overflow::Visible => Overflow::Auto,
        Overflow::Clip => Overflow::Hidden,
        other => *other,
    };
    Some([used(style.overflow_x()), used(style.overflow_y())])
}

/// El elemento cuyo `overflow` pasa a la ventana, y que por tanto se queda en `visible`.
pub fn overflow_source(document: &Document, styles: &dyn StyleSource, root: NodeId) -> Option<NodeId> {
    let is_visible = |style: &ComputedStyle| [style.overflow_x(), style.overflow_y()] == [&Overflow::Visible; 2];
    let root_style = styles.style(root)?;
    if !is_visible(root_style) || !document.is_html(root, &names::HTML) {
        return Some(root);
    }
    let body = document.body(document.root());
    body.filter(|b| styles.style(*b).is_some_and(|s| !s.display().is_none())).or(Some(root))
}

impl<'a> Builder<'a> {
    fn new(
        document: &'a Document,
        styles: &'a dyn StyleSource,
        content: &'a dyn ContentSource,
        fonts: &'a FontContext,
    ) -> Builder<'a> {
        Builder {
            document,
            styles,
            content,
            fonts,
            counters: Counters::default(),
            quotes: 0,
            depth: 0,
            has_loose_counts: false,
            has_contents: false,
            top: None,
            marker: None,
        }
    }
}

impl Builder<'_> {
    /// Cajas de un nodo cualquiera. `parent` es el estilo del elemento que lo contiene, que es el del texto.
    fn node(&mut self, node: NodeId, parent: &Arc<ComputedStyle>, out: &mut Vec<Proto>) {
        match self.document.kind(node) {
            Some(NodeKind::Text(text)) if !text.is_empty() => {
                out.push(Proto::text(Source::Text(node), text, parent.clone()));
            }
            Some(NodeKind::Element(_)) => self.element(node, out),
            _ => {}
        }
    }

    fn element(&mut self, node: NodeId, out: &mut Vec<Proto>) {
        let Some(style) = self.styles.style(node).cloned() else { return };
        if style.display().is_none() || self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        self.counters.enter();
        let numbering = counters::list_numbering(self.document, node, &style);
        let before = self.counters.changes;
        self.counters.apply(&style, numbering);
        let counts = self.counters.changes != before;
        if self.top == Some(node) {
            // Lo que cuenta él ya estaba contado.
            self.counters.changes = 0;
        }
        if *style.display() == Display::Contents {
            self.has_loose_counts |= counts;
            self.has_contents = true;
            self.contents(node, &style, out);
        } else {
            let mut proto = self.element_box(node, &style);
            proto.b.counts = counts;
            if proto.b.kind_has_children() && !self.fill_special(node, &style, &mut proto) {
                let mut children = Vec::new();
                self.marker(node, &style, &mut proto, &mut children);
                children.extend(self.group_label(node, &style));
                self.contents(node, &style, &mut children);
                if self.document.is_html(node, &names::FIELDSET) {
                    self.legend(&mut proto, &mut children);
                }
                self.arrange(&mut proto, children);
                self.list_height(node, &style, &mut proto);
            }
            out.push(proto);
        }
        self.counters.leave();
        self.depth -= 1;
    }

    /// Aparta la leyenda de un `<fieldset>`: la primera que no flote ni esté fuera del flujo (HTML §15.3.13).
    fn legend(&mut self, fieldset: &mut Proto, children: &mut Vec<Proto>) {
        fieldset.b.is_fieldset = true;
        let is_legend = |c: &Proto| {
            let Source::Element(node) = c.b.source else { return false };
            self.document.is_html(node, &names::LEGEND) && !c.is_displaced()
        };
        let Some(at) = children.iter().position(is_legend) else { return };
        let mut legend = children.remove(at);
        // Es un bloque que se ajusta a su contenido, aunque su `display` sea de línea.
        if matches!(legend.b.kind, BoxKind::Inline) {
            legend.b.kind = BoxKind::Block;
            legend.children = self.flow(std::mem::take(&mut legend.children), &legend.b.style.clone());
        }
        legend.b.inline_level = false;
        legend.b.is_legend = true;
        legend.b.shrinks = true;
        fieldset.children.push(legend);
    }

    /// Un elemento de la capa superior, con su telón de fondo.
    fn top_layer_element(&mut self, node: NodeId, out: &mut Vec<Proto>) {
        if let Some(style) = self.styles.pseudo(node, Pseudo::Backdrop)
            && !style.display().is_none()
        {
            let source = Source::Pseudo(node, Pseudo::Backdrop);
            out.push(self.styled_box(source, style.clone(), BoxKind::Block, false));
        }
        self.element(node, out);
    }

    /// Lo que hay dentro de un elemento: `::before`, sus hijos y `::after`.
    fn contents(&mut self, node: NodeId, style: &Arc<ComputedStyle>, out: &mut Vec<Proto>) {
        self.pseudo(node, Pseudo::Before, out);
        // Lo que se salta la página sigue ahí, pero no ocupa ni se ve.
        let is_skipped = *style.content_visibility() == ContentVisibility::Hidden
            && !matches!(kind_for(style).0, BoxKind::Inline)
            && *style.display() != Display::Contents;
        if is_skipped {
            return;
        }
        let children = if self.document.is_html(node, &names::DETAILS) {
            self.details(node, style, out)
        } else {
            self.document.flat_children(node)
        };
        for child in children {
            if !self.is_top_layer(child) {
                self.node(child, style, out);
            }
        }
        self.pseudo(node, Pseudo::After, out);
    }

    /// Lo que se ve de un `<details>`: primero su `<summary>`, esté donde esté, y lo demás solo si está abierto. Si no tiene, se escribe uno.
    fn details(&mut self, node: NodeId, style: &Arc<ComputedStyle>, out: &mut Vec<Proto>) -> Vec<NodeId> {
        let mut children = self.document.flat_children(node);
        let is_open = self.document.attr(node, &names::OPEN).is_some();
        match children.iter().position(|child| self.document.is_html(*child, &names::SUMMARY)) {
            Some(at) => children[..=at].rotate_right(1),
            None => {
                let own = Arc::new(ComputedStyle::inheriting(style));
                let shape = if is_open { MarkerShape::DisclosureOpen } else { MarkerShape::DisclosureClosed };
                let source = Source::Generated(node);
                let marker = Proto::inline(source, BoxKind::Marker(shape), own.clone());
                let mut summary = Proto::new(source, BoxKind::Block, own.clone());
                self.arrange(&mut summary, vec![marker, Proto::text(source, "Detalles", own)]);
                out.push(summary);
                if !is_open {
                    children.clear();
                }
            }
        }
        if !is_open {
            children.truncate(1);
        }
        children
    }

    /// Está en la capa superior: se dibuja allí y no en su sitio.
    fn is_top_layer(&self, node: NodeId) -> bool {
        self.content.top_layer().contains(&node)
    }

    /// Caja vacía de un elemento.
    fn element_box(&mut self, node: NodeId, style: &Arc<ComputedStyle>) -> Proto {
        let (kind, inline_level) = kind_for(style);
        if let Some(replaced) = self.replaced_kind(node, style) {
            return self.styled_box(
                Source::Element(node),
                style.clone(),
                BoxKind::Replaced(replaced),
                is_inline(style),
            );
        }
        let kind = match self.document.html_name(node) {
            Some(&names::BR) => BoxKind::LineBreak,
            Some(&names::WBR) => BoxKind::WordBreak,
            Some(&names::TD | &names::TH) if matches!(kind, BoxKind::TableCell(_)) => {
                BoxKind::TableCell(table::spans(self.document, node))
            }
            _ => kind,
        };
        let mut proto = self.styled_box(Source::Element(node), style.clone(), kind, inline_level);
        let root = self.document.document_element(self.document.root());
        if root.is_some_and(|r| overflow_source(self.document, self.styles, r) == Some(node)) {
            proto.b.overflow = [Overflow::Visible; 2];
        }
        proto
    }

    /// Caja con las propiedades que se deciden al construirla.
    fn styled_box(&self, source: Source, style: Arc<ComputedStyle>, kind: BoxKind, inline_level: bool) -> Proto {
        let mut proto = Proto::new(source, kind, style);
        let b = &mut proto.b;
        let s = b.style.clone();
        b.inline_level = inline_level;
        if !b.is_out_of_flow() {
            let rtl = *s.direction() == Direction::Rtl;
            b.float = match s.float() {
                Float::None => None,
                Float::Left => Some(HorizontalSide::Left),
                Float::Right => Some(HorizontalSide::Right),
                Float::InlineStart => Some(if rtl { HorizontalSide::Right } else { HorizontalSide::Left }),
                Float::InlineEnd => Some(if rtl { HorizontalSide::Left } else { HorizontalSide::Right }),
            };
        }
        if b.is_out_of_flow() || b.float.is_some() {
            b.inline_level = false;
            b.was_inline = s.original_display().outside() == Some(DisplayOutside::Inline);
        }
        if !b.is_fragmented() {
            b.overflow = [*s.overflow_x(), *s.overflow_y()];
        }
        if matches!(b.kind, BoxKind::Block) {
            b.content_edge = match s.align_content().keyword {
                AlignKeyword::Center => Edge::Center,
                AlignKeyword::End | AlignKeyword::FlexEnd | AlignKeyword::FlowEnd | AlignKeyword::LastBaseline => {
                    Edge::End
                }
                _ => Edge::Start,
            };
        }
        b.shrinks = matches!(b.kind, BoxKind::Table(_));
        proto
    }

    /// Caja de `::before` o `::after`, con lo que diga su `content`.
    fn pseudo(&mut self, node: NodeId, which: Pseudo, out: &mut Vec<Proto>) {
        let Some(style) = self.styles.pseudo(node, which).cloned() else { return };
        let Content::Items { items, .. } = style.content() else { return };
        if style.display().is_none() {
            return;
        }
        self.counters.enter();
        let before = self.counters.changes;
        self.counters.apply(&style, None);
        let counts = self.counters.changes != before;
        let source = Source::Pseudo(node, which);
        let mut children = Vec::new();
        self.generated(node, source, items, &style, &mut children);
        if *style.display() == Display::Contents {
            self.has_loose_counts |= counts;
            out.append(&mut children);
        } else {
            let (kind, inline_level) = kind_for(&style);
            let mut proto = self.styled_box(source, style.clone(), kind, inline_level);
            proto.b.counts = counts;
            if let Display::Box { list_item: true, .. } = style.display() {
                self.marker(node, &style, &mut proto, &mut children);
            }
            self.arrange(&mut proto, children);
            out.push(proto);
        }
        self.counters.leave();
    }

    /// Contenido generado por `content`.
    fn generated(
        &mut self,
        node: NodeId,
        source: Source,
        items: &[ContentItem],
        style: &Arc<ComputedStyle>,
        out: &mut Vec<Proto>,
    ) {
        let mut text = String::new();
        for item in items {
            match item {
                ContentItem::Text(t) => text.push_str(t),
                ContentItem::Counter(name, format) => text.push_str(&self.counters.text(&name.0, format)),
                ContentItem::Counters(name, separator, format) => {
                    text.push_str(&self.counters.nested_text(&name.0, separator, format));
                }
                ContentItem::Quote(quote) => {
                    // Las comillas también se cuentan desde el principio.
                    self.counters.was_read.set(true);
                    self.has_loose_counts = true;
                    if matches!(quote, ContentQuote::Close | ContentQuote::NoClose) {
                        self.quotes = self.quotes.saturating_sub(1);
                    }
                    match quote {
                        ContentQuote::Open => text.push_str(&counters::quote(style, self.quotes, true)),
                        ContentQuote::Close => text.push_str(&counters::quote(style, self.quotes, false)),
                        _ => {}
                    }
                    if matches!(quote, ContentQuote::Open | ContentQuote::NoOpen) {
                        self.quotes += 1;
                    }
                }
                ContentItem::Image(image) => {
                    if !text.is_empty() {
                        out.push(Proto::text(Source::Generated(node), &std::mem::take(&mut text), style.clone()));
                    }
                    out.push(self.generated_image(source, image, style));
                }
            }
        }
        if !text.is_empty() {
            out.push(Proto::text(Source::Generated(node), &text, style.clone()));
        }
    }

    /// Imagen de `content` o de `list-style-image`. No hereda nada de lo que rodea a la caja: solo ocupa su tamaño.
    fn generated_image(&self, source: Source, image: &Image, style: &Arc<ComputedStyle>) -> Proto {
        let natural = self.content.image_size(image).scaled(style.effective_zoom());
        let kind =
            BoxKind::Replaced(Replaced { kind: ReplacedKind::Image, natural, image: Some(image.clone().into()) });
        Proto::inline(source, kind, Arc::new(ComputedStyle::inheriting(style)))
    }

    /// Viñeta de un elemento de lista. Si va por dentro es lo primero de su contenido; si va por fuera, el bloque la coloca aparte.
    fn marker(&mut self, node: NodeId, style: &Arc<ComputedStyle>, proto: &mut Proto, children: &mut Vec<Proto>) {
        if !matches!(style.display(), Display::Box { list_item: true, .. }) {
            return;
        }
        if self.top == Some(node)
            && let Some(marker) = self.marker.take()
        {
            proto.children.push(marker);
            return;
        }
        let own = self.styles.pseudo(node, Pseudo::Marker).cloned();
        let own = own.unwrap_or_else(|| Arc::new(ComputedStyle::inheriting(style)));
        let source = Source::Pseudo(node, Pseudo::Marker);
        // Dentro de una caja en línea no hay ningún bloque que la pueda colgar fuera.
        let outside = *style.list_style_position() == ListStylePosition::Outside && !proto.b.inline_level;
        let mut content = Vec::new();
        match own.content() {
            Content::None => return,
            Content::Items { items, .. } => self.generated(node, source, items, &own, &mut content),
            Content::Normal => match (style.list_style_image(), style.list_style_type()) {
                (NoneOr::Value(image), _) if self.content.image_size(image).width.is_some() => {
                    content.push(self.generated_image(source, image, &own));
                }
                (_, ListStyleType::None) => return,
                (_, ListStyleType::Text(text)) => content.push(Proto::text(source, text, own.clone())),
                (_, ListStyleType::Counter(format)) => match counters::marker_shape(format) {
                    Some(shape) => content.push(Proto::inline(source, BoxKind::Marker(shape), own.clone())),
                    None => {
                        let text = self.counters.marker_text(format);
                        content.push(Proto::text(source, &text, own.clone()));
                    }
                },
            },
        }
        if !outside {
            let mut inside = Proto::inline(source, BoxKind::Inline, own);
            inside.children = content;
            children.insert(0, inside);
            return;
        }
        // Una sola imagen o viñeta dibujada no necesita líneas.
        let mut marker = match content.pop() {
            Some(only) if content.is_empty() && !matches!(only.b.kind, BoxKind::Text(_)) => only,
            last => {
                content.extend(last);
                let mut block = Proto::new(source, BoxKind::Block, own);
                self.lines(&mut content, false);
                block.children = content;
                block
            }
        };
        marker.b.inline_level = false;
        marker.b.is_marker = true;
        proto.children.push(marker);
    }

    /// Reparte los hijos de una caja como los necesita su algoritmo.
    fn arrange(&mut self, proto: &mut Proto, mut children: Vec<Proto>) {
        let style = proto.b.style.clone();
        let takes_parts = matches!(
            proto.b.kind,
            BoxKind::Table(_) | BoxKind::TableRowGroup | BoxKind::TableRow | BoxKind::TableColumnGroup
        );
        if !takes_parts {
            children = self.wrap_strays(children, &style, matches!(proto.b.kind, BoxKind::Inline));
        }
        match proto.b.kind {
            BoxKind::Inline => {
                proto.has_block = children.iter().any(|c| c.is_block_in_flow() || c.has_block);
            }
            BoxKind::Flex | BoxKind::Grid => children = self.items(children, &style),
            BoxKind::Table(_) => children = self.table_children(children, &style),
            BoxKind::TableRowGroup => children = self.row_group_children(children, &style),
            BoxKind::TableRow => children = self.row_children(children, &style),
            BoxKind::TableColumnGroup => children.retain(|c| matches!(c.b.kind, BoxKind::TableColumn)),
            BoxKind::Block | BoxKind::TableCell(_) | BoxKind::TableCaption => children = self.flow(children, &style),
            _ => children.clear(),
        }
        proto.children.append(&mut children);
    }

    /// Hijos de un bloque: o todo líneas, o todo bloques.
    pub(super) fn flow(&mut self, children: Vec<Proto>, style: &Arc<ComputedStyle>) -> Vec<Proto> {
        if !children.iter().any(|c| c.is_block_in_flow() || c.has_block) {
            let mut children = children;
            self.lines(&mut children, true);
            return children;
        }
        let mut flat = Vec::with_capacity(children.len());
        for child in children {
            split_inline(child, &mut flat);
        }
        self.group(flat, style, Proto::is_block_in_flow)
    }

    /// Hijos de un contenedor `flex` o `grid`: el texto suelto va en bloques anónimos, y todo lo demás es ya una caja.
    fn items(&mut self, children: Vec<Proto>, style: &Arc<ComputedStyle>) -> Vec<Proto> {
        let is_box = |c: &Proto| !c.b.is_fragmented() || c.is_displaced();
        let mut out = self.group(children, style, is_box);
        for child in &mut out {
            // En estos contenedores no se flota ni se está en línea (CSS Flexbox 1 §3).
            child.b.float = None;
            child.b.inline_level = false;
        }
        out
    }

    /// Mete en bloques anónimos lo que hay entre las cajas que `is_box` deja como están. Si solo hay espacios, desaparece.
    fn group(
        &mut self,
        children: Vec<Proto>,
        style: &Arc<ComputedStyle>,
        is_box: impl Fn(&Proto) -> bool,
    ) -> Vec<Proto> {
        let anonymous = Arc::new(ComputedStyle::inheriting(style));
        let mut out: Vec<Proto> = Vec::new();
        let mut run: Vec<Proto> = Vec::new();
        let close = |builder: &mut Self, run: &mut Vec<Proto>, out: &mut Vec<Proto>| {
            if run.iter().all(|c| c.is_displaced() || c.is_blank()) {
                out.extend(run.drain(..).filter(Proto::is_displaced));
                return;
            }
            let mut block = Proto::new(Source::Anonymous, BoxKind::Block, anonymous.clone());
            block.children = std::mem::take(run);
            builder.lines(&mut block.children, true);
            out.push(block);
        };
        for child in children {
            if is_box(&child) {
                close(self, &mut run, &mut out);
                out.push(child);
            } else {
                run.push(child);
            }
        }
        close(self, &mut run, &mut out);
        out
    }

    /// Deja listo el texto de un bloque que contiene líneas. `trims`, si los espacios del principio y del final desaparecen.
    fn lines(&mut self, children: &mut Vec<Proto>, trims: bool) {
        text::Collapser::new(trims).run(children);
        remove_empty_text(children);
        if children.iter().all(|c| c.is_displaced() || matches!(c.b.kind, BoxKind::Text(_)) && c.is_blank()) {
            children.retain(Proto::is_displaced);
        }
    }
}

/// Quita las cajas de texto que se han quedado sin nada y no hacen falta para saber dónde se puede cortar la línea.
fn remove_empty_text(children: &mut Vec<Proto>) {
    children.retain(|c| !matches!(&c.b.kind, BoxKind::Text(data) if data.text.is_empty() && !data.starts_with_break));
    for child in children.iter_mut().filter(|c| matches!(c.b.kind, BoxKind::Inline)) {
        remove_empty_text(&mut child.children);
    }
}

/// Saca los bloques que hay dentro de una caja en línea y la parte alrededor (CSS 2 §9.2.1.1). Los trozos comparten elemento y estilo, y solo
/// el primero y el último llevan los bordes de los lados.
fn split_inline(proto: Proto, out: &mut Vec<Proto>) {
    if !proto.has_block {
        out.push(proto);
        return;
    }
    let Proto { b, children, .. } = proto;
    let mut current = Vec::new();
    let mut from_before = b.continues.0;
    let mut is_first = true;
    let piece = |children: Vec<Proto>, continues: (bool, bool)| {
        let mut piece = Proto { b: b.clone(), children, has_block: false };
        piece.b.continues = continues;
        piece
    };
    for child in children {
        let mut parts = Vec::new();
        split_inline(child, &mut parts);
        for part in parts {
            if !part.is_block_in_flow() {
                current.push(part);
                continue;
            }
            // Entre dos bloques seguidos no queda ningún trozo.
            if is_first || !current.is_empty() {
                out.push(piece(std::mem::take(&mut current), (from_before, true)));
            }
            (is_first, from_before) = (false, true);
            let mut part = part;
            part.b.splits_inline = true;
            out.push(part);
        }
    }
    out.push(piece(current, (from_before, b.continues.1)));
}

/// Clase de caja que corresponde a un `display`, y si se coloca en una línea.
fn kind_for(style: &ComputedStyle) -> (BoxKind, bool) {
    let inside = match style.display() {
        Display::Box { inside, .. } => *inside,
        Display::Internal(part) => {
            let kind = match part {
                DisplayInternal::TableRowGroup
                | DisplayInternal::TableHeaderGroup
                | DisplayInternal::TableFooterGroup => BoxKind::TableRowGroup,
                DisplayInternal::TableRow => BoxKind::TableRow,
                DisplayInternal::TableCell => BoxKind::TableCell(CellSpan { row: 0, column: 0, rows: 1, columns: 1 }),
                DisplayInternal::TableColumnGroup => BoxKind::TableColumnGroup,
                DisplayInternal::TableColumn => BoxKind::TableColumn,
                DisplayInternal::TableCaption => BoxKind::TableCaption,
                DisplayInternal::RubyText => return (BoxKind::Inline, true),
            };
            return (kind, false);
        }
        Display::None | Display::Contents => return (BoxKind::Inline, true),
    };
    let inline = is_inline(style);
    let kind = match inside {
        DisplayInside::Flow | DisplayInside::Ruby if inline => BoxKind::Inline,
        DisplayInside::Flow | DisplayInside::FlowRoot | DisplayInside::Ruby => BoxKind::Block,
        DisplayInside::Table => BoxKind::Table(Box::default()),
        // `-webkit-line-clamp` solo funciona en una caja vertical de las antiguas, que entonces es un bloque corriente con líneas.
        DisplayInside::WebkitBox if !style.line_clamp().is_keyword() && *style.box_orient() == BoxOrient::Vertical => {
            BoxKind::Block
        }
        DisplayInside::Flex | DisplayInside::WebkitBox => BoxKind::Flex,
        DisplayInside::Grid => BoxKind::Grid,
    };
    (kind, inline)
}

fn is_inline(style: &ComputedStyle) -> bool {
    style.display().outside() == Some(DisplayOutside::Inline)
}
