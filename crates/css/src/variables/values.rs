//! Las variables calculadas de un elemento, guardadas sin copiar las de su padre.

use faro_base::hash::{HashMap, HashSet};
use std::sync::Arc;

use super::RegisteredProperty;

/// Valores por nombre. Una variable que se queda sin valor también está, porque tapa el que tuviera más abajo.
type Values = HashMap<Arc<str>, Option<Arc<str>>>;

/// Variables calculadas de un elemento.
///
/// Muchas páginas ponen mil en la raíz, y casi todos sus componentes, unas pocas más. Con una copia de todas en cada uno se irían cientos
/// de megas: un elemento solo guarda las que cambia, y apunta a las de su padre.
#[derive(Debug, Clone, Default)]
pub struct CustomProperties {
    /// Las que pasan a los hijos.
    inherited: Option<Arc<Layer>>,
    /// Las que se registraron con `inherits: false`, si aquí no valen lo que al principio.
    own: Option<Arc<Values>>,
}

/// Lo que cambia un elemento, encima de lo que cambiaron sus antepasados.
#[derive(Debug, Clone)]
struct Layer {
    values: Values,
    below: Option<Arc<Layer>>,
}

impl CustomProperties {
    /// Las del elemento raíz antes de que declare ninguna: las registradas ya valen algo.
    pub(crate) fn initial<'a>(registry: impl Iterator<Item = &'a RegisteredProperty>) -> CustomProperties {
        let values: Values =
            registry.filter(|p| p.initial.is_some()).map(|p| (p.name.clone(), p.initial.clone())).collect();
        let inherited = (!values.is_empty()).then(|| Arc::new(Layer { values, below: None }));
        CustomProperties { inherited, own: None }
    }

    /// Las de un hijo que no declara ninguna.
    pub(crate) fn inheriting(parent: &CustomProperties) -> CustomProperties {
        CustomProperties { inherited: parent.inherited.clone(), own: None }
    }

    /// Valor de una variable, con sus guiones.
    pub fn get(&self, name: &str) -> Option<&str> {
        let own = self.own.as_ref().and_then(|own| own.get(name));
        own.or_else(|| self.layers().find_map(|layer| layer.values.get(name)))?.as_deref()
    }

    /// Nombres y valores, sin ningún orden.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        let mut seen = HashSet::default();
        let layers = self.own.as_deref().into_iter().chain(self.layers().map(|layer| &layer.values));
        let entries = layers.flatten().filter(move |(name, _)| seen.insert(&***name));
        entries.filter_map(|(name, value)| Some((&**name, value.as_deref()?)))
    }

    /// Verdadero si son las mismas y no cuesta verlo. Puede decir que no cuando sí lo son: quien pregunta rehará algo de más, pero nada mal.
    ///
    /// Hay páginas que ponen y quitan unas pocas de las mil de la raíz, y entonces hay que preguntarlo de todos sus elementos.
    pub(crate) fn are_clearly(&self, other: &CustomProperties) -> bool {
        match (self.layers().last(), other.layers().last()) {
            (Some(a), Some(b)) if a.values.len() != b.values.len() => false,
            _ => self == other,
        }
    }

    /// Dónde están. Si coinciden, y mientras vivan, son las mismas.
    pub(crate) fn addresses(&self) -> [usize; 2] {
        let inherited = self.inherited.as_ref().map_or(0, |layer| Arc::as_ptr(layer).addr());
        [inherited, self.own.as_ref().map_or(0, |own| Arc::as_ptr(own).addr())]
    }

    /// Verdadero si no hay ninguna que pase a los hijos.
    pub(crate) fn is_empty(&self) -> bool {
        self.inherited.is_none()
    }

    /// De arriba abajo.
    fn layers(&self) -> impl Iterator<Item = &Arc<Layer>> {
        std::iter::successors(self.inherited.as_ref(), |layer| layer.below.as_ref())
    }

    /// Los nombres que hay encima de una capa, o todos.
    fn names_above<'a>(&'a self, base: Option<&'a Arc<Layer>>) -> impl Iterator<Item = &'a Arc<str>> {
        let layers = self.layers().take_while(move |layer| base.is_none_or(|base| !Arc::ptr_eq(layer, base)));
        self.own.as_deref().into_iter().chain(layers.map(|layer| &layer.values)).flat_map(HashMap::keys)
    }

    /// Cambia una; `None` la deja sin valor. Si no se hereda, los hijos no se enteran.
    pub(crate) fn set(&mut self, name: &Arc<str>, value: Option<Arc<str>>, inherits: bool) {
        if self.get(name) == value.as_deref() {
            return;
        }
        let values = if inherits {
            let top = match self.inherited.take() {
                Some(layer) if Arc::strong_count(&layer) == 1 => layer,
                // La de arriba también es de otro, casi siempre el padre: la de este elemento va encima.
                below => Arc::new(Layer { values: Values::default(), below }),
            };
            &mut Arc::make_mut(self.inherited.insert(top)).values
        } else {
            Arc::make_mut(self.own.get_or_insert_default())
        };
        values.insert(name.clone(), value);
    }

    /// Mete en la capa de este elemento las que tiene debajo mientras sean pequeñas. Así cada una es más del doble que la de encima, y por
    /// muy anidado que esté un elemento solo hay unas pocas que mirar.
    pub(crate) fn compact(&mut self) {
        let Some(Layer { values, below }) = self.inherited.as_mut().and_then(Arc::get_mut) else { return };
        while let Some(layer) = below.take_if(|layer| layer.values.len() <= 2 * values.len()) {
            for (name, value) in &layer.values {
                values.entry(name.clone()).or_insert_with(|| value.clone());
            }
            below.clone_from(&layer.below);
        }
    }
}

