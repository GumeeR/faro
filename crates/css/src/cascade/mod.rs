//! La cascada (CSS Cascading 5): qué declaraciones le tocan a un elemento, cuál gana en cada propiedad y qué estilo resulta.
//!
//! Va en tres pasos, uno por módulo. [`rules`] prepara las reglas de un árbol para encontrar deprisa las que pueden casar; [`collect`]
//! pregunta cuáles casan de verdad y las pone por orden de prioridad, y [`apply`] recorre esa lista y calcula los valores. Al final,
//! [`adjust`] retoca las combinaciones que la norma no permite y [`zoom`] agranda lo que haya que agrandar. [`stylist`] lo junta todo.

mod adjust;
mod anchored;
mod apply;
mod collect;
mod controls;
mod derived;
mod highlight;
mod layers;
mod pseudo;
mod rules;
mod sharing;
mod stylist;
mod zoom;

pub(crate) use anchored::{Turn, answer_node};
pub(crate) use zoom::Magnified;

pub use highlight::Highlight;
pub use rules::{Keyframe, Keyframes, RuleSet, SheetSource};
pub use sharing::{Lineage, Sharing};
pub use stylist::{Kin, Relation, StyleRequest, Stylist, Tree};
