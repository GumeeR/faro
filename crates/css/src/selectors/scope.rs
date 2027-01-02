//! `@scope`: en qué ámbitos está un elemento, y con qué raíz.
//!
//! Las raíces de un elemento son las de su padre, con él delante si también lo es, menos las que corta el límite. Así que se recuerdan: cada
//! elemento pregunta una vez si él empieza el ámbito y si lo acaba, y no lo que ya preguntaron todos los que lo contienen. Las listas comparten lo
//! que tienen igual, que casi siempre es todo.

use std::sync::Arc;

use faro_base::hash::HashMap;

use super::matching::{Matcher, Subject};
use super::{Element, SelectorList};

/// Los `@scope` en los que está una regla, de dentro afuera.
#[derive(Debug)]
pub(crate) struct ScopeChain {
    /// Quién puede ser la raíz. Si no se dice, el dueño de la hoja.
    pub start: Option<SelectorList>,
    /// Dónde deja de valer.
    pub end: Option<SelectorList>,
    /// Elemento que contiene a la hoja.
    pub owner: Option<usize>,
    pub outer: Option<Arc<ScopeChain>>,
}

/// Una raíz y las que tiene por encima.
#[derive(Debug, Clone, Copy)]
struct Root {
    key: usize,
    /// Cuántos la contienen.
    level: u32,
    above: Option<u32>,
    /// La más lejana de la lista.
    farthest: usize,
}

/// Las raíces de un ámbito en las que está un elemento. Solo vale hasta que se vuelve a preguntar al [`Matcher`] por otras.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Roots {
    nearest: Option<u32>,
    /// Cuántos contienen al elemento.
    level: u32,
}

impl Roots {
    pub fn is_empty(self) -> bool {
        self.nearest.is_none()
    }
}

/// Ámbito, elemento y anfitrión del árbol.
type Asked = (usize, usize, Option<usize>);

/// Lo que se recuerda.
#[derive(Debug, Default)]
pub(super) struct Scopes {
    roots: Vec<Root>,
    known: HashMap<Asked, Roots>,
}

/// Raíces y respuestas que se guardan antes de empezar de nuevo.
const MAX_REMEMBERED: usize = 1 << 17;

/// Cuántos antecesores se apuntan de una vez. Más arriba se calcula sin dejar rastro: en un árbol muy hondo, cada uno podría tener una lista
/// distinta y tan larga como su hondura.
const STRETCH: usize = 256;

impl Scopes {
    pub fn clear(&mut self) {
        self.roots.clear();
        self.known.clear();
    }

    fn push(&mut self, key: usize, level: u32, above: Option<u32>) -> Option<u32> {
        let farthest = above.map_or(key, |above| self.roots[above as usize].farthest);
        self.roots.push(Root { key, level, above, farthest });
        u32::try_from(self.roots.len() - 1).ok()
    }
}

impl Matcher {
    /// Las raíces de un ámbito en las que está el elemento. `host` es el anfitrión del árbol de las reglas.
    pub(crate) fn scope_roots<E: Element>(&self, chain: &ScopeChain, element: &E, host: Option<usize>) -> Roots {
        let mut scopes = self.scopes.borrow_mut();
        if scopes.roots.len().max(scopes.known.len()) >= MAX_REMEMBERED {
            scopes.clear();
        }
        drop(scopes);
        self.roots(chain, element, host)
    }

    /// Cada raíz, de la más cercana a la más lejana, con los pasos que hay hasta ella.
    pub(crate) fn each_root(&self, roots: Roots) -> impl Iterator<Item = (usize, u16)> {
        self.chained(roots.nearest).map(move |root| {
            let distance = roots.level - root.level;
            (root.key, u16::try_from(distance).unwrap_or(u16::MAX))
        })
    }

    /// La más lejana.
    pub(crate) fn farthest_root(&self, roots: Roots) -> Option<usize> {
        roots.nearest.map(|at| self.root(at).farthest)
    }

    fn root(&self, at: u32) -> Root {
        self.scopes.borrow().roots[at as usize]
    }

    fn chained(&self, nearest: Option<u32>) -> impl Iterator<Item = Root> {
        std::iter::successors(nearest.map(|at| self.root(at)), |root| root.above.map(|at| self.root(at)))
    }

