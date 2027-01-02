//! ¿Casa este selector con este elemento?

use faro_base::hash::HashMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::nth::{NthCache, NthKind};
use super::scope::Scopes;
use super::{
    AttributeCase, AttributeOperator, AttributeSelector, Combinator, Compound, Element, ElementState, Nth, PseudoClass,
    PseudoElementSelector, Selector, SelectorList, Simple, TypeSelector,
};
use crate::selectors::element::HTML_NAMESPACE;
use crate::values::Direction;

/// Compara selectores con elementos y recuerda lo que más cuesta: los puestos de `:nth-child()`, las búsquedas de `:has()`, en qué ámbitos está cada
/// uno y qué idioma habla.
///
/// Lo recordado deja de valer en cuanto cambia el documento o se quita una hoja: se hace uno nuevo en cada recorrido, o se llama a
/// [`Matcher::clear`].
#[derive(Debug, Default)]
pub struct Matcher {
    quirks: bool,
    nth: RefCell<NthCache>,
    pub(super) has: RefCell<HashMap<Question, bool>>,
    /// Las respuestas de `:has()` de las que depende algún estilo. Estas no se olvidan aunque cambie el documento.
    pub(super) watched: RefCell<HashMap<Question, (SelectorList, bool)>>,
    /// Ha habido demasiadas para apuntarlas todas.
    pub(super) lost_count: Cell<bool>,
    /// Qué partes de un `:has(…)` se encuentran a partir de cada elemento.
    pub(super) ahead: RefCell<HashMap<Question, bool>>,
    /// Lo mismo de otras listas largas de comparar.
    nested: RefCell<HashMap<Question, bool>>,
    /// Cómo acaba la búsqueda de un hermano o de un antecesor a partir de un elemento, si es larga.
    trails: RefCell<HashMap<Trail, Outcome>>,
    /// En qué ámbitos está cada elemento.
    pub(super) scopes: RefCell<Scopes>,
    /// El idioma de cada uno.
    languages: RefCell<HashMap<usize, Option<Rc<str>>>>,
}

/// Lista de selectores o parte de uno, elemento, ámbito y anfitrión del árbol: la misma hoja puede estar en varios.
pub(super) type Question = (usize, usize, Option<usize>, Option<usize>);

/// Selector, parte de él, elemento desde el que se busca y desde dónde se compara.
type Trail = (usize, usize, usize, Subject);

/// Pasos que se dan buscando un hermano o un antecesor antes de mirar si otro ya hizo el resto del camino.
const SHORT_TRAIL: usize = 32;

/// A partir de cuántas partes seguidas (`a b c`) se recuerda si casa la lista que va entre paréntesis. Con menos se tarda lo mismo en
/// volver a mirarlo, y casi todas las que se escriben tienen una o dos.
const REMEMBERED_REACH: u32 = 3;

/// Respuestas que se guardan de cada clase antes de empezar de nuevo: caben las de cien listas para mil elementos.
const MAX_REMEMBERED: usize = 1 << 17;

/// Se puede escribir en un elemento por su `contenteditable` o por el del más cercano de los que lo contienen y dicen algo. Hay que subir hasta ahí: a los que
/// se parecen ([`Sharing`](crate::cascade::Sharing)) no se les pregunta.
fn is_in_editor<E: Element>(element: &E) -> bool {
    let mut around = std::iter::successors(Some(element.clone()), Element::parent);
    element.namespace() == HTML_NAMESPACE && around.find_map(|element| element.own_editing()).unwrap_or(false)
}

/// Apunta una respuesta. Lo que se recuerda no puede crecer sin fin.
pub(super) fn remember<K: std::hash::Hash + Eq, V: Copy>(known: &RefCell<HashMap<K, V>>, key: K, found: V) -> V {
    let mut known = known.borrow_mut();
    if known.len() >= MAX_REMEMBERED {
        known.clear();
    }
    known.insert(key, found);
    found
}

