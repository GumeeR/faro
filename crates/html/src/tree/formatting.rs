//! Elementos de formato activos: los que se vuelven a abrir si algo los cierra antes de tiempo, y la agencia de adopción que arregla
//! `<b>uno<p>dos</b>tres`.

use faro_dom::{Attr, Name, NodeId};

use super::Builder;
use super::stack::Open;

/// Una entrada de la lista.
#[derive(Debug, Clone)]
pub(super) enum Entry {
    /// Lo que hay antes no se reabre: se ha entrado en una celda, un `<caption>`, una `<template>`, un `<object>`…
    Marker,
    Element(Active),
}

#[derive(Debug, Clone)]
pub(super) struct Active {
    pub id: NodeId,
    pub name: Name,
    /// Los atributos de su etiqueta, para crear otro igual. Mientras nadie más toque el documento son los del propio elemento y no hace
    /// falta copiarlos: [`Builder::snapshot_formatting`] lo hace antes de dar paso a JavaScript.
    pub attrs: Option<Vec<Attr>>,
}

/// La lista, en orden de apertura.
#[derive(Debug, Default)]
pub(super) struct Formatting(Vec<Entry>);

/// Topes para que ningún archivo haga que buscar en la lista salga caro. Al pasarlos se olvidan las entradas más antiguas. Una página que
/// deje abiertos doscientos elementos de formato **distintos** (de los iguales solo se guardan tres) ya es ilegible sin esto.
const MAX_SINCE_MARKER: usize = 256;
const MAX_ENTRIES: usize = 2048;

impl Formatting {
    fn push(&mut self, entry: Entry) {
        if self.0.len() >= MAX_ENTRIES {
            self.0.drain(..MAX_ENTRIES / 2);
        }
        self.0.push(entry);
    }

    pub fn push_marker(&mut self) {
        self.push(Entry::Marker);
    }

    /// Quita lo que haya hasta la última marca, y la marca.
    pub fn clear_to_marker(&mut self) {
        while let Some(Entry::Element(_)) = self.0.pop() {}
    }

    /// Los de detrás de la última marca, del más reciente al más antiguo, con su posición.
    fn since_marker(&self) -> impl Iterator<Item = (usize, &Active)> {
        self.0.iter().enumerate().rev().map_while(|(index, entry)| match entry {
            Entry::Marker => None,
            Entry::Element(active) => Some((index, active)),
        })
    }

    /// El último con ese nombre detrás de la última marca.
    pub fn last_named(&self, name: &Name) -> Option<(usize, NodeId)> {
        self.since_marker().find(|(_, active)| active.name == *name).map(|(index, active)| (index, active.id))
    }

    pub fn position(&self, id: NodeId) -> Option<usize> {
        self.0.iter().rposition(|entry| matches!(entry, Entry::Element(active) if active.id == id))
    }

    pub fn remove_node(&mut self, id: NodeId) {
        if let Some(index) = self.position(id) {
            self.0.remove(index);
        }
    }

    /// Los nodos de la lista, para que nadie los libere.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> {
        self.0.iter().filter_map(|entry| if let Entry::Element(active) = entry { Some(active.id) } else { None })
    }
}

