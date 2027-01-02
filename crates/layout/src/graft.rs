//! Cambiar una rama del árbol de cajas por otra sin tocar lo demás.

use std::ops::Range;

use faro_base::hash::HashSet;
use faro_css::ComputedStyle;
use faro_css::properties::Change;
use faro_dom::NodeId;

use crate::anchored::Anchored;
use crate::engine::Memo;
use crate::overflow;
use crate::tree::{BoxId, BoxKind, LayoutBox, LayoutTree, Line, LineItem, Source};

impl LayoutTree {
    pub(crate) fn id_at(&self, index: usize) -> BoxId {
        BoxId(index as u32)
    }

    /// Los puestos que ocupan una caja y todo lo que contiene: van seguidos.
    pub(crate) fn branch(&self, id: BoxId) -> Range<usize> {
        let mut last = id;
        while let Some(child) = self[last].children.last() {
            last = *child;
        }
        id.index()..last.index() + 1
    }

    pub(crate) fn take_memo(&mut self, id: BoxId) -> Option<Box<Memo>> {
        self.memos.get_mut(id.index())?.take()
    }

    /// Las cajas fuera del flujo que hay dentro de una, sin contarla a ella, con sus bloques contenedores.
    pub(crate) fn adrift_in(&self, id: BoxId) -> &[(BoxId, BoxId)] {
        let branch = self.branch(id);
        let from = self.adrift.partition_point(|(x, _)| *x <= id);
        let to = self.adrift.partition_point(|(x, _)| x.index() < branch.end);
        &self.adrift[from..to.max(from)]
    }

    /// Olvida lo que se sabía de una caja y de todas las que la contienen: ha cambiado algo dentro.
    pub(crate) fn forget(&mut self, id: BoxId) {
        let mut at = Some(id);
        while let Some(id) = at {
            self.memos[id.index()] = None;
            self.letters[id.index()] = None;
            at = self[id].parent;
        }
    }

    /// Pone `fresh` en el sitio de la rama de una caja.
    pub(crate) fn graft(&mut self, id: BoxId, fresh: LayoutTree) {
        let old = &self[id];
        let (before, parent, letter) = (old.traits, old.parent, self.letters[id.index()]);
        let (seen, extent) = (old.seen, old.extent);
        self.has_contents |= fresh.has_contents;
        self.splice(self.branch(id), parent, fresh.boxes);
        self.letters[id.index()] = letter;
        // Lo que asomaba se queda hasta que se vuelva a medir: si no, al quedarse vacía no se notaría que ha cambiado.
        (self[id].seen, self[id].extent) = (seen, extent);
        if self[id].traits != before {
            self.take_stock_above(id);
        }
    }

    /// Mete una rama nueva entre las hijas de una caja, en el puesto `place`.
    pub(crate) fn insert(&mut self, container: BoxId, place: usize, fresh: LayoutTree) -> BoxId {
        self.has_contents |= fresh.has_contents;
        let at = self[container].children.get(place).map_or_else(|| self.branch(container).end, |next| next.index());
        self.splice(at..at, Some(container), fresh.boxes);
        let id = self.id_at(at);
        self[container].children.insert(place, id);
        self.take_stock_above(id);
        id
    }

    /// Quita una caja con todo lo que contiene.
    pub(crate) fn remove(&mut self, id: BoxId) {
        let (branch, parent) = (self.branch(id), self[id].parent);
        let Some(container) = parent else { return };
        self[container].children.retain(|c| *c != id);
        self.splice(branch, parent, Vec::new());
        let traits = self.traits_of(container);
        if self[container].traits != traits {
            self[container].traits = traits;
            self.take_stock_above(container);
        }
    }

