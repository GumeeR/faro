//! Cajas ancladas a otra (CSS Anchor Positioning 1): cómo se nombra un ancla, cómo se le pide una medida y qué se hace si no cabe.

use std::sync::Arc;

use super::calc::Node;
use super::macros::{keywords, plain, plain_animation};
use super::numeric::{Calc, LengthPercentage, Numeric, Percentage, Range, Ranged};
use super::units::Unit;
use super::{Animate, Blend, CssWriter, Layers, LengthOrPercentage, Magnify, NoneOrList, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::properties::{Axes, LonghandId};
use crate::syntax::Parser;

/// Nombre que empieza por dos guiones. Distingue mayúsculas.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DashedIdent(pub Arc<str>);

impl Parse for DashedIdent {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        p.attempt(|p| p.ident().filter(|name| name.starts_with("--")).map(|name| DashedIdent(name.into())))
    }
}

impl ToCss for DashedIdent {
    fn to_css(&self, w: &mut CssWriter) {
        w.ident(&self.0);
    }
}

/// Valor de `anchor-name`: con qué nombres se la puede encontrar.
pub type AnchorNames = NoneOrList<DashedIdent, true>;

/// Valor de `anchor-scope`: qué nombres no se ven desde fuera del elemento, ni desde dentro los de fuera.
#[derive(Debug, Clone, PartialEq)]
pub enum AnchorScope {
    /// Ninguno.
    None,
    /// Todos.
    All,
    /// Estos.
    Names(Layers<DashedIdent>),
}

impl AnchorScope {
    /// Verdadero si ese nombre se queda dentro.
    pub fn holds(&self, name: &DashedIdent) -> bool {
        match self {
            AnchorScope::None => false,
            AnchorScope::All => true,
            AnchorScope::Names(names) => names.contains(name),
        }
    }
}

impl Parse for AnchorScope {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(AnchorScope::None);
        }
        if p.keyword("all") {
            return Some(AnchorScope::All);
        }
        Layers::parse(p, cx).map(AnchorScope::Names)
    }
}

impl ToCss for AnchorScope {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            AnchorScope::None => w.raw("none"),
            AnchorScope::All => w.raw("all"),
            AnchorScope::Names(names) => names.to_css(w),
        }
    }
}

/// Valor de `position-anchor`: el ancla de la que se habla cuando no se dice cuál.
#[derive(Debug, Clone, PartialEq)]
pub enum PositionAnchor {
    /// La implícita, pero solo si hay `position-area`.
    Normal,
    /// La implícita: la de un `popover` es el botón que lo abrió, y la de un pseudoelemento, su elemento.
    Auto,
    /// Ninguna.
    None,
    /// La que se llama así.
    Name(DashedIdent),
}

impl Parse for PositionAnchor {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        for (word, value) in
            [("normal", PositionAnchor::Normal), ("auto", PositionAnchor::Auto), ("none", PositionAnchor::None)]
        {
            if p.keyword(word) {
                return Some(value);
            }
        }
        DashedIdent::parse(p, cx).map(PositionAnchor::Name)
    }
}

impl ToCss for PositionAnchor {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            PositionAnchor::Normal => w.raw("normal"),
            PositionAnchor::Auto => w.raw("auto"),
            PositionAnchor::None => w.raw("none"),
            PositionAnchor::Name(name) => name.to_css(w),
        }
    }
}

keywords! {
    /// Valor de `position-try-order`: cuál de las alternativas se prueba antes.
    pub enum PositionTryOrder {
        Normal = "normal",
        MostWidth = "most-width",
        MostHeight = "most-height",
        MostBlockSize = "most-block-size",
        MostInlineSize = "most-inline-size",
    }
}

/// Valor de `position-visibility`: cuándo no se enseña una caja anclada. Sin nada marcado, se enseña siempre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PositionVisibility {
    /// Solo mientras se vea su ancla.
    pub anchor_visible: bool,
    /// Solo si cabe.
    pub no_overflow: bool,
}

impl PositionVisibility {
    /// El inicial: no se queda sola cuando su ancla se va de la vista.
    pub const INITIAL: PositionVisibility = PositionVisibility { anchor_visible: true, no_overflow: false };
}

