//! De la estructura de la hoja a las reglas.

use std::sync::Arc;

use super::{
    ContainerRule, CounterStyleRule, FontFaceRule, ImportRule, KeyframeRule, KeyframesRule, LayerName, NamespaceRule,
    OwnedNesting, PageRule, PositionTryRule, PropertyRule, Rule, RuleError, RuleId, ScopeRule, StyleRule, Stylesheet,
    SupportsRule,
};
use crate::conditions::{ContainerCondition, MediaList, evaluate_supports, evaluate_supports_test};
use crate::context::ParseContext;
use crate::declarations::{Declaration, DeclarationBlock, parse_declaration};
use crate::properties::{LonghandId, PropertyName, ShorthandId};
use crate::selectors::{Namespaces, SelectorContext, SelectorList};
use crate::syntax::{
    BlockItem, Parser, RawAtRule, RawDeclaration, RawQualified, Token, block_items, declarations, has_loose_end,
    is_any_value, rule_items, single_rule, top_level_items,
};
use crate::values::{CustomIdent, DashedIdent, Parse, SpecifiedUrl, serialize_identifier};
use crate::variables::RegisteredProperty;

/// Dónde está lo que se lee, que decide qué se admite.
pub(super) struct Place {
    pub nesting: OwnedNesting,
    /// Dentro de una regla de estilo, a cualquier profundidad.
    pub in_style: bool,
}

impl Place {
    pub const TOP: Place = Place { nesting: OwnedNesting::None, in_style: false };

    /// En una regla de estilo con esos selectores.
    pub fn nested_in(selectors: &SelectorList) -> Place {
        Place { nesting: OwnedNesting::Rule(selectors.without_pseudo_elements()), in_style: true }
    }

    pub fn scoped(in_style: bool) -> Place {
        Place { nesting: OwnedNesting::Scope, in_style }
    }
}

/// Hasta dónde se ha llegado en el orden que impone la norma al principio de una hoja.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    /// Las capas se pueden ordenar antes de importar nada.
    Layers,
    Imports,
    Namespaces,
    Body,
}

pub(super) struct Builder<'a> {
    pub sheet: &'a mut Stylesheet,
}

