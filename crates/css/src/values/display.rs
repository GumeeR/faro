//! `display` y las demás palabras que deciden qué caja genera un elemento.

use super::macros::{keywords, plain, plain_animation};
use super::{CssWriter, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

keywords! {
    /// Cómo se coloca una caja entre sus vecinas.
    pub enum DisplayOutside { Block = "block", Inline = "inline" }
}

keywords! {
    /// Cómo coloca una caja lo que lleva dentro.
    pub enum DisplayInside {
        Flow = "flow",
        FlowRoot = "flow-root",
        Table = "table",
        Flex = "flex" | "-webkit-flex",
        Grid = "grid",
        Ruby = "ruby",
        WebkitBox = "-webkit-box",
    }
}

keywords! {
    /// Partes internas de una tabla o de un texto con ruby.
    pub enum DisplayInternal {
        TableRowGroup = "table-row-group",
        TableHeaderGroup = "table-header-group",
        TableFooterGroup = "table-footer-group",
        TableRow = "table-row",
        TableCell = "table-cell",
        TableColumnGroup = "table-column-group",
        TableColumn = "table-column",
        TableCaption = "table-caption",
        RubyText = "ruby-text",
    }
}

/// Valor de `display`, siempre con sus dos partes a la vista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Display {
    /// No genera nada.
    None,
    /// No genera caja, pero sus hijos sí.
    Contents,
    /// Caja normal.
    Box {
        /// Por fuera.
        outside: DisplayOutside,
        /// Por dentro.
        inside: DisplayInside,
        /// Con viñeta.
        list_item: bool,
    },
    /// Parte de una tabla o de un ruby.
    Internal(DisplayInternal),
}

impl Display {
    /// `inline`.
    pub const INLINE: Display = Display::flow(DisplayOutside::Inline, DisplayInside::Flow);
    /// `block`.
    pub const BLOCK: Display = Display::flow(DisplayOutside::Block, DisplayInside::Flow);
    /// `inline-block`.
    pub const INLINE_BLOCK: Display = Display::flow(DisplayOutside::Inline, DisplayInside::FlowRoot);

    const fn flow(outside: DisplayOutside, inside: DisplayInside) -> Display {
        Display::Box { outside, inside, list_item: false }
    }

    /// Cómo se coloca por fuera, si genera una caja que se coloca sola.
    pub const fn outside(self) -> Option<DisplayOutside> {
        if let Display::Box { outside, .. } = self { Some(outside) } else { None }
    }

    /// Cómo coloca su contenido, si genera una caja normal.
    pub const fn inside(self) -> Option<DisplayInside> {
        if let Display::Box { inside, .. } = self { Some(inside) } else { None }
    }

    /// Verdadero si no genera ninguna caja propia.
    pub const fn is_none(self) -> bool {
        matches!(self, Display::None)
    }

    /// Verdadero si sus hijos se colocan con flex o con rejilla.
    pub const fn is_flex_or_grid(self) -> bool {
        matches!(self.inside(), Some(DisplayInside::Flex | DisplayInside::Grid | DisplayInside::WebkitBox))
    }

    /// El mismo valor convertido en bloque (CSS Display 3 §2.7): lo sufren los flotantes, los posicionados en absoluto, la raíz y
    /// los hijos de flex y de rejilla.
    #[must_use]
    pub const fn blockified(self) -> Display {
        match self {
            Display::Box { outside: DisplayOutside::Inline, inside: DisplayInside::FlowRoot, list_item } => {
                // `inline-block` se queda en `block`: el bloque no necesita declararse raíz.
                Display::Box { outside: DisplayOutside::Block, inside: DisplayInside::Flow, list_item }
            }
            Display::Box { inside, list_item, .. } => {
                Display::Box { outside: DisplayOutside::Block, inside, list_item }
            }
            Display::Internal(_) => Display::BLOCK,
            other => other,
        }
    }

    /// Verdadero si no es una caja aparte sino un trozo de la línea en la que está, que se puede partir donde acabe.
    pub const fn is_line(self) -> bool {
        matches!(self, Display::Box { outside: DisplayOutside::Inline, inside: DisplayInside::Flow, .. })
    }

