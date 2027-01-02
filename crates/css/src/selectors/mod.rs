//! Selectores (Selectors 4): qué elementos de un árbol describe un texto como `ul > li:nth-child(2n+1)`.
//!
//! Esta crate no conoce ningún documento. Compara contra lo que implemente [`Element`], y así sirve igual para la cascada, para
//! `querySelector` y para las pruebas.

mod bloom;
mod element;
mod invalidation;
mod matching;
mod nth;
mod parse;
mod pseudo;
mod relative;
mod scope;
mod write;

use std::fmt;
use std::ops::AddAssign;
use std::sync::Arc;

pub use bloom::AncestorFilter;
pub(crate) use bloom::AncestorHashes;
pub(crate) use element::HTML_NAMESPACE;
pub use element::{Element, ElementState, editing};
pub(crate) use invalidation::Triggers;
pub use invalidation::{Change, Effect, Names, Place};
pub use matching::{Finder, Matcher};
pub(crate) use matching::{Subject, hosts_up_to, matches_attribute, matches_ranges};
use nth::{AnPlusB, NthKind};
pub use parse::Namespaces;
pub(crate) use parse::{Nesting, SelectorContext, supports_selector};
pub use pseudo::PseudoElement;
pub(crate) use pseudo::PseudoElementSelector;
pub(crate) use scope::{Roots, ScopeChain};

/// Peso de un selector en la cascada: primero cuentan los id, luego las clases y al final las etiquetas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Specificity {
    /// Selectores de id.
    pub ids: u16,
    /// Clases, atributos y pseudoclases.
    pub classes: u16,
    /// Etiquetas y pseudoelementos.
    pub types: u16,
}

impl Specificity {
    const ID: Specificity = Specificity { ids: 1, classes: 0, types: 0 };
    const CLASS: Specificity = Specificity { ids: 0, classes: 1, types: 0 };
    const TYPE: Specificity = Specificity { ids: 0, classes: 0, types: 1 };
}

impl AddAssign for Specificity {
    fn add_assign(&mut self, other: Specificity) {
        self.ids = self.ids.saturating_add(other.ids);
        self.classes = self.classes.saturating_add(other.classes);
        self.types = self.types.saturating_add(other.types);
    }
}

/// Lista de selectores separados por comas, ya analizada. Copiarla no cuesta nada.
#[derive(Clone, PartialEq)]
pub struct SelectorList(Arc<List>);

#[derive(PartialEq)]
struct List {
    selectors: Box<[Selector]>,
    /// La mayor de todas, que es la que cuenta en `:is()`, `:not()` y `&`.
    specificity: Specificity,
    cost: Cost,
}

/// El texto no es un selector válido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidSelector(String);

impl fmt::Display for InvalidSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "«{}» no es un selector válido", self.0)
    }
}

impl std::error::Error for InvalidSelector {}

impl FromIterator<Selector> for SelectorList {
    fn from_iter<I: IntoIterator<Item = Selector>>(selectors: I) -> SelectorList {
        let selectors: Box<[Selector]> = selectors.into_iter().collect();
        let specificity = selectors.iter().map(|s| s.specificity).max().unwrap_or_default();
        let cost = selectors.iter().fold(Cost::default(), |all, selector| Cost {
            size: all.size.saturating_add(selector.cost.size),
            reach: all.reach.max(selector.cost.reach),
            has_scope: all.has_scope || selector.cost.has_scope,
            needs_every_scope: all.needs_every_scope || selector.cost.needs_every_scope,
            has_host: all.has_host || selector.cost.has_host,
        });
        SelectorList(Arc::new(List { selectors, specificity, cost }))
    }
}