    fn roots<E: Element>(&self, chain: &ScopeChain, element: &E, host: Option<usize>) -> Roots {
        let asked = |element: &E| (std::ptr::from_ref(chain) as usize, element.key(), host);
        let known = |element: &E| self.scopes.borrow().known.get(&asked(element)).copied();
        if let Some(known) = known(element) {
            return known;
        }
        let note = |element: &E, roots| _ = self.scopes.borrow_mut().known.insert(asked(element), roots);
        let mut pending = vec![element.clone()];
        let mut parent: Option<(E, Roots)> = None;
        while let Some(above) = parent_in_tree(&pending[pending.len() - 1], host) {
            if let Some(roots) = known(&above) {
                parent = Some((above, roots));
                break;
            }
            if pending.len() == STRETCH {
                let outer = chain.outer.as_ref().map(|outer| self.roots(outer, &above, host));
                let roots = self.roots_afresh(chain, &above, outer, host);
                note(&above, roots);
                parent = Some((above, roots));
                break;
            }
            pending.push(above);
        }
        while let Some(element) = pending.pop() {
            let roots = self.roots_below(chain, &element, parent.as_ref(), host);
            note(&element, roots);
            if pending.is_empty() {
                return roots;
            }
            parent = Some((element, roots));
        }
        unreachable!("el primero que se apunta es el elemento, y es el último que sale")
    }

    /// Las de un elemento, a partir de las de su padre.
    fn roots_below<E: Element>(
        &self,
        chain: &ScopeChain,
        element: &E,
        parent: Option<&(E, Roots)>,
        host: Option<usize>,
    ) -> Roots {
        let level = parent.map_or(0, |(_, roots)| roots.level + 1);
        let outer = chain.outer.as_ref().map(|outer| self.roots(outer, element, host));
        if let (Some(now), Some((parent, _)), Some(chain_outside)) = (outer, parent, &chain.outer) {
            let before = self.roots(chain_outside, parent, host).nearest;
            let has_only_grown = now.nearest == before
                || now
                    .nearest
                    .map(|at| self.root(at))
                    .is_some_and(|root| root.key == element.key() && root.above == before);
            if !has_only_grown {
                // El ámbito de fuera se ha acabado, al menos para alguna de sus raíces, y con ella las que colgaban de ella.
                return self.roots_afresh(chain, element, outer, host);
            }
        }
        if outer.is_some_and(Roots::is_empty) {
            return Roots { nearest: None, level };
        }
        let mut nearest = parent.and_then(|(_, roots)| roots.nearest);
        if let (Some(end), Some(at)) = (&chain.end, nearest)
            && (!end.needs_only_farthest_scope() || self.is_there(end, element, Some(self.root(at).farthest), host))
        {
            let mut stack: Vec<(usize, u32)> = self.chained(nearest).map(|root| (root.key, root.level)).collect();
            stack.reverse();
            let before = stack.len();
            self.cut(end, element, &mut stack, host);
            if stack.len() < before {
                nearest = self.stacked(&stack);
            }
        }
        if self.is_scope_root(chain, element, level, outer, host) {
            nearest = self.scopes.borrow_mut().push(element.key(), level, nearest);
        }
        Roots { nearest, level }
    }

    /// Las de un elemento, sin saber las de su padre. `outer` son las que tiene él en el ámbito de fuera.
    fn roots_afresh<E: Element>(
        &self,
        chain: &ScopeChain,
        element: &E,
        outer: Option<Roots>,
        host: Option<usize>,
    ) -> Roots {
        // Un ámbito dentro de otro no puede salirse de él.
        let farthest = outer.and_then(|outer| self.farthest_root(outer));
        let mut around = vec![element.clone()];
        if outer.is_none_or(|outer| !outer.is_empty()) {
            while let Some(above) = around.last().filter(|last| farthest != Some(last.key()))
                && let Some(above) = parent_in_tree(above, host)
            {
                around.push(above);
            }
        }
        let level = outer.map_or(around.len() as u32 - 1, |outer| outer.level);
        if outer.is_some_and(Roots::is_empty) {
            return Roots { nearest: None, level };
        }
        let mut stack = Vec::new();
        for (i, candidate) in around.iter().enumerate().rev() {
            if let Some(end) = &chain.end {
                self.cut(end, candidate, &mut stack, host);
            }
            let level = level - i as u32;
            if self.is_scope_root(chain, candidate, level, outer, host) {
                stack.push((candidate.key(), level));
            }
        }
        Roots { nearest: self.stacked(&stack), level }
    }

