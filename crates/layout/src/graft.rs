//! Cambiar una rama del árbol de cajas por otra sin tocar lo demás.

use std::ops::Range;

use faro_base::hash::HashSet;
use faro_dom::NodeId;

use crate::engine::Memo;
use crate::tree::{BoxId, BoxKind, LayoutBox, LayoutTree, LineItem, Source};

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

    pub(crate) fn has_memo(&self, id: BoxId) -> bool {
        self.memos.get(id.index()).is_some_and(Option::is_some)
    }

    pub(crate) fn take_memo(&mut self, id: BoxId) -> Option<Box<Memo>> {
        self.memos.get_mut(id.index())?.take()
    }

    /// Pone `fresh` en el sitio de la rama de una caja. Las que van detrás cambian de número si no son las mismas.
    pub(crate) fn graft(&mut self, id: BoxId, mut fresh: LayoutTree) {
        let old = self.branch(id);
        let (parent, from, to) = (self[id].parent, old.start as u32, old.end as u32);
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

        let grown = from + fresh.boxes.len() as u32;
        if grown != to {
            let renumber = |id: &mut BoxId| {
                if id.0 >= to {
                    id.0 = id.0 - to + grown;
                }
            };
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

        for b in &mut fresh.boxes {
            b.renumber(|id| id.0 += from);
        }
        fresh.boxes[0].parent = parent;
        for (i, b) in fresh.boxes.iter().enumerate() {
            let Some(node) = own_node(b) else { continue };
            let id = BoxId(from + i as u32);
            match self.of_node.get_mut(node) {
                Some(list) => list.insert(list.partition_point(|other| *other < id), id),
                None => drop(self.of_node.insert(node, vec![id])),
            }
        }
        self.memos.splice(old.clone(), fresh.boxes.iter().map(|_| None));
        self.boxes.splice(old, fresh.boxes);
    }

    /// Los dos árboles dicen lo mismo de todas las cajas. Para comprobar que recolocar una parte da lo mismo que hacerlo todo.
    pub fn differences(&self, other: &LayoutTree) -> Vec<String> {
        let mut out = Vec::new();
        if self.boxes.len() != other.boxes.len() {
            out.push(format!("{} cajas en vez de {}", self.boxes.len(), other.boxes.len()));
        }
        for (i, (a, b)) in self.boxes.iter().zip(&other.boxes).enumerate() {
            let (a, b) = (a.describe(), b.describe());
            if a != b {
                out.push(format!("caja {i}:\n  {a}\n  {b}"));
            }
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
        out.content_edge = self.content_edge;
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
        self.offset = old.offset;
        self.carried = old.carried;
        self.placed_like(old);
        self
    }

    /// Las medidas y los márgenes de otra. Quien la contiene los puede haber retocado después de preguntarle.
    pub(crate) fn placed_like(&mut self, old: &LayoutBox) {
        (self.rect, self.margin, self.border, self.padding) = (old.rect, old.margin, old.border, old.padding);
    }

    fn describe(&self) -> String {
        let b = self;
        let place = (b.rect, b.margin, b.border, b.padding, b.offset, b.carried, b.pushed, b.is_collapsed);
        let inside = (b.extent, b.scrollable, b.flow_end, b.grid_area, &b.grid_tracks, &b.columns, &b.sticky);
        let links = (b.parent, &b.children, b.enclosing, b.continues, b.splits_inline, b.has_inline, b.counts);
        let look = (b.inline_level, b.float, b.overflow, b.shrinks, b.auto_size, b.content_edge, b.collapsed_border);
        format!("{:?} {:?} {place:?} {inside:?} {links:?} {look:?} {:?}", b.source, b.kind, b.lines)
    }
}
