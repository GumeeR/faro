//! A quién puede cambiar de estilo un cambio en el documento.
//!
//! Quien aplica el estilo no puede recalcular la página entera cada vez que el ratón se mueve. De cada selector se apunta qué
//! nombres menciona y en qué sitio: si `.abierto` solo aparece en `.abierto > ul`, ponérsela a un elemento no le afecta a él sino a
//! lo que cuelga de él.

use faro_base::hash::{HashMap, HashSet};
use std::ops::BitOrAssign;

use super::{Combinator, Compound, ElementState, PseudoClass, PseudoElementSelector, Selector, SelectorList, Simple};

/// Algo que ha cambiado en un elemento.
#[derive(Debug, Clone, Copy)]
pub enum Change<'a> {
    /// Ha ganado o perdido esta clase.
    Class(&'a str),
    /// Ha ganado o perdido este id.
    Id(&'a str),
    /// Ha cambiado el valor de este atributo. También hay que preguntar por `class` e `id` además de por cada nombre.
    Attribute(&'a str),
    /// Ha entrado en alguno de estos estados o ha salido de él.
    State(ElementState),
    /// Se ha añadido, quitado o movido un hijo suyo. Solo cuenta lo que no depende de cómo se llamen él y sus hijos: lo demás lo dice
    /// [`Stylist::effect_on`](crate::Stylist::effect_on).
    Children,
}

/// Quién puede cambiar de estilo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Effect {
    /// El propio elemento.
    pub own: bool,
    /// Todo lo que cuelga de él.
    pub descendants: bool,
    /// Los hermanos que le siguen.
    pub siblings: bool,
    /// Lo que cuelga de esos hermanos.
    pub sibling_descendants: bool,
    /// Todos sus hermanos, también los que tiene delante: se cuentan solo algunos, con `:nth-child(… of …)`, y quizá ahora él cuente o deje de contar.
    pub family: bool,
    /// Lo que cuelga de todos ellos, y de él.
    pub family_descendants: bool,
    /// Puede cambiar la respuesta de un `:has()` de los que tiene alrededor. Cuál, lo dice [`Matcher::flipped`](super::Matcher::flipped).
    pub has: bool,
}

impl Effect {
    /// Verdadero si no afecta a nadie.
    pub fn is_empty(self) -> bool {
        self == Effect::default()
    }
}

impl BitOrAssign for Effect {
    fn bitor_assign(&mut self, other: Effect) {
        self.own |= other.own;
        self.descendants |= other.descendants;
        self.siblings |= other.siblings;
        self.sibling_descendants |= other.sibling_descendants;
        self.family |= other.family;
        self.family_descendants |= other.family_descendants;
        self.has |= other.has;
    }
}

/// Camino desde una parte de un selector hasta el elemento que describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
struct Path {
    /// Primer paso: `None` si la parte describe al propio elemento.
    first: Option<Combinator>,
    /// En algún paso se baja por el árbol.
    down: bool,
    /// Lo que describe la parte decide el estilo de quien describe el selector y el de todo lo que cuelga de él.
    reaches_below: bool,
    /// De quien describe la parte depende el puesto de sus hermanos. Lo de dentro es si lo que cambia con el puesto cuelga de ellos.
    counted: Option<bool>,
    /// Dentro de un `:has()`.
    has: bool,
}

impl Path {
    fn effect(self) -> Effect {
        if self.has {
            return Effect { has: true, ..Effect::default() };
        }
        let mut out = Effect::default();
        let is_beside = self.first.is_none_or(Combinator::is_sibling) && !self.down;
        if let Some(below) = self.counted.filter(|_| is_beside) {
            return Effect { own: true, descendants: below, family: true, family_descendants: below, ..out };
        }
        match self.first {
            None => (out.own, out.descendants) = (true, self.reaches_below),
            Some(step) if !step.is_sibling() => out.descendants = true,
            Some(_) if self.down => out.sibling_descendants = true,
            Some(_) => (out.siblings, out.sibling_descendants) = (true, self.reaches_below),
        }
        out
    }
}

/// Dónde está quien mira, respecto a lo que ha cambiado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Detrás, entre los hermanos.
    After,
    /// Delante.
    Before,
    /// Es el padre.
    Parent,
}

