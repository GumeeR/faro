//! Las listas de opciones siempre a la vista: que la elegida se vea.

use faro_base::Point;
use faro_dom::{Mutation, NodeId, names};

use super::Core;

impl Core {
    /// Desplaza una lista lo justo para que se vea una de sus opciones. En un desplegable las opciones no tienen caja, y no hace nada.
    pub fn reveal_option(&mut self, select: NodeId, option: NodeId) {
        let found = self.with_view(|core, view| {
            let id = view.tree.scroll_box(&core.document, select)?;
            let port = view.tree.to_viewport(id, view.tree[id].padding_box(), &core.scroll).first().copied()?;
            view.tree.box_of(option)?;
            Some((port, view.tree.bounding_rect(option, &core.scroll)))
        });
        let Some((port, place)) = found.flatten() else { return };
        let by = if place.y < port.y {
            place.y - port.y
        } else if place.bottom() > port.bottom() {
            // Si no cabe entera, que se vea por donde empieza.
            (place.bottom() - port.bottom()).min(place.y - port.y)
        } else {
            return;
        };
        let now = self.scroll_offset(select);
        self.scroll_node(select, Point::new(now.x, now.y + by));
    }

    /// Apunta las opciones que llegan al documento ya elegidas: su lista tiene que enseñarlas en cuanto tenga cajas.
    pub(super) fn note_new_options(&mut self, mutations: &[Mutation]) {
        let document = &self.document;
        for mutation in mutations {
            let Mutation::Children { added, .. } = mutation else { continue };
            for node in added.iter().flat_map(|added| document.inclusive_descendants(*added)) {
                if document.is_html(node, &names::OPTION) && document.attr(node, &names::SELECTED).is_some() {
                    let select = document.ancestors(node).take(2).find(|n| document.is_html(*n, &names::SELECT));
                    self.unrevealed.extend(select.map(|select| (select, node)));
                }
            }
        }
    }

    pub(super) fn reveal_new_options(&mut self) {
        // Se vacía antes: desplazar vuelve a pedir las cajas.
        for (select, option) in std::mem::take(&mut self.unrevealed) {
            if self.fields.is_checked(&self.document, option) {
                self.reveal_option(select, option);
            }
        }
    }
}