    /// Cambia las cajas de un tramo por otras, que forman una rama y cuelgan de `parent`. Las que van detrás cambian de número si no son las mismas.
    fn splice(&mut self, old: Range<usize>, parent: Option<BoxId>, mut fresh: Vec<LayoutBox>) {
        let (from, to) = (old.start as u32, old.end as u32);
        for i in old.clone() {
            if let Some(node) = own_node(&self.boxes[i])
                && let Some(list) = self.of_node.get_mut(node)
            {
                list.retain(|id| !old.contains(&id.index()));
                if list.is_empty() {
                    self.of_node.remove(node);
                }
            }
        }

        let grown = from + fresh.len() as u32;
        // Las que se colocaban respecto a otra de más arriba dejan de contar allí.
        for i in 0..self.adrift.len() {
            let (id, container) = self.adrift[i];
            if old.contains(&id.index()) && container.index() < old.start {
                self.stale.extend(overflow::target(self, id));
            }
        }
        self.adrift.retain(|(id, _)| !old.contains(&id.index()));
        self.pegged.retain(|id| !old.contains(&id.index()));
        self.anchored.retain(|own| !old.contains(&own.id().index()));
        self.stale.retain(|id| !old.contains(&id.index()));
        if grown != to {
            let renumber = |id: &mut BoxId| {
                if id.0 >= to {
                    id.0 = id.0 - to + grown;
                }
            };
            self.adrift.iter_mut().for_each(|(id, container)| {
                renumber(id);
                renumber(container);
            });
            self.pegged.iter_mut().chain(&mut self.stale).for_each(renumber);
            self.anchored.iter_mut().for_each(|own| own.renumber(renumber));
            // Las de un nodo con varias cajas se cambian de una vez, al llegar a la primera.
            let mut seen = HashSet::default();
            for i in old.end..self.boxes.len() {
                if let Some(node) = own_node(&self.boxes[i])
                    && let Some(list) = self.of_node.get_mut(node)
                    && (list.len() == 1 || seen.insert(node))
                {
                    list.iter_mut().for_each(renumber);
                }
            }
            for b in &mut self.boxes[old.end..] {
                b.renumber(renumber);
            }
            let mut above = parent;
            while let Some(id) = above {
                self[id].renumber(renumber);
                above = self[id].parent;
            }
        }

        for b in &mut fresh {
            b.renumber(|id| id.0 += from);
        }
        if let Some(top) = fresh.first_mut() {
            top.parent = parent;
        }
        for (i, b) in fresh.iter().enumerate() {
            let Some(node) = own_node(b) else { continue };
            let id = BoxId(from + i as u32);
            match self.of_node.get_mut(node) {
                Some(list) => list.insert(list.partition_point(|other| *other < id), id),
                None => drop(self.of_node.insert(node, vec![id])),
            }
        }
        self.memos.splice(old.clone(), fresh.iter().map(|_| None));
        self.letters.splice(old.clone(), fresh.iter().map(|_| None));
        self.boxes.splice(old, fresh);
        self.take_stock(from as usize..grown as usize);
    }

    /// Los dos árboles dicen lo mismo de todas las cajas. Para comprobar que recolocar una parte da lo mismo que hacerlo todo.
    pub fn differences(&self, other: &LayoutTree) -> Vec<String> {
        let mut out = Vec::new();
        if self.boxes.len() != other.boxes.len() {
            out.push(format!("{} cajas en vez de {}", self.boxes.len(), other.boxes.len()));
        }
        for (i, (a, b)) in self.boxes.iter().zip(&other.boxes).enumerate() {
            let (first, second) = (a.describe(), b.describe());
            if first != second {
                out.push(format!("caja {i}:\n  {first}\n  {second}"));
            } else if a.style.change_to(&b.style) > Change::None {
                out.push(format!("caja {i}: {:?} tiene un estilo de antes", a.source));
            }
        }
        if (&self.adrift, &self.pegged) != (&other.adrift, &other.pegged) {
            out.push(format!("sueltas: {:?} {:?}\n  {:?} {:?}", self.adrift, self.pegged, other.adrift, other.pegged));
        }
        let held = |tree: &LayoutTree| tree.anchored().iter().map(Anchored::describe).collect::<Vec<_>>();
        let (first, second) = (held(self), held(other));
        if first != second {
            out.push(format!("ancladas:\n  {}\n  {}", first.join("\n  "), second.join("\n  ")));
        }
        for (i, b) in other.boxes.iter().enumerate() {
            if let Some(node) = own_node(b)
                && self.boxes_of(node) != other.boxes_of(node)
            {
                out.push(format!("caja {i}: {:?} en vez de {:?}", self.boxes_of(node), other.boxes_of(node)));
            }
        }
        out
    }
}