impl Builder<'_> {
    /// Toda la hoja.
    pub fn sheet(&mut self, p: Parser<'_>) {
        let mut stage = Stage::Layers;
        for item in top_level_items(p) {
            let Ok(id) = self.item(item, None, &Place::TOP) else { continue };
            let allowed = match self.sheet.rule(id) {
                Rule::LayerStatement(_) if stage == Stage::Layers => Stage::Layers,
                Rule::Import(_) => Stage::Imports,
                Rule::Namespace(_) => Stage::Namespaces,
                _ => Stage::Body,
            };
            if allowed < stage {
                continue;
            }
            stage = allowed;
            if let Rule::Namespace(rule) = self.sheet.rule(id) {
                let rule = rule.clone();
                self.sheet.namespaces.declare(rule.prefix.as_deref(), &rule.url);
            }
            self.sheet.top.push(id);
        }
    }

    /// Una regla suelta, sin ponerla en ningún sitio: la que se le da a `insertRule()`.
    pub fn single(&mut self, p: Parser<'_>, parent: Option<RuleId>, place: &Place) -> Result<RuleId, RuleError> {
        let found = single_rule(p).ok_or(RuleError::Syntax).and_then(|item| self.item(item, parent, place));
        if found != Err(RuleError::Syntax) || !parent.is_some_and(|parent| self.takes_declarations(parent, place)) {
            return found;
        }
        let list = self.plain_declarations(p, |_| true);
        if list.is_empty() {
            return Err(RuleError::Syntax);
        }
        Ok(self.sheet.add(parent, Rule::NestedDeclarations(Arc::new(DeclarationBlock::from_list(list)))))
    }

    /// Verdadero si en una regla caben declaraciones sueltas: en las de estilo, con los `@media` que tengan dentro, y directamente en
    /// un `@scope`.
    fn takes_declarations(&self, rule: RuleId, place: &Place) -> bool {
        matches!(place.nesting, OwnedNesting::Rule(_)) || matches!(self.sheet.rule(rule), Rule::Scope(_))
    }

    /// El contenido de una regla que contiene a otras.
    fn contents(&mut self, block: Parser<'_>, parent: RuleId, place: &Place) {
        if !self.takes_declarations(parent, place) {
            for item in rule_items(block) {
                if let Ok(id) = self.item(item, Some(parent), place) {
                    self.sheet.node_mut(parent).children.push(id);
                }
            }
            return;
        }
        // Las declaraciones que no están separadas por ninguna regla forman un bloque.
        let mut run = Vec::new();
        for item in block_items(block) {
            if let BlockItem::Declaration(raw) = item {
                parse_declaration(raw.name, raw.value, raw.important, &self.sheet.cx, &mut run);
                continue;
            }
            // Una regla que no se entiende no corta nada.
            if let Ok(id) = self.item(item, Some(parent), place) {
                self.flush(&mut run, parent);
                self.sheet.node_mut(parent).children.push(id);
            }
        }
        self.flush(&mut run, parent);
    }

    /// Guarda las declaraciones acumuladas: en la propia regla de estilo si son las primeras y, si no, en una hija.
    fn flush(&mut self, run: &mut Vec<Declaration>, parent: RuleId) {
        if run.is_empty() {
            return;
        }
        let block = Arc::new(DeclarationBlock::from_list(std::mem::take(run)));
        let node = self.sheet.node_mut(parent);
        if let Rule::Style(rule) = &mut node.rule
            && node.children.is_empty()
        {
            rule.declarations = block;
            return;
        }
        let id = self.sheet.add(Some(parent), Rule::NestedDeclarations(block));
        self.sheet.node_mut(parent).children.push(id);
    }

    /// Una regla cualquiera, sin ponerla en ningún sitio. Si falla, es que no se entiende o que ahí no cabe.
    fn item(&mut self, item: BlockItem<'_>, parent: Option<RuleId>, place: &Place) -> Result<RuleId, RuleError> {
        match item {
            BlockItem::Qualified(raw) => self.style(raw, parent, place).ok_or(RuleError::Syntax),
            BlockItem::At(raw) => self.at_rule(raw, parent, place),
            BlockItem::Declaration(_) => Err(RuleError::Syntax),
        }
    }

    fn style(&mut self, raw: RawQualified<'_>, parent: Option<RuleId>, place: &Place) -> Option<RuleId> {
        let selectors = self.selectors(raw.prelude, &place.nesting)?;
        let place = Place::nested_in(&selectors);
        let id = self.sheet.add(parent, Rule::Style(StyleRule { selectors, declarations: Arc::default() }));
        self.contents(raw.block, id, &place);
        Some(id)
    }

    fn selectors(&self, p: Parser<'_>, nesting: &OwnedNesting) -> Option<SelectorList> {
        let sheet = &self.sheet;
        SelectorContext { namespaces: &sheet.namespaces, nesting: nesting.borrow(), xml: sheet.cx.xml }.parse(p)
    }

    fn at_rule(&mut self, raw: RawAtRule<'_>, parent: Option<RuleId>, place: &Place) -> Result<RuleId, RuleError> {
        let name = raw.name.to_ascii_lowercase();
        if let Some(block) = raw.block
            && let Some((rule, inner)) = self.group(&name, raw.prelude, place)
        {
            let id = self.sheet.add(parent, rule.ok_or(RuleError::Syntax)?);
            self.contents(block, id, inner.as_ref().unwrap_or(place));
            return Ok(id);
        }
        let rule = self.leaf(&name, &raw).ok_or(RuleError::Syntax)?;
        // Dentro de una regla de estilo solo caben las que agrupan, y estas dos no caben dentro de ninguna.
        if place.in_style || (parent.is_some() && matches!(rule, Rule::Import(_) | Rule::Namespace(_))) {
            return Err(RuleError::HierarchyRequest);
        }
        let id = self.sheet.add(parent, rule);
        if let (Rule::Keyframes(_), Some(block)) = (self.sheet.rule(id), raw.block) {
            for item in rule_items(block) {
                if let Some(frame) = self.keyframe(item, id) {
                    self.sheet.node_mut(id).children.push(frame);
                }
            }
        }
        Ok(id)
    }

    /// Reglas que no contienen a otras, y `@keyframes` sin sus fotogramas.
    fn leaf(&self, name: &str, raw: &RawAtRule<'_>) -> Option<Rule> {
        let mut p = raw.prelude;
        Some(match (name, raw.block) {
            ("layer", None) => Rule::LayerStatement(p.comma_list(LayerName::parse)?),
            ("import", None) => Rule::Import(import(p, &self.sheet.cx)?),
            ("namespace", None) => Rule::Namespace(namespace(p)?),
            ("font-face", Some(block)) => {
                p.finish()?;
                Rule::FontFace(FontFaceRule::parse(block, &self.sheet.cx))
            }
            ("keyframes" | "-webkit-keyframes", Some(_)) => {
                Rule::Keyframes(KeyframesRule { name: keyframes_name(p)?, prefixed: name.starts_with('-') })
            }
            ("property", Some(block)) => Rule::Property(property(p, block)?),
            ("counter-style", Some(block)) => Rule::CounterStyle(CounterStyleRule::parse(p, block)?),
            ("page", Some(block)) => {
                let selector = page_selector(p)?.into();
                let declarations = DeclarationBlock::from_list(self.plain_declarations(block, |_| true));
                Rule::Page(PageRule { selector, declarations })
            }
            ("position-try", Some(block)) => {
                let name = DashedIdent::parse(&mut p, &self.sheet.cx)?;
                p.finish()?;
                let list = self.plain_declarations(block, |raw| {
                    !raw.important && PropertyName::from_name(raw.name).is_some_and(PositionTryRule::admits)
                });
                Rule::PositionTry(PositionTryRule { name, declarations: Arc::new(DeclarationBlock::from_list(list)) })
            }
            _ => return None,
        })
    }

    /// Reglas que contienen a otras. `None` si no es una de ellas y `Some((None, …))` si está mal escrita. Lo segundo es qué se admite
    /// dentro, si no es lo mismo que fuera.
    #[allow(clippy::type_complexity)]
    fn group(&mut self, name: &str, prelude: Parser<'_>, place: &Place) -> Option<(Option<Rule>, Option<Place>)> {
        let mut p = prelude;
        let rule = match name {
            "media" => Some(Rule::Media(MediaList::from_parser(p))),
            "supports" => evaluate_supports(p, &self.sheet.namespaces)
                .map(|holds| Rule::Supports(SupportsRule { condition: collapse_spaces(p.text()).into(), holds })),
            "container" => {
                let conditions: Option<Vec<ContainerCondition>> =
                    p.split_commas().into_iter().map(ContainerCondition::parse).collect();
                conditions.map(|conditions| Rule::Container(ContainerRule { conditions: conditions.into() }))
            }
            "layer" if p.is_done() => Some(Rule::Layer(None)),
            "layer" => LayerName::parse(&mut p).filter(|_| p.is_done()).map(|name| Rule::Layer(Some(name))),
            "starting-style" => p.is_done().then_some(Rule::StartingStyle),
            "scope" => {
                return Some((self.scope(p, place).map(Rule::Scope), Some(Place::scoped(place.in_style))));
            }
            _ => return None,
        };
        Some((rule, None))
    }

    fn scope(&mut self, mut p: Parser<'_>, place: &Place) -> Option<ScopeRule> {
        let plain = |list: &SelectorList| list.selectors().iter().all(|s| s.pseudo_element().is_none());
        let start = match p.block(&Token::OpenParen) {
            Some(inside) => Some(self.selectors(inside, &place.nesting).filter(plain)?),
            None => None,
        };
        let end = if p.keyword("to") {
            let inside = p.block(&Token::OpenParen)?;
            Some(self.selectors(inside, &OwnedNesting::Scope).filter(plain)?)
        } else {
            None
        };
        p.finish()?;
        Some(ScopeRule { start, end })
    }

    /// Un fotograma de un `@keyframes`.
    pub fn keyframe(&mut self, item: BlockItem<'_>, parent: RuleId) -> Option<RuleId> {
        let BlockItem::Qualified(raw) = item else { return None };
        let mut prelude = raw.prelude;
        let offsets = prelude.comma_list(|p| {
            if p.keyword("from") {
                return Some(0.0);
            }
            if p.keyword("to") {
                return Some(1.0);
            }
            match p.next() {
                Some(Token::Percentage(n)) if (0.0..=100.0).contains(&n.value) => Some((n.value / 100.0) as f32),
                _ => None,
            }
        })?;
        // La importancia no significa nada en un fotograma.
        let list = self.plain_declarations(raw.block, |raw| {
            !raw.important && PropertyName::from_name(raw.name).is_none_or(fits_in_keyframe)
        });
        let declarations = Arc::new(DeclarationBlock::from_list(list));
        Some(self.sheet.add(Some(parent), Rule::Keyframe(KeyframeRule { offsets, declarations })))
    }

    /// Las declaraciones de un bloque en el que no hay reglas anidadas.
    fn plain_declarations(&self, block: Parser<'_>, keep: impl Fn(&RawDeclaration<'_>) -> bool) -> Vec<Declaration> {
        let mut list = Vec::new();
        for raw in declarations(block).filter(keep) {
            parse_declaration(raw.name, raw.value, raw.important, &self.sheet.cx, &mut list);
        }
        list
    }
}

