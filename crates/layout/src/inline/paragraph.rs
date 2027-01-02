//! El contenido de un bloque con texto, visto como una sola tira: todo lo que no depende del ancho disponible.
//!
//! Se calcula una vez por bloque y sirve para medirlo y para repartirlo en líneas todas las veces que haga falta.

use faro_base::hash::{HashMap, HashSet};
use std::cell::OnceCell;
use std::hash::{BuildHasher, Hash, Hasher, RandomState};
use std::mem::Discriminant;
use std::ops::{Deref, Range};
use std::rc::Rc;
use std::sync::Arc;

use faro_css::ComputedStyle;
use faro_css::values::{
    AutoOr, Direction, Hyphens, LineBreak as CssLineBreak, OverflowWrap, TextOverflow, TextWrapMode, UnicodeBidi,
    VerticalAlign, VerticalAlignKeyword, WhiteSpaceCollapse, WordBreak as CssWordBreak,
};
use faro_font::FontContext;
use faro_unicode::{BaseDirection, LineBreak, LineBreakOptions, Strictness, WordBreak, bidi_levels, line_breaks};

use super::shape::Shaped;
use super::style_has_edge;
use crate::fonts::TextStyle;
use crate::tree::{BoxId, BoxKind, LayoutTree, Pseudo, Source};

/// Lo que se pone en el texto por cada caja que se coloca como una letra.
pub(super) const OBJECT: char = '\u{fffc}';
const SOFT_HYPHEN: char = '\u{ad}';

/// Qué pasa con los espacios que quedan al final de una línea.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LineEndSpaces {
    /// Desaparecen.
    Vanish,
    /// Están, pero cuelgan: no cuentan para saber si la línea cabe.
    Hang,
    /// Ocupan como cualquier letra.
    Stay,
}

/// Lo que importa de un estilo para el texto que lo lleva.
pub(super) struct InlineStyle {
    pub computed: Arc<ComputedStyle>,
    pub text: TextStyle,
    pub spaces: LineEndSpaces,
    /// La línea se puede partir dentro.
    pub wraps: bool,
    /// Una palabra que no cabe se puede partir por cualquier letra.
    pub breaks_words: bool,
    /// Lo mismo, y además cuenta para saber cuál es el ancho mínimo.
    pub breaks_words_in_min: bool,
    hyphen: OnceCell<(Arc<str>, Shaped)>,
    ellipsis: OnceCell<(Arc<str>, Shaped)>,
}

impl InlineStyle {
    /// El de un campo de una línea: no se parte ni pierde ningún espacio, diga lo que diga su `white-space`.
    fn in_field(fonts: &FontContext, computed: Arc<ComputedStyle>) -> InlineStyle {
        InlineStyle {
            text: TextStyle::of_field(fonts, &computed),
            spaces: LineEndSpaces::Stay,
            wraps: false,
            breaks_words: false,
            breaks_words_in_min: false,
            hyphen: OnceCell::new(),
            ellipsis: OnceCell::new(),
            computed,
        }
    }

    fn new(fonts: &FontContext, computed: Arc<ComputedStyle>) -> InlineStyle {
        let s = &*computed;
        let wraps = *s.text_wrap_mode() == TextWrapMode::Wrap;
        let spaces = match s.white_space_collapse() {
            WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks => LineEndSpaces::Vanish,
            WhiteSpaceCollapse::Preserve if wraps => LineEndSpaces::Hang,
            _ => LineEndSpaces::Stay,
        };
        let anywhere = *s.overflow_wrap() == OverflowWrap::Anywhere || *s.word_break() == CssWordBreak::BreakWord;
        InlineStyle {
            text: TextStyle::new(fonts, s),
            spaces,
            wraps,
            breaks_words: wraps && (anywhere || *s.overflow_wrap() == OverflowWrap::BreakWord),
            breaks_words_in_min: wraps && anywhere,
            hyphen: OnceCell::new(),
            ellipsis: OnceCell::new(),
            computed,
        }
    }

    /// El guion que se añade al partir una palabra, y su texto.
    pub fn hyphen(&self, fonts: &FontContext) -> &(Arc<str>, Shaped) {
        self.hyphen.get_or_init(|| {
            self.mark(
                fonts,
                match self.computed.hyphenate_character() {
                    AutoOr::Value(text) => (*text.0).into(),
                    AutoOr::Auto => "\u{2010}".into(),
                },
            )
        })
    }

    /// Lo que se pone al final de una línea recortada, y su texto.
    pub fn ellipsis(&self, fonts: &FontContext) -> &(Arc<str>, Shaped) {
        self.ellipsis.get_or_init(|| {
            self.mark(
                fonts,
                match self.computed.text_overflow() {
                    TextOverflow::Text(text) => text.clone(),
                    TextOverflow::Clip | TextOverflow::Ellipsis => "\u{2026}".into(),
                },
            )
        })
    }