impl SelectorList {
    /// Analiza un texto como hacen `querySelector`, `matches` y `closest`, donde no hay prefijos de espacios de nombres.
    ///
    /// ```
    /// use faro_css::SelectorList;
    ///
    /// let list = SelectorList::parse("UL>li:NTH-CHILD( odd ), a[href = x]").unwrap();
    /// assert_eq!(list.to_string(), "ul > li:nth-child(2n+1), a[href=\"x\"]");
    /// assert!(SelectorList::parse("ul > > li").is_err());
    /// ```
    pub fn parse(text: &str) -> Result<SelectorList, InvalidSelector> {
        crate::syntax::with_parser(text, |p| SelectorContext::default().parse(*p))
            .ok_or_else(|| InvalidSelector(text.chars().take(200).collect()))
    }

    /// Especificidad de cada selector de la lista, en el orden en que se escribieron.
    pub fn specificities(&self) -> impl Iterator<Item = Specificity> {
        self.selectors().iter().map(|selector| selector.specificity)
    }

    pub(crate) fn selectors(&self) -> &[Selector] {
        &self.0.selectors
    }

    /// El resultado depende de cuál sea la raíz del ámbito.
    pub(crate) fn has_scope(&self) -> bool {
        self.0.cost.has_scope
    }

    /// En alguna parte señala al anfitrión de la sombra: el resultado depende de desde cuál se pregunte.
    pub fn has_host(&self) -> bool {
        self.0.cost.has_host
    }

    /// De todas las raíces posibles basta con mirar la más lejana.
    pub(crate) fn needs_only_farthest_scope(&self) -> bool {
        !self.0.cost.needs_every_scope
    }

    /// Los que representan a un elemento, que son los que valen para `&`: `a::before` no representa a nadie.
    pub(crate) fn without_pseudo_elements(&self) -> SelectorList {
        let plain = |selector: &&Selector| selector.pseudo_element().is_none();
        if self.selectors().iter().all(|selector| plain(&selector)) {
            return self.clone();
        }
        self.selectors().iter().filter(plain).cloned().collect()
    }

    /// Identidad de la lista mientras siga viva: sirve para apuntar resultados.
    fn address(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}

impl fmt::Debug for SelectorList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SelectorList({self})")
    }
}

/// Un selector completo: `ul > li.a:hover`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Selector {
    /// De derecha a izquierda, que es como se compara: el primero describe al propio elemento. Nunca está vacío.
    compounds: Box<[Compound]>,
    pub specificity: Specificity,
    cost: Cost,
}

/// Medidas de un selector, o de una lista entera, contando los que lleva dentro y los de la regla que lo contiene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Cost {
    /// Condiciones en total.
    size: u32,
    /// Partes separadas por combinadores en el camino más largo hacia dentro. Comparar gasta pila por cada una.
    reach: u32,
    /// En alguna parte dice `:scope`, aunque sea sin escribirlo: el resultado depende de cuál sea.
    has_scope: bool,
    /// Y no basta con que esté por encima de todo lo demás: lo que vale con una raíz puede no valer con otra más lejana.
    needs_every_scope: bool,
    /// En alguna parte dice `:host`.
    has_host: bool,
}

impl Selector {
    /// De derecha a izquierda.
    pub fn compounds(&self) -> &[Compound] {
        &self.compounds
    }

    /// La parte que describe al propio elemento.
    pub fn subject(&self) -> &Compound {
        &self.compounds[0]
    }

    /// El resultado depende de cuál sea la raíz del ámbito.
    pub fn has_scope(&self) -> bool {
        self.cost.has_scope
    }

    /// De la raíz del ámbito solo dice que está por encima, así que si casa con una también casa con cualquiera más lejana.
    pub fn is_below_scope(&self) -> bool {
        self.cost.has_scope && !self.cost.needs_every_scope
    }

    /// El pseudoelemento al que se aplica, si no es al propio elemento.
    pub fn pseudo_element(&self) -> Option<&PseudoElementSelector> {
        self.subject().simples.iter().rev().find_map(|simple| match simple {
            Simple::PseudoElement(pseudo) => Some(&**pseudo),
            _ => None,
        })
    }
}

