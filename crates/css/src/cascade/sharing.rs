//! Lo que comparten los elementos que se parecen: qué reglas casan con ellos y qué estilo resulta.
//!
//! Una página tiene miles de elementos y muy pocos distintos. Abriendo YouTube se buscan reglas más de cuatrocientas mil veces, y hay menos de
//! dos mil respuestas. Aquí se buscan una vez por cada **huella**.
//!
//! La huella de un elemento dice qué condiciones cumple, pero solo de las que alguna regla llega a poner: una clase de la que no habla nadie no
//! cuenta. Y la de su **linaje** resume lo mismo de todos los que lo contienen: es un número que sale del linaje del padre y de su huella, así
//! que dos elementos de sitios muy distintos pueden tener el mismo. Un selector que solo mira al elemento y a los que lo contienen no puede
//! distinguir dos elementos con la misma huella y el mismo linaje. Es un autómata de árboles que se construye según hace falta, como los que se
//! usan para buscar muchos caminos a la vez en un XML; de sus estados solo existen los que salen en la página.
//!
//! Los selectores que miran otra cosa (hermanos, `:nth-child()`, `:has()`…) van en cajones aparte y se comparan siempre: ver [`is_plain`].
//!
//! El estilo, además de las reglas, depende del estilo del padre y de poco más. Si todo eso coincide es el mismo, y se comparte: como entonces
//! los hijos de los dos también tienen el mismo padre, lo que se ahorra se multiplica al bajar.

use faro_base::hash::{HashMap, HashSet};
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::adjust::{Fitting, legacy_alignment};
use super::collect::Priority;
use super::controls::Control;
use super::rules::RuleSet;
use crate::context::Dependencies;
use crate::properties::{ComputedStyle, INHERITED_GROUPS};
use crate::selectors::{
    AttributeSelector, Combinator, Compound, Element, ElementState, HTML_NAMESPACE, Matcher, PseudoClass,
    PseudoElement, PseudoElementSelector, Selector, SelectorList, Simple, matches_attribute, matches_ranges,
};

/// Entradas de cada tabla a partir de las cuales se empieza de cero. Solo se mira entre un recorrido y otro.
const MAX_KNOWN: usize = 1 << 16;
/// Estilos a partir de los cuales se mira cuáles ya no usa nadie más.
const MANY_STYLES: usize = 1 << 11;

/// Resumen de los que contienen a un elemento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lineage(u32);

impl Lineage {
    /// El del elemento raíz, y el de los que están arriba de un árbol de sombra: a los selectores de dentro no los contiene nadie.
    pub const TOP: Lineage = Lineage(0);
}

/// Lo que cumple un elemento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Signature {
    /// Todo lo que miran las reglas.
    pub own: u32,
    /// Solo lo que miran de quien contiene a otro. `None` si nada.
    above: Option<u32>,
    pub tag: u32,
}

/// Una regla que casa, con lo que decide si manda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Hit {
    pub priority: Priority,
    /// El número del conjunto de reglas en el que está.
    pub rules: u64,
    pub rule: u32,
}

/// Todo aquello de lo que depende un estilo. Las direcciones son de estilos que [`Known`] mantiene vivos.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct StyleKey {
    pub hits: u32,
    pub heritage: Heritage,
    pub pseudo: Option<PseudoElement>,
    pub tag: u32,
    pub control: Option<Control>,
    /// Está en la capa superior, va dentro de otra caja, lo ha quitado el navegador, es una figura de un `<svg>`.
    pub traits: [bool; 4],
}

/// Lo que un elemento toma de los que lo contienen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Heritage {
    /// Lo que se hereda y cómo caben las cajas. Es lo que mira casi todo el mundo, y es lo mismo con padres muy distintos.
    Common { groups: [usize; INHERITED_GROUPS], variables: [usize; 2], fitting: Fitting },
    /// Los estilos del padre y del contenedor, enteros.
    Whole([usize; 2]),
}