fn own_node(b: &LayoutBox) -> Option<NodeId> {
    match b.source {
        Source::Element(node) | Source::Text(node) => Some(node),
        _ => None,
    }
}

impl LayoutBox {
    /// Cambia los números de todas las cajas de las que habla.
    fn renumber(&mut self, change: impl Fn(&mut BoxId)) {
        self.parent.iter_mut().for_each(&change);
        self.children.iter_mut().for_each(&change);
        self.enclosing.iter_mut().for_each(&change);
        if let BoxKind::Table(table) = &mut self.kind {
            table.collapsed.iter_mut().for_each(|strip| change(&mut strip.owner));
        }
        if self.lines.is_empty() {
            return;
        }
        self.places.renumber(&change);
        for item in self.lines.iter_mut().flat_map(|line| line.items.iter_mut().chain(&mut line.concealed)) {
            change(match item {
                LineItem::Text(text) => &mut text.id,
                LineItem::Inline(fragment) => &mut fragment.id,
                LineItem::Atomic(id) => id,
            });
        }
    }

    /// La misma caja, sin nada de lo que se decide al maquetar ni sitio en ningún árbol.
    pub(crate) fn unplaced(&self) -> LayoutBox {
        let mut out = LayoutBox::new(self.source, self.kind.clone(), self.style.clone());
        out.inline_level = self.inline_level;
        out.is_marker = self.is_marker;
        out.was_inline = self.was_inline;
        out.counts = self.counts;
        out.float = self.float;
        out.overflow = self.overflow;
        out.shrinks = self.shrinks;
        out.auto_size = self.auto_size;
        (out.content_edge, out.content_spills) = (self.content_edge, self.content_spills);
        out.field = self.field;
        out.content_indent = self.content_indent;
        out
    }

    /// Lo que decide quien la contiene, de la que había antes en su sitio.
    pub(crate) fn in_place_of(mut self, old: &LayoutBox) -> LayoutBox {
        self.inline_level = old.inline_level;
        self.was_inline = old.was_inline;
        self.float = old.float;
        self.splits_inline = old.splits_inline;
        self.enclosing = old.enclosing;
        self.is_collapsed = old.is_collapsed;
        self.pushed = old.pushed;
        self.trimmed = old.trimmed;
        self.offset = old.offset;
        self.carried = old.carried;
        self.resting = old.resting.clone();
        // Las medidas y los márgenes los puede haber retocado después de preguntarle.
        (self.rect, self.margin, self.border, self.padding) = (old.rect, old.margin, old.border, old.padding);
        self
    }

    fn describe(&self) -> String {
        let b = self;
        let place = (b.rect, b.margin, b.border, b.padding, b.offset, b.carried, b.pushed, b.is_collapsed);
        let inside = (b.extent, b.scrollable, b.flow_end, b.grid_area, &b.grid_tracks, &b.columns, &b.sticky);
        let links = (b.parent, &b.children, b.enclosing, b.continues, b.splits_inline, b.has_inline, b.counts);
        let look = (
            b.inline_level,
            b.float,
            b.overflow,
            b.shrinks,
            b.auto_size,
            (b.content_edge, b.content_spills),
            b.field,
            b.trimmed,
            b.content_indent,
            b.collapsed_border,
        );
        let look = (look, b.traits, b.seen, b.is_uneven, b.resting.as_ref().filter(|_| b.is_out_of_flow()));
        // De los estilos basta con saber si son el de la propia caja: al escribirlos, sus variables pueden salir en otro orden.
        let mut lines = b.lines.clone();
        let mut styles = Vec::new();
        for style in lines.iter_mut().flat_map(Line::styles_mut) {
            styles.push(b.style.change_to(style) == Change::None);
            *style = ComputedStyle::initial().clone().into();
        }
        format!("{:?} {:?} {place:?} {inside:?} {links:?} {look:?} {lines:?} {styles:?}", b.source, b.kind)
    }
}