impl Parse for PositionVisibility {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let mut value = PositionVisibility { anchor_visible: false, no_overflow: false };
        if p.keyword("always") {
            return Some(value);
        }
        loop {
            if !value.anchor_visible && (p.keyword("anchors-visible") || p.keyword("anchor-visible")) {
                value.anchor_visible = true;
            } else if !value.no_overflow && p.keyword("no-overflow") {
                value.no_overflow = true;
            } else {
                return (value.anchor_visible || value.no_overflow).then_some(value);
            }
        }
    }
}

impl ToCss for PositionVisibility {
    fn to_css(&self, w: &mut CssWriter) {
        match (self.anchor_visible, self.no_overflow) {
            (false, false) => w.raw("always"),
            (true, false) => w.raw("anchor-visible"),
            (false, true) => w.raw("no-overflow"),
            (true, true) => w.raw("anchor-visible no-overflow"),
        }
    }
}

/// De qué eje habla una palabra de `position-area`, y cómo lo llama.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaAxis {
    /// `left`, `right`.
    Left,
    /// `x-start`: el horizontal, en el sentido de la escritura de su bloque contenedor.
    X,
    /// `self-x-start`: en el sentido de la suya.
    SelfX,
    /// `top`, `bottom`.
    Top,
    /// `y-start`.
    Y,
    /// `self-y-start`.
    SelfY,
    /// `block-start`.
    Block,
    /// `inline-start`.
    Inline,
    /// `self-block-start`.
    SelfBlock,
    /// `self-inline-start`.
    SelfInline,
    /// `start`: el que no diga la otra palabra.
    Either,
    /// `self-start`.
    SelfEither,
    /// `center` y `span-all`, que valen con cualquiera.
    Any,
}

/// Qué casillas de las tres de un eje.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaSpan {
    /// La de antes del ancla.
    Start,
    /// La del ancla.
    Center,
    /// La de después.
    End,
    /// Las dos primeras.
    SpanStart,
    /// Las dos últimas.
    SpanEnd,
    /// Las tres.
    All,
}

impl AreaSpan {
    /// Lo mismo visto desde el otro lado.
    #[must_use]
    pub fn flipped(self) -> AreaSpan {
        match self {
            AreaSpan::Start => AreaSpan::End,
            AreaSpan::End => AreaSpan::Start,
            AreaSpan::SpanStart => AreaSpan::SpanEnd,
            AreaSpan::SpanEnd => AreaSpan::SpanStart,
            AreaSpan::Center | AreaSpan::All => self,
        }
    }
}

/// Una de las dos palabras de `position-area`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaWord {
    /// De qué eje habla.
    pub axis: AreaAxis,
    /// Qué casillas coge de él.
    pub span: AreaSpan,
}

/// A qué pareja de ejes pertenece una palabra: solo se juntan las de la misma.
#[derive(Clone, Copy, PartialEq)]
enum AreaFamily {
    Physical,
    Logical,
    SelfLogical,
    Either,
    SelfEither,
    Any,
}