impl Heritage {
    fn of(parent: &Arc<ComputedStyle>, container_box: &Arc<ComputedStyle>, is_exacting: bool) -> Heritage {
        let is_common = Arc::ptr_eq(parent, container_box)
            && parent.magnified.is_none()
            && legacy_alignment(container_box).is_none()
            && !is_exacting;
        if is_common {
            let (groups, variables) = (parent.inherited_groups(), parent.variables.addresses());
            Heritage::Common { groups, variables, fitting: Fitting::of(container_box) }
        } else {
            Heritage::Whole([parent, container_box].map(|style| Arc::as_ptr(style).addr()))
        }
    }
}

struct Known {
    /// `None` si es un pseudoelemento que no se muestra.
    style: Option<Arc<ComputedStyle>>,
    /// Para que nadie más pueda tener su dirección.
    _above: [Arc<ComputedStyle>; 2],
}

/// Una condición que pone alguna regla.
#[derive(Debug, Clone, Copy)]
struct Atom {
    number: u32,
    /// Alguna regla se la pone a quien contiene al elemento, y no solo a él.
    is_above: bool,
}

/// Las condiciones que ponen todas las reglas.
#[derive(Debug, Default)]
struct Alphabet {
    classes: HashMap<Box<str>, Atom>,
    ids: HashMap<Box<str>, Atom>,
    /// Etiquetas de quien contiene a otro. La propia cuenta siempre.
    types: HashSet<Box<str>>,
    /// Por el nombre del atributo, en minúsculas.
    attributes: HashMap<Box<str>, Vec<(AttributeSelector, Atom)>>,
    states: Vec<(ElementState, Atom)>,
    /// Los idiomas por los que pregunta cada `:lang()`.
    languages: Vec<(Box<[Box<str>]>, Atom)>,
    /// El último idioma por el que se ha mirado, y cuáles de esas lo cumplen.
    spoken: RefCell<Option<(Option<Rc<str>>, Vec<Atom>)>>,
    /// Las de [`GLANCES`], en el mismo orden.
    glances: [Option<Atom>; GLANCES.len()],
    /// Alguna regla pregunta si se puede escribir en el elemento.
    asks_editing: bool,
    next: u32,
    ignores_case: bool,
}

/// Pseudoclases que se averiguan de un vistazo.
const GLANCES: [PseudoClass; 5] = [
    PseudoClass::FirstChild,
    PseudoClass::LastChild,
    PseudoClass::OnlyChild,
    PseudoClass::Empty,
    PseudoClass::ReadOnly,
];

/// Números que no usa ninguna condición.
const ROOT: u32 = u32::MAX;
const SPEAKS: u32 = ROOT - 1;
/// Uno con `contenteditable`, y uno que lo apaga.
const EDITED: u32 = ROOT - 2;
const SEALED: u32 = ROOT - 3;
const TAGS: u32 = 1 << 31;

#[derive(Default)]
struct Inner {
    /// De qué conjuntos de reglas es lo que se sabe.
    sources: Vec<u64>,
    alphabet: Alphabet,
    tags: HashMap<Box<str>, Vec<(Box<str>, u32)>>,
    tag_count: u32,
    signatures: HashMap<Box<[u32]>, u32>,
    lineages: HashMap<(Lineage, Option<u32>), Lineage>,
    /// Por linaje, si acaba en alguien de quien ninguna regla mira nada.
    gaps: Vec<bool>,
    /// Lo que casa con cada huella: del elemento y de sus pseudoelementos. Lo último es cuántos árboles hay por fuera del suyo, que cuenta en la prioridad.
    found: HashMap<(Lineage, u32, usize), Vec<(Option<PseudoElement>, u32)>>,
    lists: HashMap<Rc<[Hit]>, u32>,
    hits: Vec<Rc<[Hit]>>,
    /// La raíz y `<body>` con los que se calcularon los estilos.
    around: [Option<Arc<ComputedStyle>>; 2],
    styles: HashMap<StyleKey, Known>,
    /// Listas de reglas con las que el estilo depende de algo del padre que no se hereda.
    exacting: HashSet<u32>,
    /// Los que quedaron la última vez que se quitaron los que sobraban.
    in_use: usize,
    /// La última huella, que se pide al calcular el estilo y al pasar a sus hijos.
    last: Option<(usize, Signature)>,
    /// Para no pedir memoria cada vez.
    scratch: [Vec<u32>; 2],
}