/// Dónde se está comparando.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Subject {
    /// A qué elemento equivale `:scope`. Si no hay, a la raíz.
    pub(super) scope: Option<usize>,
    /// Anfitrión del árbol de sombra del que son las reglas.
    pub(super) host: Option<usize>,
    /// Elemento del que cuelga el `:has()` que se está probando.
    pub(super) anchor: Option<usize>,
    /// Dentro de los paréntesis de otro selector.
    pub(super) nested: bool,
}

impl Subject {
    pub fn new(scope: Option<usize>, host: Option<usize>) -> Subject {
        Subject { scope, host, anchor: None, nested: false }
    }
}

/// Cómo ha fallado una comparación, que dice desde dónde merece la pena seguir probando. Sin esto, `a b c d e` probaría todas las
/// combinaciones de antecesores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Matched,
    /// Puede salir bien con otro hermano.
    TryAnotherSibling,
    /// Puede salir bien con otro antecesor.
    TryAnotherAncestor,
    /// Nada de lo que quede por probar puede salir bien.
    Failed,
}

impl Matcher {
    /// Uno sin nada recordado. `quirks` es el modo de compatibilidad, en el que las clases y los id no distinguen mayúsculas.
    pub fn new(quirks: bool) -> Matcher {
        Matcher { quirks, ..Matcher::default() }
    }

    /// Olvida lo recordado.
    pub fn clear(&mut self) {
        self.nth.get_mut().clear();
        self.has.get_mut().clear();
        self.ahead.get_mut().clear();
        self.nested.get_mut().clear();
        self.trails.get_mut().clear();
        self.scopes.get_mut().clear();
        self.languages.get_mut().clear();
    }

    /// Verdadero si alguno de los selectores de la lista casa con el elemento, como `element.matches()`. `scope` es a lo que
    /// equivale `:scope`: el elemento desde el que se busca, o la raíz del documento si no se dice.
    pub fn matches<E: Element>(&self, list: &SelectorList, element: &E, scope: Option<&E>) -> bool {
        self.matches_from(list, element, scope, None)
    }

    /// Lo mismo, preguntado desde una sombra: `:host` es su anfitrión.
    pub fn matches_from<E: Element>(
        &self,
        list: &SelectorList,
        element: &E,
        scope: Option<&E>,
        host: Option<&E>,
    ) -> bool {
        self.specificity(list, element, &Subject::new(scope.map(Element::key), host.map(Element::key))).is_some()
    }

    /// La mayor especificidad de los selectores de la lista que casan con el elemento, sin contar los de pseudoelementos.
    pub(crate) fn specificity<E: Element>(
        &self,
        list: &SelectorList,
        element: &E,
        cx: &Subject,
    ) -> Option<super::Specificity> {
        let plain = |s: &&Selector| s.pseudo_element().is_none();
        list.selectors().iter().filter(plain).filter(|s| self.selector(s, element, cx)).map(|s| s.specificity).max()
    }

    /// Verdadero si un selector casa con el elemento. Si acaba en un pseudoelemento, el elemento es el que lo tiene.
    pub(crate) fn selector<E: Element>(&self, selector: &Selector, element: &E, cx: &Subject) -> bool {
        self.selector_by(selector, None, element, cx)
    }

    /// Lo mismo, si se ha llegado al selector por una clase que se sabe que tiene el elemento: esa no se vuelve a buscar entre las suyas.
    pub(crate) fn selector_by<E: Element>(
        &self,
        selector: &Selector,
        class: Option<&str>,
        element: &E,
        cx: &Subject,
    ) -> bool {
        self.from(selector, 0, class, element, cx) == Outcome::Matched
    }

    /// Lo mismo sin mirar más que la parte que describe al elemento.
    pub(crate) fn subject<E: Element>(
        &self,
        selector: &Selector,
        class: Option<&str>,
        element: &E,
        cx: &Subject,
    ) -> bool {
        let compound = selector.subject();
        match self.jump(compound, element, cx) {
            Ok(None) => self.compound_by(compound, class, element, cx),
            Ok(Some(other)) => self.compound(compound, &other, cx),
            Err(()) => false,
        }
    }

