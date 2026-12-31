//! Interacción, desplazamiento y pistas para el navegador (CSS UI 4, CSS Scroll Snap 1, CSS Will Change 1…).

use std::sync::Arc;

use super::generic::{AutoOr, NonNegative, Pair};
use super::ident::CustomIdent;
use super::macros::{keywords, plain, plain_animation, staged};
use super::numeric::{Length, Number};
use super::{CssWriter, Image, Parse, Specified, SpecifiedColor, Stage, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::properties::PropertyName;
use crate::syntax::{Parser, Token};

keywords! {
    /// Forma del puntero.
    pub enum CursorKeyword {
        Auto = "auto",
        Default = "default",
        None = "none",
        ContextMenu = "context-menu",
        Help = "help",
        Pointer = "pointer",
        Progress = "progress",
        Wait = "wait",
        Cell = "cell",
        Crosshair = "crosshair",
        Text = "text",
        VerticalText = "vertical-text",
        Alias = "alias",
        Copy = "copy",
        Move = "move",
        NoDrop = "no-drop",
        NotAllowed = "not-allowed",
        Grab = "grab",
        Grabbing = "grabbing",
        AllScroll = "all-scroll",
        ColResize = "col-resize",
        RowResize = "row-resize",
        NResize = "n-resize",
        EResize = "e-resize",
        SResize = "s-resize",
        WResize = "w-resize",
        NeResize = "ne-resize",
        NwResize = "nw-resize",
        SeResize = "se-resize",
        SwResize = "sw-resize",
        EwResize = "ew-resize",
        NsResize = "ns-resize",
        NeswResize = "nesw-resize",
        NwseResize = "nwse-resize",
        ZoomIn = "zoom-in",
        ZoomOut = "zoom-out",
    }
}

impl super::generic::LegacyKeywords for CursorKeyword {
    const LEGACY: &'static [(&'static str, CursorKeyword)] = &[
        ("-webkit-grab", CursorKeyword::Grab),
        ("-webkit-grabbing", CursorKeyword::Grabbing),
        ("-webkit-zoom-in", CursorKeyword::ZoomIn),
        ("-webkit-zoom-out", CursorKeyword::ZoomOut),
    ];
}

staged! {
    /// Imagen que se usa como puntero.
    pub struct CursorImage<S> {
        /// Imagen.
        pub image: Image<S>,
        /// Punto que señala, desde su esquina.
        pub hotspot: Option<[S::Number; 2]>,
    }
}

impl<S: Stage> ToCss for CursorImage<S>
where
    Image<S>: ToCss,
{
    fn to_css(&self, w: &mut CssWriter) {
        self.image.to_css(w);
        for number in self.hotspot.iter().flatten() {
            w.part(number);
        }
    }
}

/// Valor de `cursor`: imágenes por orden de preferencia y una palabra por si ninguna se puede usar.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor<I = CursorImage, K = CursorKeyword> {
    /// Imágenes.
    pub images: Vec<I>,
    /// Alternativa.
    pub keyword: K,
}

/// `cursor` como se escribió.
pub(crate) type SpecifiedCursor = Cursor<CursorImage<Specified>, super::generic::Legacy<CursorKeyword>>;

impl Cursor {
    /// `auto`.
    pub fn auto() -> Cursor {
        Cursor { images: Vec::new(), keyword: CursorKeyword::Auto }
    }
}

impl Parse for SpecifiedCursor {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut images = Vec::new();
        while matches!(p.peek(), Some(Token::Url(_) | Token::Function(_))) {
            let image = Image::parse(p, cx).filter(|i| matches!(i, Image::Url(_) | Image::Set(_)))?;
            // El punto es un píxel entero.
            let coordinate = |p: &mut Parser<'_>| {
                let number = Number::parse(p, cx)?;
                Some(number.to_absolute().map_or(number, |number| Number::literal(number.trunc())))
            };
            let hotspot = p.attempt(|p| Some([coordinate(p)?, coordinate(p)?]));
            images.push(CursorImage { image, hotspot });
            p.comma().then_some(())?;
        }
        Some(Cursor { images, keyword: super::generic::Legacy::parse(p, cx)? })
    }
}