/// La memoria de un árbol: la del documento, o la que comparten todos los árboles de sombra que tienen las mismas reglas.
#[derive(Default)]
pub struct Sharing(RefCell<Inner>);

impl std::fmt::Debug for Sharing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.0.borrow();
        write!(f, "Sharing({} huellas, {} estilos)", inner.found.len(), inner.styles.len())
    }
}

impl Sharing {
    /// Hay que llamarlo antes de cada recorrido, con las reglas del navegador, las de la persona y las del propio árbol. Si han cambiado, lo de antes no vale, ni los linajes, y devuelve verdadero.
    pub(super) fn begin(&self, rules: &[&RuleSet], ignores_case: bool) -> bool {
        let mut inner = self.0.borrow_mut();
        inner.last = None;
        let sources: Vec<u64> = rules.iter().map(|rules| rules.id).chain([u64::from(ignores_case)]).collect();
        let is_full = inner.found.len().max(inner.lineages.len()).max(inner.hits.len()) > MAX_KNOWN;
        if inner.sources != sources || is_full {
            let mut alphabet = Alphabet { ignores_case, ..Alphabet::default() };
            for selector in rules.iter().flat_map(|rules| rules.plain_selectors()) {
                alphabet.add(selector, false);
            }
            *inner = Inner { sources, alphabet, gaps: vec![false], ..Inner::default() };
            return true;
        }
        if inner.styles.len() > MANY_STYLES.max(2 * inner.in_use) {
            inner.styles.retain(|_, known| known.style.as_ref().is_some_and(|style| Arc::strong_count(style) > 1));
            inner.in_use = inner.styles.len();
        }
        false
    }

    /// Olvida los estilos: ha cambiado algo que no está en las reglas, como la ventana o una fuente.
    pub fn forget(&self) {
        self.0.borrow_mut().styles.clear();
    }

    /// El linaje de los hijos de un elemento.
    pub fn below<E: Element>(&self, lineage: Lineage, element: &E, matcher: &Matcher) -> Lineage {
        let signature = self.signature(element, matcher);
        let inner = &mut *self.0.borrow_mut();
        if signature.above.is_none() && inner.gaps[lineage.0 as usize] {
            // Ninguna regla puede contar cuántos hay seguidos así.
            return lineage;
        }
        *inner.lineages.entry((lineage, signature.above)).or_insert_with(|| {
            inner.gaps.push(signature.above.is_none());
            Lineage(inner.gaps.len() as u32 - 1)
        })
    }

    pub(super) fn signature<E: Element>(&self, element: &E, matcher: &Matcher) -> Signature {
        let inner = &mut *self.0.borrow_mut();
        if let Some((key, signature)) = inner.last
            && key == element.key()
        {
            return signature;
        }
        let tag = inner.tag(element);
        let [own, above] = &mut inner.scratch;
        own.clear();
        above.clear();
        own.push(tag);
        if element.is_root() {
            own.push(ROOT);
            above.push(ROOT);
        }
        inner.alphabet.read(element, tag, matcher, own, above);
        for list in [&mut *own, &mut *above] {
            list.sort_unstable();
            list.dedup();
        }
        let mut number = |list: &[u32]| {
            if let Some(known) = inner.signatures.get(list) {
                return *known;
            }
            let new = inner.signatures.len() as u32;
            inner.signatures.insert(list.into(), new);
            new
        };
        let above = (!above.is_empty()).then(|| number(above));
        let signature = Signature { own: number(own), above, tag };
        inner.last = Some((element.key(), signature));
        signature
    }

    /// Lo que casa con una huella, si ya se ha buscado.
    pub(super) fn found(&self, key: (Lineage, u32, usize), pseudo: Option<&PseudoElement>) -> Option<u32> {
        let inner = self.0.borrow();
        let known = inner.found.get(&key)?;
        known.iter().find(|(which, _)| which.as_ref() == pseudo).map(|(_, hits)| *hits)
    }

    pub(super) fn learn(&self, key: (Lineage, u32, usize), pseudo: Option<&PseudoElement>, hits: u32) {
        self.0.borrow_mut().found.entry(key).or_default().push((pseudo.cloned(), hits));
    }

