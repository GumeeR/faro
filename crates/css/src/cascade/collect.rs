//! Qué reglas casan con un elemento y en qué orden mandan.

use std::cell::OnceCell;
use std::sync::Arc;

use super::rules::{Contents, Drawer, Reach, RuleData, RuleSet};
use crate::declarations::DeclarationBlock;
use crate::selectors::{
    AncestorFilter, Element, Matcher, PseudoElement, Roots, ScopeChain, Selector, Specificity, Subject, hosts_up_to,
};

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
        let inside = OnceCell::new();
        // Las reglas de un mismo ámbito suelen ir seguidas.
        let mut last: Option<(*const ScopeChain, Option<Roots>)> = None;
        buckets.each(self.element, drawers, |entry, class| {
            if !entry.ancestors.may_match(self.filter) {
                return;
            }
            let rule = &source.rules.rules[entry.rule as usize];
            let distance = match &rule.scope {
                None => {
                    let subject = Subject::new(None, source.host);
                    self.matcher.selector_by(entry.selector(), class, self.element, &subject).then_some(None)
                }
                Some(chain) => {
                    let address = Arc::as_ptr(chain);
                    let roots =
                        last.filter(|(known, _)| *known == address).map(|(_, roots)| roots).unwrap_or_else(|| {
                            let inside = inside.get_or_init(|| self.inside(source)).as_ref();
                            inside.map(|inside| self.matcher.scope_roots(chain, inside, source.host))
                        });
                    last = Some((address, roots));
                    roots.and_then(|roots| self.distance(entry.selector(), class, roots, source.host)).map(Some)
                }
            };
            let Some(distance) = distance else { return };
            if rule.containers.is_some() && !(self.containers)(rule) {
                return;
            }
            let priority = Priority::new(source.origin, source.tree, false, rule.layer);
            let priority = priority.with_rule(entry.selector().specificity, distance, entry.rule);
            out(entry.rule, Matched { declarations: &rule.declarations, contents: rule.contents, priority });
        });
    }

    /// Quien tiene que estar en los `@scope`, que es del árbol de las reglas: el elemento, o el anfitrión que ofrece la pieza de `::part()`.
    /// Lo que se enseña en un hueco es de otro árbol y no está en ninguno.
    fn inside(&self, source: &Source<'_>) -> Option<E> {
        match source.reach {
            Reach::Inside | Reach::Host => Some(self.element.clone()),
            Reach::Part => hosts_up_to(self.element, source.host).and_then(|mut hosts| hosts.pop()),
            Reach::Slotted => None,
        }
    }

    /// Los pasos que hay hasta la raíz más cercana con la que casa un selector, si casa con alguna.
    fn distance(&self, selector: &Selector, class: Option<&str>, roots: Roots, host: Option<usize>) -> Option<u16> {
        let fits = |root| self.matcher.selector_by(selector, class, self.element, &Subject::new(Some(root), host));
        if selector.is_below_scope() {
            if let [_, _] = selector.compounds() {
                // De la raíz solo pide que esté por encima del elemento, y eso ya se sabe.
                let (root, distance) = self.matcher.each_root(roots).find(|(_, distance)| *distance > 0)?;
                let subject = Subject::new(Some(root), host);
                return self.matcher.subject(selector, class, self.element, &subject).then_some(distance);
            }
            // Si no casa ni con la más lejana, con ninguna.
            if !fits(self.matcher.farthest_root(roots)?) {
                return None;
            }
        }
        // Si el selector no dice nada de la raíz da igual cuál sea: vale la más cercana.
        let count = if selector.has_scope() { usize::MAX } else { 1 };
        self.matcher.each_root(roots).take(count).find(|(root, _)| fits(*root)).map(|(_, distance)| distance)
    }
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
