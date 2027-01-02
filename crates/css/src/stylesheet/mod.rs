//! Hojas de estilos: un árbol de reglas que se puede consultar y cambiar (CSSOM 1 §6).

mod counter_style;
mod font_face;
mod parse;
mod rule;
mod write;

use std::fmt;
use std::sync::Arc;

pub use counter_style::{CounterStyleRule, CounterSystem};
pub use font_face::{FontDisplay, FontFace, FontFaceRule, FontFaceStyle, FontSource};
pub use rule::{
    ContainerRule, ImportRule, KeyframeRule, KeyframesRule, LayerName, NamespaceRule, PageRule, PositionTryRule,
    PropertyRule, Rule, ScopeRule, StyleRule, SupportsRule,
};

use parse::{Builder, Place};

use crate::conditions::MediaList;
use crate::context::ParseContext;
use crate::declarations::DeclarationBlock;
use crate::selectors::{Namespaces, Nesting, SelectorContext, SelectorList};
use crate::syntax::{single_rule, with_parser};

/// Identificador de una regla dentro de su hoja. Sigue valiendo aunque la regla se quite: quien la tenga puede seguir leyéndola.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RuleId(u32);

impl RuleId {
    /// Su número, para guardarlo fuera de Rust.
    pub fn number(self) -> u32 {
        self.0
    }

    /// La regla con ese número. Solo vale con uno que haya dado [`number`](Self::number) en la misma hoja.
    pub fn from_number(number: u32) -> RuleId {
        RuleId(number)
    }
}

#[derive(Debug, Clone)]
struct Node {
    parent: Option<RuleId>,
    rule: Rule,
    children: Vec<RuleId>,
}

/// Una hoja de estilos.
///
/// ```
/// use faro_css::{ParseContext, Rule, Stylesheet};
///
/// let mut sheet = Stylesheet::parse("@media print { p { color: red } } b { margin: 0 }", &ParseContext::default());
/// let [media, bold] = *sheet.rules() else { panic!() };
/// assert!(matches!(sheet.rule(media), Rule::Media(_)));
/// assert_eq!(sheet.css_text(bold), "b { margin: 0px; }");
/// sheet.insert_rule(Some(media), "i { color: blue }", 1).unwrap();
/// assert_eq!(sheet.children(media).len(), 2);
/// ```
#[derive(Debug, Clone, Default)]
pub struct Stylesheet {
    nodes: Vec<Node>,
    top: Vec<RuleId>,
    namespaces: Namespaces,
    cx: ParseContext,
    /// Cuántas hojas hay una dentro de otra a partir de esta.
    imported_depth: usize,
}

/// Reglas unas dentro de otras, y hojas que importan a otras que importan a otras. Las dos cosas se recorren con recursión, y sin tope
/// un guion que las fuera metiendo de una en una agotaría la pila.
const MAX_DEPTH: usize = 128;

/// Por qué no se puede añadir o quitar una regla. Cada caso es una excepción del DOM con ese nombre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleError {
    /// `SyntaxError`: el texto no es una regla, o es más de una.
    Syntax,
    /// `IndexSizeError`: esa posición no existe.
    IndexSize,
    /// `HierarchyRequestError`: esa regla no puede ir ahí.
    HierarchyRequest,
    /// `InvalidStateError`: hay reglas que dependen de los prefijos de `@namespace` que hay, o uno no puede ir ahí.
    InvalidState,
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RuleError::Syntax => "el texto no es exactamente una regla",
            RuleError::IndexSize => "no hay ninguna regla en esa posición",
            RuleError::HierarchyRequest => "esa regla no puede ir en ese sitio",
            RuleError::InvalidState => "no se puede cambiar @namespace cuando ya hay otras reglas",
        })
    }
}

impl std::error::Error for RuleError {}

impl Stylesheet {
    /// Analiza una hoja. Nunca falla: lo que no se entiende se salta, como manda la norma.
    pub fn parse(text: &str, cx: &ParseContext) -> Stylesheet {
        let mut sheet = Stylesheet { cx: cx.clone(), ..Stylesheet::default() };
        with_parser(text, |p| Builder { sheet: &mut sheet }.sheet(*p));
        sheet
    }