    /// El número de una lista de reglas. Si son las mismas es el mismo, se hayan encontrado como se hayan encontrado.
    pub(super) fn number(&self, mut hits: Vec<Hit>) -> u32 {
        hits.sort_unstable();
        let inner = &mut *self.0.borrow_mut();
        if let Some(known) = inner.lists.get(&*hits) {
            return *known;
        }
        let (hits, number): (Rc<[Hit]>, u32) = (hits.into(), inner.hits.len() as u32);
        inner.hits.push(hits.clone());
        inner.lists.insert(hits, number);
        number
    }

    pub(super) fn hits(&self, number: u32) -> Rc<[Hit]> {
        self.0.borrow().hits[number as usize].clone()
    }

    /// Lo que toma del padre y del contenedor quien tiene esas reglas.
    pub(super) fn heritage(
        &self,
        hits: u32,
        pseudo: Option<&PseudoElement>,
        [parent, container_box]: [&Arc<ComputedStyle>; 2],
    ) -> Heritage {
        // La viñeta se coloca según la caja de su elemento.
        let is_exacting = pseudo == Some(&PseudoElement::Marker) || self.0.borrow().exacting.contains(&hits);
        Heritage::of(parent, container_box, is_exacting)
    }

    /// El estilo que resultó de lo mismo.
    pub(super) fn style(
        &self,
        key: &StyleKey,
        around: [Option<&Arc<ComputedStyle>>; 2],
    ) -> Option<Option<Arc<ComputedStyle>>> {
        let inner = self.0.borrow();
        if !inner.is_around(around) {
            return None;
        }
        inner.styles.get(key).map(|known| known.style.clone())
    }

    /// Recuerda un estilo, si depende solo de lo que hay en la clave.
    pub(super) fn keep(
        &self,
        mut key: StyleKey,
        around: [Option<&Arc<ComputedStyle>>; 2],
        above: [&Arc<ComputedStyle>; 2],
        style: Option<Arc<ComputedStyle>>,
        dependencies: Dependencies,
    ) {
        const OTHERS: Dependencies = Dependencies::CONTAINER
            .union(Dependencies::SIBLINGS)
            .union(Dependencies::ATTRIBUTES)
            .union(Dependencies::FONT_METRICS);
        if dependencies.intersects(OTHERS) {
            return;
        }
        let inner = &mut *self.0.borrow_mut();
        if dependencies.intersects(Dependencies::PARENT) && inner.exacting.insert(key.hits) {
            key.heritage = Heritage::of(above[0], above[1], true);
        }
        if !inner.is_around(around) {
            inner.styles.clear();
            inner.around = around.map(Option::<&Arc<_>>::cloned);
        }
        inner.styles.insert(key, Known { style, _above: above.map(Arc::clone) });
    }
}

impl Inner {
    /// Los estilos que se recuerdan se calcularon con esa raíz y ese `<body>`.
    fn is_around(&self, around: [Option<&Arc<ComputedStyle>>; 2]) -> bool {
        self.around.iter().zip(around).all(|(old, new)| match (old, new) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        })
    }

    /// El número de una etiqueta, con su espacio de nombres.
    fn tag<E: Element>(&mut self, element: &E) -> u32 {
        let (name, namespace) = (element.local_name(), element.namespace());
        if let Some(known) = self.tags.get(name)
            && let Some((_, number)) = known.iter().find(|(own, _)| **own == *namespace)
        {
            return *number;
        }
        let number = TAGS | self.tag_count;
        self.tag_count += 1;
        self.tags.entry(name.into()).or_default().push((namespace.into(), number));
        number
    }
}