    /// Lo que añade el navegador no lleva `letter-spacing`.
    fn mark(&self, fonts: &FontContext, text: Arc<str>) -> (Arc<str>, Shaped) {
        let style = TextStyle { letter_spacing: 0.0, word_spacing: 0.0, ..self.text.clone() };
        let shaped = Shaped::new(fonts, &style, &text, 0..text.len() as u32, false);
        (text, shaped)
    }

    fn break_options(&self) -> LineBreakOptions {
        LineBreakOptions {
            word_break: match self.computed.word_break() {
                CssWordBreak::BreakAll => WordBreak::BreakAll,
                CssWordBreak::KeepAll => WordBreak::KeepAll,
                CssWordBreak::Normal | CssWordBreak::AutoPhrase | CssWordBreak::BreakWord => WordBreak::Normal,
            },
            strictness: match self.computed.line_break() {
                CssLineBreak::Auto | CssLineBreak::Normal => Strictness::Normal,
                CssLineBreak::Loose => Strictness::Loose,
                CssLineBreak::Strict => Strictness::Strict,
                CssLineBreak::Anywhere => Strictness::Anywhere,
            },
        }
    }
}

/// Clase de elemento de un párrafo.
pub(super) enum ItemKind {
    /// Letras seguidas del mismo estilo y del mismo sentido.
    Text(Shaped),
    /// Un tabulador que se conserva. Su ancho depende de dónde caiga.
    Tab,
    /// `<br>`, o un salto de línea que se conserva.
    Break,
    /// `<wbr>`.
    WordBreak,
    /// Empieza una caja en línea.
    Open,
    /// Acaba una caja en línea.
    Close,
    /// Una caja que se coloca como si fuera una letra.
    Atomic,
    /// Un flotante, en el sitio del texto en el que aparece.
    Float,
    /// Una caja fuera del flujo: solo hay que decir dónde habría quedado.
    OutOfFlow,
}

/// Un elemento de un párrafo.
pub(super) struct Item {
    pub kind: ItemKind,
    /// Qué número hacía antes de dividir el texto por donde cambia de sentido. De ahí sale su caja: [`Paragraph::id`].
    pub mark: usize,
    /// Lo que ocupa en el texto del párrafo. Vacío en lo que no es una letra ni hace de letra.
    pub range: Range<u32>,
    /// Posición en la que empieza el texto de su caja.
    pub base: u32,
    /// Nivel de anidamiento de sentidos: par si va de izquierda a derecha.
    pub level: u8,
    /// Su estilo en [`Paragraph::styles`]. El de una caja atómica o flotante es el de la caja que la contiene.
    pub style: usize,
}

/// Todo el contenido de un bloque con texto. Lo que cuesta calcular se comparte con las maquetaciones siguientes.
#[derive(Clone)]
pub(crate) struct Paragraph {
    composed: Rc<Composed>,
    /// La caja de cada elemento, por su número.
    ids: Rc<[BoxId]>,
}

impl Deref for Paragraph {
    type Target = Composed;

    fn deref(&self) -> &Composed {
        &self.composed
    }
}

impl Paragraph {
    /// La caja de la que sale un elemento.
    pub(super) fn id(&self, item: &Item) -> BoxId {
        self.ids[item.mark]
    }
}

/// Lo que se ve de un elemento antes de componerlo.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Mark {
    kind: Discriminant<ItemKind>,
    range: Range<u32>,
    base: u32,
    style: usize,
}

impl Mark {
    fn of(item: &Item) -> Mark {
        let kind = std::mem::discriminant(&item.kind);
        Mark { kind, range: item.range.clone(), base: item.base, style: item.style }
    }
}

/// Párrafos nuevos que se pueden juntar recolocando solo partes, además de otros tantos como hay en la página.
const MAX_FRESH: usize = 1024;

/// Los párrafos de la última vez que se maquetó un documento, para no volver a componer los que siguen igual.
#[derive(Default)]
pub struct TextMemory {
    /// La versión de las fuentes con la que se hicieron.
    fonts: u64,
    before: Known,
    now: Known,
    /// Los que se han compuesto o recuperado desde que se maquetó todo, y los que hicieron falta la vez anterior.
    fresh: usize,
    whole: usize,
    /// Distinta en cada una: así una página no puede preparar textos que caigan todos en el mismo sitio.
    seed: RandomState,
}

/// Los párrafos por el resumen de su texto y de sus estilos.
type Known = HashMap<u64, Vec<Rc<Composed>>>;

impl TextMemory {
    /// Una sin nada.
    pub fn new() -> TextMemory {
        TextMemory::default()
    }