    /// El mismo valor convertido en línea, como los hijos de un ruby.
    #[must_use]
    pub const fn inlinified(self) -> Display {
        match self {
            // Uno de una lista pasa a ser un trozo de línea, no una caja aparte.
            Display::Box { outside: DisplayOutside::Block, inside: DisplayInside::Flow, list_item: false } => {
                Display::INLINE_BLOCK
            }
            Display::Box { inside, list_item, .. } => {
                Display::Box { outside: DisplayOutside::Inline, inside, list_item }
            }
            other => other,
        }
    }
}

/// `display` como se escribió: `math` se lee de vuelta, aunque se calcule como `inline`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpecifiedDisplay {
    Display(Display),
    /// Se conserva la palabra antigua.
    Old(&'static str, Display),
}

impl Parse for SpecifiedDisplay {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        use DisplayInside::{Flex, Flow, FlowRoot, Grid, Table, WebkitBox};
        use DisplayOutside::{Block, Inline};
        // Las palabras sueltas que resumen dos.
        let shorts = [
            ("none", Display::None),
            ("contents", Display::Contents),
            ("inline-block", Display::flow(Inline, FlowRoot)),
            ("inline-table", Display::flow(Inline, Table)),
            ("inline-flex", Display::flow(Inline, Flex)),
            ("inline-grid", Display::flow(Inline, Grid)),
            ("-webkit-inline-box", Display::flow(Inline, WebkitBox)),
            ("-webkit-box", Display::flow(Block, WebkitBox)),
        ];
        for (word, display) in shorts {
            if p.keyword(word) {
                return Some(SpecifiedDisplay::Display(display));
            }
        }
        let old = [("-webkit-flex", Display::flow(Block, Flex)), ("-webkit-inline-flex", Display::flow(Inline, Flex))];
        for (word, display) in old {
            if p.keyword(word) {
                return Some(SpecifiedDisplay::Old(word, display));
            }
        }
        if let Some(internal) = DisplayInternal::parse(p, cx) {
            return Some(SpecifiedDisplay::Display(Display::Internal(internal)));
        }
        let (mut outside, mut inside, mut list_item, mut math) = (None, None, false, false);
        loop {
            if outside.is_none()
                && let Some(found) = DisplayOutside::parse(p, cx)
            {
                outside = Some(found);
            } else if inside.is_none()
                && !math
                && let Some(found) = p.attempt(|p| DisplayInside::parse(p, cx).filter(|i| *i != WebkitBox))
            {
                inside = Some(found);
            } else if !list_item && p.keyword("list-item") {
                list_item = true;
            } else if !math && inside.is_none() && p.keyword("math") {
                math = true;
            } else {
                break;
            }
        }
        if math {
            // No hay maquetación de fórmulas: se queda en una caja corriente.
            return (!list_item).then_some(if outside == Some(Block) {
                SpecifiedDisplay::Old("block math", Display::BLOCK)
            } else {
                SpecifiedDisplay::Old("math", Display::INLINE)
            });
        }
        if outside.is_none() && inside.is_none() && !list_item {
            return None;
        }
        if list_item && !matches!(inside, None | Some(Flow | FlowRoot)) {
            return None;
        }
        // Todo es de bloque si no se dice, menos el ruby.
        let default = if inside == Some(DisplayInside::Ruby) { Inline } else { Block };
        Some(SpecifiedDisplay::Display(Display::Box {
            outside: outside.unwrap_or(default),
            inside: inside.unwrap_or(Flow),
            list_item,
        }))
    }
}

impl ToCss for SpecifiedDisplay {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedDisplay::Display(display) => display.to_css(w),
            SpecifiedDisplay::Old(word, _) => w.raw(word),
        }
    }
}

