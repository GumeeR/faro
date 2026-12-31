//! Recolocar solo lo que cambia.
//!
//! # El interrogatorio
//!
//! Mientras se maqueta una página, lo que hay fuera de un bloque solo sabe de lo que hay dentro por lo que pregunta: cuánto mides con este ancho, cuál
//! es tu línea base, cuánto ocupas como poco. El motor apunta esas preguntas con sus respuestas ([`Memo`](crate::engine::Memo)).
//!
//! Cuando cambia algo dentro de un bloque se vuelven a hacer solo sus cajas y se repiten las mismas preguntas. Si las respuestas son las mismas, todo
//! lo de fuera, que se calculó a partir de ellas, saldría igual: no hace falta tocarlo. Si alguna cambia se prueba con un bloque de más arriba, y si
//! no hay ninguno que valga se maqueta la página entera.
//!
//! Lo que mira dentro de un bloque sin preguntar no se puede apuntar, así que esos casos se dejan fuera: columnas, límites de líneas, flotantes que
//! entran o salen, cajas colocadas respecto a otra de fuera y contadores que alguien lee más adelante.

use faro_css::properties::Change;
use faro_css::values::{Display, NoneOr};
use faro_dom::{Document, Mutation, Name, Namespace, NodeId, names};
use faro_font::FontContext;
use faro_style::Damage;

use crate::engine::Engine;
use crate::inline::TextMemory;
use crate::input::{ContentSource, StyleSource};
use crate::tree::{BoxId, LayoutTree};
use crate::{build, columns, overflow};

/// Sitios distintos que se arreglan por separado. Con más sale a cuenta hacerlo todo.
const MAX_SPOTS: usize = 16;

/// Bloques que se prueban por cada sitio, de dentro afuera.
const MAX_TRIES: usize = 3;

/// Una rama con más cajas que estas y que sea casi toda la página no se intenta: si sale mal se habría hecho el trabajo dos veces.
const SMALL: usize = 64;

/// A partir de aquí la página es tan profunda que hay que contar niveles, y eso solo se hace desde arriba.
const MAX_DEPTH: usize = 2048;

/// Dónde ha cambiado algo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Spot {
    /// En lo que hay dentro de un nodo. Él sigue igual.
    Inside(NodeId),
    /// En el propio nodo: su estilo, o algún atributo que decide qué caja tiene.
    Itself(NodeId),
}

/// Lo que ha cambiado en una página desde la última vez que se maquetó.
#[derive(Clone, Default, Debug)]
pub struct Changes {
    spots: Vec<Spot>,
    is_everything: bool,
}

impl Changes {
    /// No se sabe qué ha cambiado, o ha cambiado todo.
    pub fn everything() -> Changes {
        Changes { spots: Vec::new(), is_everything: true }
    }

    /// Apunta que ha cambiado todo.
    pub fn note_everything(&mut self) {
        *self = Changes::everything();
    }

    /// Apunta que se ve otra cosa dentro de un elemento, como cuando alguien escribe en un campo.
    pub fn note_contents(&mut self, node: NodeId) {
        self.add(Spot::Inside(node));
    }

    /// Apunta cambios del documento.
    pub fn note(&mut self, document: &Document, mutations: &[Mutation]) {
        for mutation in mutations {
            match mutation {
                Mutation::Children { parent, .. } => self.add(Spot::Inside(*parent)),
                Mutation::Text { node, .. } => {
                    if let Some(parent) = document.parent(*node) {
                        self.add(Spot::Inside(parent));
                    }
                }
                Mutation::Shadow { host } => self.add(Spot::Itself(*host)),
                Mutation::Attribute { element, namespace, name, .. } if decides_boxes(namespace, name) => {
                    self.add(Spot::Itself(*element));
                    // Al cambiar de ranura también cambia la que deja.
                    if let Some(host) = document.parent(*element).filter(|_| *name == names::SLOT) {
                        self.add(Spot::Inside(host));
                    }
                }
                Mutation::Attribute { .. } => {}
            }
        }
    }

    /// Apunta los elementos a los que les ha cambiado el estilo de forma que se muevan.
    pub fn note_styles(&mut self, damage: &Damage) {
        for (node, change) in &damage.nodes {
            if *change > Change::Paint {
                self.add(Spot::Itself(*node));
            }
        }
    }

    fn add(&mut self, spot: Spot) {
        if self.is_everything || self.spots.contains(&spot) {
            return;
        }
        // Una lista larga de hermanos nuevos es un solo sitio: el que los contiene.
        if self.spots.len() == MAX_SPOTS * 4 {
            return self.note_everything();
        }
        self.spots.push(spot);
    }
}

/// Un atributo que puede decidir qué cajas hay. Los que solo pueden cambiar el estilo ya se notan en él.
fn decides_boxes(namespace: &Namespace, name: &Name) -> bool {
    let is_style = matches!(*name, names::CLASS | names::ID | names::STYLE);
    let text = name.as_str();
    *namespace != Namespace::None || !(is_style || text.starts_with("data-") || text.starts_with("aria-"))
}

