//! El estilo de una caja anclada a otra (CSS Anchor Positioning 1), que no se acaba de saber hasta que se coloca.
//!
//! Las medidas del ancla se quedan sin resolver en el estilo, y quien maqueta pide otro con ellas ya en píxeles ([`ComputedStyle::answered`]).
//! También pide los que hay que probar cuando la caja no cabe: el de un `@position-try` ([`Stylist::placement`]), el de otra
//! `position-area` y los que salen de darles la vuelta.

use std::sync::Arc;

use super::rules::Contents;
use super::stylist::{Relation, StyleRequest, Stylist};
use crate::context::Dependencies;
use crate::declarations::Declared;
use crate::properties::{Axes, ComputedStyle, LonghandId, LonghandSet};
use crate::selectors::{Element, PseudoElement};
use crate::values::anchor::{AnchorFunction, SpecifiedAnchorPart};
use crate::values::calc::Node;
use crate::values::measures::to_f32;
use crate::values::numeric::{Calc, Numeric, Percentage};
use crate::values::units::Unit;
use crate::values::{
    AlignKeyword, Alignment, AnchorMeasure, AnchorQuery, AnchorSide, AutoOr, BoxSize, LengthOrPercentage, NoneOr,
    PositionArea, TryTactic,
};

/// Los lados, en el orden de CSS.
const INSETS: [LonghandId; 4] = [LonghandId::Top, LonghandId::Right, LonghandId::Bottom, LonghandId::Left];
const MARGINS: [LonghandId; 4] =
    [LonghandId::MarginTop, LonghandId::MarginRight, LonghandId::MarginBottom, LonghandId::MarginLeft];
/// Los tamaños. El de dos sitios más allá es el mismo en el otro eje.
const WIDTHS: [LonghandId; 3] = [LonghandId::Width, LonghandId::MinWidth, LonghandId::MaxWidth];
const HEIGHTS: [LonghandId; 3] = [LonghandId::Height, LonghandId::MinHeight, LonghandId::MaxHeight];

impl ComputedStyle {
    /// Verdadero si pregunta por la medida de un ancla en alguna propiedad.
    pub fn asks_anchors(&self) -> bool {
        self.dependencies.intersects(Dependencies::ANCHORS)
    }

    fn side_mut(&mut self, id: LonghandId) -> &mut AutoOr<LengthOrPercentage> {
        let spacing = Arc::make_mut(&mut self.spacing);
        match id {
            LonghandId::Top => &mut spacing.top,
            LonghandId::Right => &mut spacing.right,
            LonghandId::Bottom => &mut spacing.bottom,
            LonghandId::Left => &mut spacing.left,
            LonghandId::MarginTop => &mut spacing.margin_top,
            LonghandId::MarginRight => &mut spacing.margin_right,
            LonghandId::MarginBottom => &mut spacing.margin_bottom,
            _ => &mut spacing.margin_left,
        }
    }

    fn size_mut(&mut self, id: LonghandId) -> &mut BoxSize {
        let size = Arc::make_mut(&mut self.size);
        match id {
            LonghandId::Width => &mut size.width,
            LonghandId::MinWidth => &mut size.min_width,
            LonghandId::MaxWidth => &mut size.max_width,
            LonghandId::Height => &mut size.height,
            LonghandId::MinHeight => &mut size.min_height,
            _ => &mut size.max_height,
        }
    }