impl<I: ToCss, K: ToCss> ToCss for Cursor<I, K> {
    fn to_css(&self, w: &mut CssWriter) {
        for image in &self.images {
            image.to_css(w);
            w.raw(", ");
        }
        self.keyword.to_css(w);
    }
}

impl ToComputed for SpecifiedCursor {
    type Computed = Cursor;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Cursor {
        Cursor { images: self.images.to_computed(cx), keyword: self.keyword.get() }
    }
}

plain_animation! { Cursor }

keywords! {
    /// `pointer-events`.
    pub enum PointerEvents {
        Auto = "auto",
        None = "none",
        VisiblePainted = "visiblepainted",
        VisibleFill = "visiblefill",
        VisibleStroke = "visiblestroke",
        Visible = "visible",
        Painted = "painted",
        Fill = "fill",
        Stroke = "stroke",
        All = "all",
        BoundingBox = "bounding-box",
    }
}

keywords! {
    /// `user-select`.
    pub enum UserSelect { Auto = "auto", None = "none", Text = "text", All = "all" }
}

keywords! {
    /// `-webkit-user-drag`.
    pub enum UserDrag { Auto = "auto", None = "none", Element = "element" }
}

keywords! {
    /// `-webkit-user-modify`.
    pub enum UserModify {
        ReadOnly = "read-only",
        ReadWrite = "read-write",
        ReadWritePlaintextOnly = "read-write-plaintext-only",
    }
}

keywords! {
    /// `resize`.
    pub enum Resize {
        None = "none",
        Both = "both",
        Horizontal = "horizontal",
        Vertical = "vertical",
        Block = "block",
        Inline = "inline",
    }
}

/// `auto` viene de cuando solo existía para `<textarea>`.
impl super::generic::LegacyKeywords for Resize {
    const LEGACY: &'static [(&'static str, Resize)] = &[("auto", Resize::Both)];
}

keywords! {
    /// `appearance`.
    pub enum Appearance {
        None = "none",
        Auto = "auto",
        Button = "button",
        Checkbox = "checkbox",
        Listbox = "listbox",
        Menulist = "menulist",
        MenulistButton = "menulist-button",
        Meter = "meter",
        ProgressBar = "progress-bar",
        Radio = "radio",
        Searchfield = "searchfield",
        Textarea = "textarea",
        Textfield = "textfield",
        SliderVertical = "slider-vertical",
    }
}

keywords! {
    /// `print-color-adjust`.
    pub enum PrintColorAdjust { Economy = "economy", Exact = "exact" }
}

keywords! {
    /// `forced-color-adjust`.
    pub enum ForcedColorAdjust { Auto = "auto", None = "none", PreserveParentColor = "preserve-parent-color" }
}

keywords! {
    /// `image-rendering`.
    pub enum ImageRendering {
        Auto = "auto",
        CrispEdges = "crisp-edges",
        Pixelated = "pixelated",
        OptimizeContrast = "-webkit-optimize-contrast",
    }
}

keywords! {
    /// `image-orientation`.
    pub enum ImageOrientation { FromImage = "from-image", None = "none" }
}

keywords! {
    /// `caret-shape`.
    pub enum CaretShape { Auto = "auto", Bar = "bar", Block = "block", Underscore = "underscore" }
}

keywords! {
    /// `caret-animation`.
    pub enum CaretAnimation { Auto = "auto", Manual = "manual" }
}

keywords! {
    /// `speak`.
    pub enum Speak {
        Normal = "normal",
        None = "none",
        SpellOut = "spell-out",
        Digits = "digits",
        LiteralPunctuation = "literal-punctuation",
        NoPunctuation = "no-punctuation",
    }
}

keywords! {
    /// `interpolate-size`: si se puede animar entre un número y una palabra como `auto`.
    pub enum InterpolateSize { NumericOnly = "numeric-only", AllowKeywords = "allow-keywords" }
}

keywords! {
    /// `interactivity`.
    pub enum Interactivity { Auto = "auto", Inert = "inert" }
}

keywords! {
    /// `scroll-behavior`.
    pub enum ScrollBehavior { Auto = "auto", Smooth = "smooth" }
}