impl ToCss for Display {
    /// La forma más corta que significa lo mismo.
    fn to_css(&self, w: &mut CssWriter) {
        use DisplayInside::{Flex, Flow, FlowRoot, Grid, Ruby, Table, WebkitBox};
        use DisplayOutside::{Block, Inline};
        let (outside, inside, list_item) = match *self {
            Display::None => return w.raw("none"),
            Display::Contents => return w.raw("contents"),
            Display::Internal(internal) => return internal.to_css(w),
            Display::Box { outside, inside, list_item } => (outside, inside, list_item),
        };
        if list_item {
            if outside == Inline {
                w.word("inline");
            }
            if inside == FlowRoot {
                w.word("flow-root");
            }
            return w.word("list-item");
        }
        w.raw(match (outside, inside) {
            (Block, Flow) => "block",
            (Block, FlowRoot) => "flow-root",
            (Block, Table) => "table",
            (Block, Flex) => "flex",
            (Block, Grid) => "grid",
            (Block, Ruby) => "block ruby",
            (Block, WebkitBox) => "-webkit-box",
            (Inline, Flow) => "inline",
            (Inline, FlowRoot) => "inline-block",
            (Inline, Table) => "inline-table",
            (Inline, Flex) => "inline-flex",
            (Inline, Grid) => "inline-grid",
            (Inline, Ruby) => "ruby",
            (Inline, WebkitBox) => "-webkit-inline-box",
        });
    }
}

impl ToComputed for SpecifiedDisplay {
    type Computed = Display;
    fn to_computed(&self, _: &ComputeContext<'_>) -> Display {
        match self {
            SpecifiedDisplay::Display(display) | SpecifiedDisplay::Old(_, display) => *display,
        }
    }
}

plain_animation! { Display }

keywords! {
    /// `position`.
    pub enum PositionScheme {
        Static = "static",
        Relative = "relative",
        Absolute = "absolute",
        Fixed = "fixed",
        Sticky = "sticky",
    }
}

impl PositionScheme {
    /// Fuera del flujo: `absolute` o `fixed`.
    pub const fn is_out_of_flow(self) -> bool {
        matches!(self, PositionScheme::Absolute | PositionScheme::Fixed)
    }
}

keywords! {
    /// `float`.
    pub enum Float {
        None = "none",
        Left = "left",
        Right = "right",
        InlineStart = "inline-start",
        InlineEnd = "inline-end",
    }
}

keywords! {
    /// `clear`.
    pub enum Clear {
        None = "none",
        Left = "left",
        Right = "right",
        Both = "both",
        InlineStart = "inline-start",
        InlineEnd = "inline-end",
    }
}

keywords! {
    /// `overflow-x` y `overflow-y`.
    pub enum Overflow {
        Visible = "visible",
        Hidden = "hidden",
        Clip = "clip",
        Scroll = "scroll",
        Auto = "auto",
    }
}

impl super::generic::LegacyKeywords for Overflow {
    const LEGACY: &'static [(&'static str, Overflow)] = &[("overlay", Overflow::Auto)];
}

impl Overflow {
    /// Se puede desplazar, aunque sea solo desde un programa.
    pub const fn is_scrollable(self) -> bool {
        matches!(self, Overflow::Hidden | Overflow::Scroll | Overflow::Auto)
    }
}

keywords! {
    /// `visibility`.
    pub enum Visibility { Visible = "visible", Hidden = "hidden", Collapse = "collapse" }
}

keywords! {
    /// `box-sizing`.
    pub enum BoxSizing { ContentBox = "content-box", BorderBox = "border-box" }
}

keywords! {
    /// `object-fit`.
    pub enum ObjectFit {
        Fill = "fill",
        Contain = "contain",
        Cover = "cover",
        None = "none",
        ScaleDown = "scale-down",
    }
}

keywords! {
    /// `flex-direction`.
    pub enum FlexDirection {
        Row = "row",
        RowReverse = "row-reverse",
        Column = "column",
        ColumnReverse = "column-reverse",
    }
}

impl FlexDirection {
    /// El eje principal es el de los bloques.
    pub const fn is_column(self) -> bool {
        matches!(self, FlexDirection::Column | FlexDirection::ColumnReverse)
    }

    /// Va de atrás adelante.
    pub const fn is_reverse(self) -> bool {
        matches!(self, FlexDirection::RowReverse | FlexDirection::ColumnReverse)
    }
}

keywords! {
    /// `flex-wrap`.
    pub enum FlexWrap { Nowrap = "nowrap", Wrap = "wrap", WrapReverse = "wrap-reverse" }
}

keywords! {
    /// `table-layout`.
    pub enum TableLayout { Auto = "auto", Fixed = "fixed" }
}

keywords! {
    /// `border-collapse`.
    pub enum BorderCollapse { Separate = "separate", Collapse = "collapse" }
}

