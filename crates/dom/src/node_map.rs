//! Datos asociados a nodos.

use std::num::NonZeroU32;

use crate::node::NodeId;

/// Tabla de nodos a valores: un `Vec` que se indexa por [`NodeId::index`]. Es mucho más rápida que un `HashMap` cuando casi todos los
/// nodos tienen valor, como pasa con los estilos o las cajas.
///
/// Un valor guardado para un nodo que se liberó no aparece al preguntar por el que ocupa ahora su hueco.
///
/// ```
/// use faro_dom::{Document, NodeMap};
///
/// let mut doc = Document::new();
/// let (viejo, mut notas) = (doc.create_text("a"), NodeMap::new());
/// notas.insert(viejo, 7);
/// doc.free(viejo);
/// let nuevo = doc.create_text("b");
/// assert_eq!((nuevo.index(), notas.get(nuevo)), (viejo.index(), None));
/// ```
#[derive(Debug, Clone)]
pub struct NodeMap<T>(Vec<Option<(NonZeroU32, T)>>);

impl<T> Default for NodeMap<T> {
    fn default() -> NodeMap<T> {
        NodeMap::new()
    }
}

impl<T> NodeMap<T> {
    /// Tabla vacía.
    pub const fn new() -> NodeMap<T> {
        NodeMap(Vec::new())
    }

    /// Valor de un nodo.
    pub fn get(&self, id: NodeId) -> Option<&T> {
        match self.0.get(id.index())? {
            Some((generation, value)) if *generation == id.generation => Some(value),
            _ => None,
        }
    }

    /// Valor de un nodo, para cambiarlo.
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut T> {
        match self.0.get_mut(id.index())? {
            Some((generation, value)) if *generation == id.generation => Some(value),
            _ => None,
        }
    }

    /// Asocia un valor a un nodo y devuelve el que tenía.
    pub fn insert(&mut self, id: NodeId, value: T) -> Option<T> {
        if self.0.len() <= id.index() {
            self.0.resize_with(id.index() + 1, || None);
        }
        let old = self.0[id.index()].replace((id.generation, value));
        old.filter(|(generation, _)| *generation == id.generation).map(|(_, value)| value)
    }

    /// Quita el valor de un nodo.
    pub fn remove(&mut self, id: NodeId) -> Option<T> {
        self.get(id)?;
        self.0[id.index()].take().map(|(_, value)| value)
    }

    /// Si el nodo tiene valor.
    pub fn contains(&self, id: NodeId) -> bool {
        self.get(id).is_some()
    }

    /// Lo vacía sin soltar la memoria.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Todos los pares, por orden de hueco (que no es el del documento).
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &T)> {
        self.0.iter().enumerate().filter_map(|(index, entry)| {
            let (generation, value) = entry.as_ref()?;
            Some((NodeId { index: index as u32, generation: *generation }, value))
        })
    }

    /// Conserva solo los valores que digan que sí. Con `|id, _| doc.is_alive(id)` se quitan los de los nodos liberados.
    pub fn retain(&mut self, mut keep: impl FnMut(NodeId, &mut T) -> bool) {
        for (index, entry) in self.0.iter_mut().enumerate() {
            if let Some((generation, value)) = entry
                && !keep(NodeId { index: index as u32, generation: *generation }, value)
            {
                *entry = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    #[test]
    fn guarda_quita_y_recorre() {
        let mut doc = Document::new();
        let nodes: Vec<NodeId> = (0..4).map(|i| doc.create_text(i.to_string())).collect();
        let mut map = NodeMap::new();
        assert_eq!(map.insert(nodes[3], 'd'), None);
        assert_eq!(map.insert(nodes[1], 'b'), None);
        assert_eq!(map.insert(nodes[1], 'B'), Some('b'));
        *map.get_mut(nodes[3]).unwrap() = 'D';
        assert_eq!(map.iter().collect::<Vec<_>>(), [(nodes[1], &'B'), (nodes[3], &'D')]);
        assert!(!map.contains(nodes[0]) && map.get(nodes[2]).is_none());
        doc.free(nodes[1]);
        map.retain(|id, _| doc.is_alive(id));
        assert_eq!(map.iter().count(), 1);
        assert_eq!((map.remove(nodes[3]), map.remove(nodes[3])), (Some('D'), None));
    }

    #[test]
    fn un_valor_antiguo_no_se_ve_ni_se_devuelve() {
        let mut doc = Document::new();
        let old = doc.create_text("a");
        let mut map = NodeMap::new();
        map.insert(old, 1);
        doc.free(old);
        let new = doc.create_text("b");
        assert_eq!(new.index(), old.index());
        assert_eq!((map.remove(new), map.insert(new, 2), map.get(old)), (None, None, None));
    }
}