    /// El idioma de un elemento: el que diga él o el más cercano de los que lo contienen, también fuera de su árbol de sombra.
    pub(crate) fn language<E: Element>(&self, element: &E) -> Option<Rc<str>> {
        if let Some(known) = self.languages.borrow().get(&element.key()) {
            return known.clone();
        }
        let mut passed = vec![element.key()];
        let mut at = element.clone();
        let found = loop {
            if let Some(own) = at.own_language() {
                break Some(own.into());
            }
            let Some(above) = at.parent().or_else(|| at.containing_host()) else { break None };
            if let Some(known) = self.languages.borrow().get(&above.key()) {
                break known.clone();
            }
            passed.push(above.key());
            at = above;
        };
        let mut languages = self.languages.borrow_mut();
        languages.extend(passed.into_iter().map(|key| (key, found.clone())));
        found
    }

    fn any<E: Element>(&self, list: &SelectorList, element: &E, cx: &Subject) -> bool {
        let cx = Subject { nested: true, ..*cx };
        let compare = || list.selectors().iter().any(|selector| self.selector(selector, element, &cx));
        if list.0.cost.reach < REMEMBERED_REACH {
            return compare();
        }
        // Al volver atrás se repiten las comparaciones de dentro. Con `:is(:is(:is(a b) b) b) b`, o con reglas anidadas así, serían
        // tantas como la hondura del documento elevada al número de paréntesis.
        let key = (list.address(), element.key(), cx.scope, cx.host);
        if let Some(known) = self.nested.borrow().get(&key) {
            return *known;
        }
        remember(&self.nested, key, compare())
    }

    /// Compara las partes de un selector a partir de una, empezando por este elemento y subiendo.
    fn from<E: Element>(
        &self,
        selector: &Selector,
        index: usize,
        class: Option<&str>,
        element: &E,
        cx: &Subject,
    ) -> Outcome {
        let compound = &selector.compounds[index];
        let jumped = match self.jump(compound, element, cx) {
            Ok(jumped) => jumped,
            Err(()) => return Outcome::Failed,
        };
        let (element, class) = jumped.as_ref().map_or((element, class), |other| (other, None));
        if !self.compound_by(compound, class, element, cx) {
            return Outcome::TryAnotherSibling;
        }
        let Some(combinator) = compound.combinator else { return Outcome::Matched };
        if matches!(combinator, Combinator::Child | Combinator::NextSibling) {
            let Some(only) = step(element, combinator, cx) else { return exhausted(combinator) };
            return match (self.from(selector, index + 1, None, &only, cx), combinator) {
                // Con un solo padre no hay más que probar aquí, pero sí más arriba.
                (Outcome::TryAnotherSibling, Combinator::Child) => Outcome::TryAnotherAncestor,
                (outcome, _) => outcome,
            };
        }
        self.search_back(selector, index, element, combinator, cx)
    }

    /// Prueba con todos los hermanos anteriores, o con todos los antecesores.
    ///
    /// Con `a ~ b` y miles de hermanos, cada uno repetiría el camino del que tiene delante. Por eso, si es largo, se apunta cómo acaba.
    fn search_back<E: Element>(
        &self,
        selector: &Selector,
        index: usize,
        element: &E,
        combinator: Combinator,
        cx: &Subject,
    ) -> Outcome {
        let trail = |from: &E| (std::ptr::from_ref(selector) as usize, index, from.key(), *cx);
        let mut at = step(element, combinator, cx);
        let mut steps = 0;
        let outcome = loop {
            let Some(candidate) = at else { break exhausted(combinator) };
            match (self.from(selector, index + 1, None, &candidate, cx), combinator) {
                (outcome @ (Outcome::Matched | Outcome::Failed), _) => break outcome,
                (Outcome::TryAnotherAncestor, Combinator::LaterSibling) => break Outcome::TryAnotherAncestor,
                (Outcome::TryAnotherSibling | Outcome::TryAnotherAncestor, _) => {}
            }
            steps += 1;
            if steps >= SHORT_TRAIL
                && let Some(known) = self.trails.borrow().get(&trail(&candidate))
            {
                break *known;
            }
            at = step(&candidate, combinator, cx);
        };
        if steps >= SHORT_TRAIL { remember(&self.trails, trail(element), outcome) } else { outcome }
    }