keywords! {
    /// `caption-side`.
    pub enum CaptionSide { Top = "top", Bottom = "bottom" }
}

keywords! {
    /// `empty-cells`.
    pub enum EmptyCells { Show = "show", Hide = "hide" }
}

keywords! {
    /// `column-fill`.
    pub enum ColumnFill { Balance = "balance", Auto = "auto" }
}

keywords! {
    /// `column-span`.
    pub enum ColumnSpan { None = "none", All = "all" }
}

keywords! {
    /// `break-before` y `break-after`.
    pub enum BreakBetween {
        Auto = "auto",
        Avoid = "avoid",
        AvoidPage = "avoid-page",
        AvoidColumn = "avoid-column",
        Page = "page",
        Column = "column",
        Left = "left",
        Right = "right",
        Recto = "recto",
        Verso = "verso",
    }
}

keywords! {
    /// `break-inside`.
    pub enum BreakInside {
        Auto = "auto",
        Avoid = "avoid",
        AvoidPage = "avoid-page",
        AvoidColumn = "avoid-column",
    }
}

keywords! {
    /// `box-decoration-break`.
    pub enum BoxDecorationBreak { Slice = "slice", Clone = "clone" }
}

keywords! {
    /// `margin-trim`.
    pub enum MarginTrim { None = "none", Block = "block" }
}

keywords! {
    /// `baseline-source`.
    pub enum BaselineSource { Auto = "auto", First = "first", Last = "last" }
}

keywords! {
    /// `isolation`.
    pub enum Isolation { Auto = "auto", Isolate = "isolate" }
}

keywords! {
    /// `backface-visibility`.
    pub enum BackfaceVisibility { Visible = "visible", Hidden = "hidden" }
}

keywords! {
    /// `mix-blend-mode` y `background-blend-mode`.
    pub enum BlendMode {
        Normal = "normal",
        Multiply = "multiply",
        Screen = "screen",
        Overlay = "overlay",
        Darken = "darken",
        Lighten = "lighten",
        ColorDodge = "color-dodge",
        ColorBurn = "color-burn",
        HardLight = "hard-light",
        SoftLight = "soft-light",
        Difference = "difference",
        Exclusion = "exclusion",
        Hue = "hue",
        Saturation = "saturation",
        Color = "color",
        Luminosity = "luminosity",
        PlusLighter = "plus-lighter",
    }
}

keywords! {
    /// `content-visibility`.
    pub enum ContentVisibility { Visible = "visible", Auto = "auto", Hidden = "hidden" }
}

keywords! {
    /// `-webkit-box-orient`.
    pub enum BoxOrient { Horizontal = "horizontal", Vertical = "vertical" }
}

impl super::generic::LegacyKeywords for BoxOrient {
    const LEGACY: &'static [(&'static str, BoxOrient)] =
        &[("inline-axis", BoxOrient::Horizontal), ("block-axis", BoxOrient::Vertical)];
}

keywords! {
    /// `-webkit-box-direction`.
    pub enum BoxDirection { Normal = "normal", Reverse = "reverse" }
}

keywords! {
    /// `-webkit-box-align`.
    pub enum BoxAlign {
        Stretch = "stretch",
        Start = "start",
        End = "end",
        Center = "center",
        Baseline = "baseline",
    }
}

keywords! {
    /// `-webkit-box-pack`.
    pub enum BoxPack { Start = "start", End = "end", Center = "center", Justify = "justify" }
}

keywords! {
    /// `field-sizing`.
    pub enum FieldSizing { Fixed = "fixed", Content = "content" }
}

/// Valor de `contain`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Contain(u8);

impl Contain {
    /// `none`.
    pub const NONE: Contain = Contain(0);
    /// `size`: el contenido no influye en el tamaño.
    pub const SIZE: Contain = Contain(1);
    /// `inline-size`: solo no influye en el ancho.
    pub const INLINE_SIZE: Contain = Contain(2);
    /// `layout`: lo de dentro no afecta a lo de fuera.
    pub const LAYOUT: Contain = Contain(4);
    /// `style`: los contadores no salen.
    pub const STYLE: Contain = Contain(8);
    /// `paint`: nada se pinta fuera.
    pub const PAINT: Contain = Contain(16);

