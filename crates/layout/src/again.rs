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
//! # Las hermanas
//!
//! Las cajas que no han cambiado siguen siendo las mismas, con lo que se sabía de ellas: qué se les preguntó y qué contestaron, y la
//! [letra](crate::block::Letter) con la que su contenedor las coloca. Cuando un bloque contesta otra cosa solo se vuelven a hacer las cuentas de los
//! que lo contienen, y en ellas las demás valen lo que valían. Meter un mensaje en una lista de mil cuesta lo que cuesta ese mensaje, más sumar las
//! mil letras.
//!
//! Lo que mira dentro de un bloque sin preguntar no se puede apuntar, así que esos casos se dejan fuera: columnas, límites de líneas y contadores
//! que alguien lee más adelante.

use faro_base::hash::HashSet;
use faro_css::properties::Change;
use faro_css::values::Display;
use faro_dom::{Document, Mutation, Name, Namespace, NodeId, NodeKind, names};
use faro_font::FontContext;
use faro_style::Damage;

use crate::anchored::{self, Around};
use crate::engine::{Engine, Memo};
use crate::inline::TextMemory;
use crate::input::{ContentSource, StyleSource};
use crate::tree::{BoxId, BoxKind, LayoutBox, LayoutTree, Source};
use crate::{build, columns, overflow, table};

/// Cambios que se apuntan antes de dejarlo y hacer la página entera.
const MAX_NOTES: usize = 1 << 14;

/// Cuántas cajas se pueden cambiar de sitio en lo que se tarda en hacer una.
const MOVES: usize = 40;

/// Una rama con más cajas que estas y que sea casi toda la página no se rehace: para eso, se hace todo de una vez.
const SMALL: usize = 64;

/// A partir de aquí la página es tan profunda que hay que contar niveles, y eso solo se hace desde arriba.
const MAX_DEPTH: usize = 2048;

/// Lo que ha cambiado en una página desde la última vez que se maquetó.
#[derive(Clone, Default)]
pub struct Changes {
    /// Los nodos que han entrado o han salido, con quien los contiene o los contenía.
    children: Vec<(NodeId, NodeId)>,
    /// Los nodos en los que hay otra cosa dentro. Ellos siguen igual.
    inside: Vec<NodeId>,
    /// Los que han cambiado ellos: su estilo, o algún atributo que decide qué caja tienen.
    itself: Vec<NodeId>,
    /// Todo lo anterior, para no apuntar nada dos veces.
    noted: HashSet<Note>,
    is_everything: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Note {
    Child(NodeId, NodeId),
    Inside(NodeId),
    Itself(NodeId),
}

impl std::fmt::Debug for Changes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Changes { children, inside, itself, is_everything, .. } = self;
        write!(
            f,
            "Changes {{ children: {children:?}, inside: {inside:?}, itself: {itself:?}, is_everything: {is_everything} }}"
        )
    }
}

impl Changes {
    /// No se sabe qué ha cambiado, o ha cambiado todo.
    pub fn everything() -> Changes {
        Changes { is_everything: true, ..Changes::default() }
    }

    /// Apunta que ha cambiado todo.
    pub fn note_everything(&mut self) {
        *self = Changes::everything();
    }

    /// Apunta que se ve otra cosa dentro de un elemento, como cuando alguien escribe en un campo.
    pub fn note_contents(&mut self, node: NodeId) {
        if self.is_new(Note::Inside(node)) {
            self.inside.push(node);
        }
    }