    /// Si la parte lleva `::slotted()` o `::part()`, comprueba el elemento y devuelve aquel al que se refiere lo demás.
    fn jump<E: Element>(&self, compound: &Compound, element: &E, cx: &Subject) -> Result<Option<E>, ()> {
        let special = compound.simples.iter().find_map(|simple| match simple {
            Simple::PseudoElement(pseudo) => Some(&**pseudo),
            _ => None,
        });
        match special {
            None | Some(PseudoElementSelector::Named(..)) => Ok(None),
            Some(PseudoElementSelector::Part(names)) => part_host(names, element, cx).map(Some).ok_or(()),
            Some(PseudoElementSelector::Slotted(argument)) => {
                // Un hueco que se enseña en otro no cuenta: en su lugar está lo que él enseña.
                let is_slot = element.local_name() == "slot" && element.containing_host().is_some();
                if is_slot || !self.any(argument, element, cx) {
                    return Err(());
                }
                // Un hueco puede ir dentro de otro: vale el del árbol de esta regla.
                let mut slot = element.assigned_slot();
                while let Some(found) = slot {
                    if found.containing_host().map(|host| host.key()) == cx.host {
                        return Ok(Some(found));
                    }
                    slot = found.assigned_slot();
                }
                Err(())
            }
        }
    }

    pub(super) fn compound<E: Element>(&self, compound: &Compound, element: &E, cx: &Subject) -> bool {
        self.compound_by(compound, None, element, cx)
    }

    /// `class` es una clase que se sabe que tiene el elemento.
    fn compound_by<E: Element>(&self, compound: &Compound, class: Option<&str>, element: &E, cx: &Subject) -> bool {
        if cx.host == Some(element.key()) {
            return self.featureless_host(compound, element, cx);
        }
        // En modo de compatibilidad, `:hover` a secas solo vale para los enlaces: había hojas que lo ponían en todo.
        if self.quirks && !cx.nested && !element.has_state(ElementState::ANY_LINK) {
            let pointer = ElementState::HOVER | ElementState::ACTIVE;
            let quirky = |s: &Simple| matches!(s, Simple::PseudoClass(_, PseudoClass::State(state)) if pointer.intersects(*state));
            if compound.simples.iter().all(quirky) {
                return false;
            }
        }
        let is_known =
            |simple: &Simple| matches!((simple, class), (Simple::Class(asked), Some(known)) if **asked == *known);
        compound.simples.iter().all(|simple| is_known(simple) || self.simple(simple, element, cx))
    }

    /// Al anfitrión, visto desde dentro de su árbol, solo se le puede llamar `:host`. No tiene nombre, ni clases, ni estados:
    /// `:host:hover` no vale nunca y hay que escribir `:host(:hover)`.
    fn featureless_host<E: Element>(&self, compound: &Compound, element: &E, cx: &Subject) -> bool {
        let mut named = false;
        let fits = compound.simples.iter().all(|simple| match simple {
            Simple::PseudoClass(_, PseudoClass::Host)
            | Simple::HostMatching { .. }
            | Simple::Is(..)
            | Simple::Where(_)
            | Simple::Nesting(_)
            | Simple::Anchor
            | Simple::ImplicitScope => {
                named = true;
                self.simple(simple, element, cx)
            }
            // Puede ser la raíz de un `@scope (:host)`.
            Simple::PseudoClass(_, PseudoClass::Scope) => {
                named = true;
                cx.scope == cx.host
            }
            Simple::Has(_) | Simple::PseudoElement(_) => self.simple(simple, element, cx),
            _ => false,
        });
        named && fits
    }