    /// Se va a recolocar solo una parte, y los párrafos de las demás hacen falta. `false` si las fuentes son otras, o si hay ya tantos nuevos que
    /// conviene hacerlo entero y olvidar los que sobren.
    pub(crate) fn goes_on(&mut self, fonts: &FontContext) -> bool {
        if self.whole == 0 {
            (self.whole, self.fresh) = (self.fresh.max(1), 0);
        }
        self.fresh <= self.whole + MAX_FRESH && self.fonts == fonts.version()
    }

    /// Se va a maquetar otra vez. Lo que no hizo falta la última se olvida.
    pub(crate) fn start(&mut self, fonts: &FontContext) {
        (self.whole, self.fresh) = (0, 0);
        self.before = std::mem::take(&mut self.now);
        self.now.reserve(self.before.len());
        let version = fonts.version();
        if std::mem::replace(&mut self.fonts, version) != version {
            self.before.clear();
        }
    }

    /// Un párrafo compuesto con lo mismo que este, si lo hay.
    fn compose(&mut self, fonts: &FontContext, raw: Raw) -> Rc<Composed> {
        let key = self.summary(&raw);
        let now = self.now.entry(key).or_default();
        if let Some(known) = now.iter().find(|known| known.is_from(&raw)) {
            return known.clone();
        }
        let before = self.before.get(&key).and_then(|all| all.iter().find(|known| known.is_from(&raw)));
        let composed = before.cloned().unwrap_or_else(|| Rc::new(Composed::new(fonts, raw)));
        now.push(composed.clone());
        self.fresh += 1;
        composed
    }

    /// El resumen de lo que casi siempre distingue a un párrafo de otro. Solo con el texto, cada vez que una web cambia el estilo de una caja habría otro más en
    /// la misma lista, y se repasarían todos.
    fn summary(&self, raw: &Raw) -> u64 {
        let mut hasher = self.seed.build_hasher();
        raw.text.hash(&mut hasher);
        raw.styles.iter().for_each(|style| Arc::as_ptr(style).hash(&mut hasher));
        hasher.finish()
    }
}

/// Un párrafo por componer. Con las fuentes que haya, es todo lo que hace falta.
struct Raw {
    text: String,
    items: Vec<Item>,
    /// El primero es el del bloque.
    styles: Vec<Arc<ComputedStyle>>,
    allowed: Vec<usize>,
    /// Es el de un campo de una línea.
    is_field: bool,
}

/// Un párrafo ya compuesto, sin decir de qué cajas es.
pub(crate) struct Composed {
    pub(super) text: String,
    pub(super) items: Vec<Item>,
    /// El primero es el del bloque.
    pub(super) styles: Vec<InlineStyle>,
    /// Dónde se puede cortar la línea, en orden. No están ni el principio ni el final.
    pub(super) breaks: Vec<LineBreak>,
    /// Hay algo que va en sentido contrario al del bloque, o el bloque va de derecha a izquierda.
    pub(super) is_bidi: bool,
    /// Nivel de cada párrafo y dónde acaba. Con `unicode-bidi: plaintext` cada uno va en el sentido de su primera letra.
    bases: Vec<(u32, u8)>,
    /// De lo que salió: cómo eran los elementos antes de dividirlos, y dónde se podía cortar de todas formas.
    marks: Vec<Mark>,
    allowed: Vec<usize>,
    /// Es el de un campo de una línea.
    pub(super) is_field: bool,
}

impl Paragraph {
    pub(crate) fn new(tree: &LayoutTree, fonts: &FontContext, id: BoxId, memory: &mut TextMemory) -> Paragraph {
        let mut collector = Collector::new(tree);
        let style = collector.style(&tree[id].style);
        collector.children(id, style);
        let Collector { text, items, ids, styles, allowed, .. } = collector;
        let composed = memory.compose(fonts, Raw { text, items, styles, allowed, is_field: tree[id].field.is_some() });
        Paragraph { composed, ids: ids.into() }
    }
}