/// Cómo se llama un elemento.
#[derive(Debug, Clone, Copy)]
pub struct Names<'a> {
    /// La etiqueta.
    pub tag: &'a str,
    /// El atributo `id`.
    pub id: Option<&'a str>,
    /// El atributo `class`.
    pub class: Option<&'a str>,
}

/// Lo que tiene que llevar un elemento para que un selector hable de él. Sin distinguir mayúsculas: como mucho sobra alguno.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Id(Box<str>),
    Class(Box<str>),
    Tag(Box<str>),
    Any,
}

impl Key {
    /// Lo más concreto que se pide.
    fn of(compound: &Compound) -> Key {
        let lower = |name: &str| -> Box<str> { name.to_ascii_lowercase().into() };
        let mut out = Key::Any;
        for simple in &compound.simples {
            out = match (simple, &out) {
                (Simple::Id(name), _) => return Key::Id(lower(name)),
                (Simple::Class(name), Key::Any | Key::Tag(_)) => Key::Class(lower(name)),
                (Simple::Type(named), Key::Any) => named.name.as_deref().map_or(Key::Any, |name| Key::Tag(lower(name))),
                _ => continue,
            };
        }
        out
    }
}

/// A quién afecta, según cómo se llame quien mira.
#[derive(Debug, Clone, Default)]
struct Watchers(HashMap<Key, Effect>);

impl Watchers {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn effect(&self, seen: &Names<'_>) -> Effect {
        let mut out = Effect::default();
        if self.is_empty() {
            return out;
        }
        let lower = |name: &str| -> Box<str> { name.to_ascii_lowercase().into() };
        let classes = seen.class.unwrap_or_default().split_ascii_whitespace().map(|name| Key::Class(lower(name)));
        let others = [Key::Any, Key::Tag(lower(seen.tag))].into_iter().chain(seen.id.map(|id| Key::Id(lower(id))));
        others.chain(classes).filter_map(|key| self.0.get(&key)).for_each(|effect| out |= *effect);
        out
    }
}

/// Todo lo que mencionan los selectores de una hoja.
#[derive(Debug, Clone, Default)]
pub(crate) struct Triggers {
    classes: HashMap<Box<str>, Effect>,
    ids: HashMap<Box<str>, Effect>,
    attributes: HashMap<Box<str>, Effect>,
    states: Vec<(ElementState, Effect)>,
    children: Effect,
    /// Quién mira qué hermanos tiene delante o cuántos: `:first-child`, `a + b`…
    after: Watchers,
    /// Quién mira los que tiene detrás: `:last-child`…
    before: Watchers,
    /// Quién mira si tiene algo dentro: `:empty`.
    parent: Watchers,
    /// A quién afecta que cambie la respuesta de cada `:has()`, por la dirección de su lista.
    answers: HashMap<usize, Effect>,
    /// Listas ya vistas y desde dónde. Todas las reglas que hay dentro de otra llevan la lista de esa.
    seen: HashSet<(usize, Path)>,
}

impl Triggers {
    /// Añade un selector. Las hojas de las que salen tienen que seguir vivas hasta [`Triggers::finish`].
    pub fn add(&mut self, selector: &Selector) {
        self.visit(selector, Path::default(), &Key::Any);
    }

    /// Ya no va a haber más.
    pub fn finish(&mut self) {
        self.seen = HashSet::default();
    }

    /// Añade un selector que dice dónde empieza o dónde acaba un `@scope`: si cambia a quién describe, puede cambiar él y todo lo que contiene.
    pub fn add_edge(&mut self, selector: &Selector) {
        self.visit(selector, Path { reaches_below: true, ..Path::default() }, &Key::Any);
    }

    pub fn effect(&self, change: Change<'_>) -> Effect {
        let find = |map: &HashMap<Box<str>, Effect>, name: &str| {
            let is_lower = !name.bytes().any(|b| b.is_ascii_uppercase());
            let found = if is_lower { map.get(name) } else { map.get(&*name.to_ascii_lowercase()) };
            found.copied().unwrap_or_default()
        };
        match change {
            Change::Class(name) => find(&self.classes, name),
            Change::Id(name) => find(&self.ids, name),
            Change::Attribute(name) => self.attributes.get(name).copied().unwrap_or_default(),
            Change::State(changed) => {
                let mut out = Effect::default();
                self.states
                    .iter()
                    .filter(|(state, _)| state.intersects(changed))
                    .for_each(|(_, effect)| out |= *effect);
                out
            }
            Change::Children => self.children,
        }
    }