    /// Los nodos en los que se ha apuntado algo; de los que han entrado o salido, quien los contiene. `None` si puede haber cambiado cualquiera.
    pub fn nodes(&self) -> Option<impl Iterator<Item = NodeId> + '_> {
        let around = self.children.iter().map(|(parent, _)| parent);
        (!self.is_everything).then(|| around.chain(&self.inside).chain(&self.itself).copied())
    }

    /// Hay que apuntarlo, y se va a hacer ahora.
    fn is_new(&mut self, note: Note) -> bool {
        if self.is_everything || !self.noted.insert(note) {
            return false;
        }
        if self.noted.len() > MAX_NOTES {
            self.note_everything();
        }
        !self.is_everything
    }

    /// Apunta cambios del documento.
    pub fn note(&mut self, document: &Document, mutations: &[Mutation]) {
        for mutation in mutations {
            match mutation {
                Mutation::Children { parent, added, removed, .. } => {
                    for child in added.iter().chain(removed) {
                        self.note_child(*parent, *child);
                    }
                }
                Mutation::Text { node, .. } => {
                    if let Some(parent) = document.parent(*node) {
                        self.note_contents(parent);
                    }
                }
                Mutation::Shadow { host } => self.note_itself(*host),
                Mutation::Attribute { element, namespace, name, .. } if decides_boxes(namespace, name) => {
                    self.note_itself(*element);
                    // Al cambiar de ranura también cambia la que deja.
                    if let Some(host) = document.parent(*element).filter(|_| *name == names::SLOT) {
                        self.note_contents(host);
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
                self.note_itself(*node);
            }
        }
    }

    /// Apunta un elemento que puede medir otra cosa por algo que no está en el documento ni en los estilos: ha llegado su imagen.
    pub fn note_element(&mut self, node: NodeId) {
        self.note_itself(node);
    }

    fn note_child(&mut self, parent: NodeId, child: NodeId) {
        if self.is_new(Note::Child(parent, child)) {
            self.children.push((parent, child));
        }
    }

    /// Arreglar cada sitio cuesta menos que hacer la página entera.
    fn are_few(&self, tree: &LayoutTree) -> bool {
        // Al meter o quitar algo se mueve todo lo que va detrás. Lo que no tiene caja va dentro de algo nuevo o no se ve.
        let first = |node: &NodeId| tree.boxes_of(*node).first().copied();
        let after = |id: BoxId| (tree.len() - id.index()) / MOVES + 1;
        let moves = self.children.iter().filter_map(|(parent, _)| first(parent)).map(after);
        let own = self.inside.iter().chain(&self.itself).filter_map(first).map(|id| after(id) + tree.branch(id).len());
        let mut cost = 0;
        moves.chain(own).all(|more| {
            cost += more;
            cost <= tree.len().max(SMALL)
        })
    }

    fn note_itself(&mut self, node: NodeId) {
        // Los de una rama nueva vienen todos, y luego se saltan: ya se hacen con ella.
        if self.is_new(Note::Itself(node)) {
            self.itself.push(node);
        }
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
    let is_nothing = changes.children.is_empty() && changes.inside.is_empty() && changes.itself.is_empty();
    if changes.is_everything || is_nothing || !memory.goes_on(fonts) || !changes.are_few(tree) {
        return false;
    }
    let itself = changes.itself.iter().copied().collect();
    let mut work = Work { document, styles, content, fonts, memory, itself, done: HashSet::default(), is_moved: false };
    if !work.fix(tree, changes) {
        return false;
    }
    let around = Around { document, styles, content };
    if work.is_moved || anchored::has_any(tree) {
        let whole = std::mem::replace(tree, LayoutTree::nothing());
        let engine = Engine::along(whole, document, fonts, work.memory);
        *tree = if work.is_moved { engine.run(around) } else { engine.settle_anchored(around) };
    }
    overflow::finish_stale(tree);
    tree.renew();
    true
}

/// Vuelve a colocar solo las cajas ancladas: su ancla se ha movido sin que se maquete nada, como al desplazar algo.
pub fn layout_anchored(
    tree: &mut LayoutTree,
    document: &Document,
    styles: &dyn StyleSource,
    content: &dyn ContentSource,
    fonts: &FontContext,
    memory: &mut TextMemory,
) {
    let whole = std::mem::replace(tree, LayoutTree::nothing());
    let engine = Engine::along(whole, document, fonts, memory);
    *tree = engine.settle_anchored(Around { document, styles, content });
    tree.renew();
}

struct Work<'a> {
    document: &'a Document,
    styles: &'a dyn StyleSource,
    content: &'a dyn ContentSource,
    fonts: &'a FontContext,
    memory: &'a mut TextMemory,
    /// Los elementos a los que les ha cambiado algo suyo.
    itself: HashSet<NodeId>,
    /// Los elementos que se han vuelto a hacer, con todo lo que contienen.
    done: HashSet<NodeId>,
    /// Alguna caja contesta otra cosa que antes, así que hay que volver a colocar lo que la rodea.
    is_moved: bool,
}

/// Dónde está un nodo respecto a lo que se ve y a lo que ya está hecho.
enum Place {
    /// No se ve, o ya se ha hecho.
    Done,
    /// Hay que hacerlo. Él y los que lo contienen, de dentro afuera.
    Pending(Vec<NodeId>),
}

impl Work<'_> {
    fn fix(&mut self, tree: &mut LayoutTree, changes: &Changes) -> bool {
        // Primero se quita lo que ya no está donde estaba: una caja que se ha mudado no puede salir dos veces.
        let mut inside = Vec::new();
        for (parent, child) in &changes.children {
            let is_gone = if tree.boxes_of(*child).is_empty() {
                self.left_nothing(tree, *parent, *child)
            } else {
                self.take_away(tree, *child)
            };
            if !is_gone {
                inside.push(*parent);
            }
        }
        // Al meter una rama nueva se apunta todo lo que lleva. Se empieza por lo que va en una caja que ya existe, y lo demás se hace con ello.
        let has_box = |tree: &LayoutTree, node: NodeId| !tree.boxes_of(node).is_empty();
        inside.extend(changes.inside.iter().filter(|node| has_box(tree, **node)));
        type Entry = (NodeId, NodeId);
        let (outer, inner): (Vec<&Entry>, Vec<&Entry>) =
            changes.children.iter().partition(|(parent, _)| has_box(tree, *parent));
        inside.into_iter().all(|node| self.redo_inside(tree, node))
            && outer.into_iter().chain(inner).all(|(_, child)| self.renew(tree, *child))
            && changes.inside.iter().all(|node| self.redo_inside(tree, *node))
            && changes.itself.iter().all(|node| self.renew(tree, *node))
    }

    /// Mira si hay que hacer algo con un nodo.
    fn place(&self, node: NodeId) -> Place {
        if !self.document.is_connected(node) {
            return Place::Done;
        }
        let mut around = Vec::new();
        let mut at = Some(node);
        while let Some(node) = at {
            if self.done.contains(&node) || at != around.first().copied() && !around.is_empty() && self.is_hidden(node)
            {
                return Place::Done;
            }
            around.push(node);
            at = if self.content.top_layer().contains(&node) { None } else { self.document.flat_parent(node) };
        }
        Place::Pending(around)
    }

    /// Ni él ni nada de lo suyo se ve.
    fn is_hidden(&self, node: NodeId) -> bool {
        self.styles.style(node).is_some_and(|style| *style.display() == Display::None)
    }

    /// Un nodo sin caja que ha salido de otro no se nota en las demás.
    fn left_nothing(&self, tree: &LayoutTree, parent: NodeId, child: NodeId) -> bool {
        match self.document.kind(child) {
            // Si tenía `display: contents`, las de lo que llevaba dentro siguen ahí.
            Some(NodeKind::Element(_)) => !tree.contents.contains(&child),
            // Unos espacios que han desaparecido entre bloques dan igual. Dentro de una línea pueden separar dos cosas.
            Some(NodeKind::Text(_)) => match *tree.boxes_of(parent) {
                [] => !tree.contents.contains(&parent),
                [id] => can_hold(&tree[id]),
                _ => false,
            },
            _ => true,
        }
    }

    /// Quita la caja de un nodo que ya no está ahí. `false` si no va suelta entre sus hermanas y hay que rehacer lo que la contiene.
    fn take_away(&mut self, tree: &mut LayoutTree, node: NodeId) -> bool {
        let [id] = *tree.boxes_of(node) else { return false };
        let Some(container) = tree[id].parent else { return false };
        if !is_loose(tree, id) || looks_inside(tree, container) || !can_close(tree, container, id) {
            return false;
        }
        if tree.is_numbered && tree.branch(id).any(|i| tree[tree.id_at(i)].counts) {
            return false;
        }
        tree.remove(id);
        tree.forget(container);
        self.is_moved = true;
        true
    }

    /// Vuelve a hacer la caja de un elemento sin tocar las de sus hermanos. `false` si hay que hacer la página entera.
    fn renew(&mut self, tree: &mut LayoutTree, node: NodeId) -> bool {
        let Place::Pending(around) = self.place(node) else { return true };
        let Some(parent) = around.get(1).copied() else { return false };
        if self.renew_alone(tree, node, parent) {
            self.done.insert(node);
            return true;
        }
        self.redo_inside(tree, parent)
    }

    fn renew_alone(&mut self, tree: &mut LayoutTree, node: NodeId, parent: NodeId) -> bool {
        let [container] = *tree.boxes_of(parent) else { return false };
        let is_ordinary = self.document.element(node).is_some()
            && self.document.parent(node) == Some(parent)
            && self.document.shadow_root(parent).is_none()
            && !self.document.is_html(parent, &names::DETAILS)
            && !self.content.top_layer().contains(&node);
        if !is_ordinary || !can_hold(&tree[container]) || looks_inside(tree, container) {
            return false;
        }
        let old = match *tree.boxes_of(node) {
            [] if tree.contents.contains(&node) => return false,
            [] => None,
            [id] if tree[id].parent == Some(container) && is_loose(tree, id) => Some(id),
            _ => return false,
        };
        if let Some(id) = old
            && tree[id].can_stand_alone()
        {
            // Sigue siendo una caja parecida: basta con cambiarla por otra.
            match self.redo(tree, id, true) {
                Redone::Done => return true,
                Redone::Unknown => {}
            }
        }
        let numbers = |tree: &LayoutTree, id: BoxId| tree.branch(id).any(|i| tree[tree.id_at(i)].counts);
        if old.is_some_and(|id| tree.is_numbered && numbers(tree, id)) {
            return false;
        }
        let Some(fresh) = build::raise(tree, container, node, self.document, self.styles, self.content, self.fonts)
        else {
            return false;
        };
        let place = match (old, &fresh) {
            (None, None) => return true,
            (Some(id), _) => {
                let place = tree[container].children().partition_point(|c| *c < id);
                if !can_close(tree, container, id) {
                    return false;
                }
                place
            }
            (None, Some(_)) => match self.find_place(tree, container, node) {
                Some(place) => place,
                None => return false,
            },
        };
        if let Some(fresh) = &fresh
            && !can_open(tree, container, old, place, &fresh[fresh.root()])
        {
            return false;
        }
        if let Some(id) = old {
            tree.remove(id);
        }
        if let Some(fresh) = fresh {
            let id = tree.insert(container, place, fresh);
            table::prepare(tree, self.document, tree.branch(id));
        }
        tree.forget(container);
        self.is_moved = true;
        true
    }

    /// El puesto que le toca a la caja de un elemento entre las de sus hermanos. `None` si no va suelta entre ellas.
    fn find_place(&self, tree: &LayoutTree, container: BoxId, node: NodeId) -> Option<usize> {
        // `None`, si no se sabe; `Some(None)`, si ese hermano no tiene caja.
        let place_of = |sibling: NodeId| match *tree.boxes_of(sibling) {
            [] => {
                let is_open = |style: &std::sync::Arc<_>| {
                    let style: &faro_css::ComputedStyle = style;
                    *style.display() == Display::Contents
                };
                let is_apart =
                    self.styles.style(sibling).is_some_and(is_open) || self.content.top_layer().contains(&sibling);
                (!is_apart).then_some(None)
            }
            [id] if tree[id].parent == Some(container) => {
                Some(Some(tree[container].children().partition_point(|c| *c < id)))
            }
            _ => None,
        };
        let mut at = self.document.next_sibling(node);
        while let Some(sibling) = at {
            if let Some(place) = place_of(sibling)? {
                return Some(place);
            }
            at = self.document.next_sibling(sibling);
        }
        let mut at = self.document.previous_sibling(node);
        while let Some(sibling) = at {
            if let Some(place) = place_of(sibling)? {
                return Some(place + 1);
            }
            at = self.document.previous_sibling(sibling);
        }
        None
    }

    /// Rehace el elemento más pequeño que contiene un nodo y puede hacerse solo, empezando por él. `false` si no hay ninguno.
    fn redo_inside(&mut self, tree: &mut LayoutTree, node: NodeId) -> bool {
        if self.is_hidden(node) {
            return true;
        }
        let Place::Pending(around) = self.place(node) else { return true };
        for (i, node) in around.iter().copied().enumerate() {
            let is_done = if self.itself.contains(&node) {
                // Con otro estilo, puede que ya no quepa en su sitio de la misma manera.
                around.get(i + 1).is_some_and(|parent| self.renew_alone(tree, node, *parent))
            } else {
                candidate(tree, node).is_some_and(|id| matches!(self.redo(tree, id, false), Redone::Done))
            };
            if is_done {
                self.done.insert(node);
                return true;
            }
        }
        false
    }

    /// Cambia una caja por la que saldría ahora. Si contesta lo mismo que la otra, no hay nada más que hacer, salvo que haya cambiado algo suyo
    /// (`is_itself`): su contenedor también mira sus márgenes, su orden…
    fn redo(&mut self, tree: &mut LayoutTree, id: BoxId, is_itself: bool) -> Redone {
        let fresh = build::rebuild(tree, id, is_itself, self.document, self.styles, self.content, self.fonts);
        let Some(fresh) = fresh else { return Redone::Unknown };
        // Las que se colocaban respecto a otra de más arriba también contaban allí.
        let had_escapes = tree.adrift_in(id).iter().any(|(_, container)| *container < id);
        let (before, traits) = (tree.take_memo(id), tree[id].traits);
        tree.graft(id, fresh);
        table::prepare(tree, self.document, tree.branch(id));
        let mut is_same = false;
        let is_comparable =
            |before: &Memo| !is_itself && !had_escapes && before.is_whole(&tree[id]) && tree[id].traits == traits;
        if let Some(before) = before.filter(|before| is_comparable(before)) {
            let whole = std::mem::replace(tree, LayoutTree::nothing());
            let engine = Engine::for_branch(whole, id, self.document, self.fonts, self.memory);
            (*tree, is_same) = engine.ask_again(id, &before);
        }
        let branch = tree.branch(id);
        let branch = branch.map(|i| tree.id_at(i)).collect::<Vec<_>>();
        tree.stale.extend(branch);
        if !is_same {
            tree.letters[id.index()] = None;
            if let Some(parent) = tree[id].parent {
                tree.forget(parent);
            }
            self.is_moved = true;
        }
        Redone::Done
    }
}

