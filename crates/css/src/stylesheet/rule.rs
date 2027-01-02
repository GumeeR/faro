//! Las clases de reglas.

use std::fmt;
use std::sync::Arc;

use super::{CounterStyleRule, FontFaceRule, Stylesheet};
use crate::conditions::{ContainerCondition, MediaList};
use crate::declarations::DeclarationBlock;
use crate::properties::{ComputedStyle, LonghandId, PropertyName, ShorthandId};
use crate::selectors::SelectorList;
use crate::syntax::{Parser, Token};
use crate::values::{DashedIdent, Identifier, Url};
use crate::variables::RegisteredProperty;

/// Una regla. Las que contienen a otras no las llevan dentro: las da [`Stylesheet::children`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Rule {
    /// `selector { … }`
    Style(StyleRule),
    /// Declaraciones que van detrás de una regla anidada, o dentro de un `@media` anidado.
    NestedDeclarations(Arc<DeclarationBlock>),
    /// `@media`
    Media(MediaList),
    /// `@supports`
    Supports(SupportsRule),
    /// `@container`
    Container(ContainerRule),
    /// `@layer nombre { … }`; sin nombre, una capa que no se puede ampliar.
    Layer(Option<LayerName>),
    /// `@layer a, b;`
    LayerStatement(Vec<LayerName>),
    /// `@scope`
    Scope(ScopeRule),
    /// `@starting-style`
    StartingStyle,
    /// `@import`
    Import(ImportRule),
    /// `@namespace`
    Namespace(NamespaceRule),
    /// `@font-face`
    FontFace(FontFaceRule),
    /// `@keyframes`
    Keyframes(KeyframesRule),
    /// Un fotograma de `@keyframes`.
    Keyframe(KeyframeRule),
    /// `@property`
    Property(PropertyRule),
    /// `@counter-style`
    CounterStyle(CounterStyleRule),
    /// `@page`
    Page(PageRule),
    /// `@position-try`
    PositionTry(PositionTryRule),
}

/// Regla de estilo.
#[derive(Debug, Clone)]
pub struct StyleRule {
    /// A quién se aplica.
    pub selectors: SelectorList,
    /// Las declaraciones anteriores a la primera regla anidada.
    pub declarations: Arc<DeclarationBlock>,
}

/// `@supports`.
#[derive(Debug, Clone)]
pub struct SupportsRule {
    /// La condición como se escribió.
    pub condition: Box<str>,
    /// Si se cumple.
    pub holds: bool,
}

/// `@container`. Se cumple si lo hace alguna de sus condiciones.
#[derive(Debug, Clone)]
pub struct ContainerRule {
    pub(crate) conditions: Arc<[ContainerCondition]>,
}

impl ContainerRule {
    /// La condición como texto.
    pub fn condition_text(&self) -> String {
        let all: Vec<String> = self.conditions.iter().map(ToString::to_string).collect();
        all.join(", ")
    }
}

/// Nombre de una capa: `base.reset` son dos partes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LayerName(pub Box<[Box<str>]>);

impl LayerName {
    /// Lee un nombre, sin espacios alrededor de los puntos.
    pub(super) fn parse(p: &mut Parser<'_>) -> Option<LayerName> {
        let mut parts: Vec<Box<str>> = vec![p.ident()?.into()];
        while p.peek_raw() == Some(&Token::Delim('.')) {
            p.next_raw();
            let Some(Token::Ident(part)) = p.next_raw() else { return None };
            parts.push((&**part).into());
        }
        Some(LayerName(parts.into()))
    }
}

impl fmt::Display for LayerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .enumerate()
            .try_for_each(|(i, part)| write!(f, "{}{}", if i > 0 { "." } else { "" }, Identifier(part)))
    }
}

/// `@scope (desde) to (hasta)`.
#[derive(Debug, Clone)]
pub struct ScopeRule {
    /// Elementos dentro de los que valen las reglas. Si no se dice, el que contiene al `<style>`.
    pub start: Option<SelectorList>,
    /// Descendientes en los que dejan de valer.
    pub end: Option<SelectorList>,
}