    /// A quién puede cambiar de estilo que un elemento empiece a cumplir ese `:has()`, o deje de hacerlo.
    pub fn answer(&self, list: &SelectorList) -> Effect {
        self.answers.get(&list.address()).copied().unwrap_or_default()
    }

    /// A quién afecta que cambien los hermanos de un elemento, o sus hijos, por lo que mira él de ellos.
    pub fn effect_on(&self, place: Place, seen: &Names<'_>) -> Effect {
        self.watchers(place).effect(seen)
    }

    /// Alguien mira eso.
    pub fn looks_at(&self, place: Place) -> bool {
        !self.watchers(place).is_empty()
    }

    fn watchers(&self, place: Place) -> &Watchers {
        match place {
            Place::After => &self.after,
            Place::Before => &self.before,
            Place::Parent => &self.parent,
        }
    }

    /// `known` es lo que se sabe del elemento por el selector que lleva dentro a este.
    fn visit(&mut self, selector: &Selector, outer: Path, known: &Key) {
        let mut path = outer;
        for (i, compound) in selector.compounds.iter().enumerate() {
            let key = match Key::of(compound) {
                Key::Any if i == 0 => known.clone(),
                key => key,
            };
            let jumps =
                |s: &Simple| matches!(s, Simple::PseudoElement(p) if !matches!(**p, PseudoElementSelector::Named(..)));
            if let Some(jump) = compound.simples.iter().find(|simple| jumps(simple)) {
                // En `.a::part(b)` y `.a::slotted(b)`, `.a` es el anfitrión o el hueco, y el elemento cuelga de él al dibujarse.
                self.simple(jump, path, &Key::Any);
                path = Path { first: Some(Combinator::Descendant), down: true, ..path };
            }
            for simple in compound.simples.iter().filter(|simple| !jumps(simple)) {
                self.simple(simple, path, &key);
            }
            let Some(combinator) = compound.combinator else { break };
            if combinator.is_sibling() {
                // Quitar o poner un hermano cambia quién va detrás de quién.
                self.look(Place::After, path, &key);
            }
            path = Path { first: Some(combinator), down: path.down || !combinator.is_sibling(), ..path };
        }
    }

    /// Apunta que quien se llame así mira algo de los que tiene alrededor.
    fn look(&mut self, place: Place, path: Path, key: &Key) {
        let effect = path.effect();
        if path.has {
            self.children |= effect;
            return;
        }
        let watchers = match place {
            Place::After => &mut self.after,
            Place::Before => &mut self.before,
            Place::Parent => &mut self.parent,
        };
        *watchers.0.entry(key.clone()).or_default() |= effect;
    }

