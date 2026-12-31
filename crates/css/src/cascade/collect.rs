//! Qué reglas casan con un elemento y en qué orden mandan.

use super::rules::{Contents, Drawer, Entry, Reach, RuleData, RuleSet, ScopeChain};
use crate::declarations::DeclarationBlock;
use crate::selectors::SelectorList;
use crate::selectors::{AncestorFilter, Element, Matcher, PseudoElement, Specificity, Subject, hosts_up_to};

/// De dónde viene una declaración, de la que menos manda a la que más. En lo importante, al revés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(super) enum Origin {
    /// La hoja del navegador.
    UserAgent = 0,
    /// Una hoja de la persona que navega.
    User = 1,
    /// Atributos de HTML y de SVG que son estilo, como `bgcolor`. Cuentan como del autor, pero cualquier regla les gana.
    Hint = 2,
    /// La página.
    Author = 3,
}

/// Todo lo que decide entre dos declaraciones normales, en un número: gana el mayor.
///
/// De los bits altos a los bajos van el origen, el árbol, si está en el propio elemento, la capa, la especificidad, la cercanía de la
/// raíz de `@scope` y el orden de aparición, que es justo la lista de criterios de la norma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Priority(u128);

impl Priority {
    const LAYER_BITS: u32 = 21;
    const NO_LAYER: u32 = (1 << Priority::LAYER_BITS) - 1;
    /// Lo que se compara al revés en las declaraciones importantes: el origen, el árbol y la capa.
    const FLIPPED: u128 = (0b11 << 126) | (0xff << 118) | ((Priority::NO_LAYER as u128) << 96);

    fn new(origin: Origin, tree: usize, attached: bool, layer: u32) -> Priority {
        // Los árboles llegan de fuera adentro, y en lo normal gana el de fuera.
        let tree = 0xff - tree.min(0xff);
        Priority(
            ((origin as u128) << 126)
                | ((tree as u128) << 118)
                | (u128::from(attached) << 117)
                | (u128::from(layer.min(Priority::NO_LAYER)) << 96),
        )
    }

    fn with_rule(self, specificity: Specificity, distance: Option<u16>, order: u32) -> Priority {
        let Specificity { ids, classes, types } = specificity;
        // Cuanto más cerca, más manda; lo que no está en ningún ámbito es lo más lejano.
        let closeness = u16::MAX - distance.map_or(u16::MAX, |distance| distance.min(u16::MAX - 1));
        Priority(
            self.0
                | (u128::from(ids) << 80)
                | (u128::from(classes) << 64)
                | (u128::from(types) << 48)
                | (u128::from(closeness) << 32)
                | u128::from(order),
        )
    }

    /// Lo mismo entre declaraciones importantes.
    pub fn important(self) -> Priority {
        Priority(self.0 ^ Priority::FLIPPED)
    }

    /// Lo que hace falta para `revert-layer`: el sitio de la capa, sin más detalle.
    pub fn position(self) -> u32 {
        (self.0 >> 96) as u32
    }
}

/// Primer sitio del origen al que pertenece otro: `revert` vuelve a lo que haya por debajo.
pub(super) fn origin_floor(position: u32) -> u32 {
    // Los atributos y las reglas son un mismo origen.
    let origin = (position >> 30).min(Origin::Hint as u32);
    origin << 30
}

/// Verdadero si es un sitio de la página: de sus hojas, de un atributo `style` o de una animación.
pub(super) fn is_author(position: u32) -> bool {
    position >> 30 == Origin::Author as u32
}

/// Un bloque que vale para el elemento.
#[derive(Debug, Clone, Copy)]
pub(super) struct Matched<'a> {
    pub declarations: &'a DeclarationBlock,
    pub contents: Contents,
    pub priority: Priority,
}

impl<'a> Matched<'a> {
    /// Un bloque del propio elemento: su atributo `style` o los atributos que son estilo.
    pub fn attached(declarations: &'a DeclarationBlock, origin: Origin, tree: usize) -> Matched<'a> {
        let priority = if origin == Origin::Author {
            Priority::new(origin, tree, true, Priority::NO_LAYER)
        } else {
            Priority::new(origin, tree, false, 0)
        };
        Matched { declarations, contents: Contents::of(declarations), priority }
    }
}

/// Lo que se busca.
pub(super) struct Search<'a, E> {
    pub element: &'a E,
    pub pseudo: Option<&'a PseudoElement>,
    pub matcher: &'a Matcher,
    pub filter: &'a AncestorFilter,
    /// Estilo de partida de un elemento que acaba de aparecer.
    pub starting: bool,
    /// Dice si se cumplen los `@container` de una regla.
    pub containers: &'a dyn Fn(&RuleData) -> bool,
}