/// Lo mismo que `a == b`. Casi siempre se comparan las de un elemento con las que tenía hace un momento: las dos tablas se han llenado igual, y como comparten la
/// semilla también se recorren en el mismo orden. Así no hace falta buscar ninguna.
fn are_equal(a: &Values, b: &Values) -> bool {
    a.len() == b.len() && (a.iter().zip(b).all(|(a, b)| a == b) || a == b)
}

impl PartialEq for CustomProperties {
    fn eq(&self, other: &CustomProperties) -> bool {
        // Lo más corriente, y lo más rápido de ver: el mismo elemento en otro momento, con el mismo padre y sin tocar ninguna.
        let below = |v: &CustomProperties| v.inherited.as_ref().and_then(|top| top.below.as_ref()).map(Arc::as_ptr);
        let values = |v: &CustomProperties| v.inherited.as_ref().map(Arc::as_ptr);
        let is_same_top = values(self) == values(other)
            || (below(self) == below(other)
                && matches!((&self.inherited, &other.inherited), (Some(a), Some(b)) if are_equal(&a.values, &b.values)));
        let is_same_own = match (&self.own, &other.own) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || are_equal(a, b),
            (None, None) => true,
            _ => false,
        };
        if is_same_top && is_same_own {
            return true;
        }
        // De las capas que comparten no hay nada que mirar.
        let shared = self.layers().find(|layer| other.layers().any(|other| Arc::ptr_eq(layer, other)));
        self.names_above(shared).chain(other.names_above(shared)).all(|name| self.get(name) == other.get(name))
    }
}

#[cfg(test)]
mod tests {
    use faro_base::rng::check;

    use super::*;

    fn name(i: usize) -> Arc<str> {
        format!("--{i}").into()
    }

    fn depth(variables: &CustomProperties) -> usize {
        variables.layers().count()
    }

    #[test]
    fn un_hijo_solo_guarda_lo_que_cambia() {
        let mut root = CustomProperties::default();
        (0..1000).for_each(|i| root.set(&name(i), Some("raíz".into()), true));
        let mut child = CustomProperties::inheriting(&root);
        child.set(&name(1), Some("hijo".into()), true);
        child.set(&name(2), None, true);
        child.set(&name(3), Some("raíz".into()), true);
        assert_eq!(depth(&child), 2);
        child.compact();
        assert_eq!((child.get("--1"), child.get("--2"), child.get("--3")), (Some("hijo"), None, Some("raíz")));
        assert_eq!(child.inherited.as_ref().map(|layer| layer.values.len()), Some(2));
        assert_eq!(root.get("--1"), Some("raíz"));
        assert_eq!(child.iter().count(), 999);
    }

    #[test]
    fn declarar_lo_mismo_no_ocupa_nada() {
        let mut parent = CustomProperties::default();
        parent.set(&name(1), Some("a".into()), true);
        let mut child = CustomProperties::inheriting(&parent);
        child.set(&name(1), Some("a".into()), true);
        assert!(Arc::ptr_eq(child.inherited.as_ref().unwrap(), parent.inherited.as_ref().unwrap()));
    }

    #[test]
    fn lo_que_no_se_hereda_se_queda() {
        let mut parent = CustomProperties::default();
        parent.set(&name(1), Some("a".into()), true);
        let before = parent.clone();
        parent.set(&name(2), Some("b".into()), false);
        assert!(parent != before);
        let child = CustomProperties::inheriting(&parent);
        assert_eq!((parent.get("--2"), child.get("--2")), (Some("b"), None));
        assert!(child == before);
    }

    /// Sin capas, con un mapa para cada elemento, sale lo mismo.
    #[test]
    fn como_un_mapa_por_elemento() {
        check("variables por capas", 200, |rng| {
            let mut line: Vec<(CustomProperties, HashMap<Arc<str>, Arc<str>>)> = vec![Default::default()];
            for _ in 0..rng.between(1, 60) {
                let (parent, plain) = rng.pick(&line);
                let (mut variables, mut plain) = (CustomProperties::inheriting(parent), plain.clone());
                for _ in 0..rng.below(6) {
                    let (name, value) = (name(rng.below(12)), rng.chance(0.8).then(|| rng.below(3).to_string().into()));
                    variables.set(&name, value.clone(), true);
                    match value {
                        Some(value) => plain.insert(name, value),
                        None => plain.remove(&name),
                    };
                }
                variables.compact();
                assert!(depth(&variables) <= 4, "hay {} capas", depth(&variables));
                line.push((variables, plain));
            }
            for (variables, plain) in &line {
                let entries: HashMap<Arc<str>, Arc<str>> =
                    variables.iter().map(|(name, value)| (name.into(), value.into())).collect();
                assert_eq!(entries, *plain);
                assert!((0..12).map(name).all(|name| variables.get(&name) == plain.get(&name).map(|value| &**value)));
                let (other, other_plain) = rng.pick(&line);
                assert_eq!(variables == other, plain == other_plain);
            }
        });
    }
}
