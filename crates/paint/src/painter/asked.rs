//! Dónde hay que preguntar a la página antes de mover nada con la rueda.
//!
//! Sale de dónde está cada caja y no de lo que pinta: una capa transparente no pinta nada y atrapa la rueda igual. Puede sobrar, nunca faltar.

use faro_base::hash::{HashMap, HashSet};
use faro_base::{Lu, Rect, Sides};
use faro_dom::NodeId;
use faro_layout::{BoxId, Source};

use super::effects::border_box;
use super::{Painter, Place};
use crate::list::{ClipId, SpaceId};
use crate::sheet::Area;

impl Painter<'_> {
    /// Apunta las cajas de todo lo que cuelga de `asked`, incluido lo que está fuera de la de su elemento.
    pub(super) fn gather_asked(&mut self, asked: &[NodeId]) {
        if asked.is_empty() {
            return;
        }
        let (tree, document) = (self.tree, self.scene.document);
        let asked: HashSet<NodeId> = asked.iter().copied().collect();
        // Si cada nodo cuelga de alguno: se pregunta una vez por cada uno.
        let mut known: HashMap<NodeId, bool> = HashMap::default();
        // La primera que se ha apuntado en cada sitio, que casi siempre es la de fuera.
        let mut outer: HashMap<(SpaceId, ClipId), Rect> = HashMap::default();
        let mut pending = vec![tree.root()];
        while let Some(id) = pending.pop() {
            pending.extend(tree[id].children().iter().rev());
            let mut path = Vec::new();
            let mut at = Some(tree.node_of(id));
            let is_under = loop {
                let Some(node) = at else { break false };
                if let Some(found) = known.get(&node) {
                    break *found;
                }
                path.push(node);
                if asked.contains(&node) {
                    break true;
                }
                at = document.flat_parent(node);
            };
            known.extend(path.into_iter().map(|node| (node, is_under)));
            if !is_under {
                continue;
            }
            self.ask_box(id, id, false, &mut outer);
            // Los bloques que parten una caja en línea también son ella, de lado a lado del contenedor.
            if tree[id].is_fragmented() && tree[id].continues != (false, false) {
                let mut around = std::iter::successors(tree.container(id), |c| tree.container(*c));
                if let Some(container) = around.find(|c| tree[*c].source != Source::Anonymous) {
                    self.ask_box(container, container, true, &mut outer);
                }
            }
        }
    }

    fn ask_box(&mut self, id: BoxId, sized: BoxId, is_split: bool, outer: &mut HashMap<(SpaceId, ClipId), Rect>) {
        let (tree, b) = (self.tree, &self.tree[sized]);
        let mut areas = vec![border_box(tree, sized)];
        if !b.is_fragmented() {
            // En una tabla, los títulos también son ella. Y las columnas que no caben se salen de la caja, pero siguen siendo suyas.
            areas[0] = areas[0].union(&b.border_box());
            // Los huecos de una caja en línea partida pueden estar en lo que se desborda.
            if is_split {
                areas[0] = areas[0].union(&b.extent);
            }
            let slices = b.columns.as_deref().map_or(&[][..], |columns| &columns.slices);
            areas.extend(
                slices.iter().map(|s| Rect::new(s.flow.x, s.flow.y, s.flow.width, s.height).translate(s.shift)),
            );
        }
        for place in self.places(id).iter() {
            for area in &areas {
                self.ask_area(*place, *area, outer);
            }
        }
    }

    fn ask_area(&mut self, place: Place, area: Rect<Lu>, outer: &mut HashMap<(SpaceId, ClipId), Rect>) {
        // Un píxel de más, por el redondeo.
        let rect = self.snap(area.translate(place.at)).outset(Sides::all(1.0));
        let Place { space, clip, .. } = place;
        // Sin contar lo que la recorta: se mira al preguntar, y ahí los cortes de columna no valen.
        let limit = self.out.area(space, ClipId::default());
        if limit.is_none_or(|limit| self.out.to_page(space).apply_rect(&rect).intersect(&limit).is_none()) {
            return;
        }
        let first = *outer.entry((space, clip)).or_insert_with(|| {
            self.out.ask(Area { space, clip, rect });
            rect
        });
        if first.union(&rect) != first {
            self.out.ask(Area { space, clip, rect });
        }
    }
}
