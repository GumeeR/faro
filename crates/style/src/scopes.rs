//! Las reglas del documento y las de cada raíz de sombra.
//!
//! Una página hecha con componentes tiene miles de raíces y muy pocas listas de hojas distintas: todos los botones llevan las mismas. Cada lista se
//! prepara una vez y la comparten todas las raíces que la usan. A quién afecta un cambio se pregunta también una vez por lista, y no por raíz. Y lo que
//! sale en un botón les vale a los demás, igual que entre los elementos del documento que se parecen.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use faro_base::hash::HashMap;
use faro_css::{FontFace, RuleSet, Sharing, Stylist};
use faro_dom::NodeId;

/// Para recordar lo que sale en una raíz hay que apuntar antes qué nombran sus reglas. Merece la pena si hay una raíz por cada tantas, y por lo menos
/// unas cuantas.
const RULES_PER_ROOT: usize = 10;
const SEVERAL: usize = 4;

#[derive(Default)]
pub(crate) struct Scopes {
    of: HashMap<NodeId, Rc<RuleSet>>,
    /// Las distintas. Por orden de creación, para que entre dos que digan algo de toda la página mande siempre la misma.
    distinct: BTreeMap<u64, Distinct>,
}

/// Unas reglas y quién las usa.
struct Distinct {
    rules: Rc<RuleSet>,
    /// En cuántas raíces.
    uses: usize,
    /// Lo que se sabe de los elementos que se parecen dentro de esas raíces. El documento lleva el suyo aparte.
    sharing: Sharing,
    /// Ya ha hecho falta.
    is_sharing: Cell<bool>,
}

/// Lo que ha entrado y lo que ha salido de la página entera al cambiar las reglas de una raíz.
pub(crate) struct Swap {
    entered: Option<Rc<RuleSet>>,
    left: Option<Rc<RuleSet>>,
}

impl Scopes {
    pub fn get(&self, scope: NodeId) -> Option<&RuleSet> {
        self.of.get(&scope).map(|rules| &**rules)
    }

    /// Las distintas.
    pub fn all(&self) -> impl Iterator<Item = &RuleSet> {
        self.distinct.values().map(|distinct| &*distinct.rules)
    }

    /// Prepara para un recorrido lo que se recuerda de los árboles de sombra. Verdadero si algo de eso ya no vale.
    pub fn begin(&self, stylist: &Stylist) -> bool {
        let mut is_lost = false;
        for distinct in self.distinct.values().filter(|distinct| distinct.is_sharing.get()) {
            is_lost |= stylist.begin(&distinct.sharing, Some(&distinct.rules));
        }
        is_lost
    }

    /// Lo que comparten los elementos de esa raíz de sombra con los de las que tienen sus mismas reglas. `None` si son pocas para lo que cuesta.
    pub fn sharing(&self, scope: NodeId, stylist: &Stylist) -> Option<&Sharing> {
        let distinct = self.distinct.get(&self.of.get(&scope)?.id())?;
        if !distinct.is_sharing.get() {
            if distinct.uses < SEVERAL.max(distinct.rules.len() / RULES_PER_ROOT) {
                return None;
            }
            distinct.is_sharing.set(true);
            stylist.begin(&distinct.sharing, Some(&distinct.rules));
        }
        Some(&distinct.sharing)
    }

    /// Olvida los estilos que se comparten.
    pub fn forget_shared(&self) {
        self.distinct.values().for_each(|distinct| distinct.sharing.forget());
    }

    /// Cambia las de una raíz, o se las quita. `None` si ya eran esas.
    pub fn put(&mut self, scope: NodeId, rules: Option<Rc<RuleSet>>) -> Option<Swap> {
        let old = match &rules {
            Some(rules) => self.of.insert(scope, rules.clone()),
            None => self.of.remove(&scope),
        };
        if old.as_ref().map(|rules| rules.id()) == rules.as_ref().map(|rules| rules.id()) {
            return None;
        }
        let entered = rules.filter(|rules| {
            let distinct = self.distinct.entry(rules.id()).or_insert_with(|| Distinct {
                rules: rules.clone(),
                uses: 0,
                sharing: Sharing::default(),
                is_sharing: Cell::new(false),
            });
            distinct.uses += 1;
            distinct.uses == 1
        });
        let left = old.filter(|rules| {
            let Some(distinct) = self.distinct.get_mut(&rules.id()) else { return false };
            distinct.uses -= 1;
            let is_last = distinct.uses == 0;
            if is_last {
                self.distinct.remove(&rules.id());
            }
            is_last
        });
        Some(Swap { entered, left })
    }

    /// Verdadero si con ese cambio la página ofrece alguna fuente que no ofrecía, o deja de ofrecer alguna.
    pub fn changes_fonts(&self, swap: &Swap) -> bool {
        let entered = swap.entered.as_ref().map(|rules| rules.id());
        let (new, old) = (faces(&swap.entered), faces(&swap.left));
        let is_kept = |face| {
            let mut others = self.all().filter(|rules| Some(rules.id()) != entered);
            others.any(|rules| rules.font_faces().contains(face))
        };
        new.iter().any(|face| !old.contains(face) && !is_kept(face))
            || old.iter().any(|face| !new.contains(face) && !is_kept(face))
    }
}

fn faces(rules: &Option<Rc<RuleSet>>) -> &[FontFace] {
    rules.as_ref().map_or(&[], |rules| rules.font_faces())
}