    fn simple(&mut self, simple: &Simple, path: Path, own: &Key) {
        let effect = path.effect();
        // Sin distinguir mayúsculas, que en una página antigua dan igual: como mucho se recalcula alguno de más.
        let key = |name: &str| -> Box<str> { name.to_ascii_lowercase().into() };
        match simple {
            Simple::Class(name) => *self.classes.entry(key(name)).or_default() |= effect,
            Simple::Id(name) => *self.ids.entry(key(name)).or_default() |= effect,
            Simple::Attribute(selector) => *self.attributes.entry(selector.name.clone()).or_default() |= effect,
            Simple::PseudoClass(_, class) => match class {
                PseudoClass::State(state) => self.state(*state, effect),
                PseudoClass::ReadOnly => self.state(ElementState::READ_WRITE, effect),
                PseudoClass::Empty => self.look(Place::Parent, path, own),
                PseudoClass::FirstChild | PseudoClass::FirstOfType => self.look(Place::After, path, own),
                PseudoClass::LastChild | PseudoClass::LastOfType => self.look(Place::Before, path, own),
                PseudoClass::OnlyChild | PseudoClass::OnlyOfType => {
                    self.look(Place::After, path, own);
                    self.look(Place::Before, path, own);
                }
                PseudoClass::Root | PseudoClass::Scope | PseudoClass::Host | PseudoClass::Never => {}
            },
            Simple::Nth(nth) => {
                self.look(if nth.kind.counts_from_end() { Place::Before } else { Place::After }, path, own);
                if let Some(of) = &nth.of {
                    let below = path.down || path.reaches_below || path.counted == Some(true);
                    let inside = Path { first: None, down: false, counted: Some(below), ..path };
                    of.selectors().iter().for_each(|s| self.visit(s, inside, own));
                }
            }
            Simple::Nesting(Some(list)) => {
                if self.seen.insert((SelectorList::address(list), path)) {
                    list.selectors().iter().for_each(|s| self.visit(s, path, &Key::Any));
                }
            }
            Simple::Is(_, list)
            | Simple::Where(list)
            | Simple::Not(list)
            | Simple::HostMatching { argument: list, context: false } => {
                list.selectors().iter().for_each(|s| self.visit(s, path, own));
            }
            Simple::HostMatching { argument: list, context: true } => {
                // Puede cumplirlo el anfitrión o cualquiera de los que tiene por encima.
                let above = Path { first: Some(Combinator::Descendant), down: true, ..path };
                list.selectors().iter().for_each(|s| {
                    self.visit(s, path, &Key::Any);
                    self.visit(s, above, &Key::Any);
                });
            }
            Simple::Has(list) => {
                // También cambia al añadir o quitar elementos.
                self.children.has = true;
                *self.answers.entry(list.address()).or_default() |= effect;
                list.selectors().iter().for_each(|s| self.visit(s, Path { has: true, ..path }, &Key::Any));
            }
            Simple::Lang(_) => {
                *self.attributes.entry("lang".into()).or_default() |= Effect { descendants: true, ..effect }
            }
            Simple::Dir(_) => {
                *self.attributes.entry("dir".into()).or_default() |= Effect { descendants: true, ..effect }
            }
            Simple::PseudoElement(pseudo) => match &**pseudo {
                PseudoElementSelector::Slotted(list) => {
                    list.selectors().iter().for_each(|s| self.visit(s, path, &Key::Any));
                }
                PseudoElementSelector::Part(_) => {
                    *self.attributes.entry("part".into()).or_default() |= effect;
                    *self.attributes.entry("exportparts".into()).or_default() |= Effect { descendants: true, ..effect };
                }
                PseudoElementSelector::Named(..) => {}
            },
            Simple::Type(_) | Simple::Never(_) | Simple::Nesting(None) | Simple::Anchor | Simple::ImplicitScope => {}
        }
    }