impl Composed {
    fn new(fonts: &FontContext, raw: Raw) -> Composed {
        let Raw { text, items, styles, allowed, is_field } = raw;
        let marks = items.iter().map(Mark::of).collect();
        let root = styles[0].clone();
        let style = if is_field { InlineStyle::in_field } else { InlineStyle::new };
        let styles: Vec<InlineStyle> = styles.into_iter().map(|computed| style(fonts, computed)).collect();
        let rtl = *root.direction() == Direction::Rtl;
        let base = if *root.unicode_bidi() == UnicodeBidi::Plaintext {
            BaseDirection::Auto
        } else if rtl {
            BaseDirection::RightToLeft
        } else {
            BaseDirection::LeftToRight
        };
        let is_bidi = base != BaseDirection::LeftToRight || text.chars().any(may_change_direction);
        let levels = if is_bidi { bidi_levels(&text, base) } else { Vec::new() };
        let mut bases = vec![(u32::MAX, u8::from(rtl))];
        if base == BaseDirection::Auto {
            // El salto que cierra un párrafo lleva siempre el nivel del párrafo.
            let closed = text.clone() + "\n";
            let levels = bidi_levels(&closed, base);
            bases = closed.match_indices('\n').map(|(i, _)| (i as u32, levels[i])).collect();
        }
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            if is_bidi {
                split_by_level(item, &levels, u8::from(rtl), &mut out);
            } else {
                out.push(item);
            }
        }
        shape(fonts, &styles, &text, &mut out);
        let breaks = opportunities(&text, &out, &styles, &allowed);
        Composed { marks, allowed, is_field, text, items: out, styles, breaks, is_bidi, bases }
    }

    /// Salió de lo mismo. Los estilos se distinguen por su dirección, que mientras los tenga este párrafo no puede ser la de otros.
    fn is_from(&self, raw: &Raw) -> bool {
        self.text == raw.text
            && self.allowed == raw.allowed
            && self.is_field == raw.is_field
            && self.styles.iter().map(|style| Arc::as_ptr(&style.computed)).eq(raw.styles.iter().map(Arc::as_ptr))
            && raw.items.iter().map(Mark::of).eq(self.marks.iter().cloned())
    }

    /// Se puede cortar justo en `at`.
    pub(super) fn breaks_at(&self, at: u32) -> bool {
        self.breaks.binary_search_by_key(&(at as usize), |b| b.at).is_ok()
    }

    /// Los sitios donde se puede cortar que hay dentro de un tramo, sin contar sus extremos.
    pub(super) fn breaks_inside(&self, range: Range<u32>) -> &[LineBreak] {
        let from = self.breaks.partition_point(|b| b.at <= range.start as usize);
        let to = self.breaks.partition_point(|b| b.at < range.end as usize);
        &self.breaks[from.min(to)..to]
    }

    /// Final de un tramo sin los espacios que no se ven o no cuentan al final de una línea.
    pub(super) fn trimmed(&self, style: usize, range: Range<u32>) -> u32 {
        if self.styles[style].spaces == LineEndSpaces::Stay {
            return range.end;
        }
        let part = &self.text[range.start as usize..range.end as usize];
        range.start + part.trim_end_matches(' ').len() as u32
    }

    /// Nivel del párrafo en el que cae una posición.
    pub(super) fn base_level(&self, at: u32) -> u8 {
        let i = self.bases.partition_point(|(end, _)| *end < at);
        self.bases.get(i).or(self.bases.last()).map_or(0, |(_, level)| *level)
    }

    /// Ese párrafo se lee de derecha a izquierda.
    pub(super) fn is_rtl(&self, at: u32) -> bool {
        self.base_level(at) % 2 == 1
    }

    /// La última letra que hay delante de una posición es un guion opcional. Con `skips_spaces`, aunque haya espacios en medio.
    pub(super) fn is_after_soft_hyphen(&self, at: u32, skips_spaces: bool) -> bool {
        let before = &self.text[..at as usize];
        (if skips_spaces { before.trim_end_matches(' ') } else { before }).ends_with(SOFT_HYPHEN)
    }
}

/// Letras de derecha a izquierda y caracteres de control del sentido. No hace falta que sea exacto: solo evita el trabajo cuando seguro que
/// no hay nada que hacer.
fn may_change_direction(c: char) -> bool {
    matches!(u32::from(c), 0x590..=0x8ff | 0x200f | 0x202a..=0x202e | 0x2066..=0x2069 | 0xfb1d..=0xfdff | 0xfe70..=0xfeff
        | 0x10800..=0x10fff | 0x1e800..=0x1efff)
}

struct Collector<'a> {
    tree: &'a LayoutTree,
    text: String,
    items: Vec<Item>,
    /// La caja de cada uno.
    ids: Vec<BoxId>,
    styles: Vec<Arc<ComputedStyle>>,
    /// Dónde está en la lista cada estilo.
    known: HashMap<*const ComputedStyle, usize>,
    /// Posiciones en las que se puede cortar aunque lo que tienen delante no se parta.
    allowed: Vec<usize>,
}