    /// Apunta una lista de raíces, de la más lejana a la más cercana.
    fn stacked(&self, stack: &[(usize, u32)]) -> Option<u32> {
        let mut scopes = self.scopes.borrow_mut();
        stack.iter().fold(None, |above, (key, level)| scopes.push(*key, *level, above))
    }

    /// Quita las raíces que tienen su límite en este elemento. Van de la más lejana a la más cercana.
    fn cut<E: Element>(&self, end: &SelectorList, element: &E, stack: &mut Vec<(usize, u32)>, host: Option<usize>) {
        let is_end = |root: &(usize, u32)| self.is_there(end, element, Some(root.0), host);
        if end.needs_only_farthest_scope() {
            // Si lo es para una, también para las que están más lejos.
            let gone = stack.partition_point(is_end);
            stack.drain(..gone);
        } else {
            stack.retain(|root| !is_end(root));
        }
    }

    /// Verdadero si el elemento empieza el ámbito y no lo acaba él mismo.
    fn is_scope_root<E: Element>(
        &self,
        chain: &ScopeChain,
        element: &E,
        level: u32,
        outer: Option<Roots>,
        host: Option<usize>,
    ) -> bool {
        let starts = match (&chain.start, outer) {
            // Una hoja que cuelga directamente del árbol de sombra es del anfitrión.
            (None, _) => match chain.owner.or(host) {
                Some(owner) => owner == element.key(),
                None => element.is_root(),
            },
            (Some(start), None) => self.is_there(start, element, None, host),
            (Some(start), Some(outer)) if start.needs_only_farthest_scope() => {
                self.farthest_root(outer).is_some_and(|scope| self.is_there(start, element, Some(scope), host))
            }
            (Some(start), Some(outer)) => self
                .chained(outer.nearest)
                .filter(|scope| scope.level <= level)
                .any(|scope| self.is_there(start, element, Some(scope.key), host)),
        };
        starts && !chain.end.as_ref().is_some_and(|end| self.is_there(end, element, Some(element.key()), host))
    }

    /// Verdadero si un elemento es de los que describe un borde del ámbito.
    fn is_there<E: Element>(
        &self,
        list: &SelectorList,
        element: &E,
        scope: Option<usize>,
        host: Option<usize>,
    ) -> bool {
        self.specificity(list, element, &Subject::new(scope, host)).is_some()
    }
}

/// El padre o, en lo más alto de un árbol de sombra, el anfitrión, que es donde acaba.
fn parent_in_tree<E: Element>(element: &E, host: Option<usize>) -> Option<E> {
    if host == Some(element.key()) {
        return None;
    }
    element.parent().or_else(|| if host.is_some() { element.containing_host() } else { None })
}

#[cfg(test)]
mod tests {
    use faro_base::rng::{Rng, check};

    use super::*;
    use crate::selectors::{ElementState, Nesting, SelectorContext};
    use crate::syntax::with_parser;

    /// Un árbol en el que cada uno tiene como mucho una clase. El primero es la raíz, y los padres van antes que los hijos.
    struct Tree(Vec<(Option<usize>, &'static str)>);

    #[derive(Clone)]
    struct Node<'a>(&'a Tree, usize);

    impl Node<'_> {
        fn sibling(&self, mut among: impl Iterator<Item = usize>) -> Option<Self> {
            let parent = self.0.0[self.1].0?;
            among.find(|other| self.0.0[*other].0 == Some(parent)).map(|other| Node(self.0, other))
        }
    }