/// Verdadero si una propiedad cabe en un fotograma: una animación no puede cambiar otras animaciones.
fn fits_in_keyframe(property: PropertyName) -> bool {
    use LonghandId as Id;
    !matches!(
        property,
        PropertyName::Shorthand(ShorthandId::Animation)
            | PropertyName::Longhand(
                Id::AnimationName
                    | Id::AnimationDuration
                    | Id::AnimationDelay
                    | Id::AnimationDirection
                    | Id::AnimationFillMode
                    | Id::AnimationIterationCount
                    | Id::AnimationPlayState
            )
    )
}

/// Deja un solo espacio donde haya varios.
fn collapse_spaces(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

/// `"a.css"`, `url(a.css)` o `url("a.css")`.
fn address(p: &mut Parser<'_>) -> Option<Box<str>> {
    if let Some(text) = p.string() {
        return Some(text.into());
    }
    if let Some(mut args) = p.function_named("url") {
        let text = args.string()?;
        args.finish()?;
        return Some(text.into());
    }
    if let Token::Url(text) = p.next()? { Some((&**text).into()) } else { None }
}

fn import(mut p: Parser<'_>, cx: &ParseContext) -> Option<ImportRule> {
    let href = address(&mut p)?;
    let layer = if p.keyword("layer") {
        Some(None)
    } else {
        // `layer()` sin nombre no es una capa: acaba siendo una consulta de medios que nadie entiende.
        p.attempt(|p| {
            let mut args = p.function_named("layer")?;
            LayerName::parse(&mut args).filter(|_| args.is_done())
        })
        .map(Some)
    };
    let supports = match p.function_named("supports") {
        Some(inside) => {
            // Los `@namespace` van detrás, así que aquí no hay ninguno. Si no es una condición, es una declaración, y tiene que
            // entenderse: Chromium descarta la regla entera cuando no.
            let holds = evaluate_supports(inside, Namespaces::NONE)
                .or_else(|| evaluate_supports_test(inside, Namespaces::NONE).then_some(true))?;
            Some(SupportsRule { condition: inside.text().into(), holds })
        }
        None => None,
    };
    let media = MediaList::from_parser(p);
    let url = SpecifiedUrl::new(&href, cx).computed();
    Some(ImportRule { url, href, layer, supports, media, sheet: None })
}

/// Las páginas de un `@page`: un nombre, una posición o las dos cosas juntas, como `carta:first`. La norma admite más de una, pero
/// ningún navegador.
fn page_selector(mut p: Parser<'_>) -> Option<String> {
    let mut out = String::new();
    p.skip_space();
    if let Some(Token::Ident(name)) = p.peek_raw() {
        p.next_raw();
        serialize_identifier(&mut out, name);
    }
    if p.peek_raw() == Some(&Token::Colon) {
        p.next_raw();
        let Some(Token::Ident(word)) = p.next_raw() else { return None };
        out.push(':');
        out.push_str(["first", "left", "right"].iter().find(|known| known.eq_ignore_ascii_case(word))?);
    }
    p.finish()?;
    Some(out)
}

fn namespace(mut p: Parser<'_>) -> Option<NamespaceRule> {
    let prefix = p.ident().map(Into::into);
    let url = address(&mut p)?;
    p.finish()?;
    Some(NamespaceRule { prefix, url })
}

fn keyframes_name(mut p: Parser<'_>) -> Option<Arc<str>> {
    let name = match p.string() {
        Some(text) => text.into(),
        None => CustomIdent::parse_except(&mut p, &["none"])?.0,
    };
    p.finish()?;
    Some(name).filter(|name| !name.is_empty())
}

fn property(mut p: Parser<'_>, block: Parser<'_>) -> Option<PropertyRule> {
    let name = p.ident()?;
    p.finish()?;
    let (mut syntax, mut inherits, mut initial) = (None, None, None);
    for raw in declarations(block).filter(|raw| !raw.important) {
        let mut value = raw.value;
        match &*raw.name.to_ascii_lowercase() {
            "syntax" => syntax = value.string().filter(|_| value.is_done()).map(str::to_owned).or(syntax),
            "inherits" => match value.ident().filter(|_| value.is_done()) {
                Some(word) if word.eq_ignore_ascii_case("true") => inherits = Some(true),
                Some(word) if word.eq_ignore_ascii_case("false") => inherits = Some(false),
                _ => {}
            },
            "initial-value" if is_any_value(value) && !has_loose_end(value) => {
                initial = Some(value.text().to_owned()).filter(|text| !text.is_empty());
            }
            _ => {}
        }
    }
    let syntax = syntax?;
    let property = RegisteredProperty::new(name, &syntax, inherits?, initial.as_deref())?;
    Some(PropertyRule { property, syntax: syntax.into(), initial_value: initial.map(Into::into) })
}
