//! `<template>`, que además de guardar contenido inerte puede declarar una raíz de sombra (`shadowrootmode`) o rellenar un hueco de la página
//! (`for`).

use faro_dom::{NodeId, NodeKind, ShadowInit, names};

use super::Flow::{self, Done};
use super::patch::Patch;
use super::stack::Open;
use super::{Builder, Mode, Place, StartTag};

impl Builder<'_> {
    pub(super) fn open_template(&mut self, tag: &mut StartTag) -> Flow {
        if let Some(contents) = self.shadow_place(tag).or_else(|| self.patch_place(tag)) {
            // La plantilla no llega al documento: está en la pila mientras se lee, y lo que contiene va directo a su sitio.
            let id = self.create_html(names::TEMPLATE, Vec::new());
            if let Some(patch) = self.s.patches.last_mut().filter(|patch| patch.template.is_none()) {
                patch.template = Some(id);
            }
            self.s.stack.push(Open { contents: Some(contents), ..Open::html(id, names::TEMPLATE) });
        } else {
            self.insert(tag);
        }
        self.s.formatting.push_marker();
        self.s.frameset_ok = false;
        self.s.mode = Mode::InTemplate;
        self.s.template_modes.push(Mode::InTemplate);
        Done
    }

    /// Crea la raíz de sombra que pide `shadowrootmode`. Nada si no la pide, si no se admite o si el elemento no puede tenerla.
    fn shadow_place(&mut self, tag: &StartTag) -> Option<Place> {
        let init = shadow_init(tag).filter(|_| self.s.options.declarative_shadow_roots)?;
        let host = self.s.adjusted_current()?.id;
        if self.s.stack.get(0).is_some_and(|root| root.id == host) {
            return None;
        }
        let parent = self.doc.attach_declarative_shadow(host, init).ok()?;
        Some(Place { parent, before: None })
    }

    pub(super) fn close_template(&mut self) -> Flow {
        if self.s.stack.has(&names::TEMPLATE) {
            self.leave_template();
        }
        Done
    }

    /// Cierra la plantilla abierta más interna, con todo lo que tenga dentro.
    pub(super) fn leave_template(&mut self) {
        self.pop_until(&names::TEMPLATE);
        self.s.formatting.clear_to_marker();
        self.s.template_modes.pop();
        self.s.reset_mode();
    }

    /// Se ha cerrado una `<template>`.
    pub(super) fn template_closed(&mut self, id: NodeId, contents: Option<Place>) {
        if let Some(Patch { start, end, .. }) = self.s.patches.pop_if(|patch| patch.template == Some(id)) {
            for mark in [Some(start), end].into_iter().flatten() {
                self.doc.detach(mark);
            }
            self.doc.free(id);
        } else if contents.is_some_and(|place| matches!(self.doc.kind(place.parent), Some(NodeKind::ShadowRoot(_)))) {
            self.doc.free(id);
        }
    }
}

/// Las opciones de la raíz de sombra que pide la etiqueta.
fn shadow_init(tag: &StartTag) -> Option<ShadowInit> {
    let mode = tag.attr(&names::SHADOWROOTMODE)?;
    let open = mode.eq_ignore_ascii_case("open");
    if !open && !mode.eq_ignore_ascii_case("closed") {
        return None;
    }
    let slots = tag.attr(&names::SHADOWROOTSLOTASSIGNMENT);
    Some(ShadowInit {
        open,
        delegates_focus: tag.attr(&names::SHADOWROOTDELEGATESFOCUS).is_some(),
        manual_slots: slots.is_some_and(|value| value.eq_ignore_ascii_case("manual")),
        clonable: tag.attr(&names::SHADOWROOTCLONABLE).is_some(),
        serializable: tag.attr(&names::SHADOWROOTSERIALIZABLE).is_some(),
    })
}