impl Builder<'_> {
    fn attrs_of<'a>(&'a self, active: &'a Active) -> &'a [Attr] {
        let from_document = || self.doc.element(active.id).map_or(&[][..], |element| element.attrs());
        active.attrs.as_deref().unwrap_or_else(from_document)
    }

    /// Copia los atributos de los elementos de la lista que aún no los tengan guardados. Se llama antes de devolver el control: un guion podría
    /// cambiar `class` en un `<b>` abierto, y el que se cree después para reabrirlo ha de llevar los de la etiqueta.
    pub(crate) fn snapshot_formatting(&mut self) {
        for entry in &mut self.s.formatting.0 {
            if let Entry::Element(active) = entry
                && active.attrs.is_none()
            {
                active.attrs = self.doc.element(active.id).map(|element| element.attrs().to_vec());
            }
        }
    }

    /// Añade a la lista el elemento actual, recién insertado. Es el «arca de Noé»: si ya hay tres iguales detrás de la última marca, se olvida el
    /// más antiguo.
    pub(super) fn push_formatting(&mut self) {
        let Some(open) = self.s.stack.current() else { return };
        let active = Active { id: open.id, name: open.name.clone(), attrs: None };
        let attrs = self.attrs_of(&active);
        let is_same = |other: &Active| {
            let theirs = self.attrs_of(other);
            other.name == active.name && theirs.len() == attrs.len() && attrs.iter().all(|attr| theirs.contains(attr))
        };
        let mut same = 0;
        let mut oldest = None;
        for (count, (index, other)) in self.s.formatting.since_marker().enumerate() {
            if count + 1 >= MAX_SINCE_MARKER {
                oldest = Some(index);
                break;
            }
            if is_same(other) {
                same += 1;
                if same == 3 {
                    oldest = Some(index);
                    break;
                }
            }
        }
        if let Some(index) = oldest {
            self.s.formatting.0.remove(index);
        }
        self.s.formatting.push(Entry::Element(active));
    }

    /// Copiar elementos de formato multiplica: con unas decenas de etiquetas sin cerrar, cada párrafo crearía otras tantas. Una página de verdad no
    /// se acerca a crear más elementos así que con sus propias etiquetas; a partir de ahí, lo que se cierra antes de tiempo se queda cerrado.
    fn has_copied_too_much(&self) -> bool {
        self.s.copied > 100_000 + self.s.tokens
    }

    /// Los atributos de una entrada, para un elemento nuevo.
    fn copy_attrs(&mut self, entry: usize) -> Vec<Attr> {
        let Entry::Element(active) = &self.s.formatting.0[entry] else { return Vec::new() };
        let attrs = self.attrs_of(active).to_vec();
        // Un solo atributo puede ocupar lo que miles de elementos.
        self.s.copied += 1 + attrs.iter().map(|attr| attr.value().len()).sum::<usize>() / 64;
        attrs
    }

    /// «Reconstruct the active formatting elements»: reabre los que se hayan cerrado sin su etiqueta.
    pub(super) fn reconstruct_formatting(&mut self) {
        if self.has_copied_too_much() {
            return;
        }
        let is_closed = |entry: &Entry| matches!(entry, Entry::Element(a) if self.s.stack.position(a.id).is_none());
        let list = &self.s.formatting.0;
        let closed = list.iter().rev().take_while(|entry| is_closed(entry)).count();
        // Buscarlos en la pila también cuesta.
        self.s.copied += closed / 8;
        let list = &self.s.formatting.0;
        for index in list.len() - closed..list.len() {
            if self.has_copied_too_much() {
                return;
            }
            let Entry::Element(active) = &self.s.formatting.0[index] else { continue };
            let (name, snapshot) = (active.name.clone(), active.attrs.clone());
            let attrs = self.copy_attrs(index);
            let id = self.insert_html(name.clone(), attrs);
            self.s.formatting.0[index] = Entry::Element(Active { id, name, attrs: snapshot });
        }
    }

    /// La agencia de adopción: cierra un elemento de formato aunque dentro queden bloques abiertos. Lo que hay en ellos se mete en una copia del
    /// elemento, de modo que `<b>1<p>2</b>3` da `<b>1</b><p><b>2</b>3`. Devuelve si no había nada que cerrar y hay que tratar la etiqueta como
    /// una cualquiera.
    pub(super) fn adoption_agency(&mut self, subject: &Name) -> bool {
        let is_listed = |s: &Self, id| s.s.formatting.position(id).is_some();
        if self.s.stack.current().is_some_and(|open| open.is_html(subject) && !is_listed(self, open.id)) {
            self.pop();
            return false;
        }
        for _ in 0..8 {
            let Some((_, formatting)) = self.s.formatting.last_named(subject) else { return true };
            let Some(depth) = self.s.stack.position(formatting) else {
                self.s.formatting.remove_node(formatting);
                return false;
            };
            if !self.s.stack.node_in_scope(formatting) {
                return false;
            }
            let furthest = self.s.stack.as_slice()[depth + 1..].iter().position(Open::is_special);
            let furthest = furthest.filter(|_| !self.has_copied_too_much());
            let Some(furthest) = furthest.map(|offset| depth + 1 + offset) else {
                self.pop_to(depth);
                self.s.formatting.remove_node(formatting);
                return false;
            };
            self.adopt(depth, furthest);
        }
        false
    }

    /// Una vuelta: el elemento de formato está en `depth` y el bloque más externo que contiene, en `furthest`.
    fn adopt(&mut self, depth: usize, furthest: usize) {
        // Siempre hay algo por encima: el elemento raíz no es de formato.
        let Some(ancestor) = depth.checked_sub(1).and_then(|above| self.s.stack.get(above)).cloned() else { return };
        let (Some(formatting), Some(block)) = (self.s.stack.get(depth).cloned(), self.s.stack.get(furthest).cloned())
        else {
            return;
        };
        // Tras qué entrada de la lista irá la copia. Nada: en el sitio del original.
        let mut bookmark = None;
        let mut last = block.id;
        let mut block_index = furthest;
        for (count, index) in (depth + 1..furthest).rev().enumerate() {
            let Some(node) = self.s.stack.get(index).cloned() else { break };
            let listed = self.s.formatting.position(node.id);
            let keep = listed.filter(|_| count < 3);
            let Some(entry) = keep else {
                self.s.formatting.remove_node(node.id);
                self.s.stack.remove(index);
                block_index -= 1;
                continue;
            };
            let copy = self.copy_active(entry);
            self.s.stack.replace(index, copy);
            if last == block.id {
                bookmark = Some(copy);
            }
            let _ = self.doc.append_child(copy, last);
            last = copy;
        }
        self.insert_adopted(&ancestor, last);

        let Some(entry) = self.s.formatting.position(formatting.id) else { return };
        let original = self.s.formatting.0[entry].clone();
        let copy = self.copy_active(entry);
        // `copy_active` ha cambiado la entrada: la copia ha de ir donde diga la marca, no donde estaba el original.
        let renewed = std::mem::replace(&mut self.s.formatting.0[entry], original);
        for child in self.doc.children(block.id).collect::<Vec<_>>() {
            let _ = self.doc.append_child(copy, child);
        }
        let _ = self.doc.append_child(block.id, copy);
        self.s.formatting.0.remove(entry);
        let place = bookmark.and_then(|id| self.s.formatting.position(id)).map_or(entry, |index| index + 1);
        self.s.formatting.0.insert(place.min(self.s.formatting.0.len()), renewed);
        self.s.stack.remove(depth);
        self.s.stack.insert(block_index, Open { id: copy, ..formatting });
    }

    /// Crea otro elemento como el de una entrada y pone la entrada a su nombre.
    fn copy_active(&mut self, entry: usize) -> NodeId {
        let Entry::Element(active) = self.s.formatting.0[entry].clone() else {
            unreachable!("solo se copian entradas que ya se sabe que son elementos")
        };
        let attrs = self.copy_attrs(entry);
        let id = self.create_html(active.name.clone(), attrs);
        self.s.formatting.0[entry] = Entry::Element(Active { id, ..active });
        id
    }

    /// Coloca en `ancestor` lo que se ha sacado del elemento de formato. Dentro de una tabla no cabe: va delante de ella.
    fn insert_adopted(&mut self, ancestor: &Open, node: NodeId) {
        let place = if ancestor.fosters() { self.foster_place() } else { self.inside(ancestor) };
        let _ = self.doc.insert_before(place.parent, node, place.before);
    }
}