keywords! {
    /// `overscroll-behavior-x` y `overscroll-behavior-y`.
    pub enum OverscrollBehavior { Auto = "auto", Contain = "contain", None = "none", Chain = "chain" }
}

keywords! {
    /// `overflow-anchor`.
    pub enum OverflowAnchor { Auto = "auto", None = "none", Visible = "visible" }
}

keywords! {
    /// `scrollbar-width`.
    pub enum ScrollbarWidth { Auto = "auto", Thin = "thin", None = "none" }
}

keywords! {
    /// `scroll-snap-stop`.
    pub enum ScrollSnapStop { Normal = "normal", Always = "always" }
}

keywords! {
    /// Eje de `scroll-snap-type`.
    pub enum SnapAxis { X = "x", Y = "y", Block = "block", Inline = "inline", Both = "both" }
}

/// Valor de `scroll-snap-type` cuando no es `none`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollSnapType {
    /// Eje que se engancha.
    pub axis: SnapAxis,
    /// Obligatorio: nunca se queda entre dos puntos.
    pub mandatory: bool,
}

impl Parse for ScrollSnapType {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let axis = SnapAxis::parse(p, cx)?;
        let mandatory = p.keyword("mandatory");
        if !mandatory {
            p.keyword("proximity");
        }
        Some(ScrollSnapType { axis, mandatory })
    }
}

impl ToCss for ScrollSnapType {
    fn to_css(&self, w: &mut CssWriter) {
        self.axis.to_css(w);
        if self.mandatory {
            w.word("mandatory");
        }
    }
}

plain! { ScrollSnapType }

keywords! {
    /// Punto de una caja que se engancha.
    pub enum SnapAlign { None = "none", Start = "start", End = "end", Center = "center" }
}

/// Valor de `scroll-snap-align`: eje de bloque y eje en línea.
pub type ScrollSnapAlign = Pair<SnapAlign>;

/// Valor de `scrollbar-gutter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScrollbarGutter {
    /// El sitio de la barra se reserva aunque no haga falta.
    pub stable: bool,
    /// También en el lado opuesto.
    pub both_edges: bool,
}

impl ScrollbarGutter {
    /// `auto`.
    pub const AUTO: ScrollbarGutter = ScrollbarGutter { stable: false, both_edges: false };
}

impl Parse for ScrollbarGutter {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("auto") {
            return Some(ScrollbarGutter::AUTO);
        }
        let mut both_edges = p.keyword("both-edges");
        p.keyword("stable").then_some(())?;
        if !both_edges {
            both_edges = p.keyword("both-edges");
        }
        Some(ScrollbarGutter { stable: true, both_edges })
    }
}

impl ToCss for ScrollbarGutter {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw(match (self.stable, self.both_edges) {
            (false, _) => "auto",
            (true, false) => "stable",
            (true, true) => "stable both-edges",
        });
    }
}

plain! { ScrollbarGutter }

staged! {
    /// Colores de la barra de desplazamiento.
    pub struct ScrollbarColors<S> {
        /// Pulgar.
        pub thumb: S::Color,
        /// Carril.
        pub track: S::Color,
    }
}

impl Parse for ScrollbarColors<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        Some(ScrollbarColors { thumb: SpecifiedColor::parse(p, cx)?, track: SpecifiedColor::parse(p, cx)? })
    }
}

impl<S: Stage> ToCss for ScrollbarColors<S> {
    fn to_css(&self, w: &mut CssWriter) {
        self.thumb.to_css(w);
        w.part(&self.track);
    }
}

/// Valor de `touch-action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchAction(u8);

impl TouchAction {
    /// `none`: la página se encarga de todo.
    pub const NONE: TouchAction = TouchAction(0);
    /// `auto`: el navegador se encarga de todo.
    pub const AUTO: TouchAction = TouchAction(0b11_1111);