    /// Las reglas del primer nivel.
    pub fn rules(&self) -> &[RuleId] {
        &self.top
    }

    /// Las reglas que hay dentro de otra.
    pub fn children(&self, id: RuleId) -> &[RuleId] {
        &self.node(id).children
    }

    /// La regla que contiene a esta, si no está en el primer nivel.
    pub fn parent(&self, id: RuleId) -> Option<RuleId> {
        self.node(id).parent
    }

    /// Una regla.
    pub fn rule(&self, id: RuleId) -> &Rule {
        &self.node(id).rule
    }

    /// Con qué licencias se analizó, que son las que hay que dar a [`DeclarationBlock::set_property`] en sus reglas.
    pub fn context(&self) -> &ParseContext {
        &self.cx
    }

    fn node(&self, id: RuleId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    fn node_mut(&mut self, id: RuleId) -> &mut Node {
        &mut self.nodes[id.0 as usize]
    }

    /// Guarda una regla suelta: quien la crea la pone en su sitio.
    fn add(&mut self, parent: Option<RuleId>, rule: Rule) -> RuleId {
        let id = RuleId(u32::try_from(self.nodes.len()).expect("una hoja no llega a cuatro mil millones de reglas"));
        self.nodes.push(Node { parent, rule, children: Vec::new() });
        id
    }

    fn siblings(&mut self, parent: Option<RuleId>) -> &mut Vec<RuleId> {
        match parent {
            Some(parent) => &mut self.node_mut(parent).children,
            None => &mut self.top,
        }
    }

    /// Las declaraciones de una regla, si las tiene.
    pub fn declarations(&self, id: RuleId) -> Option<&DeclarationBlock> {
        match self.rule(id) {
            Rule::Style(rule) => Some(&rule.declarations),
            Rule::NestedDeclarations(declarations) => Some(declarations),
            Rule::Keyframe(rule) => Some(&rule.declarations),
            Rule::Page(rule) => Some(&rule.declarations),
            Rule::PositionTry(rule) => Some(&rule.declarations),
            _ => None,
        }
    }

    /// Las declaraciones de una regla, para cambiarlas.
    pub fn declarations_mut(&mut self, id: RuleId) -> Option<&mut DeclarationBlock> {
        match &mut self.node_mut(id).rule {
            Rule::Style(rule) => Some(Arc::make_mut(&mut rule.declarations)),
            Rule::NestedDeclarations(declarations) => Some(Arc::make_mut(declarations)),
            Rule::Keyframe(rule) => Some(Arc::make_mut(&mut rule.declarations)),
            Rule::Page(rule) => Some(&mut rule.declarations),
            Rule::PositionTry(rule) => Some(Arc::make_mut(&mut rule.declarations)),
            _ => None,
        }
    }

    /// La lista de medios de un `@media` o de un `@import`, para cambiarla.
    pub fn media_mut(&mut self, id: RuleId) -> Option<&mut MediaList> {
        match &mut self.node_mut(id).rule {
            Rule::Media(media) => Some(media),
            Rule::Import(rule) => Some(&mut rule.media),
            _ => None,
        }
    }

    /// Los descriptores de un `@font-face`, para cambiarlos.
    pub fn font_face_mut(&mut self, id: RuleId) -> Option<&mut FontFaceRule> {
        if let Rule::FontFace(rule) = &mut self.node_mut(id).rule { Some(rule) } else { None }
    }

    /// Cambia los selectores de una regla de estilo. Devuelve si el texto era válido; si no, todo se queda como estaba.
    pub fn set_selector_text(&mut self, id: RuleId, text: &str) -> bool {
        if !matches!(self.rule(id), Rule::Style(_)) {
            return false;
        }
        let Some(selectors) = self.parse_selectors(self.parent(id), text) else { return false };
        if let Rule::Style(rule) = &mut self.node_mut(id).rule {
            rule.selectors = selectors;
        }
        self.refresh_nested(id);
        true
    }

    /// Vuelve a analizar los selectores que cuelgan de una regla: los suyos llevan dentro los de ella.
    fn refresh_nested(&mut self, id: RuleId) {
        let mut pending = self.children(id).to_vec();
        while let Some(child) = pending.pop() {
            if let Rule::Style(rule) = self.rule(child) {
                let text = rule.selectors.to_string();
                if let Some(selectors) = self.parse_selectors(self.parent(child), &text)
                    && let Rule::Style(rule) = &mut self.node_mut(child).rule
                {
                    rule.selectors = selectors;
                }
            }
            pending.extend_from_slice(self.children(child));
        }
    }

    fn parse_selectors(&self, parent: Option<RuleId>, text: &str) -> Option<SelectorList> {
        let nesting = self.place(parent).nesting;
        let cx = SelectorContext { namespaces: &self.namespaces, nesting: nesting.borrow(), xml: self.cx.xml };
        with_parser(text, |p| cx.parse(*p))
    }

    /// Qué se admite dentro de una regla.
    fn place(&self, parent: Option<RuleId>) -> Place {
        let mut at = parent;
        while let Some(id) = at {
            match self.rule(id) {
                Rule::Style(rule) => return Place::nested_in(&rule.selectors),
                Rule::Scope(_) => {
                    let outside = self.place(self.parent(id));
                    return Place::scoped(outside.in_style);
                }
                _ => at = self.parent(id),
            }
        }
        Place::TOP
    }

    /// Añade una regla: `insertRule()`. Sin `parent`, en el primer nivel. Donde caben declaraciones sueltas, también vale un texto que
    /// solo lleve declaraciones.
    ///
    /// No se puede meter nada a más de 128 niveles, los mismos que se leen de un texto.
    pub fn insert_rule(&mut self, parent: Option<RuleId>, text: &str, index: usize) -> Result<RuleId, RuleError> {
        let depth = std::iter::successors(parent, |id| self.parent(*id)).take(MAX_DEPTH).count();
        if depth == MAX_DEPTH || matches!(parent.map(|id| self.rule(id)), Some(Rule::Keyframes(_))) {
            return Err(RuleError::HierarchyRequest);
        }
        if index > self.siblings(parent).len() {
            return Err(RuleError::IndexSize);
        }
        let place = self.place(parent);
        let id = with_parser(text, |p| Builder { sheet: self }.single(*p, parent, &place))?;
        if parent.is_none() {
            self.check_order(id, index)?;
        }
        if let Rule::Namespace(rule) = self.rule(id) {
            let rule = rule.clone();
            self.namespaces.declare(rule.prefix.as_deref(), &rule.url);
        }
        self.siblings(parent).insert(index, id);
        Ok(id)
    }

    /// Cuántas reglas del primer nivel hay en cada uno de los tramos por los que empieza una hoja: los `@layer` sin bloque que van
    /// delante de los otros dos, los `@import` y los `@namespace`.
    fn head(&self) -> [usize; 3] {
        let run = |from: usize, kind: fn(&Rule) -> bool| {
            self.top[from..].iter().take_while(|id| kind(self.rule(**id))).count()
        };
        let layers = run(0, |rule| matches!(rule, Rule::LayerStatement(_)));
        let imports = run(layers, |rule| matches!(rule, Rule::Import(_)));
        let namespaces = run(layers + imports, |rule| matches!(rule, Rule::Namespace(_)));
        // Sin nada que importar ni prefijos detrás, son reglas como las demás.
        if imports + namespaces == 0 { [0; 3] } else { [layers, imports, namespaces] }
    }

    /// Comprueba que una regla puede ir en ese lugar del primer nivel.
    fn check_order(&self, id: RuleId, index: usize) -> Result<(), RuleError> {
        let head = self.head();
        let (own, error) = match self.rule(id) {
            Rule::LayerStatement(_) => (Some(0), RuleError::HierarchyRequest),
            Rule::Import(_) => (Some(1), RuleError::HierarchyRequest),
            // Las reglas que ya hay se leyeron sin ese prefijo.
            Rule::Namespace(_) if self.top.len() > head.iter().sum() => return Err(RuleError::InvalidState),
            Rule::Namespace(_) => (Some(2), RuleError::InvalidState),
            _ => (None, RuleError::HierarchyRequest),
        };
        let mut start = 0;
        for (stretch, len) in head.into_iter().enumerate() {
            let end = start + len;
            if index < end || (index == end && own == Some(stretch)) {
                return if own == Some(stretch) { Ok(()) } else { Err(error) };
            }
            start = end;
        }
        // Entre las demás cabe cualquiera menos esas dos.
        if own.is_none_or(|own| own == 0) { Ok(()) } else { Err(error) }
    }

    /// Quita una regla: `deleteRule()`. Sigue existiendo para quien tenga su identificador.
    pub fn delete_rule(&mut self, parent: Option<RuleId>, index: usize) -> Result<(), RuleError> {
        let id = *self.siblings(parent).get(index).ok_or(RuleError::IndexSize)?;
        if matches!(self.rule(id), Rule::Namespace(_)) && self.top.len() > self.head().iter().sum() {
            return Err(RuleError::InvalidState);
        }
        self.siblings(parent).remove(index);
        self.node_mut(id).parent = None;
        Ok(())
    }

    /// Añade un fotograma a un `@keyframes`: `appendRule()`. No hace nada si no se entiende.
    pub fn append_keyframe(&mut self, keyframes: RuleId, text: &str) -> Option<RuleId> {
        if !matches!(self.rule(keyframes), Rule::Keyframes(_)) {
            return None;
        }
        let id = with_parser(text, |p| Builder { sheet: self }.keyframe(single_rule(*p)?, keyframes))?;
        self.siblings(Some(keyframes)).push(id);
        Some(id)
    }

    /// Las hojas que esta importa y que hay que ir a buscar. Las que piden un `supports()` que no se cumple no salen.
    pub fn imports(&self) -> impl Iterator<Item = (RuleId, &ImportRule)> {
        self.top.iter().filter_map(|id| match self.rule(*id) {
            Rule::Import(rule) if rule.supports.as_ref().is_none_or(|rule| rule.holds) => Some((*id, rule)),
            _ => None,
        })
    }

    /// Entrega la hoja que pedía un `@import`, con las que importe ella ya puestas. Dice si se ha aceptado: una que lleve debajo una
    /// cadena de 128 hojas no se admite.
    pub fn set_imported(&mut self, id: RuleId, sheet: Stylesheet) -> bool {
        let depth = sheet.imported_depth + 1;
        let Rule::Import(rule) = &mut self.node_mut(id).rule else { return false };
        if depth > MAX_DEPTH {
            return false;
        }
        rule.sheet = Some(Box::new(sheet));
        self.imported_depth = self.imported_depth.max(depth);
        true
    }

    /// La hoja que llegó para un `@import`, para entregarle a su vez las que pida ella. Quien vaya entregándolas así, de fuera adentro, es quien
    /// tiene que limitar cuántas se encadenan.
    pub fn imported_mut(&mut self, id: RuleId) -> Option<&mut Stylesheet> {
        if let Rule::Import(rule) = &mut self.node_mut(id).rule { rule.sheet.as_deref_mut() } else { None }
    }
}

/// Codificación que declara una hoja con `@charset` (CSS Syntax 3 §3.2). Solo cuenta si son exactamente los primeros bytes.
///
/// ```
/// assert_eq!(faro_css::charset_label(b"@charset \"latin1\"; p {}"), Some("latin1"));
/// assert_eq!(faro_css::charset_label(b"@charset 'latin1'; p {}"), None);
/// ```
pub fn charset_label(bytes: &[u8]) -> Option<&str> {
    let rest = bytes.get(..1024).unwrap_or(bytes).strip_prefix(b"@charset \"")?;
    let end = rest.windows(2).position(|pair| pair == b"\";")?;
    std::str::from_utf8(&rest[..end]).ok()
}

/// Selectores de los que depende `&`, guardados.
#[derive(Debug, Clone)]
pub(crate) enum OwnedNesting {
    None,
    Rule(SelectorList),
    Scope,
}

impl OwnedNesting {
    fn borrow(&self) -> Nesting<'_> {
        match self {
            OwnedNesting::None => Nesting::None,
            OwnedNesting::Rule(list) => Nesting::Rule(list),
            OwnedNesting::Scope => Nesting::Scope,
        }
    }
}