/// Un conjunto de reglas y su sitio en la cascada.
pub(super) struct Source<'a> {
    pub rules: &'a RuleSet,
    pub origin: Origin,
    /// Lugar del árbol, de fuera adentro.
    pub tree: usize,
    pub reach: Reach,
    /// Anfitrión del árbol, si es de sombra.
    pub host: Option<usize>,
}

impl<E: Element> Search<'_, E> {
    /// Da los bloques de un conjunto de reglas que valen para el elemento, cada uno con el número de su regla. Solo busca en esos cajones.
    pub fn collect<'a>(&self, source: &Source<'a>, drawers: &[Drawer], mut out: impl FnMut(u32, Matched<'a>)) {
        // Cuesta menos mirar si hay algo que construir la clave con el nombre del pseudoelemento.
        let Some(buckets) = source.rules.buckets.get(&(source.reach, self.pseudo.cloned())) else { return };
        let mut scopes = Scopes::new(self.element, source);
        buckets.each(self.element, drawers, |entry| {
            if !entry.ancestors.may_match(self.filter) {
                return;
            }
            let rule = &source.rules.rules[entry.rule as usize];
            if rule.starting && !self.starting {
                return;
            }
            let Some(distance) = self.matches(entry, rule, &mut scopes) else { return };
            if rule.containers.is_some() && !(self.containers)(rule) {
                return;
            }
            let priority = Priority::new(source.origin, source.tree, false, rule.layer);
            let priority = priority.with_rule(entry.selector().specificity, distance, entry.rule);
            out(entry.rule, Matched { declarations: &rule.declarations, contents: rule.contents, priority });
        });
    }

    /// Si el selector casa, a qué distancia está la raíz de su ámbito, que solo la hay en un `@scope`.
    fn matches(&self, entry: &Entry, rule: &RuleData, scopes: &mut Scopes<E>) -> Option<Option<u16>> {
        let selector = entry.selector();
        let host = scopes.host;
        let Some(chain) = &rule.scope else {
            let subject = Subject::new(None, host);
            return self.matcher.selector(selector, self.element, &subject).then_some(None);
        };
        // Si el selector no dice nada de la raíz da igual cuál sea: vale la más cercana.
        let roots = scopes.roots(chain, self.matcher);
        let roots = if selector.has_scope() { roots } else { &roots[..roots.len().min(1)] };
        if selector.is_below_scope() && roots.len() > 1 {
            // Si no casa ni con la más lejana, con ninguna.
            let (farthest, _) = roots[roots.len() - 1];
            if !self.matcher.selector(selector, self.element, &Subject::new(Some(farthest), host)) {
                return None;
            }
        }
        roots.iter().find_map(|(root, distance)| {
            let subject = Subject::new(Some(*root), host);
            self.matcher.selector(selector, self.element, &subject).then_some(Some(*distance))
        })
    }
}

/// Raíces de los `@scope` en los que está el elemento, de la más cercana a la más lejana y con los pasos que hay hasta ellas. Todas las
/// reglas de un mismo ámbito preguntan lo mismo.
struct Scopes<E> {
    /// Quien tiene que estar en el ámbito, que es del árbol de las reglas: el elemento, o el anfitrión que ofrece la pieza de `::part()`.
    /// Lo que se enseña en un hueco es de otro árbol y no está en ninguno.
    inside: Option<E>,
    /// Anfitrión de ese árbol.
    host: Option<usize>,
    known: Vec<(*const ScopeChain, Vec<(usize, u16)>)>,
}

impl<E: Element> Scopes<E> {
    fn new(element: &E, source: &Source<'_>) -> Scopes<E> {
        let inside = match source.reach {
            Reach::Inside | Reach::Host => Some(element.clone()),
            Reach::Part => hosts_up_to(element, source.host).and_then(|mut hosts| hosts.pop()),
            Reach::Slotted => None,
        };
        Scopes { inside, host: source.host, known: Vec::new() }
    }

