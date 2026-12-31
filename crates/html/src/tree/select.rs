//! `<select>`, `<option>` y `<selectedcontent>`.
//!
//! Desde 2025 un `<select>` puede contener casi cualquier cosa. Hasta entonces el analizador tiraba todo lo que no fueran opciones.

use faro_dom::{NodeId, names};

use super::stack::Scope;
use super::{Builder, Flow, StartTag};

/// Lo que hay que saber de un `<select>` abierto para que sus `<selectedcontent>` muestren una copia de la opción elegida.
#[derive(Debug)]
pub(crate) struct Selection {
    select: NodeId,
    /// La elegida, según los atributos: el analizador no sabe si un guion ha elegido otra.
    chosen: Option<NodeId>,
    /// Lo es por tener `selected`, y no por ser la primera.
    is_explicit: bool,
    /// Los `<selectedcontent>` que hay que mantener al día.
    mirrors: Vec<NodeId>,
}

/// Cuántos `<selectedcontent>` se atienden por `<select>`. Cada uno guarda una copia entera de la opción.
const MAX_MIRRORS: usize = 8;

impl Builder<'_> {
    pub(super) fn open_select(&mut self, tag: &mut StartTag) {
        // Tampoco cabe al asignar `select.innerHTML`. La norma dice lo mismo de `<input>`, pero Chromium sí lo admite.
        if self.s.context.as_ref().is_some_and(|open| open.is_html(&names::SELECT)) {
            return;
        }
        // Un `<select>` dentro de otro solo lo cierra.
        if self.s.stack.in_scope(&names::SELECT, Scope::Default) {
            self.pop_until(&names::SELECT);
            return;
        }
        self.reconstruct_formatting();
        let select = self.insert(tag);
        self.s.selections.push(Selection { select, chosen: None, is_explicit: false, mirrors: Vec::new() });
        self.s.frameset_ok = false;
    }

    pub(super) fn open_input(&mut self, tag: &mut StartTag) -> Flow {
        if self.s.stack.in_scope(&names::SELECT, Scope::Default) {
            self.pop_until(&names::SELECT);
        }
        let is_hidden = tag.attr(&names::TYPE).is_some_and(|kind| kind.eq_ignore_ascii_case("hidden"));
        self.reconstruct_formatting();
        self.s.frameset_ok &= is_hidden;
        self.insert_void(tag)
    }

    pub(super) fn open_option(&mut self, tag: &mut StartTag) {
        if self.s.stack.in_scope(&names::SELECT, Scope::Default) {
            self.close_implied(Some(&names::OPTGROUP));
        } else if self.s.stack.current().is_some_and(|open| open.is_html(&names::OPTION)) {
            self.pop();
        }
        self.reconstruct_formatting();
        let option = self.insert(tag);
        self.choose(option);
    }

    pub(super) fn open_optgroup(&mut self, tag: &mut StartTag) {
        if self.s.stack.in_scope(&names::SELECT, Scope::Default) {
            self.close_implied(None);
        } else if self.s.stack.current().is_some_and(|open| open.is_html(&names::OPTION)) {
            self.pop();
        }
        self.reconstruct_formatting();
        self.insert(tag);
    }

    /// Un `<option>` recién abierto es el elegido si tiene `selected`. Si no lo tiene ninguno, lo es el primero que se pueda elegir.
    fn choose(&mut self, option: NodeId) {
        let Some(selection) = self.s.selections.last() else { return };
        let is_explicit = self.doc.attr(option, &names::SELECTED).is_some();
        let has_effect = is_explicit || (selection.chosen.is_none() && self.is_default(option, selection.select));
        if !has_effect || !self.shows_one(option, selection.select) {
            return;
        }
        if let Some(selection) = self.s.selections.last_mut() {
            (selection.chosen, selection.is_explicit) = (Some(option), is_explicit);
        }
    }

    /// Si es una opción de ese `<select>`, y este no admite varias a la vez.
    fn shows_one(&self, option: NodeId, select: NodeId) -> bool {
        self.doc.attr(select, &names::MULTIPLE).is_none() && self.owner_select(option) == Some(select)
    }

    /// Si se puede elegir una opción sin que nadie lo pida.
    fn is_default(&self, option: NodeId, select: NodeId) -> bool {
        // Una lista con varias filas a la vista empieza sin ninguna elegida.
        let rows = self.doc.attr(select, &names::SIZE).map_or(1, leading_number);
        let mut above = self.doc.ancestors(option).take_while(|&id| id != select);
        let group = above.find(|&id| self.doc.is_html(id, &names::OPTGROUP));
        let is_disabled = |id| self.doc.attr(id, &names::DISABLED).is_some();
        rows <= 1 && !is_disabled(option) && !group.is_some_and(is_disabled)
    }

    /// El `<select>` al que pertenece una opción.
    fn owner_select(&self, option: NodeId) -> Option<NodeId> {
        let mut groups = 0;
        for id in self.doc.ancestors(option) {
            match self.doc.html_name(id) {
                Some(&names::SELECT) => return Some(id),
                Some(&names::DATALIST | &names::HR | &names::OPTION) => return None,
                Some(&names::OPTGROUP) if groups > 0 => return None,
                Some(&names::OPTGROUP) => groups += 1,
                _ => {}
            }
        }
        None
    }

    /// `<selectedcontent>` contiene siempre una copia de la opción elegida.
    pub(super) fn open_selected_content(&mut self, tag: &mut StartTag) {
        self.reconstruct_formatting();
        let mirror = self.insert(tag);
        // Tiene que estar en un `<select>`, y no dentro de otra cosa que ya se copie: ni una opción, ni otro `<selectedcontent>`.
        let mut above = self.doc.ancestors(mirror).filter(|&id| {
            matches!(self.doc.html_name(id), Some(&names::SELECT | &names::OPTION | &names::SELECTEDCONTENT))
        });
        let owner = above.next().filter(|_| above.next().is_none());
        drop(above);
        let Some(selection) = self.s.selections.last_mut().filter(|selection| owner == Some(selection.select)) else {
            return;
        };
        if selection.mirrors.len() == MAX_MIRRORS || self.doc.attr(selection.select, &names::MULTIPLE).is_some() {
            return;
        }
        selection.mirrors.push(mirror);
        // Si la opción ya se ha leído se copia ahora, pero solo en un documento: ni en una `<template>` ni con `innerHTML`.
        if let Some(chosen) = selection.chosen.filter(|_| self.s.context.is_none() && self.doc.is_connected(mirror)) {
            self.copy_option(chosen, mirror);
        }
    }

    /// Se ha acabado de leer un `<option>`: si es el elegido, su contenido se copia en cada `<selectedcontent>` de su `<select>`.
    pub(super) fn option_closed(&mut self, option: NodeId) {
        let Some(selection) = self.s.selections.last_mut().filter(|selection| selection.chosen == Some(option)) else {
            return;
        };
        let mirrors = selection.mirrors.clone();
        if self.doc.is_connected(option) && mirrors.iter().any(|&mirror| self.doc.contains(mirror, option)) {
            // Una opción dentro de `<selectedcontent>` desaparece al cambiar lo que este contiene. En un documento, el `<select>` se entera y
            // elige otra, aunque ya no se copia.
            for mirror in mirrors {
                let _ = self.doc.replace_children(mirror, None);
            }
            self.choose_again();
        } else {
            for mirror in mirrors {
                self.copy_option(option, mirror);
            }
        }
    }

    /// La primera de las que quedan que se pueda elegir.
    fn choose_again(&mut self) {
        let Some(select) = self.s.selections.last().map(|selection| selection.select) else { return };
        let budget = self.s.search_budget();
        let mut found = None;
        for id in self.doc.descendants(select) {
            self.s.searched += 1;
            if self.s.searched > budget {
                break;
            }
            if self.doc.is_html(id, &names::OPTION) && self.is_default(id, select) && self.shows_one(id, select) {
                found = Some(id);
                break;
            }
        }
        if let Some(selection) = self.s.selections.last_mut() {
            (selection.chosen, selection.is_explicit) = (found, false);
        }
    }

    fn copy_option(&mut self, option: NodeId, mirror: NodeId) {
        let copy = self.doc.create_fragment();
        for child in self.doc.children(option).collect::<Vec<_>>() {
            if let Ok(child) = self.doc.clone_node(child, true) {
                let _ = self.doc.append_child(copy, child);
            }
        }
        let _ = self.doc.replace_children(mirror, Some(copy));
        self.doc.free(copy);
    }

    pub(super) fn select_closed(&mut self, select: NodeId) {
        self.s.selections.pop_if(|selection| selection.select == select);
    }
}

/// El número por el que empieza un atributo, o cero: `size="2x"` son dos filas.
fn leading_number(text: &str) -> u32 {
    let text = text.trim_start();
    let end = text.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(text.len());
    text[..end].parse().unwrap_or(0)
}
