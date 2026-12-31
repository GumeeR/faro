//! Consultas de contenedor (CSS Containment 3): lo mismo que las de medios, pero sobre un antepasado del elemento.

use std::fmt::{self, Display, Formatter};

use super::features::{Actual, Feature, FeatureTable, Kind};
use super::{Condition, Enclosed, Truth};
use crate::context::ComputeContext;
use crate::declarations::parse_custom;
use crate::properties::ComputedStyle;
use crate::syntax::{Parser, split_important};
use crate::values::{ContainerType, Identifier};
use crate::variables::CustomDeclaration;

const FEATURES: &FeatureTable = &[
    ("width", Kind::Length),
    ("height", Kind::Length),
    ("inline-size", Kind::Length),
    ("block-size", Kind::Length),
    ("aspect-ratio", Kind::Ratio),
    ("orientation", Kind::Words(&["portrait", "landscape"])),
];

/// Un antepasado al que se le puede preguntar cuánto mide o cómo es.
#[derive(Debug, Clone, Copy)]
pub struct Container<'a> {
    /// Su estilo: dice cómo se llama y qué ejes se pueden consultar.
    pub style: &'a ComputedStyle,
    /// Ancho de su contenido tal como se ha maquetado, si `container-type` permite consultarlo y ya se sabe.
    pub width: Option<f32>,
    /// Alto de su contenido tal como se ha maquetado, si `container-type` permite consultarlo y ya se sabe.
    pub height: Option<f32>,
}

impl Container<'_> {
    /// Su ancho y su alto sin lo que lo agrande `zoom`: así se comparan con las longitudes de una consulta, y así se cuenta `cqw`.
    pub(crate) fn natural_size(&self) -> (Option<f32>, Option<f32>) {
        let shrink = |px: f32| px / self.style.effective_zoom();
        (self.width.map(shrink), self.height.map(shrink))
    }
}

/// Qué medidas necesita una consulta, o cuáles deja consultar un contenedor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContainerAxes {
    /// El ancho.
    pub width: bool,
    /// El alto.
    pub height: bool,
}

impl ContainerType {
    /// Las medidas que se pueden consultar, según hacia dónde vayan las líneas.
    pub fn physical(self, vertical: bool) -> ContainerAxes {
        let (width, height) =
            if vertical { (self.block_size, self.inline_size) } else { (self.inline_size, self.block_size) };
        ContainerAxes { width, height }
    }
}

/// `--x: valor` dentro de `style()`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StyleFeature {
    /// Una variable.
    pub name: Box<str>,
    /// Lo que tiene que valer. Si no se dice, basta con que valga algo.
    pub value: Option<CustomDeclaration>,
}

/// Lo que va entre los paréntesis de `style()`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StyleQuery {
    condition: Condition<StyleFeature>,
    /// Es una sola pregunta, sin paréntesis propios: `style(--x: 1)` y no `style((--x: 1))`.
    bare: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ContainerFeature {
    Size(Feature),
    Style(StyleQuery),
}

/// Lo que va detrás de `@container`: a quién se pregunta y qué.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ContainerCondition {
    pub name: Option<Box<str>>,
    pub query: Option<Condition<ContainerFeature>>,
}

impl ContainerCondition {
    pub fn parse(mut p: Parser<'_>) -> Option<ContainerCondition> {
        let reserved = ["none", "and", "or", "not", "default", "inherit", "initial", "unset", "revert", "revert-layer"];
        let is_name = |name: &&str| !reserved.iter().any(|word| word.eq_ignore_ascii_case(name));
        let mut ahead = p;
        let name = ahead.ident().filter(is_name);
        if name.is_some() {
            p = ahead;
        }
        if p.is_done() {
            return name.map(|name| ContainerCondition { name: Some(name.into()), query: None });
        }
        let query = Condition::parse(p, &mut |enclosed| match enclosed {
            Enclosed::Parentheses(inside) => Feature::parse(inside, FEATURES).map(ContainerFeature::Size),
            Enclosed::Function(name, args) if name.eq_ignore_ascii_case("style") => {
                StyleQuery::parse(args).map(ContainerFeature::Style)
            }
            Enclosed::Function(..) => None,
        })?;
        Some(ContainerCondition { name: name.map(Into::into), query: Some(query) })
    }

    /// Lugar del contenedor más cercano al que se le puede hacer esta consulta. No hay ninguno que conteste a algo que no se entiende,
    /// aunque sea en un `or`.
    pub fn select(&self, containers: &[Container<'_>]) -> Option<usize> {
        if self.query.as_ref().is_some_and(Condition::has_unknown) {
            return None;
        }
        let fits = |container: &Container<'_>| {
            let names = &container.style.container_name().0;
            let named = self.name.as_ref().is_none_or(|name| names.iter().any(|own| *own.0 == **name));
            named && self.query.as_ref().is_none_or(|query| !query.any(&mut |feature| !can_answer(feature, container)))
        };
        containers.iter().position(fits)
    }