    /// Este estilo con las medidas de las anclas ya en píxeles. `answer` dice lo que mide lo que se le pregunta, o nada si no hay tal ancla
    /// o si en esa propiedad no tiene sentido. Entonces vale la reserva y, si tampoco la hay, la propiedad es como si no estuviera.
    #[must_use]
    pub fn answered(&self, answer: &mut dyn FnMut(&AnchorQuery<'_>) -> Option<f32>) -> ComputedStyle {
        let mut out = self.clone();
        out.answer(1.0, answer);
        if let Some(magnified) = &mut out.magnified {
            let magnified = Arc::make_mut(magnified);
            let factor = magnified.factor();
            magnified.natural_mut().answer(factor, answer);
        }
        out
    }

    /// Lo mismo sin copiarlo. Las respuestas son `zoom` veces más grandes que este estilo.
    fn answer(&mut self, zoom: f32, answer: &mut dyn FnMut(&AnchorQuery<'_>) -> Option<f32>) {
        let mut ask = |property, function: &AnchorFunction| {
            let query = AnchorQuery { property, name: function.name.as_ref(), part: function.part.computed() };
            answer(&query).map(|px| px / zoom)
        };
        for id in INSETS.into_iter().chain(MARGINS) {
            let value = self.side_mut(id);
            if let AutoOr::Value(length) = value
                && length.asks_anchors()
            {
                let missing = if INSETS.contains(&id) { AutoOr::Auto } else { AutoOr::Value(LengthOrPercentage::ZERO) };
                *value = length.answered(&mut |f| ask(id, f)).map_or(missing, AutoOr::Value);
            }
        }
        for id in WIDTHS.into_iter().chain(HEIGHTS) {
            let is_limit = matches!(id, LonghandId::MaxWidth | LonghandId::MaxHeight);
            let value = self.size_mut(id);
            if value.asks_anchors() {
                let missing = if is_limit { BoxSize::NONE } else { BoxSize::AUTO };
                *value = value.answered(&mut |f| ask(id, f)).unwrap_or(missing);
            }
        }
        self.dependencies = self.dependencies.without(Dependencies::ANCHORS);
    }

    /// Si no está fuera del flujo no tiene a qué anclarse, y nadie le va a contestar.
    pub(super) fn settle_anchors(&mut self, parent: &ComputedStyle) {
        let inherits = self.dependencies.intersects(Dependencies::PARENT) && parent.asks_anchors();
        if inherits {
            self.dependencies = self.dependencies.union(Dependencies::ANCHORS);
        }
        if self.asks_anchors() && !self.position().is_out_of_flow() {
            self.answer(1.0, &mut |_| None);
        }
    }

    /// Este estilo con otra `position-area`.
    #[must_use]
    pub fn with_position_area(&self, area: PositionArea) -> ComputedStyle {
        self.changed(|style| Arc::make_mut(&mut style.columns).position_area = NoneOr::Value(area))
    }

    /// Este estilo después de darle una vuelta a la caja. `container` son los ejes de su bloque contenedor.
    #[must_use]
    pub fn turned(&self, tactic: TryTactic, container: Axes) -> ComputedStyle {
        let own = self.axes();
        let turn = Turn::new(tactic, own, container);
        self.changed(|style| style.turn(&turn, own, container))
    }

    /// Este estilo colocado como otro: con sus lados, sus márgenes, sus tamaños y su alineación, que son lo que cambia al buscarle sitio a una caja.
    #[must_use]
    pub fn placed_like(&self, other: &ComputedStyle) -> ComputedStyle {
        self.placed_in_part_like(other, &|_| true)
    }

    /// Lo mismo solo con algunas de esas propiedades.
    fn placed_in_part_like(&self, other: &ComputedStyle, takes: &dyn Fn(LonghandId) -> bool) -> ComputedStyle {
        let mut out = self.clone();
        out.place_like(other, takes);
        if let Some(magnified) = &mut out.magnified {
            Arc::make_mut(magnified).natural_mut().place_like(other.natural(), takes);
        }
        out
    }

    fn place_like(&mut self, other: &ComputedStyle, takes: &dyn Fn(LonghandId) -> bool) {
        let mut other = other.clone();
        for id in INSETS.into_iter().chain(MARGINS).filter(|id| takes(*id)) {
            *self.side_mut(id) = other.side_mut(id).clone();
        }
        for id in WIDTHS.into_iter().chain(HEIGHTS).filter(|id| takes(*id)) {
            *self.size_mut(id) = other.size_mut(id).clone();
        }
        let align = Arc::make_mut(&mut self.align);
        if takes(LonghandId::AlignSelf) {
            align.align_self = other.align.align_self;
        }
        if takes(LonghandId::JustifySelf) {
            align.justify_self = other.align.justify_self;
        }
        let columns = Arc::make_mut(&mut self.columns);
        if takes(LonghandId::PositionArea) {
            columns.position_area = other.columns.position_area;
        }
        if takes(LonghandId::PositionAnchor) {
            columns.position_anchor = other.columns.position_anchor.clone();
        }
        let asks = |side: &AutoOr<LengthOrPercentage>| matches!(side, AutoOr::Value(length) if length.asks_anchors());
        let is_asking = INSETS.into_iter().chain(MARGINS).any(|id| asks(self.side_mut(id)))
            || WIDTHS.into_iter().chain(HEIGHTS).any(|id| self.size_mut(id).asks_anchors());
        let others = self.dependencies.without(Dependencies::ANCHORS);
        self.dependencies = if is_asking { others.union(Dependencies::ANCHORS) } else { others };
    }

    /// Una copia con un cambio que se hace igual al estilo natural y al que ha crecido.
    fn changed(&self, change: impl Fn(&mut ComputedStyle)) -> ComputedStyle {
        let mut out = self.clone();
        change(&mut out);
        if let Some(magnified) = &mut out.magnified {
            change(Arc::make_mut(magnified).natural_mut());
        }
        out
    }

    fn turn(&mut self, turn: &Turn, own: Axes, container: Axes) {
        for sides in [INSETS, MARGINS] {
            let old = sides.map(|id| self.side_mut(id).clone());
            for (from, value) in old.into_iter().enumerate() {
                let value = match value {
                    AutoOr::Value(length) => AutoOr::Value(length.turned(turn, from % 2 == 1)),
                    AutoOr::Auto => AutoOr::Auto,
                };
                *self.side_mut(sides[turn.sides[from]]) = value;
            }
        }
        if turn.swaps {
            for (width, height) in WIDTHS.into_iter().zip(HEIGHTS) {
                let (w, h) = (self.size_mut(width).turned(turn, true), self.size_mut(height).turned(turn, false));
                (*self.size_mut(width), *self.size_mut(height)) = (h, w);
            }
        }
        let align = Arc::make_mut(&mut self.align);
        if turn.swaps {
            let (block, inline) = (align.align_self, align.justify_self);
            (align.align_self, align.justify_self) = (without_sides(inline, container), block);
        } else {
            // `align-self` va por el eje de los bloques de donde está, que no tiene por qué ser el suyo.
            let flips = |horizontal: bool| turn.sides[usize::from(horizontal)] != usize::from(horizontal);
            if flips(container.vertical) {
                align.align_self = opposite(align.align_self);
            }
            if flips(!container.vertical) {
                align.justify_self = opposite(align.justify_self);
            }
        }
        if let NoneOr::Value(area) = self.columns.position_area {
            let area = area.turned(container, own, turn.sides, turn.swaps);
            Arc::make_mut(&mut self.columns).position_area = NoneOr::Value(area);
        }
    }
}

impl Stylist {
    /// El estilo de un elemento, o de uno de sus pseudoelementos, con lo que diga el `@position-try` con ese nombre, que pesa más que
    /// cualquier regla. `None` si no hay ninguno.
    pub fn placement<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        base: &ComputedStyle,
        name: &str,
    ) -> Option<ComputedStyle> {
        let own = request.trees.iter().filter(|tree| tree.relation == Relation::Contains);
        let others = request.trees.iter().filter(|tree| tree.relation != Relation::Contains);
        let block = own.chain(others).find_map(|tree| tree.rules.placement(name))?;
        Some(self.block_style(request, base, block).1)
    }

    /// Una de las alternativas de un elemento, o de uno de sus pseudoelementos, con lo que sus reglas digan con `!important`, que no cambia al buscarle
    /// sitio. `base` es su estilo sin ninguna.
    pub fn insisting<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        pseudo: Option<&PseudoElement>,
        base: &ComputedStyle,
        option: ComputedStyle,
    ) -> ComputedStyle {
        let matching = self.matching(request, pseudo);
        let (mut fixed, mut is_all) = (LonghandSet::default(), false);
        let blocks = matching.blocks.iter().filter(|block| block.contents.has(Contents::IMPORTANT));
        for declaration in blocks.flat_map(|block| block.declarations.declarations()).filter(|d| d.important) {
            match &declaration.property {
                Declared::Longhand(id, _) => drop(fixed.insert(id.to_physical(base.axes()))),
                Declared::All(_) => is_all = true,
                Declared::Custom(..) => {}
            }
        }
        if fixed.is_empty() && !is_all {
            return option;
        }
        option.placed_in_part_like(base, &|id| is_all || fixed.contains(id))
    }
}