    fn simple<E: Element>(&self, simple: &Simple, element: &E, cx: &Subject) -> bool {
        match simple {
            Simple::Type(selector) => matches_type(selector, element),
            Simple::Id(id) => element.id().is_some_and(|own| same_text(own, id, self.quirks)),
            Simple::Class(class) => element.has_class(class, self.quirks),
            Simple::Attribute(selector) => matches_attribute(selector, element),
            Simple::PseudoClass(_, class) => self.pseudo_class(*class, element, cx),
            Simple::Nth(nth) => self.nth(nth, element, cx),
            Simple::Is(_, list) | Simple::Where(list) | Simple::Nesting(Some(list)) => self.any(list, element, cx),
            Simple::Not(list) => !self.any(list, element, cx),
            Simple::Has(list) => self.has(list, element, cx),
            Simple::Lang(ranges) => matches_ranges(ranges, self.language(element).as_deref()),
            Simple::Dir(direction) => match element.direction() {
                Direction::Ltr => direction.eq_ignore_ascii_case("ltr"),
                Direction::Rtl => direction.eq_ignore_ascii_case("rtl"),
            },
            Simple::HostMatching { argument, context } => {
                // Visto desde fuera, el anfitrión es un elemento como otro cualquiera.
                let outside = Subject { host: None, ..*cx };
                let is_host = cx.host == Some(element.key());
                is_host
                    && (self.any(argument, element, &outside)
                        || (*context && self.ancestor(argument, element, &outside)))
            }
            Simple::Nesting(None) | Simple::ImplicitScope => self.pseudo_class(PseudoClass::Scope, element, cx),
            Simple::Anchor => cx.anchor == Some(element.key()),
            Simple::Never(_) => false,
            // Quien pregunta por un pseudoelemento ya ha elegido las reglas que lo nombran.
            Simple::PseudoElement(_) => true,
        }
    }

    /// Algún antecesor casa, cruzando a los árboles que contienen a este.
    fn ancestor<E: Element>(&self, list: &SelectorList, element: &E, cx: &Subject) -> bool {
        let up = |e: &E| e.parent().or_else(|| e.containing_host());
        let mut at = up(element);
        while let Some(ancestor) = at {
            if self.any(list, &ancestor, cx) {
                return true;
            }
            at = up(&ancestor);
        }
        false
    }

    fn nth<E: Element>(&self, nth: &Nth, element: &E, cx: &Subject) -> bool {
        let filter = nth.of.as_ref();
        if filter.is_some_and(|of| !self.any(of, element, cx)) {
            return false;
        }
        nth.formula.matches(self.index(nth.kind, filter, element, cx))
    }

    /// El puesto de un elemento entre los hermanos que cumplen el filtro.
    fn index<E: Element>(&self, kind: NthKind, filter: Option<&SelectorList>, element: &E, cx: &Subject) -> i32 {
        let address = filter.map_or(0, SelectorList::address);
        // La memoria se toma prestada solo mientras se usa: el filtro puede llevar otro `:nth-child()` dentro.
        let known = self.nth.borrow().get(element, kind, address);
        let counts = |sibling: &E| filter.is_none_or(|of| self.any(of, sibling, cx));
        known.unwrap_or_else(|| NthCache::count(&self.nth, element, kind, address, counts))
    }

    fn pseudo_class<E: Element>(&self, class: PseudoClass, element: &E, cx: &Subject) -> bool {
        let is_first = |kind| self.index(kind, None, element, cx) == 1;
        match class {
            PseudoClass::State(state) if state.intersects(ElementState::READ_WRITE) => {
                element.has_state(state) || is_in_editor(element)
            }
            PseudoClass::State(state) => element.has_state(state),
            PseudoClass::ReadOnly => {
                let can_write = element.has_state(ElementState::READ_WRITE) || is_in_editor(element);
                element.namespace() == HTML_NAMESPACE && !can_write
            }
            PseudoClass::Root => element.is_root(),
            PseudoClass::Scope => cx.scope.map_or_else(|| element.is_root(), |scope| scope == element.key()),
            PseudoClass::Empty => element.is_empty(),
            PseudoClass::FirstChild => element.previous_sibling().is_none(),
            PseudoClass::LastChild => element.next_sibling().is_none(),
            PseudoClass::OnlyChild => element.previous_sibling().is_none() && element.next_sibling().is_none(),
            PseudoClass::FirstOfType => is_first(NthKind::OfType),
            PseudoClass::LastOfType => is_first(NthKind::LastOfType),
            PseudoClass::OnlyOfType => is_first(NthKind::OfType) && is_first(NthKind::LastOfType),
            PseudoClass::Host => cx.host == Some(element.key()),
            PseudoClass::Never => false,
        }
    }