impl Alphabet {
    fn fold<'n>(&self, name: &'n str) -> Cow<'n, str> {
        if self.ignores_case { lower(name) } else { name.into() }
    }

    /// Apunta lo que mira un selector. `is_above` dice si su sujeto es alguien que contiene al elemento.
    fn add(&mut self, selector: &Selector, is_above: bool) {
        for (i, compound) in selector.compounds().iter().enumerate() {
            let is_above = is_above || i > 0;
            for simple in &compound.simples {
                self.add_simple(simple, is_above);
            }
        }
    }

    fn add_list(&mut self, list: &SelectorList, is_above: bool) {
        list.selectors().iter().for_each(|selector| self.add(selector, is_above));
    }

    fn add_simple(&mut self, simple: &Simple, is_above: bool) {
        let new = Atom { number: self.next, is_above };
        let known = match simple {
            Simple::Type(selector) => {
                if let Some(name) = selector.name.as_deref().filter(|_| is_above) {
                    self.types.insert(lower(name).into());
                }
                return;
            }
            Simple::Class(class) => {
                let name = self.fold(class).into();
                self.classes.entry(name).or_insert(new)
            }
            Simple::Id(id) => {
                let name = self.fold(id).into();
                self.ids.entry(name).or_insert(new)
            }
            Simple::Attribute(selector) => {
                let known = self.attributes.entry(lower(&selector.name).into()).or_default();
                let at = known.iter().position(|(own, _)| *own == **selector).unwrap_or_else(|| {
                    known.push(((**selector).clone(), new));
                    known.len() - 1
                });
                &mut known[at].1
            }
            Simple::PseudoClass(_, PseudoClass::State(state)) => {
                self.asks_editing |= state.intersects(ElementState::READ_WRITE);
                let at = self.states.iter().position(|(own, _)| own == state).unwrap_or_else(|| {
                    self.states.push((*state, new));
                    self.states.len() - 1
                });
                &mut self.states[at].1
            }
            Simple::Lang(ranges) => {
                let at = self.languages.iter().position(|(own, _)| own == ranges).unwrap_or_else(|| {
                    self.languages.push((ranges.clone(), new));
                    self.languages.len() - 1
                });
                &mut self.languages[at].1
            }
            Simple::PseudoClass(_, class) => {
                self.asks_editing |= *class == PseudoClass::ReadOnly;
                match GLANCES.iter().position(|glance| glance == class) {
                    Some(at) => self.glances[at].get_or_insert(new),
                    None => return,
                }
            }
            Simple::Is(_, list) | Simple::Where(list) | Simple::Not(list) | Simple::Nesting(Some(list)) => {
                return self.add_list(list, is_above);
            }
            _ => return,
        };
        known.is_above |= is_above;
        self.next += 1;
    }

    /// Qué cumple un elemento.
    fn read<E: Element>(&self, element: &E, tag: u32, matcher: &Matcher, own: &mut Vec<u32>, above: &mut Vec<u32>) {
        if !self.languages.is_empty() {
            let language = matcher.language(element);
            // Los que contiene hablan lo mismo mientras no digan otra cosa: en el linaje basta con apuntar dónde cambia.
            let speaks = element.own_language().is_some() && self.languages.iter().any(|(_, atom)| atom.is_above);
            above.extend(speaks.then_some(SPEAKS));
            // Hay hojas que preguntan por decenas de idiomas, y casi toda la página habla el mismo.
            let mut spoken = self.spoken.borrow_mut();
            if spoken.as_ref().is_none_or(|(last, _)| *last != language) {
                let asked = self.languages.iter();
                let fits = asked.filter(|(ranges, _)| matches_ranges(ranges, language.as_deref()));
                let atoms = fits.map(|(_, atom)| *atom).collect();
                *spoken = Some((language, atoms));
            }
            for atom in spoken.iter().flat_map(|(_, atoms)| atoms) {
                own.push(atom.number);
                above.extend((speaks && atom.is_above).then_some(atom.number));
            }
        }
        let mut push = |atom: &Atom| {
            own.push(atom.number);
            if atom.is_above {
                above.push(atom.number);
            }
        };
        if let Some(id) = element.id()
            && let Some(atom) = self.ids.get(&*self.fold(id))
        {
            push(atom);
        }
        element.each_class(&mut |class| {
            if let Some(atom) = self.classes.get(&*self.fold(class)) {
                push(atom);
            }
        });
        element.each_attribute(&mut |name| {
            for (selector, atom) in self.attributes.get(&*lower(name)).into_iter().flatten() {
                if matches_attribute(selector, element) {
                    push(atom);
                }
            }
        });
        if !self.states.is_empty() {
            let states = element.states();
            self.states.iter().filter(|(state, _)| states.intersects(*state)).for_each(|(_, atom)| push(atom));
        }
        for (class, atom) in GLANCES.iter().zip(&self.glances) {
            if let Some(atom) = atom
                && at_a_glance(*class, element)
            {
                push(atom);
            }
        }
        if self.types.contains(&*lower(element.local_name())) {
            above.push(tag);
        }
        // Lo que no dice si se puede escribir en él es como el que lo contiene, y eso ya está en su linaje. Subir a mirarlo con cada uno costaría tanto como
        // lo hondo que esté.
        if self.asks_editing
            && let Some(can_write) = element.own_editing()
        {
            let mark = if can_write { EDITED } else { SEALED };
            own.push(mark);
            above.push(mark);
        }
    }
}