impl AreaWord {
    /// Cómo se llaman los ejes que se escriben con `start` y `end`.
    const PREFIXES: [(AreaAxis, &'static str); 10] = [
        (AreaAxis::X, "x-"),
        (AreaAxis::SelfX, "self-x-"),
        (AreaAxis::Y, "y-"),
        (AreaAxis::SelfY, "self-y-"),
        (AreaAxis::Block, "block-"),
        (AreaAxis::Inline, "inline-"),
        (AreaAxis::SelfBlock, "self-block-"),
        (AreaAxis::SelfInline, "self-inline-"),
        (AreaAxis::Either, ""),
        (AreaAxis::SelfEither, "self-"),
    ];

    const ALL: AreaWord = AreaWord { axis: AreaAxis::Any, span: AreaSpan::All };

    fn parse(p: &mut Parser<'_>) -> Option<AreaWord> {
        p.attempt(|p| {
            let word = p.ident()?.to_ascii_lowercase();
            let any = |span| Some(AreaWord { axis: AreaAxis::Any, span });
            match &*word {
                "center" => return any(AreaSpan::Center),
                "span-all" => return any(AreaSpan::All),
                _ => {}
            }
            let (spans, word) = word.strip_prefix("span-").map_or((false, &*word), |rest| (true, rest));
            let (axis, is_start) = match word {
                "left" => (AreaAxis::Left, true),
                "right" => (AreaAxis::Left, false),
                "top" => (AreaAxis::Top, true),
                "bottom" => (AreaAxis::Top, false),
                _ => {
                    let (axis, is_start) = if let Some(axis) = word.strip_suffix("start") {
                        (axis, true)
                    } else {
                        (word.strip_suffix("end")?, false)
                    };
                    (AreaWord::PREFIXES.iter().find(|(_, prefix)| *prefix == axis)?.0, is_start)
                }
            };
            let span = match (spans, is_start) {
                (false, true) => AreaSpan::Start,
                (false, false) => AreaSpan::End,
                (true, true) => AreaSpan::SpanStart,
                (true, false) => AreaSpan::SpanEnd,
            };
            Some(AreaWord { axis, span })
        })
    }

    fn family(self) -> AreaFamily {
        match self.axis {
            AreaAxis::Left | AreaAxis::X | AreaAxis::SelfX | AreaAxis::Top | AreaAxis::Y | AreaAxis::SelfY => {
                AreaFamily::Physical
            }
            AreaAxis::Block | AreaAxis::Inline => AreaFamily::Logical,
            AreaAxis::SelfBlock | AreaAxis::SelfInline => AreaFamily::SelfLogical,
            AreaAxis::Either => AreaFamily::Either,
            AreaAxis::SelfEither => AreaFamily::SelfEither,
            AreaAxis::Any => AreaFamily::Any,
        }
    }

    /// El orden en el que se escriben: primero la horizontal o la del eje de los bloques. `None` si puede ser cualquiera de las dos.
    fn place(self) -> Option<usize> {
        match self.axis {
            AreaAxis::Left | AreaAxis::X | AreaAxis::SelfX | AreaAxis::Block | AreaAxis::SelfBlock => Some(0),
            AreaAxis::Top | AreaAxis::Y | AreaAxis::SelfY | AreaAxis::Inline | AreaAxis::SelfInline => Some(1),
            AreaAxis::Either | AreaAxis::SelfEither | AreaAxis::Any => None,
        }
    }

    /// La misma casilla sin decir el eje, si el que dice es uno de los de la escritura.
    fn without_axis(self) -> AreaWord {
        let axis = match self.axis {
            AreaAxis::Block | AreaAxis::Inline => AreaAxis::Either,
            AreaAxis::SelfBlock | AreaAxis::SelfInline => AreaAxis::SelfEither,
            other => other,
        };
        AreaWord { axis, ..self }
    }
}

impl ToCss for AreaWord {
    fn to_css(&self, w: &mut CssWriter) {
        let is_start = match self.span {
            AreaSpan::Center => return w.raw("center"),
            AreaSpan::All => return w.raw("span-all"),
            AreaSpan::SpanStart | AreaSpan::SpanEnd => {
                w.raw("span-");
                self.span == AreaSpan::SpanStart
            }
            AreaSpan::Start | AreaSpan::End => self.span == AreaSpan::Start,
        };
        w.raw(match (self.axis, is_start) {
            (AreaAxis::Left, true) => return w.raw("left"),
            (AreaAxis::Left, false) => return w.raw("right"),
            (AreaAxis::Top, true) => return w.raw("top"),
            (AreaAxis::Top, false) => return w.raw("bottom"),
            (axis, _) => AreaWord::PREFIXES.iter().find(|(own, _)| *own == axis).map_or("", |(_, prefix)| prefix),
        });
        w.raw(if is_start { "start" } else { "end" });
    }
}

/// Valor de `position-area`: en qué casillas de la cuadrícula de tres por tres que hace el ancla con el bloque contenedor.
///
/// Las dos palabras van en orden: la horizontal y la vertical, o la de los bloques y la de las líneas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PositionArea {
    /// La primera palabra.
    pub first: AreaWord,
    /// La segunda.
    pub second: AreaWord,
}

/// Un eje de la pantalla y si en él se empieza por el final: de derecha a izquierda o de abajo arriba.
type Direction = (bool, bool);

