//! Nodos que pasan de un documento a otro del mismo origen: `marco.contentDocument.body.append(elemento)`.
//!
//! Cada documento guarda los suyos en su propio almacén, así que hay que copiarlos al otro. El objeto de JavaScript sigue siendo el mismo, con sus
//! propiedades y sus oyentes: solo cambia el nodo al que apunta. También sigue siendo de la clase
//! que era, que es la del documento en el que se creó.

use faro_dom::{Document, DomError, NodeId, NodeKind, Recording};
use faro_js::{Context, Object};

use super::mutation::settle;
use super::named::{FormNames, forms_changed};
use super::target::{Kind, Target};
use super::world::world;

/// El nodo que hay en un objeto, traído al documento actual si es de otro. `None` si no es un nodo o no se puede traer.
pub(super) fn bring(ctx: &mut Context, object: &Object) -> Option<NodeId> {
    let target = object.data::<Target>()?;
    let node = target.node()?;
    let here = ctx.realm();
    if object.home() == Some(here.id()) {
        return Some(node);
    }
    let new = world(ctx);
    let old = ctx.at_home(object, |ctx| world(ctx));
    if std::rc::Rc::ptr_eq(&new, &old) {
        return None;
    }
    let is_fixed = old.read(|d| matches!(d.kind(node), None | Some(NodeKind::Document(_) | NodeKind::ShadowRoot(_))));
    if is_fixed {
        return None;
    }
    ctx.at_home(object, |ctx| {
        old.write(|d| d.detach(node));
        settle(ctx);
    });
    let pairs = {
        let from = old.core.borrow();
        let mut to = new.core.borrow_mut();
        let pairs = transplant(&from.document, &mut to.document, node);
        for (before, after) in &pairs {
            to.take_canvas(&from, *before, *after);
        }
        pairs
    };
    for (before, after) in &pairs {
        old.note_moved(*before, || {
            let known = old.known_object(*before);
            known.unwrap_or_else(|| new.object(ctx, *after))
        });
        let Some(object) = old.forget_object(*before) else { continue };
        let Some(target) = object.data::<Target>() else { continue };
        target.kind.set(Kind::Node(*after));
        target.abode.replace(Some(ctx.global()));
        object.set_home(&here);
        if target.is_form() {
            target.set_form(FormNames::new(&new));
            object.names_changed();
        }
        new.adopt_object(*after, object);
        if target.is_on_wheel.get() {
            new.watch_wheel(&target);
        }
    }
    // Sus campos se han ido sin que lo cuente nadie.
    forms_changed(&old);
    pairs.first().map(|(_, after)| *after)
}

/// Copia aquí un nodo de otro documento, que se queda como está. `None` si ya es de este.
pub(super) fn import(ctx: &mut Context, object: &Object, deep: bool) -> Option<Result<NodeId, DomError>> {
    let node = object.data::<Target>()?.node()?;
    let new = world(ctx);
    let old = ctx.at_home(object, |ctx| world(ctx));
    if std::rc::Rc::ptr_eq(&new, &old) {
        return None;
    }
    let from = old.core.borrow();
    Some(new.write(|to| to.import_node(&from.document, node, deep)))
}

/// Copia un árbol de un almacén a otro. Devuelve cada nodo con su copia, empezando por el de arriba.
fn transplant(from: &Document, to: &mut Document, top: NodeId) -> Vec<(NodeId, NodeId)> {
    // Lo que se construye aparte no es un cambio del documento hasta que alguien lo inserta.
    let recording = to.recording();
    to.set_recording(Recording::Off);
    let mut pairs: Vec<(NodeId, NodeId)> =
        to.import_node(from, top, false).ok().map(|copy| (top, copy)).into_iter().collect();
    let mut at = 0;
    while let Some(&(source, copy)) = pairs.get(at) {
        at += 1;
        let children: Vec<NodeId> = from.children(source).collect();
        for child in children {
            if let Ok(child_copy) = to.import_node(from, child, false)
                && to.append_child(copy, child_copy).is_ok()
            {
                pairs.push((child, child_copy));
            }
        }
        let Some(element) = from.element(source) else { continue };
        if let (Some(own), Some(new)) =
            (element.template_contents(), to.element(copy).and_then(faro_dom::Element::template_contents))
        {
            pairs.push((own, new));
        }
        if let Some(shadow) = element.shadow_root()
            && let Some(NodeKind::ShadowRoot(root)) = from.kind(shadow)
        {
            // Las que se pueden clonar ya han venido con su anfitrión, pero con copias que no se sabe de quién son.
            let new = match to.shadow_root(copy) {
                Some(new) => to.replace_children(new, None).map(|()| new),
                None => to.attach_shadow(copy, root.init),
            };
            pairs.extend(new.ok().map(|new| (shadow, new)));
        }
    }
    to.set_recording(recording);
    pairs
}
