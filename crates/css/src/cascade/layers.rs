//! Las capas de `@layer` (CSS Cascading 5 §6.4) y el orden que resulta de cómo se han ido nombrando.

use faro_base::hash::HashMap;

use crate::stylesheet::LayerName;

/// Número de una capa. La cero es la de lo que no está en ninguna.
pub(super) type LayerId = usize;

#[derive(Debug, Default)]
struct Layer {
    /// Las que tiene dentro, por orden de aparición.
    children: Vec<LayerId>,
    /// Las que tienen nombre, por él.
    named: HashMap<Box<str>, LayerId>,
}

/// Árbol de capas de unas hojas.
#[derive(Debug)]
pub(super) struct Layers(Vec<Layer>);

impl Layers {
    /// Lo que no está en ninguna capa.
    pub const NONE: LayerId = 0;

    pub fn new() -> Layers {
        Layers(vec![Layer::default()])
    }

    /// La capa con ese nombre dentro de otra. La primera vez que se nombra es la que fija su sitio.
    pub fn named(&mut self, parent: LayerId, name: &LayerName) -> LayerId {
        name.0.iter().fold(parent, |parent, part| {
            self.0[parent].named.get(part).copied().unwrap_or_else(|| {
                let id = self.anonymous(parent);
                self.0[parent].named.insert(part.clone(), id);
                id
            })
        })
    }

    /// Una capa sin nombre, distinta de todas las demás.
    pub fn anonymous(&mut self, parent: LayerId) -> LayerId {
        let id = self.0.len();
        self.0.push(Layer::default());
        self.0[parent].children.push(id);
        id
    }

    /// Fuerza de cada capa: gana la mayor. Las que se nombraron después ganan, y lo que está directamente en una gana a sus subcapas;
    /// por eso lo que no está en ninguna gana a todas.
    pub fn ranks(&self) -> Vec<u32> {
        let mut ranks = vec![0; self.0.len()];
        let mut next = 0;
        // Recorrido en postorden sin recursión: los nombres con puntos pueden anidar cuanto quieran.
        let mut open = vec![(Layers::NONE, 0)];
        while let Some((id, visited)) = open.last_mut() {
            if let Some(child) = self.0[*id].children.get(*visited) {
                *visited += 1;
                open.push((*child, 0));
            } else {
                ranks[*id] = next;
                next += 1;
                open.pop();
            }
        }
        ranks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> LayerName {
        LayerName(text.split('.').map(Into::into).collect())
    }

    #[test]
    fn gana_la_ultima_que_se_nombra_y_la_de_fuera_a_la_de_dentro() {
        let mut layers = Layers::new();
        let base = layers.named(Layers::NONE, &name("base"));
        let theme = layers.named(Layers::NONE, &name("tema"));
        let reset = layers.named(base, &name("reset"));
        let anonymous = layers.anonymous(Layers::NONE);
        assert_eq!(layers.named(Layers::NONE, &name("base.reset")), reset);
        assert_ne!(layers.anonymous(Layers::NONE), anonymous);
        let ranks = layers.ranks();
        let order = [reset, base, theme, anonymous, Layers::NONE].map(|id| ranks[id]);
        assert!(order.is_sorted(), "{order:?}");
    }

    #[test]
    fn un_nombre_con_miles_de_partes() {
        let mut layers = Layers::new();
        layers.named(Layers::NONE, &LayerName((0..20_000).map(|_| "a".into()).collect()));
        assert_eq!(layers.ranks()[Layers::NONE], 20_000);
    }
}