/// Adónde va cada lado al darle la vuelta a una caja.
pub(crate) struct Turn {
    /// Por cada uno, en el orden de CSS, cuál ocupa. Todas las vueltas se deshacen dándolas otra vez.
    sides: [usize; 4],
    /// Lo horizontal pasa a ser vertical y al revés.
    swaps: bool,
    /// Si es así, los dos lados por los que empieza el bloque contenedor.
    starts: Option<[usize; 2]>,
}

impl Turn {
    fn new(tactic: TryTactic, axes: Axes, container: Axes) -> Turn {
        const HORIZONTAL: [usize; 4] = [0, 3, 2, 1];
        const VERTICAL: [usize; 4] = [2, 1, 0, 3];
        let flip = |horizontal: bool| {
            let sides = if horizontal { HORIZONTAL } else { VERTICAL };
            Turn { sides, swaps: false, starts: None }
        };
        match tactic {
            TryTactic::FlipX => flip(true),
            TryTactic::FlipY => flip(false),
            TryTactic::FlipBlock => flip(axes.vertical),
            TryTactic::FlipInline => flip(!axes.vertical),
            TryTactic::FlipStart => {
                let (block, inline) = axes.starts();
                let mut sides = [0; 4];
                for (a, b) in [(block, inline), (inline, block)] {
                    sides[a] = b;
                    sides[(a + 2) % 4] = (b + 2) % 4;
                }
                Turn { sides, swaps: true, starts: Some(container.starts().into()) }
            }
        }
    }