impl PositionArea {
    /// De qué eje de la pantalla habla cada palabra y en qué sentido. El primer dato es si es el horizontal.
    fn directions(self, container: Axes, own: Axes) -> [Direction; 2] {
        let block = |axes: Axes| (axes.vertical, axes.vertical && axes.block_flipped);
        let inline = |axes: Axes| (!axes.vertical, axes.inline_flipped);
        let along = |axes: Axes, horizontal: bool| if axes.vertical == horizontal { block(axes) } else { inline(axes) };
        let named = |word: AreaWord, is_first: bool| {
            Some(match word.axis {
                AreaAxis::Left => (true, false),
                AreaAxis::Top => (false, false),
                AreaAxis::X => along(container, true),
                AreaAxis::SelfX => along(own, true),
                AreaAxis::Y => along(container, false),
                AreaAxis::SelfY => along(own, false),
                AreaAxis::Block => block(container),
                AreaAxis::SelfBlock => block(own),
                AreaAxis::Inline => inline(container),
                AreaAxis::SelfInline => inline(own),
                AreaAxis::Either if is_first => block(container),
                AreaAxis::SelfEither if is_first => block(own),
                AreaAxis::Either => inline(container),
                AreaAxis::SelfEither => inline(own),
                AreaAxis::Any => return None,
            })
        };
        // La que vale para cualquiera se queda con el que deja la otra, y las casillas que dice son las mismas en los dos sentidos.
        match (named(self.first, true), named(self.second, false)) {
            (Some(first), Some(second)) => [first, second],
            (Some(first), None) => [first, (!first.0, false)],
            (None, Some(second)) => [(!second.0, false), second],
            // Entonces la primera va por el eje de los bloques.
            (None, None) => [(container.vertical, false), (!container.vertical, false)],
        }
    }

    /// Las casillas de izquierda a derecha y las de arriba abajo. `container` son los ejes de su bloque contenedor y `own`, los suyos.
    pub fn physical(self, container: Axes, own: Axes) -> [AreaSpan; 2] {
        let mut out = [AreaSpan::All; 2];
        for (word, (horizontal, flipped)) in [self.first, self.second].into_iter().zip(self.directions(container, own))
        {
            out[usize::from(!horizontal)] = if flipped { word.span.flipped() } else { word.span };
        }
        out
    }

    /// La misma después de una vuelta: `turn` dice adónde va cada lado, y `swaps`, si los dos ejes se cambian.
    pub(crate) fn turned(self, container: Axes, own: Axes, turn: [usize; 4], swaps: bool) -> PositionArea {
        let directions = self.directions(container, own);
        if swaps {
            let (block, inline) = container.starts();
            let is_crossed = [block, inline].contains(&0) != [block, inline].contains(&3);
            let crossed = |word: AreaWord| {
                let axis = match word.axis {
                    AreaAxis::Left => AreaAxis::Top,
                    AreaAxis::Top => AreaAxis::Left,
                    AreaAxis::X => AreaAxis::Y,
                    AreaAxis::Y => AreaAxis::X,
                    AreaAxis::SelfX => AreaAxis::SelfY,
                    AreaAxis::SelfY => AreaAxis::SelfX,
                    AreaAxis::Block => AreaAxis::Inline,
                    AreaAxis::Inline => AreaAxis::Block,
                    AreaAxis::SelfBlock => AreaAxis::SelfInline,
                    AreaAxis::SelfInline => AreaAxis::SelfBlock,
                    other => other,
                };
                // Las que no hablan de bloques ni de líneas se cambian como `left` y `top`: el principio de uno puede caer en el final del otro.
                let lands_far = is_crossed
                    && matches!(
                        word.axis,
                        AreaAxis::Left | AreaAxis::Top | AreaAxis::X | AreaAxis::Y | AreaAxis::SelfX | AreaAxis::SelfY
                    );
                AreaWord { axis, span: if lands_far { word.span.flipped() } else { word.span } }
            };
            return PositionArea { first: crossed(self.second), second: crossed(self.first) };
        }
        let flipped = |word: AreaWord, (horizontal, _): Direction| {
            let side = if horizontal { 3 } else { 0 };
            AreaWord { span: if turn[side] == side { word.span } else { word.span.flipped() }, ..word }
        };
        PositionArea { first: flipped(self.first, directions[0]), second: flipped(self.second, directions[1]) }
    }
}