/// Lo que pasa al rehacer un bloque.
enum Redone {
    /// Está hecho.
    Done,
    /// No se puede hacer solo.
    Unknown,
}

/// Una caja que va entre otras sin mezclarse con texto: quitarla o cambiarla no cambia las de al lado.
fn is_loose(tree: &LayoutTree, id: BoxId) -> bool {
    let b = &tree[id];
    let is_box =
        matches!(b.kind, BoxKind::Block | BoxKind::Flex | BoxKind::Grid | BoxKind::Table(_) | BoxKind::Replaced(_));
    is_box
        && matches!(b.source, Source::Element(_))
        && !(b.inline_level || b.is_topmost() || b.is_fieldset || b.is_apart() || b.splits_inline)
        && b.parent.is_some_and(|p| can_hold(&tree[p]))
}

/// Sus hijas son cajas, y no letras ni partes de una tabla.
fn can_hold(b: &LayoutBox) -> bool {
    let is_block = matches!(b.kind, BoxKind::Block | BoxKind::TableCell(_)) && !b.has_inline;
    (is_block || matches!(b.kind, BoxKind::Flex | BoxKind::Grid)) && !b.is_fieldset && b.source != Source::Anonymous
}

/// Al quitar una caja, las que quedan a los lados siguen siendo las que serían sin ella.
fn can_close(tree: &LayoutTree, container: BoxId, id: BoxId) -> bool {
    let children = tree[container].children();
    let at = children.partition_point(|c| *c < id);
    let is_text = |c: Option<&BoxId>| c.is_some_and(|c| tree[*c].source == Source::Anonymous);
    let is_block = |c: Option<&BoxId>| {
        c.is_some_and(|c| {
            let b = &tree[*c];
            b.source != Source::Anonymous && !(b.is_out_of_flow() || b.float.is_some() || b.is_apart())
        })
    };
    let (before, after) = (at.checked_sub(1).and_then(|i| children.get(i)), children.get(at + 1));
    if matches!(tree[container].kind, BoxKind::Flex | BoxKind::Grid) {
        return !(is_text(before) && is_text(after));
    }
    // Un bloque que se queda solo con texto pasa a tener líneas.
    is_block(before) && !is_text(after) || is_block(after) && !is_text(before) || children.len() == 1
}