    /// Lo que pregunta una función después de la vuelta. `horizontal` dice de qué eje es la propiedad en la que estaba.
    fn function(&self, function: &AnchorFunction, horizontal: bool) -> AnchorFunction {
        let flips = !self.swaps && self.sides[usize::from(horizontal)] != usize::from(horizontal);
        let side = |side: AnchorSide| {
            const NAMED: [AnchorSide; 4] = [AnchorSide::Top, AnchorSide::Right, AnchorSide::Bottom, AnchorSide::Left];
            if let Some(at) = NAMED.iter().position(|named| *named == side) {
                return match self.starts {
                    // Al cambiar los ejes, el lado por el que empieza uno en el bloque contenedor pasa a ser por el que empieza el otro.
                    // El que no es de este eje no vale ni antes ni después.
                    Some(_) if (at % 2 == 1) != horizontal => NAMED[3 - at],
                    Some(starts) if starts.contains(&at) => AnchorSide::Start,
                    Some(_) => AnchorSide::End,
                    None => NAMED[self.sides[at]],
                };
            }
            match side {
                AnchorSide::Start if flips => AnchorSide::End,
                AnchorSide::End if flips => AnchorSide::Start,
                AnchorSide::SelfStart if flips => AnchorSide::SelfEnd,
                AnchorSide::SelfEnd if flips => AnchorSide::SelfStart,
                other => other,
            }
        };
        let part = match &function.part {
            SpecifiedAnchorPart::Side(own) => SpecifiedAnchorPart::Side(side(*own)),
            SpecifiedAnchorPart::Percentage(at) if flips => {
                SpecifiedAnchorPart::Percentage(Percentage::literal(100.0 - at.to_absolute().unwrap_or_default()))
            }
            SpecifiedAnchorPart::Size(Some(measure)) if self.swaps => SpecifiedAnchorPart::Size(Some(match measure {
                AnchorMeasure::Width => AnchorMeasure::Height,
                AnchorMeasure::Height => AnchorMeasure::Width,
                AnchorMeasure::Block => AnchorMeasure::Inline,
                AnchorMeasure::Inline => AnchorMeasure::Block,
                AnchorMeasure::SelfBlock => AnchorMeasure::SelfInline,
                AnchorMeasure::SelfInline => AnchorMeasure::SelfBlock,
            })),
            other => other.clone(),
        };
        let fallback = function.fallback.as_ref().map(|fallback| match fallback {
            Numeric::Calc(calc) => {
                Numeric::Calc(Arc::new(Calc { node: self.node(&calc.node, horizontal), range: calc.range }))
            }
            literal => literal.clone(),
        });
        AnchorFunction { name: function.name.clone(), part, fallback }
    }

    /// Lo mismo con todas las de una cuenta.
    pub fn node(&self, node: &Node, horizontal: bool) -> Node {
        let turned = node.answer(&mut |function| Some(Node::Anchor(Arc::new(self.function(function, horizontal)))));
        turned.unwrap_or_else(|| node.clone())
    }
}

/// La misma alineación desde el otro lado.
fn opposite(alignment: Alignment) -> Alignment {
    use AlignKeyword as K;
    let keyword = match alignment.keyword {
        K::Start => K::End,
        K::End => K::Start,
        K::SelfStart => K::SelfEnd,
        K::SelfEnd => K::SelfStart,
        K::FlowStart => K::FlowEnd,
        K::FlowEnd => K::FlowStart,
        K::Left => K::Right,
        K::Right => K::Left,
        other => other,
    };
    Alignment { keyword, ..alignment }
}

/// `left` y `right` solo existen en `justify-self`.
fn without_sides(alignment: Alignment, container: Axes) -> Alignment {
    let keyword = match (alignment.keyword, container.inline_flipped) {
        (AlignKeyword::Left, false) | (AlignKeyword::Right, true) => AlignKeyword::SelfStart,
        (AlignKeyword::Right, false) | (AlignKeyword::Left, true) => AlignKeyword::SelfEnd,
        (other, _) => other,
    };
    Alignment { keyword, ..alignment }
}

/// Lo que se contesta a una función, como parte de la cuenta en la que está.
pub(crate) fn answer_node(node: &Node, answer: &mut dyn FnMut(&AnchorFunction) -> Option<f32>) -> Option<Node> {
    node.answer(&mut |function| match answer(function) {
        Some(px) => Some(Node::Literal(f64::from(to_f32(f64::from(px))), Unit::Px)),
        None => answer_node(&function.fallback_node()?, answer),
    })
}