impl Parse for PositionArea {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let first = AreaWord::parse(p)?;
        let Some(second) = AreaWord::parse(p) else {
            // Una que no dice su eje vale para los dos.
            return Some(match first.place() {
                None => PositionArea { first, second: first },
                Some(0) => PositionArea { first, second: AreaWord::ALL },
                Some(_) => PositionArea { first: AreaWord::ALL, second: first },
            });
        };
        let (a, b) = (first.family(), second.family());
        let same_axis = first.place().is_some() && first.place() == second.place();
        if same_axis || (a != b && a != AreaFamily::Any && b != AreaFamily::Any) {
            return None;
        }
        let is_swapped = first.place() == Some(1) || second.place() == Some(0);
        Some(if is_swapped { PositionArea { first: second, second: first } } else { PositionArea { first, second } })
    }
}

impl ToCss for PositionArea {
    fn to_css(&self, w: &mut CssWriter) {
        let (first, second) = (self.first, self.second);
        if first == second || (second == AreaWord::ALL && first.place().is_some()) {
            return first.to_css(w);
        }
        if first == AreaWord::ALL && second.place().is_some() {
            return second.to_css(w);
        }
        first.to_css(w);
        w.char(' ');
        second.to_css(w);
    }
}

impl ToComputed for PositionArea {
    type Computed = PositionArea;
    /// Con las dos palabras, sobra decir los ejes de la escritura: el orden ya lo dice. Con una, es al revés.
    fn to_computed(&self, _: &ComputeContext<'_>) -> PositionArea {
        let named = |word: AreaWord, [plain, own]: [AreaAxis; 2]| match word.axis {
            AreaAxis::Either => AreaWord { axis: plain, ..word },
            AreaAxis::SelfEither => AreaWord { axis: own, ..word },
            _ => word,
        };
        if self.first == AreaWord::ALL {
            let second = named(self.second, [AreaAxis::Inline, AreaAxis::SelfInline]);
            PositionArea { first: self.first, second }
        } else if self.second == AreaWord::ALL {
            let first = named(self.first, [AreaAxis::Block, AreaAxis::SelfBlock]);
            PositionArea { first, second: self.second }
        } else {
            PositionArea { first: self.first.without_axis(), second: self.second.without_axis() }
        }
    }
}

plain_animation! { PositionArea }

keywords! {
    /// Una manera de darle la vuelta a una caja anclada.
    pub enum TryTactic {
        FlipBlock = "flip-block",
        FlipInline = "flip-inline",
        FlipStart = "flip-start",
        FlipX = "flip-x",
        FlipY = "flip-y",
    }
}

/// Una alternativa de `position-try-fallbacks`.
#[derive(Debug, Clone, PartialEq)]
pub enum TryFallback {
    /// Otra `position-area`.
    Area(PositionArea),
    /// Lo que diga un `@position-try`, dándole después las vueltas que se pidan, por orden.
    Turned(Option<DashedIdent>, Arc<[TryTactic]>),
}

impl Parse for TryFallback {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut rule = DashedIdent::parse(p, cx);
        let mut tactics = Vec::new();
        while let Some(tactic) = TryTactic::parse(p, cx) {
            if tactics.contains(&tactic) {
                return None;
            }
            tactics.push(tactic);
        }
        if rule.is_none() && !tactics.is_empty() {
            rule = DashedIdent::parse(p, cx);
        }
        if rule.is_none() && tactics.is_empty() {
            return PositionArea::parse(p, cx).map(TryFallback::Area);
        }
        Some(TryFallback::Turned(rule, tactics.into()))
    }
}

impl ToCss for TryFallback {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            TryFallback::Area(area) => area.to_css(w),
            TryFallback::Turned(rule, tactics) => {
                if let Some(rule) = rule {
                    w.part(rule);
                }
                tactics.iter().for_each(|tactic| w.part(tactic));
            }
        }
    }
}

impl ToComputed for TryFallback {
    type Computed = TryFallback;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TryFallback {
        match self {
            TryFallback::Area(area) => TryFallback::Area(area.to_computed(cx)),
            other => other.clone(),
        }
    }
}

plain_animation! { TryFallback }