    impl Element for Node<'_> {
        fn key(&self) -> usize {
            self.1
        }
        fn parent(&self) -> Option<Self> {
            self.0.0[self.1].0.map(|parent| Node(self.0, parent))
        }
        fn previous_sibling(&self) -> Option<Self> {
            self.sibling((0..self.1).rev())
        }
        fn next_sibling(&self) -> Option<Self> {
            self.sibling(self.1 + 1..self.0.0.len())
        }
        fn first_child(&self) -> Option<Self> {
            self.0.0.iter().position(|(parent, _)| *parent == Some(self.1)).map(|child| Node(self.0, child))
        }
        fn is_empty(&self) -> bool {
            self.first_child().is_none()
        }
        fn is_root(&self) -> bool {
            self.1 == 0
        }
        fn local_name(&self) -> &str {
            "div"
        }
        fn namespace(&self) -> &str {
            ""
        }
        fn id(&self) -> Option<&str> {
            None
        }
        fn has_class(&self, class: &str, _: bool) -> bool {
            self.0.0[self.1].1 == class
        }
        fn each_class(&self, f: &mut dyn FnMut(&str)) {
            f(self.0.0[self.1].1);
        }
        fn attribute(&self, _: &str) -> Option<&str> {
            None
        }
        fn each_attribute(&self, _: &mut dyn FnMut(&str)) {}
        fn has_state(&self, _: ElementState) -> bool {
            false
        }
    }

    const EDGES: [&str; 12] = [
        ".a",
        ".b",
        ".c",
        ".a, .b",
        ":scope",
        ":scope > .b",
        ":scope.a, .c",
        ":not(:scope)",
        ".a .b",
        ".a + .b",
        ":is(.a, :scope > .c)",
        "> .a",
    ];

    fn edge(rng: &mut Rng, nesting: Nesting<'_>) -> SelectorList {
        let text = rng.pick(&EDGES);
        let text = if matches!(nesting, Nesting::None) { text.trim_start_matches("> ") } else { text };
        let cx = SelectorContext { nesting, ..SelectorContext::default() };
        with_parser(text, |p| cx.parse(*p)).expect("son selectores correctos")
    }

    /// Lo que dice la norma, sin recordar nada: quien empieza el ámbito dentro de una raíz del de fuera, sin ningún límite de por medio.
    fn by_definition(matcher: &Matcher, chain: &ScopeChain, element: &Node<'_>) -> Vec<(usize, u16)> {
        let outer: Vec<Option<usize>> = match &chain.outer {
            Some(outer) => by_definition(matcher, outer, element).into_iter().map(|(root, _)| Some(root)).collect(),
            None => vec![None],
        };
        let around: Vec<Node<'_>> = std::iter::successors(Some(element.clone()), Element::parent).collect();
        let describes = |list: &SelectorList, e: &Node<'_>, scope| matcher.is_there(list, e, scope, None);
        let is_root = |(i, candidate): &(usize, &Node<'_>)| {
            let starts = outer.iter().any(|scope| {
                let is_inside = scope.is_none_or(|scope| around[*i..].iter().any(|above| above.key() == scope));
                let fits = match &chain.start {
                    Some(start) => describes(start, candidate, *scope),
                    None => chain.owner.map_or(candidate.is_root(), |owner| owner == candidate.key()),
                };
                is_inside && fits
            });
            let ends = |e: &Node<'_>| chain.end.as_ref().is_some_and(|end| describes(end, e, Some(candidate.key())));
            starts && !around[..=*i].iter().any(ends)
        };
        around.iter().enumerate().filter(is_root).map(|(i, root)| (root.key(), i as u16)).collect()
    }

    #[test]
    fn las_raices_recordadas_son_las_de_la_norma() {
        check("raíces de @scope", 4000, |rng| {
            // Unas veces muy hondo y otras muy ancho.
            let (count, near) = if rng.chance(0.05) { (600, 2) } else { (24, 1 + rng.below(12)) };
            let mut tree = Tree(vec![(None, "")]);
            for i in 1..count {
                let parent = i - 1 - rng.below(near.min(i));
                tree.0.push((Some(parent), rng.pick(&["a", "b", "c", "", ""])));
            }
            let mut chain: Option<Arc<ScopeChain>> = None;
            for _ in 0..1 + rng.below(3) {
                let nesting = if chain.is_none() { Nesting::None } else { Nesting::Scope };
                let start = rng.chance(0.85).then(|| edge(rng, nesting));
                let end = rng.chance(0.75).then(|| edge(rng, Nesting::Scope));
                let owner = rng.chance(0.5).then(|| rng.below(6));
                chain = Some(Arc::new(ScopeChain { start, end, owner, outer: chain }));
            }
            let chain = chain.expect("hay al menos uno");
            let matcher = Matcher::default();
            for _ in 0..12 {
                let element = Node(&tree, rng.below(count));
                let roots = matcher.scope_roots(&chain, &element, None);
                let found: Vec<(usize, u16)> = matcher.each_root(roots).collect();
                assert_eq!(found, by_definition(&matcher, &chain, &element));
                assert_eq!(matcher.farthest_root(roots), found.last().map(|(root, _)| *root));
            }
        });
    }
}