    /// Posición de un elemento entre sus hermanos, empezando en 1, y cuántos son.
    pub(crate) fn position<E: Element>(&self, element: &E) -> (u32, u32) {
        let index = |kind| self.index(kind, None, element, &Subject::default()).unsigned_abs();
        let before = index(NthKind::Child);
        (before, before + index(NthKind::LastChild) - 1)
    }
}

/// Cómo acaba una búsqueda en la que ya no queda con quién probar.
fn exhausted(combinator: Combinator) -> Outcome {
    if combinator.is_sibling() { Outcome::TryAnotherAncestor } else { Outcome::Failed }
}

/// El siguiente elemento con el que probar según el combinador. Lo más alto de un árbol de sombra es su anfitrión, y de ahí no se pasa.
fn step<E: Element>(element: &E, combinator: Combinator, cx: &Subject) -> Option<E> {
    if cx.host == Some(element.key()) {
        None
    } else if combinator.is_sibling() {
        element.previous_sibling()
    } else {
        element.parent().or_else(|| if cx.host.is_some() { element.containing_host() } else { None })
    }
}

/// El anfitrión que ofrece esa pieza en el árbol de las reglas: `x-caja::part(titulo)`. O el del propio árbol, para `:host::part()`.
///
/// Si entre el elemento y ese árbol hay más anfitriones, cada uno tiene que volver a ofrecerla con `exportparts`, y puede cambiarle el
/// nombre.
fn part_host<E: Element>(names: &[Box<str>], element: &E, cx: &Subject) -> Option<E> {
    let mut hosts = hosts_up_to(element, cx.host)?;
    let outermost = hosts.pop()?;
    let offered = names.iter().all(|name| {
        let mut inside: Vec<Box<str>> = vec![name.clone()];
        for host in hosts.iter().rev() {
            inside = inside.iter().flat_map(|name| exported_as(host, name)).collect();
        }
        inside.iter().any(|name| element.has_part(name))
    });
    offered.then_some(outermost)
}

/// Los anfitriones que hay que cruzar para salir desde un elemento hasta el árbol de ese otro anfitrión (o hasta el documento), de dentro
/// afuera. El último está en ese árbol; si el elemento también, es el propio anfitrión. `None` si no se llega.
pub(crate) fn hosts_up_to<E: Element>(element: &E, tree: Option<usize>) -> Option<Vec<E>> {
    let mut hosts = vec![element.containing_host()?];
    loop {
        let last = hosts.last()?;
        let outer = last.containing_host();
        if tree == Some(last.key()) || outer.as_ref().map(Element::key) == tree {
            return Some(hosts);
        }
        hosts.push(outer?);
    }
}

/// Cómo se llaman dentro las piezas que un anfitrión ofrece hacia fuera con ese nombre: `exportparts="dentro: fuera, igual"`.
fn exported_as<E: Element>(host: &E, outer: &str) -> Vec<Box<str>> {
    let exported = host.attribute("exportparts").unwrap_or_default().split(',');
    let pairs = exported.map(|item| item.split_once(':').unwrap_or((item, item)));
    pairs.filter(|(_, name)| name.trim_ascii() == outer).map(|(inner, _)| inner.trim_ascii().into()).collect()
}

/// Un elemento y los hermanos que le siguen.
pub(super) fn siblings_from<E: Element>(first: Option<E>) -> impl Iterator<Item = E> {
    std::iter::successors(first, Element::next_sibling)
}