    const WORDS: [(&'static str, u8); 7] = [
        ("pan-x", 0b00_0011),
        ("pan-left", 0b00_0001),
        ("pan-right", 0b00_0010),
        ("pan-y", 0b00_1100),
        ("pan-up", 0b00_0100),
        ("pan-down", 0b00_1000),
        ("pinch-zoom", 0b01_0000),
    ];
    /// Todo menos ampliar con dos toques.
    const MANIPULATION: u8 = 0b01_1111;

    /// El navegador puede desplazar en horizontal.
    pub const fn pan_x(self) -> bool {
        self.0 & 0b11 != 0
    }

    /// El navegador puede desplazar en vertical.
    pub const fn pan_y(self) -> bool {
        self.0 & 0b1100 != 0
    }

    /// El navegador puede ampliar con dos dedos.
    pub const fn pinch_zoom(self) -> bool {
        self.0 & 0b1_0000 != 0
    }
}

/// `touch-action` como se escribió.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpecifiedTouchAction {
    Manipulation,
    Actions(TouchAction),
}

impl Parse for SpecifiedTouchAction {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("auto") {
            return Some(SpecifiedTouchAction::Actions(TouchAction::AUTO));
        }
        if p.keyword("none") {
            return Some(SpecifiedTouchAction::Actions(TouchAction::NONE));
        }
        if p.keyword("manipulation") {
            return Some(SpecifiedTouchAction::Manipulation);
        }
        let mut bits = 0;
        // `pan-x pan-left` no vale: cada eje se nombra una vez.
        let axis = |b: u8| {
            if b & 0b11 != 0 {
                0b11
            } else if b & 0b1100 != 0 {
                0b1100
            } else {
                b
            }
        };
        while let Some((_, found)) = TouchAction::WORDS.iter().find(|(word, b)| bits & axis(*b) == 0 && p.keyword(word))
        {
            bits |= found;
        }
        (bits != 0).then_some(SpecifiedTouchAction::Actions(TouchAction(bits)))
    }
}

impl ToCss for SpecifiedTouchAction {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedTouchAction::Manipulation => w.raw("manipulation"),
            SpecifiedTouchAction::Actions(actions) => write_actions(w, *actions),
        }
    }
}

fn write_actions(w: &mut CssWriter, actions: TouchAction) {
    match actions {
        TouchAction::AUTO => return w.raw("auto"),
        TouchAction::NONE => return w.raw("none"),
        _ => {}
    }
    let mut left = actions.0;
    for (word, bits) in TouchAction::WORDS {
        if left & bits == bits {
            w.word(word);
            left &= !bits;
        }
    }
}

impl ToCss for TouchAction {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0 == TouchAction::MANIPULATION { w.raw("manipulation") } else { write_actions(w, *self) }
    }
}

impl ToComputed for SpecifiedTouchAction {
    type Computed = TouchAction;
    fn to_computed(&self, _: &ComputeContext<'_>) -> TouchAction {
        match self {
            SpecifiedTouchAction::Manipulation => TouchAction(TouchAction::MANIPULATION),
            SpecifiedTouchAction::Actions(actions) => *actions,
        }
    }
}

plain_animation! { TouchAction }

/// Valor de `color-scheme`; sin nombres es `normal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorScheme {
    names: Arc<[CustomIdent]>,
    only: bool,
}

impl ColorScheme {
    pub(crate) fn normal() -> ColorScheme {
        ColorScheme { names: Arc::new([]), only: false }
    }

    /// Si el elemento se ve oscuro, sabiendo lo que prefiere el usuario.
    pub fn is_dark(&self, prefers_dark: bool) -> bool {
        let has = |name: &str| self.names.iter().any(|n| *n.0 == *name);
        has("dark") && (prefers_dark || !has("light"))
    }
}

impl Parse for ColorScheme {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("normal") {
            return Some(ColorScheme::normal());
        }
        let mut only = p.keyword("only");
        let name = |p: &mut Parser<'_>| CustomIdent::parse_except(p, &["only", "normal"]);
        let names = p.sequence(|p| name(p).map(|name| name.or_keyword(&["light", "dark"])))?;
        if !only {
            only = p.keyword("only");
        }
        Some(ColorScheme { names: names.into(), only })
    }
}

impl ToCss for ColorScheme {
    fn to_css(&self, w: &mut CssWriter) {
        if self.names.is_empty() {
            return w.raw("normal");
        }
        w.list(self.names.iter(), " ");
        if self.only {
            w.word("only");
        }
    }
}