    /// Verdadero si se cumple. `cx` es el contexto del contenedor, donde `em` es el tamaño de su letra, y `style` dice si se cumple algo
    /// de una de sus variables.
    pub fn matches(
        &self,
        container: &Container<'_>,
        cx: &ComputeContext<'_>,
        style: &mut dyn FnMut(&StyleFeature) -> bool,
    ) -> bool {
        let evaluate = &mut |feature: &ContainerFeature| match feature {
            ContainerFeature::Size(feature) => feature.evaluate(size(container, feature.name()), cx),
            ContainerFeature::Style(query) => query.evaluate(style),
        };
        self.query.as_ref().is_none_or(|query| query.evaluate(evaluate).is_true())
    }
}

impl StyleQuery {
    /// Los argumentos de `style()`.
    pub fn parse(args: Parser<'_>) -> Option<StyleQuery> {
        if let Some(feature) = StyleFeature::parse(args) {
            return Some(StyleQuery { condition: Condition::Leaf(feature), bare: true });
        }
        let leaf = &mut |enclosed: Enclosed<'_>| match enclosed {
            Enclosed::Parentheses(inside) => StyleFeature::parse(inside),
            Enclosed::Function(..) => None,
        };
        Condition::parse(args, leaf).map(|condition| StyleQuery { condition, bare: false })
    }

    /// Lo que resulta sabiendo si se cumple cada pregunta.
    pub fn evaluate(&self, holds: &mut dyn FnMut(&StyleFeature) -> bool) -> Truth {
        self.condition.evaluate(&mut |feature| holds(feature).into())
    }
}

impl StyleFeature {
    fn parse(mut p: Parser<'_>) -> Option<StyleFeature> {
        let name = p.ident().filter(|name| name.starts_with("--") && name.len() > 2)?;
        let value = if p.is_done() {
            None
        } else {
            p.colon().then_some(())?;
            // La prioridad se admite y no cuenta.
            let (value, _) = split_important(p);
            Some(parse_custom(name, value)?)
        };
        Some(StyleFeature { name: name.into(), value })
    }
}

/// Qué medidas pide una característica, con los ejes del contenedor.
fn axes(name: &str, vertical: bool) -> ContainerAxes {
    match name {
        "width" => ContainerAxes { width: true, height: false },
        "height" => ContainerAxes { width: false, height: true },
        "inline-size" => ContainerAxes { width: !vertical, height: vertical },
        "block-size" => ContainerAxes { width: vertical, height: !vertical },
        _ => ContainerAxes { width: true, height: true },
    }
}

/// Un contenedor solo contesta a lo que su `container-type` permite: si no, preguntarle cambiaría lo que mide.
fn can_answer(feature: &ContainerFeature, container: &Container<'_>) -> bool {
    let feature = match feature {
        ContainerFeature::Size(feature) => feature,
        // Variables tienen todos, pero nadie contesta a lo que no se entiende.
        ContainerFeature::Style(query) => return !query.condition.has_unknown(),
    };
    let vertical = container.style.axes().vertical;
    let needed = axes(feature.name(), vertical);
    let offered = container.style.container_type().physical(vertical);
    (offered.width || !needed.width) && (offered.height || !needed.height)
}

fn size(container: &Container<'_>, name: &str) -> Option<Actual> {
    let vertical = container.style.axes().vertical;
    let (width, height) = container.natural_size();
    let (width, height) = (width.map(f64::from), height.map(f64::from));
    match name {
        "width" => width.map(Actual::Px),
        "height" => height.map(Actual::Px),
        "inline-size" => if vertical { height } else { width }.map(Actual::Px),
        "block-size" => if vertical { width } else { height }.map(Actual::Px),
        "aspect-ratio" => Some(Actual::Ratio(width?, height?)),
        "orientation" => Some(Actual::Word(if height? >= width? { "portrait" } else { "landscape" })),
        _ => None,
    }
}

impl Display for ContainerCondition {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if let Some(name) = &self.name {
            Identifier(name).fmt(f)?;
        }
        match &self.query {
            Some(query) if self.name.is_some() => write!(f, " {query}"),
            Some(query) => query.fmt(f),
            None => Ok(()),
        }
    }
}

impl Display for ContainerFeature {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            ContainerFeature::Size(feature) => feature.fmt(f),
            ContainerFeature::Style(query) => match &query.condition {
                Condition::Leaf(feature) if query.bare => write!(f, "style({})", feature.inside()),
                condition => write!(f, "style({condition})"),
            },
        }
    }
}

impl StyleFeature {
    fn inside(&self) -> String {
        match &self.value {
            Some(value) => format!("{}: {}", Identifier(&self.name), value.text()),
            None => Identifier(&self.name).to_string(),
        }
    }
}

impl Display for StyleFeature {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "({})", self.inside())
    }
}