/// Valor de `position-try-fallbacks`: qué se prueba si la caja no cabe.
pub type TryFallbacks = NoneOrList<TryFallback, true>;

plain! { DashedIdent, AnchorScope, PositionAnchor, PositionVisibility }

impl Animate for AnchorNames {
    fn animate(&self, to: &Self, _: Blend) -> Option<Self> {
        (self == to).then(|| self.clone())
    }
}

impl Animate for TryFallbacks {
    fn animate(&self, to: &Self, _: Blend) -> Option<Self> {
        (self == to).then(|| self.clone())
    }
}

keywords! {
    /// Los lados de un ancla que tienen nombre.
    pub enum AnchorSide {
        Inside = "inside",
        Outside = "outside",
        Top = "top",
        Right = "right",
        Bottom = "bottom",
        Left = "left",
        Start = "start",
        End = "end",
        SelfStart = "self-start",
        SelfEnd = "self-end",
        Center = "center",
    }
}

keywords! {
    /// Las medidas de un ancla.
    pub enum AnchorMeasure {
        Width = "width",
        Height = "height",
        Block = "block",
        Inline = "inline",
        SelfBlock = "self-block",
        SelfInline = "self-inline",
    }
}

/// Lo que se le pide a un ancla, como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedAnchorPart {
    Side(AnchorSide),
    Percentage(Percentage),
    Size(Option<AnchorMeasure>),
}

/// `anchor()` o `anchor-size()`. Sobreviven hasta que se coloca la caja, que es cuando se sabe dónde está su ancla.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AnchorFunction {
    pub name: Option<DashedIdent>,
    pub part: SpecifiedAnchorPart,
    pub fallback: Option<Numeric>,
}

/// Dónde se puede preguntar por un ancla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnchorUse {
    Nothing,
    /// En tamaños y márgenes, solo por lo que mide.
    Size,
    /// En los lados, también por dónde está.
    All,
}

impl AnchorFunction {
    /// Lee los argumentos de una función ya abierta. `None` si no es una de las dos o no se admite ahí.
    pub fn parse(name: &str, args: &mut Parser<'_>, allowed: AnchorUse) -> Option<AnchorFunction> {
        let asks_size = name.eq_ignore_ascii_case("anchor-size");
        if allowed == AnchorUse::Nothing || (!asks_size && !name.eq_ignore_ascii_case("anchor")) {
            return None;
        }
        if !asks_size && allowed != AnchorUse::All {
            return None;
        }
        let cx = &ParseContext::default();
        let mut anchor = DashedIdent::parse(args, cx);
        let part = if asks_size {
            SpecifiedAnchorPart::Size(AnchorMeasure::parse(args, cx))
        } else if let Some(side) = AnchorSide::parse(args, cx) {
            SpecifiedAnchorPart::Side(side)
        } else {
            SpecifiedAnchorPart::Percentage(Percentage::parse_ranged(args, cx, Range::ALL)?)
        };
        if anchor.is_none() {
            anchor = DashedIdent::parse(args, cx);
        }
        let is_plain = anchor.is_none() && part == SpecifiedAnchorPart::Size(None);
        // `anchor-size(10px)` es solo la reserva: la coma separa dos cosas, y aquí no hay más que una.
        let fallback = if args.is_done() {
            None
        } else if is_plain || args.comma() {
            Some(LengthPercentage::parse_anchored(args, cx, Range::ALL, allowed)?.0)
        } else {
            return None;
        };
        args.finish()?;
        Some(AnchorFunction { name: anchor, part, fallback })
    }

    /// Con la reserva y el porcentaje ya calculados.
    pub fn compute(&self, cx: &ComputeContext<'_>) -> AnchorFunction {
        let part = match &self.part {
            SpecifiedAnchorPart::Percentage(at) => {
                SpecifiedAnchorPart::Percentage(Percentage::literal(f64::from(at.to_computed(cx).0)))
            }
            other => other.clone(),
        };
        let fallback = self.fallback.as_ref().map(|fallback| match fallback {
            Numeric::Literal(_, Unit::Percent) => fallback.clone(),
            Numeric::Literal(value, unit) => {
                Numeric::Literal(unit.to_canonical(*value).unwrap_or_else(|| value * cx.px_per(*unit)), Unit::Px)
            }
            Numeric::Calc(calc) => Numeric::Calc(Arc::new(Calc { node: calc.node.compute(cx), range: calc.range })),
        });
        AnchorFunction { name: self.name.clone(), part, fallback }
    }