plain! { ColorScheme }

/// Valor de `will-change`; vacío es `auto`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WillChange(Arc<[CustomIdent]>);

impl WillChange {
    pub(crate) fn auto() -> WillChange {
        WillChange(Arc::new([]))
    }

    /// Verdadero si anuncia que esa propiedad va a cambiar, la llame como la llame: `-webkit-transform` es `transform`.
    pub fn contains(&self, property: &str) -> bool {
        // Casi nadie anuncia nada.
        if self.0.is_empty() {
            return false;
        }
        let known = PropertyName::from_name(property);
        self.0.iter().any(|name| {
            name.0.eq_ignore_ascii_case(property) || (known.is_some() && PropertyName::from_name(&name.0) == known)
        })
    }

    /// Los nombres anunciados.
    pub fn names(&self) -> &[CustomIdent] {
        &self.0
    }
}

impl Parse for WillChange {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("auto") {
            return Some(WillChange::auto());
        }
        let name = |p: &mut Parser<'_>| CustomIdent::parse_except(p, &["will-change", "none", "all", "auto"]);
        let names = p.comma_list(|p| name(p).map(|name| name.or_keyword(&["scroll-position", "contents"])))?;
        Some(WillChange(names.into()))
    }
}

impl ToCss for WillChange {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0.is_empty() { w.raw("auto") } else { w.list(self.0.iter(), ", ") }
    }
}

plain! { WillChange }

/// Valor de `container-name`; vacío es `none`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerNames(pub Arc<[CustomIdent]>);

impl ContainerNames {
    /// `none`.
    pub fn none() -> ContainerNames {
        ContainerNames(Arc::new([]))
    }
}

impl Parse for ContainerNames {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(ContainerNames::none());
        }
        p.sequence(|p| CustomIdent::parse_except(p, &["none", "and", "or", "not"]))
            .map(|names| ContainerNames(names.into()))
    }
}

impl ToCss for ContainerNames {
    fn to_css(&self, w: &mut CssWriter) {
        if self.0.is_empty() { w.raw("none") } else { w.list(self.0.iter(), " ") }
    }
}

plain! { ContainerNames }

staged! {
    /// Rectángulo de `clip`, medido desde la esquina superior izquierda.
    pub struct ClipRect<S> {
        /// Arriba, derecha, abajo e izquierda.
        pub sides: [AutoOr<S::Length>; 4],
    }
}

impl Parse for ClipRect<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut args = p.function_named("rect")?;
        let side = |p: &mut Parser<'_>| AutoOr::<Length>::parse(p, cx);
        let first = side(&mut args)?;
        // Con comas o sin ellas, pero no a medias.
        let commas = args.comma();
        let mut next = |last: bool| {
            let value = side(&mut args)?;
            (last || args.comma() == commas).then_some(value)
        };
        let sides = [first, next(false)?, next(false)?, next(true)?];
        args.finish()?;
        Some(ClipRect { sides })
    }
}

impl<S: Stage> ToCss for ClipRect<S> {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw("rect(");
        w.list(&self.sides, ", ");
        w.char(')');
    }
}

/// `zoom` como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedZoom(AutoOr<super::numeric::NumberOrPercentage>);

impl Parse for SpecifiedZoom {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("normal") {
            return Some(SpecifiedZoom(AutoOr::Auto));
        }
        NonNegative::parse(p, cx).map(|v| SpecifiedZoom(AutoOr::Value(v.0)))
    }
}

impl ToCss for SpecifiedZoom {
    fn to_css(&self, w: &mut CssWriter) {
        match &self.0 {
            AutoOr::Auto => w.raw("normal"),
            AutoOr::Value(value) => value.to_css(w),
        }
    }
}

impl ToComputed for SpecifiedZoom {
    type Computed = f32;
    /// Cero no tiene sentido y cuenta como uno.
    fn to_computed(&self, cx: &ComputeContext<'_>) -> f32 {
        let zoom = self.0.value().map_or(1.0, |v| v.to_computed(cx));
        if zoom > 0.0 { zoom } else { 1.0 }
    }
}