/// `@import`.
#[derive(Debug, Clone)]
pub struct ImportRule {
    /// Dirección absoluta.
    pub url: Url,
    /// Dirección como se escribió.
    pub(crate) href: Box<str>,
    /// Capa en la que se mete: `Some(None)` es una sin nombre.
    pub layer: Option<Option<LayerName>>,
    /// Condición de `supports()`.
    pub supports: Option<SupportsRule>,
    /// Medios en los que vale. Una hoja que no hace falta ahora se pide igual, por si cambia la ventana.
    pub media: MediaList,
    /// La hoja, cuando ha llegado.
    pub sheet: Option<Box<Stylesheet>>,
}

/// `@namespace`.
#[derive(Debug, Clone)]
pub struct NamespaceRule {
    /// Prefijo que se declara; sin él, es el espacio de nombres por defecto.
    pub prefix: Option<Box<str>>,
    /// El espacio de nombres.
    pub url: Box<str>,
}

/// `@keyframes`.
#[derive(Debug, Clone)]
pub struct KeyframesRule {
    /// Nombre de la animación.
    pub name: Arc<str>,
    /// Se escribió `@-webkit-keyframes`.
    pub prefixed: bool,
}

/// Un fotograma: `0%, 50% { … }`.
#[derive(Debug, Clone)]
pub struct KeyframeRule {
    /// Momentos, de 0 a 1.
    pub offsets: Vec<f32>,
    /// Lo que vale en ellos.
    pub declarations: Arc<DeclarationBlock>,
}

/// `@property`.
#[derive(Debug, Clone)]
pub struct PropertyRule {
    /// La variable que registra.
    pub property: RegisteredProperty,
    /// Sintaxis, como se escribió.
    pub syntax: Box<str>,
    /// Valor inicial, como se escribió.
    pub initial_value: Option<Box<str>>,
}

/// `@page`. Se conserva para leerla; Faro no imprime.
#[derive(Debug, Clone)]
pub struct PageRule {
    /// Páginas a las que se aplica: `:first`.
    pub selector: Box<str>,
    /// Sus declaraciones.
    pub declarations: DeclarationBlock,
}

/// `@position-try`: otra manera de colocar una caja anclada, para cuando no cabe.
#[derive(Debug, Clone)]
pub struct PositionTryRule {
    /// Cómo la llama `position-try-fallbacks`.
    pub name: DashedIdent,
    /// Sus declaraciones.
    pub declarations: Arc<DeclarationBlock>,
}

impl PositionTryRule {
    /// Verdadero si una propiedad cabe en la regla: solo las que dicen dónde va la caja y cuánto mide.
    pub fn admits(property: PropertyName) -> bool {
        use {LonghandId as Long, ShorthandId as Short};
        match property {
            PropertyName::Shorthand(id) => matches!(
                id,
                Short::Margin
                    | Short::MarginBlock
                    | Short::MarginInline
                    | Short::Inset
                    | Short::InsetBlock
                    | Short::InsetInline
                    | Short::PlaceSelf
            ),
            // Las lógicas valen como sus físicas, que con cualquier escritura son del mismo grupo.
            PropertyName::Longhand(id) => matches!(
                id.to_physical(ComputedStyle::initial().axes()),
                Long::MarginTop
                    | Long::MarginRight
                    | Long::MarginBottom
                    | Long::MarginLeft
                    | Long::Top
                    | Long::Right
                    | Long::Bottom
                    | Long::Left
                    | Long::Width
                    | Long::Height
                    | Long::MinWidth
                    | Long::MinHeight
                    | Long::MaxWidth
                    | Long::MaxHeight
                    | Long::AlignSelf
                    | Long::JustifySelf
                    | Long::PositionAnchor
                    | Long::PositionArea
            ),
            PropertyName::All => false,
        }
    }
}