    /// La reserva como parte de una cuenta.
    pub fn fallback_node(&self) -> Option<Node> {
        self.fallback.as_ref().map(|fallback| match fallback {
            Numeric::Literal(value, unit) => Node::Literal(*value, *unit),
            Numeric::Calc(calc) => calc.node.clone(),
        })
    }

    pub fn write(&self, w: &mut CssWriter) {
        w.raw(if matches!(self.part, SpecifiedAnchorPart::Size(_)) { "anchor-size(" } else { "anchor(" });
        if let Some(name) = &self.name {
            name.to_css(w);
        }
        let space = if self.name.is_some() { " " } else { "" };
        match &self.part {
            SpecifiedAnchorPart::Side(side) => {
                w.raw(space);
                side.to_css(w);
            }
            SpecifiedAnchorPart::Percentage(at) => {
                w.raw(space);
                at.to_css(w);
            }
            SpecifiedAnchorPart::Size(Some(measure)) => {
                w.raw(space);
                measure.to_css(w);
            }
            SpecifiedAnchorPart::Size(None) => {}
        }
        if let Some(fallback) = &self.fallback {
            if self.name.is_some() || self.part != SpecifiedAnchorPart::Size(None) {
                w.raw(", ");
            }
            fallback.to_css(w);
        }
        w.char(')');
    }
}

impl Magnify for AnchorFunction {
    fn magnify(&mut self, factor: f32) {
        match &mut self.fallback {
            Some(Numeric::Literal(value, Unit::Px)) => *value *= f64::from(factor),
            Some(Numeric::Calc(calc)) => Arc::make_mut(calc).node.magnify(factor),
            Some(Numeric::Literal(..)) | None => {}
        }
    }
}

/// Lo que se le pide a un ancla.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnchorPart {
    /// Dónde está uno de sus lados.
    Side(AnchorSide),
    /// Un punto entre su principio y su final: 0 es el principio y 1, el final.
    Fraction(f32),
    /// Cuánto mide; si no se dice en qué, en el eje de la propiedad.
    Size(Option<AnchorMeasure>),
}

/// Una pregunta que hace un estilo sobre un ancla.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnchorQuery<'a> {
    /// La propiedad en la que está la función, que es física.
    pub property: LonghandId,
    /// De qué ancla habla; si no lo dice, de la que diga `position-anchor`.
    pub name: Option<&'a DashedIdent>,
    /// Lo que pide.
    pub part: AnchorPart,
}

impl SpecifiedAnchorPart {
    pub fn computed(&self) -> AnchorPart {
        match self {
            SpecifiedAnchorPart::Side(side) => AnchorPart::Side(*side),
            SpecifiedAnchorPart::Percentage(at) => {
                AnchorPart::Fraction((at.to_absolute().unwrap_or_default() / 100.0) as f32)
            }
            SpecifiedAnchorPart::Size(measure) => AnchorPart::Size(*measure),
        }
    }
}

macro_rules! anchored_lengths {
    ($($(#[$doc:meta])* $Name:ident $allowed:ident;)+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, PartialEq)]
            pub(crate) struct $Name(pub LengthPercentage);

            impl Parse for $Name {
                fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
                    LengthPercentage::parse_anchored(p, cx, Range::ALL, AnchorUse::$allowed).map($Name)
                }
            }

            impl ToCss for $Name {
                fn to_css(&self, w: &mut CssWriter) {
                    self.0.to_css(w);
                }
            }

            impl ToComputed for $Name {
                type Computed = LengthOrPercentage;
                fn to_computed(&self, cx: &ComputeContext<'_>) -> LengthOrPercentage {
                    self.0.to_computed(cx)
                }
            }
        )+
    };
}

anchored_lengths! {
    /// Longitud de un lado, como `top`, en la que se puede preguntar por un ancla.
    InsetLength All;
    /// Longitud de un margen, en la que se puede preguntar cuánto mide un ancla.
    MarginLength Size;
}