/// Condiciones sobre un mismo elemento: `li.a:hover`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Compound {
    pub simples: Box<[Simple]>,
    /// Qué relación tiene con el que se escribió a su izquierda, o `None` si es el primero.
    pub combinator: Option<Combinator>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Combinator {
    Descendant,
    Child,
    NextSibling,
    LaterSibling,
}

impl Combinator {
    fn is_sibling(self) -> bool {
        matches!(self, Combinator::NextSibling | Combinator::LaterSibling)
    }
}

/// Una sola condición.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Simple {
    Type(Box<TypeSelector>),
    Id(Box<str>),
    Class(Box<str>),
    Attribute(Box<AttributeSelector>),
    /// Pseudoclase sin argumentos, con el nombre que se escribió: varias tienen alias.
    PseudoClass(&'static str, PseudoClass),
    Nth(Box<Nth>),
    /// `:is()` y `:-webkit-any()`.
    Is(&'static str, SelectorList),
    Where(SelectorList),
    Not(SelectorList),
    /// `:has()`: cada selector empieza en [`Simple::Anchor`].
    Has(SelectorList),
    Lang(Box<[Box<str>]>),
    Dir(Box<str>),
    /// `:host()` o, con `context`, `:host-context()`.
    HostMatching {
        argument: SelectorList,
        context: bool,
    },
    /// Pseudoclase con argumentos que se entiende pero que aquí nunca se cumple. Guarda su texto.
    Never(Box<str>),
    /// `&`: los selectores de la regla que contiene a esta. Fuera de una regla anidada equivale a `:scope`.
    Nesting(Option<SelectorList>),
    /// El elemento del que cuelga un `:has()`. No se escribe.
    Anchor,
    /// La raíz del ámbito, cuando en un `@scope` se escribe `> p`. Ni se escribe ni pesa.
    ImplicitScope,
    PseudoElement(Box<PseudoElementSelector>),
}

/// `svg|a`, `*`…
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TypeSelector {
    /// Lo que se escribió delante de la barra. Vacío en `|a`.
    prefix: Option<Box<str>>,
    /// Espacio de nombres exigido: `None` es cualquiera y vacío, ninguno.
    namespace: Option<Arc<str>>,
    /// `None` es `*`. En minúsculas si la hoja es de un documento HTML.
    pub name: Option<Box<str>>,
    /// No se escribió: lo impone el espacio de nombres por defecto.
    implicit: bool,
}

impl TypeSelector {
    /// Exige un espacio de nombres.
    pub fn has_namespace(&self) -> bool {
        self.namespace.is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AttributeSelector {
    prefix: Option<Box<str>>,
    /// `None` es cualquiera y vacío, ninguno.
    namespace: Option<Arc<str>>,
    pub name: Box<str>,
    /// Sin comparación, basta con que exista.
    test: Option<(AttributeOperator, Box<str>)>,
    case: AttributeCase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttributeOperator {
    /// `=`
    Equals,
    /// `~=`: una de las palabras.
    Includes,
    /// `|=`: el valor, o empieza por él y un guion.
    Dash,
    /// `^=`
    Prefix,
    /// `$=`
    Suffix,
    /// `*=`
    Substring,
}

/// Cómo se comparan las letras del valor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttributeCase {
    /// Como manda HTML: distinguiéndolas, salvo en unos cuantos atributos antiguos.
    ByDocument,
    /// Con `i`.
    Insensitive,
    /// Con `s`.
    Sensitive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PseudoClass {
    /// Está en alguno de estos estados.
    State(ElementState),
    /// Elemento de HTML en el que no se puede escribir.
    ReadOnly,
    Root,
    Scope,
    Empty,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    Host,
    /// Se entiende, pero aquí nunca se cumple.
    Never,
}

/// `:nth-child(2n+1 of .a)` y parientes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Nth {
    kind: NthKind,
    formula: AnPlusB,
    of: Option<SelectorList>,
}