fn at_a_glance<E: Element>(class: PseudoClass, element: &E) -> bool {
    match class {
        PseudoClass::FirstChild => element.previous_sibling().is_none(),
        PseudoClass::LastChild => element.next_sibling().is_none(),
        PseudoClass::OnlyChild => element.previous_sibling().is_none() && element.next_sibling().is_none(),
        PseudoClass::Empty => element.is_empty(),
        // Por sí mismo: ver `Alphabet::asks_editing`.
        PseudoClass::ReadOnly => element.namespace() == HTML_NAMESPACE && !element.has_state(ElementState::READ_WRITE),
        _ => false,
    }
}

fn lower(name: &str) -> Cow<'_, str> {
    if name.bytes().any(|b| b.is_ascii_uppercase()) { name.to_ascii_lowercase().into() } else { name.into() }
}

/// Verdadero si lo que contesta un selector depende solo de la huella del elemento y de su linaje.
pub(super) fn is_plain(selector: &Selector) -> bool {
    is_plain_for(selector, false)
}

/// `is_above` dice si el sujeto del selector es alguien que contiene al elemento.
fn is_plain_for(selector: &Selector, is_above: bool) -> bool {
    let compounds = selector.compounds();
    let is_simple_enough = compounds.iter().enumerate().all(|(i, compound)| {
        matches!(compound.combinator, None | Some(Combinator::Descendant | Combinator::Child))
            && compound.simples.iter().all(|simple| is_plain_simple(simple, is_above || i > 0))
    });
    // En `.a > * > .b` importa cuántos hay en medio aunque nadie diga nada de ellos, y eso el linaje no lo cuenta.
    let counts = compounds.iter().any(|c| c.combinator == Some(Combinator::Child));
    is_simple_enough && (!counts || compounds[1..].iter().all(asks_for_something))
}

fn is_plain_simple(simple: &Simple, is_above: bool) -> bool {
    match simple {
        Simple::Type(selector) => selector.name.is_some() || !selector.has_namespace(),
        Simple::Id(_) | Simple::Class(_) | Simple::Attribute(_) | Simple::Lang(_) => true,
        Simple::PseudoClass(_, PseudoClass::State(_) | PseudoClass::Root | PseudoClass::Never) => true,
        // En los de arriba harían distintos dos linajes que para casi todas las reglas son el mismo.
        Simple::PseudoClass(_, class) => !is_above && GLANCES.contains(class),
        Simple::Is(_, list) | Simple::Where(list) | Simple::Not(list) | Simple::Nesting(Some(list)) => {
            list.selectors().iter().all(|selector| is_plain_for(selector, is_above))
        }
        Simple::Never(_) => true,
        Simple::PseudoElement(pseudo) => matches!(**pseudo, PseudoElementSelector::Named(..)),
        _ => false,
    }
}

/// Verdadero si no lo puede cumplir alguien de quien no se sabe nada. Un idioma sí, porque se lo da quien lo contiene.
fn asks_for_something(compound: &Compound) -> bool {
    compound.simples.iter().any(|simple| match simple {
        Simple::Type(selector) => selector.name.is_some(),
        Simple::Id(_) | Simple::Class(_) | Simple::Attribute(_) | Simple::PseudoClass(..) => true,
        Simple::Is(_, list) | Simple::Where(list) | Simple::Nesting(Some(list)) => {
            list.selectors().iter().all(|selector| asks_for_something(selector.subject()))
        }
        _ => false,
    })
}