impl<'a> Collector<'a> {
    fn new(tree: &'a LayoutTree) -> Collector<'a> {
        Collector {
            tree,
            text: String::new(),
            items: Vec::new(),
            ids: Vec::new(),
            styles: Vec::new(),
            known: HashMap::default(),
            allowed: Vec::new(),
        }
    }

    /// Posición del estilo en la lista. Las cajas de texto comparten el de su elemento.
    fn style(&mut self, computed: &Arc<ComputedStyle>) -> usize {
        *self.known.entry(Arc::as_ptr(computed)).or_insert_with(|| {
            self.styles.push(computed.clone());
            self.styles.len() - 1
        })
    }

    fn push(&mut self, kind: ItemKind, id: BoxId, text: &str, style: usize) {
        let start = self.text.len() as u32;
        self.text.push_str(text);
        let mark = self.items.len();
        self.ids.push(id);
        self.items.push(Item { kind, mark, range: start..self.text.len() as u32, base: start, level: 0, style });
    }

    fn children(&mut self, parent: BoxId, style: usize) {
        let tree = self.tree;
        for id in tree[parent].children().iter().copied() {
            let b = &tree[id];
            // La viñeta y la leyenda las coloca el bloque.
            if b.is_apart() {
                continue;
            }
            match &b.kind {
                _ if b.is_out_of_flow() => self.push(ItemKind::OutOfFlow, id, "", style),
                _ if b.float.is_some() => self.push(ItemKind::Float, id, "", style),
                BoxKind::Text(data) => {
                    let own = self.style(&b.style);
                    if data.starts_with_break {
                        self.allowed.push(self.text.len());
                    }
                    self.text(id, &data.text, own);
                }
                BoxKind::LineBreak => self.push(ItemKind::Break, id, "\n", style),
                BoxKind::WordBreak => self.push(ItemKind::WordBreak, id, "\u{200b}", style),
                BoxKind::Inline => {
                    let own = self.style(&b.style);
                    let (before, after) = controls(&b.style);
                    self.push(ItemKind::Open, id, before, own);
                    self.children(id, own);
                    self.push(ItemKind::Close, id, after, own);
                    if matches!(b.source, Source::Pseudo(_, Pseudo::Marker))
                        && *self.styles[style].text_wrap_mode() == TextWrapMode::Wrap
                    {
                        // El texto de una viñeta no se parte, pero se puede cortar detrás.
                        self.allowed.push(self.text.len());
                    }
                }
                _ => self.push(ItemKind::Atomic, id, OBJECT.encode_utf8(&mut [0; 4]), style),
            }
        }
    }

    fn text(&mut self, id: BoxId, text: &str, style: usize) {
        let base = self.text.len() as u32;
        let first = self.items.len();
        for part in text.split_inclusive(['\n', '\t']) {
            let letters = part.trim_end_matches(['\n', '\t']);
            if !letters.is_empty() {
                self.push(ItemKind::Text(Shaped::default()), id, letters, style);
            }
            match &part[letters.len()..] {
                "" => {}
                "\n" => self.push(ItemKind::Break, id, "\n", style),
                _ => self.push(ItemKind::Tab, id, "\t", style),
            }
        }
        self.items[first..].iter_mut().for_each(|item| item.base = base);
    }
}

/// Compone las letras. Las de elementos seguidos van juntas si llevan la misma fuente y nada las separa (CSS Text 3 §7.3): el punto que sigue a un enlace
/// se le acerca igual que a cualquier otra palabra.
fn shape(fonts: &FontContext, styles: &[InlineStyle], text: &str, items: &mut [Item]) {
    let is_text = |item: &Item| matches!(item.kind, ItemKind::Text(_));
    let mut first = 0;
    while let Some(next) = items[first..].iter().position(is_text) {
        first += next;
        let (style, level) = (&styles[items[first].style], items[first].level);
        let mut last = first;
        for (i, item) in items.iter().enumerate().skip(first + 1) {
            let own = &styles[item.style];
            match item.kind {
                ItemKind::Text(_)
                    if item.level == level
                        && (item.style == items[first].style || own.text.shapes_like(&style.text)) =>
                {
                    last = i;
                }
                ItemKind::Open | ItemKind::Close if !parts(&own.computed, item) => {}
                _ => break,
            }
        }
        let rtl = level % 2 == 1;
        let range = items[first].range.start..items[last].range.end;
        let whole = Shaped::new(fonts, &style.text, text, range, rtl);
        if last == first {
            items[first].kind = ItemKind::Text(whole);
        } else {
            for item in items[first..=last].iter_mut().filter(|item| is_text(item)) {
                let own = whole.slice(item.range.clone(), 0);
                item.kind = ItemKind::Text(Shaped::from_runs(own, item.range.clone(), rtl));
            }
        }
        first = last + 1;
    }
}

/// El principio o el final de una caja en línea separa las letras de los dos lados: ocupa algo, cambia el sentido o no está en la línea base.
fn parts(style: &ComputedStyle, item: &Item) -> bool {
    !item.range.is_empty()
        || *style.vertical_align() != VerticalAlign::Keyword(VerticalAlignKeyword::Baseline)
        || style_has_edge(style, matches!(item.kind, ItemKind::Open))
}

/// Caracteres de control que equivalen a `unicode-bidi`, delante y detrás del contenido (CSS Writing Modes 4 §2.4.2).
fn controls(style: &ComputedStyle) -> (&'static str, &'static str) {
    let rtl = *style.direction() == Direction::Rtl;
    let pick = |ltr, rtl_: &'static str| if rtl { rtl_ } else { ltr };
    match style.unicode_bidi() {
        UnicodeBidi::Normal => ("", ""),
        UnicodeBidi::Embed => (pick("\u{202a}", "\u{202b}"), "\u{202c}"),
        UnicodeBidi::BidiOverride => (pick("\u{202d}", "\u{202e}"), "\u{202c}"),
        UnicodeBidi::Isolate => (pick("\u{2066}", "\u{2067}"), "\u{2069}"),
        UnicodeBidi::Plaintext => ("\u{2068}", "\u{2069}"),
        UnicodeBidi::IsolateOverride => (pick("\u{2068}\u{202d}", "\u{2068}\u{202e}"), "\u{202c}\u{2069}"),
    }
}

/// Divide un elemento donde cambia el sentido.
fn split_by_level(mut item: Item, levels: &[u8], base: u8, out: &mut Vec<Item>) {
    let own = &levels[item.range.start as usize..item.range.end as usize];
    if !matches!(item.kind, ItemKind::Text(_)) {
        item.level = own.first().copied().unwrap_or(base);
        out.push(item);
        return;
    }
    let mut start = item.range.start;
    for part in own.chunk_by(|a, b| a == b) {
        let range = start..start + part.len() as u32;
        start = range.end;
        out.push(Item { kind: ItemKind::Text(Shaped::default()), range, level: part[0], ..item });
    }
}

/// Dónde se puede cortar la línea, con lo que dice el estilo de cada trozo. En `allowed` se puede aunque el de delante diga que no.
fn opportunities(text: &str, items: &[Item], styles: &[InlineStyle], allowed: &[usize]) -> Vec<LineBreak> {
    if !styles.iter().any(|s| s.wraps) && !items.iter().any(|i| matches!(i.kind, ItemKind::WordBreak)) {
        return Vec::new();
    }
    let normal = LineBreakOptions::default();
    let options: Vec<_> = items
        .iter()
        .map(|i| (i.range.start as usize..i.range.end as usize, styles[i.style].break_options()))
        .filter(|(range, options)| !range.is_empty() && *options != normal)
        .collect();
    let mut found = line_breaks(text, &options);

    // Con `break-spaces` se puede cortar detrás de cada espacio, no solo del último, y con `<wbr>`, justo donde está aunque le siga uno. Junto a
    // una caja atómica se puede siempre, aunque al otro lado haya un paréntesis o un espacio duro: la norma dice otra cosa, pero así lo hacen todos.
    let mut extra = Vec::new();
    let breaks_spaces =
        |style: &InlineStyle| style.wraps && *style.computed.white_space_collapse() == WhiteSpaceCollapse::BreakSpaces;
    for (i, item) in items.iter().enumerate() {
        let end = item.range.end as usize;
        let style = &styles[item.style];
        match item.kind {
            ItemKind::WordBreak => extra.push(end),
            ItemKind::Atomic => {
                extra.push(item.range.start as usize);
                let next = items[i + 1..].iter().find(|next| !next.range.is_empty());
                if !text[end..].starts_with([' ', '\t', '\n'])
                    || next.is_some_and(|next| breaks_spaces(&styles[next.style]))
                {
                    extra.push(end);
                }
            }
            _ => {}
        }
        if breaks_spaces(style) {
            let part = &text[item.range.start as usize..item.range.end as usize];
            extra.extend(part.match_indices(' ').map(|(i, _)| item.range.start as usize + i + 1));
        }
    }
    let moves = control_moves(items);
    if !extra.is_empty() || !moves.is_empty() {
        found.extend(extra.into_iter().map(|at| LineBreak { at, mandatory: false }));
        found.iter_mut().for_each(|b| b.at = follow(&moves, b.at));
        found.sort_by_key(|b| (b.at, !b.mandatory));
        found.dedup_by_key(|b| b.at);
    }
    let allowed: HashSet<usize> = allowed.iter().map(|at| follow(&moves, *at)).collect();

    // Manda el estilo de lo que hay delante. `<wbr>` vale también donde no se puede partir.
    let (wraps, leading) = wraps_between(text, items, styles);
    let mut i = 0;
    found.retain(|b| {
        if b.at == 0 || b.at >= text.len() {
            return false;
        }
        while i < items.len() && (items[i].range.end as usize) < b.at {
            i += 1;
        }
        // Hay elementos vacíos en la misma posición: interesa el que tiene letras. Los que solo cambian el sentido no cuentan.
        let has_letters =
            |item: &Item| !item.range.is_empty() && !matches!(item.kind, ItemKind::Open | ItemKind::Close);
        let Some(here) = items[i..].iter().position(|item| !item.range.is_empty()).map(|n| i + n) else { return false };
        let Some(at) = (0..=here).rev().find(|n| has_letters(&items[*n])) else { return false };
        let before = &items[at];
        let style = &styles[before.style];
        let is_soft_hyphen = text[..b.at].ends_with(SOFT_HYPHEN);
        let is_first_space = leading[at] && b.at == before.range.start as usize + 1 && text[..b.at].ends_with(' ');
        let wraps = if before.range.end as usize <= b.at { wraps[at] || allowed.contains(&b.at) } else { style.wraps }
            || is_first_space;
        b.mandatory
            || matches!(before.kind, ItemKind::WordBreak)
            || (wraps && !(is_soft_hyphen && *style.computed.hyphens() == Hyphens::None))
    });
    found
}

/// Los caracteres que abren y cierran un cambio de sentido no se separan de lo que tienen dentro: un corte pegado a ellos va delante de los que
/// abren y detrás de los que cierran. Dice adónde se mueve cada posición.
fn control_moves(items: &[Item]) -> HashMap<usize, usize> {
    let controls = items.iter().filter(|item| !item.range.is_empty());
    controls
        .filter_map(|item| match item.kind {
            ItemKind::Open => Some((item.range.end as usize, item.range.start as usize)),
            ItemKind::Close => Some((item.range.start as usize, item.range.end as usize)),
            _ => None,
        })
        .collect()
}

fn follow(moves: &HashMap<usize, usize>, mut at: usize) -> usize {
    while let Some(next) = moves.get(&at) {
        at = *next;
    }
    at
}

/// Para cada elemento con letras, si se puede cortar entre él y el siguiente que también las tenga, y si se puede cortar detrás de su primera letra
/// cuando es un espacio, aunque él no se parta.
///
/// Al salir de una caja que no se parte ya manda la de fuera, salvo que acabe en un espacio: ese no se separa de lo que lleva detrás. Y al salir de
/// una que sí se parte, el espacio que la sigue es suyo.
fn wraps_between(text: &str, items: &[Item], styles: &[InlineStyle]) -> (Vec<bool>, Vec<bool>) {
    let mut after: Vec<bool> = items.iter().map(|item| styles[item.style].wraps).collect();
    let mut leading = vec![false; items.len()];
    let mut open = Vec::new();
    let mut last: Option<usize> = None;
    let mut only_closes = false;
    for (i, item) in items.iter().enumerate() {
        match item.kind {
            ItemKind::Open => {
                open.push(item.style);
                only_closes = false;
            }
            ItemKind::Close => {
                open.pop();
                let around = open.last().copied().unwrap_or(0);
                if let Some(last) = last.filter(|last| !text[..items[*last].range.end as usize].ends_with(' ')) {
                    after[last] |= styles[around].wraps;
                }
            }
            _ if item.range.is_empty() => {}
            _ => {
                leading[i] = only_closes && last.is_some_and(|last| styles[items[last].style].wraps);
                (last, only_closes) = (Some(i), true);
            }
        }
    }
    (after, leading)
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::breaker::ItemSize;
    use super::super::shape::tests::fake;
    use super::*;
    use faro_base::Lu;

    /// Una pieza de un párrafo de mentira, sin árbol de cajas. Cada letra mide diez píxeles, y un espacio, cinco.
    #[derive(Clone, Debug)]
    pub enum Part {
        Text(&'static str),
        Nowrap(&'static str),
        Anywhere(&'static str),
        BreakWord(&'static str),
        PreWrap(&'static str),
        /// Empieza una caja con ese borde a la izquierda.
        Open(i32),
        Close(i32),
        Atomic(i32),
        Float,
        Break,
    }

    pub fn paragraph(parts: &[Part]) -> (Paragraph, Vec<ItemSize>) {
        let fonts = FontContext::system();
        let id = LayoutTree::any_id();
        let plain = || InlineStyle::new(&fonts, Arc::new(ComputedStyle::initial().clone()));
        let styles = vec![
            plain(),
            InlineStyle { wraps: false, ..plain() },
            InlineStyle { breaks_words: true, breaks_words_in_min: true, ..plain() },
            InlineStyle { breaks_words: true, ..plain() },
            InlineStyle { spaces: LineEndSpaces::Hang, ..plain() },
        ];
        let mut text = String::new();
        let mut items = Vec::new();
        let mut sizes = Vec::new();
        for part in parts {
            let (kind, letters, style, size) = match part {
                Part::Text(s) => (ItemKind::Text(Shaped::default()), *s, 0, ItemSize::None),
                Part::Nowrap(s) => (ItemKind::Text(Shaped::default()), *s, 1, ItemSize::None),
                Part::Anywhere(s) => (ItemKind::Text(Shaped::default()), *s, 2, ItemSize::None),
                Part::BreakWord(s) => (ItemKind::Text(Shaped::default()), *s, 3, ItemSize::None),
                Part::PreWrap(s) => (ItemKind::Text(Shaped::default()), *s, 4, ItemSize::None),
                Part::Open(w) => (ItemKind::Open, "", 0, ItemSize::Edge(Lu::px(*w))),
                Part::Close(w) => (ItemKind::Close, "", 0, ItemSize::Edge(Lu::px(*w))),
                Part::Atomic(w) => (ItemKind::Atomic, "\u{fffc}", 0, ItemSize::Atomic(Lu::px(*w))),
                Part::Float => (ItemKind::Float, "", 0, ItemSize::None),
                Part::Break => (ItemKind::Break, "\n", 0, ItemSize::None),
            };
            let start = text.len() as u32;
            text.push_str(letters);
            items.push(Item { kind, mark: items.len(), range: start..text.len() as u32, base: start, level: 0, style });
            sizes.push(size);
        }
        for item in &mut items {
            if matches!(item.kind, ItemKind::Text(_)) {
                item.kind = ItemKind::Text(fake(&text, item.range.clone(), false));
            }
        }
        let breaks = opportunities(&text, &items, &styles, &[]);
        let ids = vec![id; items.len()].into();
        let composed = Composed {
            text,
            items,
            styles,
            breaks,
            is_bidi: false,
            bases: vec![(u32::MAX, 0)],
            marks: Vec::new(),
            allowed: Vec::new(),
            is_field: false,
        };
        (Paragraph { composed: Rc::new(composed), ids }, sizes)
    }

    #[test]
    fn cada_parrafo_se_encuentra_a_la_primera() {
        let fonts = FontContext::system();
        let mut memory = TextMemory::new();
        memory.start(&fonts);
        let styles: Vec<_> = (0..200).map(|_| Arc::new(ComputedStyle::initial().clone())).collect();
        let compose = |memory: &mut TextMemory, text: &str, style: &Arc<ComputedStyle>| {
            memory.compose(
                &fonts,
                Raw {
                    text: text.to_owned(),
                    items: Vec::new(),
                    styles: vec![style.clone()],
                    allowed: Vec::new(),
                    is_field: false,
                },
            )
        };
        let all = |memory: &mut TextMemory| -> Vec<_> {
            let texts = ["", "a", "\u{fffc}"];
            styles.iter().flat_map(|style| texts.map(|text| compose(memory, text, style))).collect()
        };
        let first = all(&mut memory);
        for _ in 0..2 {
            let again = all(&mut memory);
            assert!(first.iter().zip(&again).all(|(a, b)| Rc::ptr_eq(a, b)));
            assert!(memory.now.len() == 600 && memory.now.values().all(|same| same.len() == 1));
            // Al maquetarlo todo otra vez se recupera lo de antes.
            memory.start(&fonts);
        }
    }

    #[test]
    fn manda_el_estilo_de_lo_que_hay_delante_del_corte() {
        let at = |parts: &[Part]| paragraph(parts).0.breaks.iter().map(|b| b.at).collect::<Vec<_>>();
        assert_eq!(at(&[Part::Text("a b "), Part::Nowrap("c d "), Part::Text("e f")]), [2, 4, 10]);
        // Al salir de una caja que no se parte ya manda la de fuera, pero no detrás de un espacio.
        assert_eq!(at(&[Part::Open(0), Part::Nowrap("c d-"), Part::Close(0), Part::Text("e f")]), [4, 6]);
        assert_eq!(at(&[Part::Open(0), Part::Nowrap("c d "), Part::Close(0), Part::Text("e f")]), [6]);
        // El espacio que sigue a una caja que sí se parte es de ella.
        assert_eq!(at(&[Part::Open(0), Part::Text("c"), Part::Close(0), Part::Nowrap(" d e")]), [2]);
        assert_eq!(
            at(&[Part::Open(0), Part::Text("c"), Part::Close(0), Part::Open(0), Part::Nowrap(" d e")]),
            [0usize; 0]
        );
        assert_eq!(at(&[Part::Nowrap("c d")]), [0usize; 0]);
        assert_eq!(at(&[Part::Text("a"), Part::Atomic(1), Part::Text("b")]), [1, 4]);
    }
}