/// Todo lo que cuelga de un elemento, en el orden del documento.
pub(super) fn descendants<E: Element>(root: &E) -> impl Iterator<Item = E> {
    let end = root.key();
    std::iter::successors(root.first_child(), move |at| {
        if let Some(child) = at.first_child() {
            return Some(child);
        }
        let mut at = at.clone();
        loop {
            if let Some(next) = at.next_sibling() {
                return Some(next);
            }
            at = at.parent().filter(|parent| parent.key() != end)?;
        }
    })
}

fn same_text(a: &str, b: &str, ignore_case: bool) -> bool {
    a == b || (ignore_case && a.eq_ignore_ascii_case(b))
}

/// Una lista de selectores con la que se va a preguntar por muchos elementos seguidos, como hace `querySelectorAll`.
///
/// Casi ninguno casa, y a casi todos se les nota por una sola cosa: no tienen esa clase, o no son de esa etiqueta. Se mira lo primero, y lo demás solo en los
/// que quedan.
#[derive(Debug)]
pub struct Finder<'a> {
    matcher: Matcher,
    /// Cada selector, lo que más distingue a los suyos, si es algo que se ve en el propio elemento, y si no pide nada más.
    selectors: Vec<(&'a Selector, Option<&'a Simple>, bool)>,
    cx: Subject,
}

impl<'a> Finder<'a> {
    /// `quirks`, `scope` y `host` son los de [`Matcher::new`] y [`Matcher::matches_from`].
    pub fn new<E: Element>(list: &'a SelectorList, quirks: bool, scope: Option<&E>, host: Option<&E>) -> Finder<'a> {
        // De más a menos raro entre los elementos de una página.
        let rank = |simple: &&Simple| match simple {
            Simple::Id(_) => Some(0),
            Simple::Class(_) => Some(1),
            Simple::Attribute(_) => Some(2),
            Simple::Type(_) => Some(3),
            _ => None,
        };
        let telling = |selector: &'a Selector| {
            let simples = &selector.subject().simples;
            let found = simples.iter().filter(|simple| rank(simple).is_some()).min_by_key(rank);
            (selector, found, found.is_some() && simples.len() == 1 && selector.compounds().len() == 1)
        };
        // Los de pseudoelementos no describen a ningún elemento.
        let plain = list.selectors().iter().filter(|selector| selector.pseudo_element().is_none());
        Finder {
            matcher: Matcher::new(quirks),
            selectors: plain.map(telling).collect(),
            cx: Subject::new(scope.map(Element::key), host.map(Element::key)),
        }
    }

    /// Alguno de los selectores casa con el elemento: lo mismo que dice [`Matcher::matches_from`].
    pub fn finds<E: Element>(&self, element: &E) -> bool {
        self.selectors.iter().any(|(selector, telling, is_all)| {
            telling.is_none_or(|simple| self.matcher.simple(simple, element, &self.cx))
                && (*is_all || self.matcher.selector(selector, element, &self.cx))
        })
    }
}

fn matches_type<E: Element>(selector: &TypeSelector, element: &E) -> bool {
    // Casi siempre están los dos en minúsculas: en qué clase de documento está se pregunta solo si hace falta.
    let is_named = |name: &str| {
        let own = element.local_name();
        own == name || (own.eq_ignore_ascii_case(name) && element.in_html_document())
    };
    selector.name.as_deref().is_none_or(is_named)
        && selector.namespace.as_deref().is_none_or(|namespace| element.namespace() == namespace)
}

/// Atributos de HTML cuyos valores no distinguen mayúsculas (HTML §4.16.2). Ordenados.
const CASE_INSENSITIVE_ATTRIBUTES: [&str; 46] = [
    "accept",
    "accept-charset",
    "align",
    "alink",
    "axis",
    "bgcolor",
    "charset",
    "checked",
    "clear",
    "codetype",
    "color",
    "compact",
    "declare",
    "defer",
    "dir",
    "direction",
    "disabled",
    "enctype",
    "face",
    "frame",
    "hreflang",
    "http-equiv",
    "lang",
    "language",
    "link",
    "media",
    "method",
    "multiple",
    "nohref",
    "noresize",
    "noshade",
    "nowrap",
    "readonly",
    "rel",
    "rev",
    "rules",
    "scope",
    "scrolling",
    "selected",
    "shape",
    "target",
    "text",
    "type",
    "valign",
    "valuetype",
    "vlink",
];