    const WORDS: [(Contain, &'static str); 5] = [
        (Contain::SIZE, "size"),
        (Contain::INLINE_SIZE, "inline-size"),
        (Contain::LAYOUT, "layout"),
        (Contain::STYLE, "style"),
        (Contain::PAINT, "paint"),
    ];
    const CONTENT: Contain = Contain(4 | 8 | 16);
    const STRICT: Contain = Contain(1 | 4 | 8 | 16);

    /// Verdadero si incluye esa contención.
    pub const fn contains(self, other: Contain) -> bool {
        self.0 & other.0 == other.0
    }

    /// Las dos juntas.
    #[must_use]
    pub const fn union(self, other: Contain) -> Contain {
        Contain(self.0 | other.0)
    }
}

/// `contain` como se escribió: `size layout paint style` no se resume en `strict` hasta calcularlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpecifiedContain {
    Strict,
    Content,
    List(Contain),
}

impl Parse for SpecifiedContain {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(SpecifiedContain::List(Contain::NONE));
        }
        if p.keyword("strict") {
            return Some(SpecifiedContain::Strict);
        }
        if p.keyword("content") {
            return Some(SpecifiedContain::Content);
        }
        let mut out = Contain::NONE;
        while let Some((kind, _)) = Contain::WORDS.iter().find(|(kind, word)| !out.contains(*kind) && p.keyword(word)) {
            out = out.union(*kind);
        }
        let both_sizes = out.contains(Contain::SIZE) && out.contains(Contain::INLINE_SIZE);
        (out != Contain::NONE && !both_sizes).then_some(SpecifiedContain::List(out))
    }
}

fn write_contain(w: &mut CssWriter, contain: Contain) {
    if contain == Contain::NONE {
        w.raw("none");
    }
    for (kind, word) in Contain::WORDS {
        if contain.contains(kind) {
            w.word(word);
        }
    }
}

impl ToCss for SpecifiedContain {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedContain::Strict => w.raw("strict"),
            SpecifiedContain::Content => w.raw("content"),
            SpecifiedContain::List(contain) => write_contain(w, *contain),
        }
    }
}

impl ToCss for Contain {
    fn to_css(&self, w: &mut CssWriter) {
        match *self {
            Contain::STRICT => w.raw("strict"),
            Contain::CONTENT => w.raw("content"),
            other => write_contain(w, other),
        }
    }
}

impl ToComputed for SpecifiedContain {
    type Computed = Contain;
    fn to_computed(&self, _: &ComputeContext<'_>) -> Contain {
        match self {
            SpecifiedContain::Strict => Contain::STRICT,
            SpecifiedContain::Content => Contain::CONTENT,
            SpecifiedContain::List(contain) => *contain,
        }
    }
}

plain_animation! { Contain }

/// Valor de `container-type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContainerType {
    /// Se puede preguntar por su ancho.
    pub inline_size: bool,
    /// Y también por su alto.
    pub block_size: bool,
}

impl ContainerType {
    /// `normal`.
    pub const NORMAL: ContainerType = ContainerType { inline_size: false, block_size: false };
}

impl Parse for ContainerType {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("normal") {
            return Some(ContainerType::NORMAL);
        }
        if p.keyword("size") {
            return Some(ContainerType { inline_size: true, block_size: true });
        }
        p.keyword("inline-size").then_some(ContainerType { inline_size: true, block_size: false })
    }
}

impl ToCss for ContainerType {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw(match (self.inline_size, self.block_size) {
            (_, true) => "size",
            (true, false) => "inline-size",
            (false, false) => "normal",
        });
    }
}

plain! { ContainerType }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convertir_en_bloque() {
        let css = |d: Display| d.blockified().to_css_string();
        let inline = |inside| Display::flow(DisplayOutside::Inline, inside);
        assert_eq!(css(Display::INLINE), "block");
        assert_eq!(css(inline(DisplayInside::FlowRoot)), "block");
        assert_eq!(css(inline(DisplayInside::Flex)), "flex");
        assert_eq!(css(Display::Internal(DisplayInternal::TableCell)), "block");
        assert_eq!(css(Display::Contents), "contents");
        assert_eq!(css(Display::None), "none");
        assert_eq!(Display::BLOCK.inlinified().to_css_string(), "inline-block");
    }
}