    fn roots(&mut self, chain: &ScopeChain, matcher: &Matcher) -> &[(usize, u16)] {
        let address: *const ScopeChain = chain;
        if let Some(i) = self.known.iter().position(|(known, _)| *known == address) {
            return &self.known[i].1;
        }
        let outer: Vec<Option<usize>> = match &chain.outer {
            Some(outer) => self.roots(outer, matcher).iter().map(|(root, _)| Some(*root)).collect(),
            None => vec![None],
        };
        let host = self.host;
        // El elemento y los que lo contienen. Un ámbito dentro de otro no puede salirse de él.
        let mut around: Vec<E> = Vec::new();
        let mut at = self.inside.clone().filter(|_| !outer.is_empty());
        while let Some(element) = at {
            at = parent_in_tree(&element, host).filter(|_| outer.last() != Some(&Some(element.key())));
            around.push(element);
        }
        let start_depends = chain.rule.start.as_ref().is_some_and(|start| !start.needs_only_farthest_scope());
        let outer = if start_depends { outer } else { outer.last().copied().into_iter().collect() };

        // Verdadero si entre el elemento y esa raíz hay un límite: `to (.b)`.
        let is_beyond = |root: usize| {
            let subject = Subject::new(Some(around[root].key()), host);
            let is_end =
                |e: &E| chain.rule.end.as_ref().is_some_and(|end| matcher.specificity(end, e, &subject).is_some());
            around[..=root].iter().any(is_end)
        };
        // Casi siempre, si lo hay para una raíz también para las que están más lejos. Entonces se busca a medias la primera: con ámbitos dentro de
        // ámbitos, mirarlas todas costaría el cubo de la hondura.
        let has_end = chain.rule.end.is_some();
        let is_simple = chain.rule.end.as_ref().is_none_or(SelectorList::needs_only_farthest_scope);
        let mut near = around.len();
        if has_end && is_simple && around.len().checked_sub(1).is_some_and(is_beyond) {
            let mut from = 0;
            while from < near {
                let middle = (from + near) / 2;
                if is_beyond(middle) { near = middle } else { from = middle + 1 }
            }
        }

        let mut found: Vec<(usize, u16)> = Vec::new();
        for scope in outer {
            let subject = Subject::new(scope, host);
            for (i, candidate) in around[..near].iter().enumerate() {
                let is_root = match &chain.rule.start {
                    Some(start) => matcher.specificity(start, candidate, &subject).is_some(),
                    // Una hoja que cuelga directamente del árbol de sombra es del anfitrión.
                    None => match chain.owner.or(host) {
                        Some(owner) => owner == candidate.key(),
                        None => candidate.is_root(),
                    },
                };
                if is_root && (is_simple || !is_beyond(i)) {
                    found.push((candidate.key(), u16::try_from(i).unwrap_or(u16::MAX)));
                }
                if Some(candidate.key()) == scope {
                    break;
                }
            }
        }
        found.sort_by_key(|(_, distance)| *distance);
        found.dedup();
        self.known.push((address, found));
        &self.known[self.known.len() - 1].1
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
    use super::*;

    #[test]
    fn orden_de_los_criterios() {
        let rule = |origin, tree, layer, ids, distance, order| {
            Priority::new(origin, tree, false, layer).with_rule(
                Specificity { ids, classes: 0, types: 0 },
                distance,
                order,
            )
        };
        let author = Origin::Author;
        // De menos a más.
        let normal = [
            rule(Origin::UserAgent, 0, 5, 9, None, 9),
            rule(Origin::User, 0, 0, 0, None, 0),
            rule(Origin::Hint, 0, 0, 0, None, 0),
            rule(author, 1, 5, 9, None, 9),
            rule(author, 0, 0, 9, None, 9),
            rule(author, 0, 1, 0, None, 9),
            rule(author, 0, 1, 1, None, 8),
            rule(author, 0, 1, 1, Some(3), 1),
            rule(author, 0, 1, 1, Some(2), 0),
            rule(author, 0, 1, 1, Some(2), 1),
            Priority::new(author, 0, true, Priority::NO_LAYER),
        ];
        assert!(normal.is_sorted(), "{normal:x?}");
        let important: Vec<Priority> = [
            rule(author, 0, 1, 9, None, 9),
            rule(author, 0, 0, 0, None, 0),
            rule(author, 0, 0, 1, None, 0),
            rule(author, 1, 1, 0, None, 0),
            rule(Origin::User, 0, 0, 0, None, 0),
            rule(Origin::UserAgent, 0, 0, 0, None, 0),
        ]
        .map(Priority::important)
        .into();
        assert!(important.is_sorted(), "{important:x?}");
        let inline = Priority::new(author, 0, true, Priority::NO_LAYER).important();
        assert!(inline > rule(author, 0, 0, 9, None, 9).important());
    }

    #[test]
    fn revert_vuelve_al_origen_anterior() {
        let position = |origin| Priority::new(origin, 0, false, 3).position();
        assert!(position(Origin::User) < origin_floor(position(Origin::Author)));
        assert!(position(Origin::Hint) >= origin_floor(position(Origin::Author)));
        assert!(position(Origin::UserAgent) < origin_floor(position(Origin::User)));
        assert_eq!(origin_floor(position(Origin::UserAgent)), 0);
    }
}