/// Una caja nueva en ese puesto no parte ningún texto ni se mete en él.
fn can_open(tree: &LayoutTree, container: BoxId, old: Option<BoxId>, place: usize, fresh: &LayoutBox) -> bool {
    let children = tree[container].children();
    let is_text = |c: Option<&BoxId>| c.is_some_and(|c| tree[*c].source == Source::Anonymous);
    let (before, after) =
        (place.checked_sub(1).and_then(|i| children.get(i)), children.get(place + usize::from(old.is_some())));
    let is_displaced = fresh.is_out_of_flow() || fresh.float.is_some();
    !is_displaced
        || matches!(tree[container].kind, BoxKind::Flex | BoxKind::Grid)
        || !(is_text(before) || is_text(after))
}

/// Algo de lo que contiene a una caja, o ella, mira las líneas de lo que lleva dentro por hondo que esté, o la página es demasiado profunda.
fn looks_inside(tree: &LayoutTree, id: BoxId) -> bool {
    let looks = |b: &LayoutBox| columns::is_multicol(b) || b.style.clamped_lines().is_some();
    let mut depth = 0;
    std::iter::once(id).chain(tree.ancestors(id)).any(|a| {
        depth += 1;
        depth > MAX_DEPTH || looks(&tree[a])
    })
}

/// La caja de un nodo, si se puede rehacer sin tocar las de al lado.
fn candidate(tree: &LayoutTree, node: NodeId) -> Option<BoxId> {
    let [id] = *tree.boxes_of(node) else { return None };
    let count = tree.branch(id).len();
    let is_most = count > SMALL && count * 2 > tree.len();
    let parent = tree[id].parent?;
    (tree[id].can_stand_alone() && !is_most && !looks_inside(tree, parent)).then_some(id)
}