pub(crate) fn matches_attribute<E: Element>(selector: &AttributeSelector, element: &E) -> bool {
    let value = match selector.namespace.as_deref() {
        Some("") => element.attribute(&selector.name),
        namespace => element.attribute_in(namespace, &selector.name),
    };
    let Some(value) = value else { return false };
    let Some((operator, wanted)) = &selector.test else { return true };
    let ignore_case = match selector.case {
        AttributeCase::Insensitive => true,
        AttributeCase::Sensitive => false,
        AttributeCase::ByDocument => {
            CASE_INSENSITIVE_ATTRIBUTES.binary_search(&&*selector.name).is_ok()
                && element.in_html_document()
                && element.namespace() == HTML_NAMESPACE
        }
    };
    // Se compara por bytes: en UTF-8 un texto bien formado no puede empezar a mitad de una letra de otro.
    let (value, wanted) = (value.as_bytes(), wanted.as_bytes());
    let same = |a: &[u8], b: &[u8]| if ignore_case { a.eq_ignore_ascii_case(b) } else { a == b };
    let shorter = !wanted.is_empty() && wanted.len() <= value.len();
    match operator {
        AttributeOperator::Equals => same(value, wanted),
        AttributeOperator::Includes => {
            !wanted.is_empty() && value.split(u8::is_ascii_whitespace).any(|word| same(word, wanted))
        }
        AttributeOperator::Dash => {
            same(value, wanted)
                || (value.len() > wanted.len() && value[wanted.len()] == b'-' && same(&value[..wanted.len()], wanted))
        }
        AttributeOperator::Prefix => shorter && same(&value[..wanted.len()], wanted),
        AttributeOperator::Suffix => shorter && same(&value[value.len() - wanted.len()..], wanted),
        AttributeOperator::Substring => shorter && value.windows(wanted.len()).any(|part| same(part, wanted)),
    }
}

/// Verdadero si un idioma es alguno de los de un `:lang()`.
pub(crate) fn matches_ranges(ranges: &[Box<str>], language: Option<&str>) -> bool {
    ranges.iter().any(|range| matches_language(range, language.unwrap_or_default()))
}

/// Filtro extendido de idiomas (RFC 4647 §3.3.2): `de-DE` encuentra `de-Latn-DE` y `*-CH`, cualquier idioma de Suiza.
fn matches_language(range: &str, language: &str) -> bool {
    if range.is_empty() || language.is_empty() {
        return range.is_empty() && language.is_empty();
    }
    let mut tags = language.split('-');
    let mut wanted = range.split('-');
    let (Some(first), Some(tag)) = (wanted.next(), tags.next()) else { return false };
    if first != "*" && !first.eq_ignore_ascii_case(tag) {
        return false;
    }
    wanted.filter(|part| *part != "*").all(|part| {
        // Se pueden saltar subetiquetas, pero no pasar de una de una letra, que empieza las extensiones.
        tags.by_ref()
            .find(|tag| tag.len() == 1 || tag.eq_ignore_ascii_case(part))
            .is_some_and(|tag| tag.eq_ignore_ascii_case(part))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idiomas() {
        for (range, language) in [
            ("es", "es"),
            ("ES", "es-MX"),
            ("de-DE", "de-Latn-DE-1996"),
            ("*", "x"),
            ("*-CH", "fr-CH"),
            ("", ""),
            ("*-CH", "de-Latn-CH"),
        ] {
            assert!(matches_language(range, language), "{range} {language}");
        }
        for (range, language) in
            [("es", ""), ("", "es"), ("e", "es"), ("es-ES", "es"), ("de-DE", "de-x-DE"), ("*", ""), ("*-CH", "ch")]
        {
            assert!(!matches_language(range, language), "{range} {language}");
        }
    }

    #[test]
    fn los_atributos_sin_mayusculas_estan_ordenados() {
        assert!(CASE_INSENSITIVE_ATTRIBUTES.is_sorted());
    }
}