/// Pone al día una página ya maquetada en la que ha cambiado `changes`. Devuelve `false` si hay que maquetarla entera, y entonces `tree` ya no vale.
///
/// La ventana y las fuentes tienen que ser las mismas que la última vez, y `memory`, la que se usó entonces.
pub fn layout_changes(
    tree: &mut LayoutTree,
    changes: &Changes,
    document: &Document,
    styles: &dyn StyleSource,
    content: &dyn ContentSource,
    fonts: &FontContext,
    memory: &mut TextMemory,
) -> bool {
    if changes.is_everything || changes.spots.is_empty() || !memory.goes_on(fonts) {
        return false;
    }
    let mut work = Work { document, styles, content, fonts, memory, done: Vec::new() };
    if !changes.spots.iter().all(|spot| work.fix(tree, *spot)) {
        return false;
    }
    overflow::finish(tree);
    tree.renew();
    true
}

struct Work<'a> {
    document: &'a Document,
    styles: &'a dyn StyleSource,
    content: &'a dyn ContentSource,
    fonts: &'a FontContext,
    memory: &'a mut TextMemory,
    /// Los bloques que ya se han vuelto a hacer. Lo que haya cambiado dentro de ellos ya está.
    done: Vec<NodeId>,
}

impl Work<'_> {
    /// Rehace el bloque más pequeño en el que cabe un cambio. `false` si no hay ninguno que valga.
    fn fix(&mut self, tree: &mut LayoutTree, spot: Spot) -> bool {
        let (Spot::Inside(node) | Spot::Itself(node)) = spot;
        if !self.document.is_connected(node) {
            return true;
        }
        let start = match spot {
            Spot::Inside(node) => Some(node),
            // Lo de la capa superior no cuelga de quien lo contiene en el documento.
            Spot::Itself(node) if self.content.top_layer().contains(&node) => None,
            Spot::Itself(node) => self.document.flat_parent(node),
        };
        let Some(start) = start else { return false };
        let mut around = Vec::new();
        let mut at = Some(start);
        while let Some(node) = at {
            if self.done.contains(&node) || self.is_hidden(node) {
                return true;
            }
            around.push(node);
            at = if self.content.top_layer().contains(&node) { None } else { self.document.flat_parent(node) };
        }
        let mut tries = 0;
        for node in around {
            let Some(id) = candidate(tree, node) else { continue };
            match self.redo(tree, id) {
                Redone::Same => {
                    self.done.push(node);
                    return self.done.len() <= MAX_SPOTS;
                }
                Redone::Different => tries += 1,
                Redone::Unknown => return false,
            }
            if tries == MAX_TRIES {
                return false;
            }
        }
        false
    }

    /// Ni él ni nada de lo suyo se ve.
    fn is_hidden(&self, node: NodeId) -> bool {
        self.styles.style(node).is_some_and(|style| *style.display() == Display::None)
    }

    fn redo(&mut self, tree: &mut LayoutTree, id: BoxId) -> Redone {
        let Some(memo) = tree.take_memo(id) else { return Redone::Unknown };
        let range = tree.branch(id);
        if range.clone().skip(1).any(|i| escapes(tree, tree.id_at(i), id)) {
            return Redone::Unknown;
        }
        let Some(fresh) = build::rebuild(tree, id, self.document, self.styles, self.content, self.fonts) else {
            return Redone::Unknown;
        };
        tree.graft(id, fresh);
        let whole = std::mem::replace(tree, LayoutTree::nothing());
        let engine = Engine::for_branch(whole, id, self.document, self.fonts, self.memory);
        let is_same;
        (*tree, is_same) = engine.ask_again(id, &memo);
        if is_same {
            Redone::Same
        } else {
            // Las respuestas de este bloque ya no son las de antes, pero las de los de más arriba siguen siendo las que valen.
            Redone::Different
        }
    }
}

/// Lo que pasa al rehacer un bloque.
enum Redone {
    /// Contesta lo mismo que antes.
    Same,
    /// Contesta otra cosa.
    Different,
    /// No se puede saber.
    Unknown,
}

/// Una caja fuera del flujo de la rama de `top` que se coloca respecto a otra de más arriba.
pub(crate) fn escapes(tree: &LayoutTree, id: BoxId, top: BoxId) -> bool {
    tree[id].is_out_of_flow() && tree.containing_block(id).is_none_or(|container| container < top)
}

/// La caja de un nodo, si de ella se apuntó todo lo que se le preguntó.
fn candidate(tree: &LayoutTree, node: NodeId) -> Option<BoxId> {
    let [id] = *tree.boxes_of(node) else { return None };
    if !tree.has_memo(id) {
        return None;
    }
    let count = tree.branch(id).len();
    if count > SMALL && count * 2 > tree.len() {
        return None;
    }
    // Estos miran las líneas de lo que llevan dentro, por hondo que esté.
    let looks_inside =
        |b: &crate::tree::LayoutBox| columns::is_multicol(b) || !matches!(b.style.line_clamp(), NoneOr::None);
    let mut depth = 0;
    for a in tree.ancestors(id) {
        depth += 1;
        if depth > MAX_DEPTH || looks_inside(&tree[a]) {
            return None;
        }
    }
    Some(id)
}