    fn state(&mut self, state: ElementState, effect: Effect) {
        match self.states.iter_mut().find(|(known, _)| *known == state) {
            Some((_, known)) => *known |= effect,
            None => self.states.push((state, effect)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::SelectorList;
    use super::*;

    fn effect(selectors: &str, change: Change<'_>) -> Effect {
        let mut triggers = Triggers::default();
        SelectorList::parse(selectors).unwrap().selectors().iter().for_each(|s| triggers.add(s));
        triggers.effect(change)
    }

    #[test]
    fn a_quien_afecta_cada_nombre() {
        let own = Effect { own: true, ..Effect::default() };
        let descendants = Effect { descendants: true, ..Effect::default() };
        let siblings = Effect { siblings: true, ..Effect::default() };
        let sibling_descendants = Effect { sibling_descendants: true, ..Effect::default() };
        let family = Effect { own: true, family: true, ..Effect::default() };
        let has = Effect { has: true, ..Effect::default() };
        assert_eq!(effect(".a", Change::Class("a")), own);
        assert_eq!(effect(".a", Change::Class("b")), Effect::default());
        assert_eq!(effect(".a .b", Change::Class("a")), descendants);
        assert_eq!(effect(".a + .b", Change::Class("a")), siblings);
        assert_eq!(effect(".a ~ .b > .c", Change::Class("a")), sibling_descendants);
        assert_eq!(effect(".a > .b ~ .c", Change::Class("a")), descendants);
        assert_eq!(effect(":not(.a) p", Change::Class("a")), descendants);
        assert_eq!(effect(":is(.a + .b) p", Change::Class("a")), sibling_descendants);
        assert_eq!(effect("p:has(.a)", Change::Class("a")), has);
        assert_eq!(effect("p:nth-child(1 of .a)", Change::Class("a")), family);
        assert_eq!(effect("p:nth-child(1 of .a + .b)", Change::Class("a")), family);
        assert_eq!(effect("p:nth-child(1 of .a .b)", Change::Class("a")), descendants);
        assert_eq!(effect("p:nth-child(1 of .a) + b", Change::Class("a")), family);
        assert_eq!(
            effect("p:nth-child(1 of .a) b", Change::Class("a")),
            Effect { descendants: true, family_descendants: true, ..family }
        );
        assert_eq!(effect("p:has(:nth-child(1 of .a))", Change::Class("a")), has);
        assert_eq!(
            effect("a:hover b, a:hover", Change::State(ElementState::HOVER)),
            Effect { own: true, ..descendants }
        );
        assert_eq!(effect("[x] b", Change::Attribute("x")), descendants);
        assert_eq!(effect("p b", Change::Children), Effect::default());
        assert_eq!(effect("p:first-child", Change::Children), Effect::default());
        assert_eq!(effect("p:nth-child(1 of .a)", Change::Children), Effect::default());
        assert_eq!(effect("p:has(b)", Change::Children), has);
    }

    #[test]
    fn a_quien_afecta_el_borde_de_un_ambito() {
        let effect = |selectors: &str, name: &str| {
            let mut triggers = Triggers::default();
            SelectorList::parse(selectors).unwrap().selectors().iter().for_each(|s| triggers.add_edge(s));
            triggers.effect(Change::Class(name))
        };
        let inside = Effect { own: true, descendants: true, ..Effect::default() };
        let beside = Effect { siblings: true, sibling_descendants: true, ..Effect::default() };
        assert_eq!(effect(".a", "a"), inside);
        assert_eq!(effect(".a .b", "a"), Effect { descendants: true, ..Effect::default() });
        assert_eq!(effect(".a + .b", "a"), beside);
        assert_eq!(effect(".a + .b", "b"), inside);
        let family = Effect { family: true, family_descendants: true, ..inside };
        assert_eq!(effect(":nth-child(1 of .a)", "a"), family);
    }

    #[test]
    fn a_quien_afecta_un_hermano_nuevo() {
        let effect = |selectors: &str, place: Place, tag: &str, class: &str| {
            let mut triggers = Triggers::default();
            SelectorList::parse(selectors).unwrap().selectors().iter().for_each(|s| triggers.add(s));
            triggers.effect_on(place, &Names { tag, id: Some("n"), class: Some(class) })
        };
        let none = Effect::default();
        let own = Effect { own: true, ..none };
        assert_eq!(effect("li:first-child", Place::After, "li", ""), own);
        assert_eq!(effect("li:first-child", Place::Before, "li", ""), none);
        assert_eq!(effect("li:first-child", Place::After, "p", ""), none);
        assert_eq!(effect("li:not(:last-child)", Place::Before, "li", ""), own);
        assert_eq!(effect("li:not(:last-child)", Place::Before, "p", ""), none);
        assert_eq!(effect(":only-child", Place::Before, "p", ""), own);
        assert_eq!(effect(".A.b:nth-last-child(2) p", Place::Before, "p", "x a"), Effect { descendants: true, ..none });
        assert_eq!(effect(".a + .b", Place::After, "p", "b"), own);
        assert_eq!(effect(".a + .b", Place::After, "p", "a"), none);
        assert_eq!(effect(".a:first-child + .b", Place::After, "p", "a"), Effect { siblings: true, ..none });
        assert_eq!(effect("#n:empty", Place::Parent, "p", ""), own);
        assert_eq!(effect(":is(.a, p):first-child", Place::After, "p", ""), own);
    }

    #[test]
    fn a_quien_afecta_en_otro_arbol() {
        let own = Effect { own: true, ..Effect::default() };
        let descendants = Effect { descendants: true, ..Effect::default() };
        let sibling_descendants = Effect { sibling_descendants: true, ..Effect::default() };
        assert_eq!(effect(".a::part(b)", Change::Class("a")), descendants);
        assert_eq!(effect(".a + x::part(b)", Change::Class("a")), sibling_descendants);
        assert_eq!(effect("x::part(b)", Change::Attribute("part")), own);
        assert_eq!(effect(".a::slotted(.b)", Change::Class("a")), descendants);
        assert_eq!(effect(".a::slotted(.b)", Change::Class("b")), own);
        assert_eq!(effect(":host(.a)", Change::Class("a")), own);
        assert_eq!(effect(":host(.a) p", Change::Class("a")), descendants);
        assert_eq!(effect(":host-context(.a)", Change::Class("a")), Effect { own: true, ..descendants });
    }
}
