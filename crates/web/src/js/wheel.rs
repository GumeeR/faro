//! Quién escucha la rueda y puede pararla.
//!
//! La ventana desplaza la página sin esperarla, salvo que alguien pueda decir que no: una función que no sea pasiva en el camino del suceso. A quién le han
//! puesto alguna se apunta aquí, porque se pregunta con cada movimiento del ratón y no hay tiempo de buscarlas.

use std::rc::{Rc, Weak};

use faro_dom::{NodeId, names};
use faro_js::{Context, Object};

use super::event;
use super::proxy::behind;
use super::target::{Kind, Target};
use super::world::{World, world};

/// El nombre que tenía antes. Con él la recibe quien no la escucha con el nuevo, como en Chromium.
pub(super) const OLD_NAME: &str = "mousewheel";

impl Target {
    /// Alguna de sus funciones puede parar la rueda.
    fn can_stop_wheel(&self) -> bool {
        let kind = if self.hears("wheel") { "wheel" } else { OLD_NAME };
        self.listeners.borrow().iter().any(|l| &*l.kind == kind && !l.passive && self.is_set(l))
    }
}

/// Apunta a quién le han puesto una función, si es para la rueda.
pub(super) fn note(ctx: &mut Context, object: &Object, kind: &str) {
    if !matches!(kind, "wheel" | OLD_NAME) {
        return;
    }
    let object = &behind(object);
    let Some(target) = object.data::<Target>().filter(|target| target.kind.get() != Kind::Other) else { return };
    if !target.is_on_wheel.replace(true) {
        ctx.at_home(object, |ctx| world(ctx).watch_wheel(&target));
    }
}

/// Alguna de las funciones por las que pasaría la rueda, si se moviera encima de un elemento, puede pararla.
pub(crate) fn may_stop_at(ctx: &mut Context, world: &World, element: NodeId) -> bool {
    if !may_stop_somewhere(world) {
        return false;
    }
    let path = world.read(|d| event::path_from(d, element, "wheel"));
    path.into_iter().any(|kind| match kind {
        Kind::Node(node) => can_stop(world, node),
        Kind::Window => ctx.global().data::<Target>().is_some_and(|window| window.can_stop_wheel()),
        Kind::Other => false,
    })
}

/// En algún sitio del documento hay quien puede pararla.
pub(crate) fn may_stop_somewhere(world: &World) -> bool {
    let (window, mut nodes) = stoppers(world);
    window || nodes.next().is_some()
}

/// Si la ventana puede pararla, y de qué nodos la puede parar alguna función.
pub(crate) fn stoppers(world: &World) -> (bool, impl Iterator<Item = NodeId>) {
    let mut window = false;
    let mut nodes: Vec<NodeId> = Vec::new();
    let targets = world.wheel_targets.borrow();
    for target in targets.iter().filter_map(Weak::upgrade).filter(|target| target.can_stop_wheel()) {
        match target.kind.get() {
            // El de un nodo que se ha ido a otro documento sigue apuntado, y allí su número es otro.
            Kind::Node(node) => {
                let own = world.known_object(node).and_then(|object| object.data::<Target>());
                if own.is_some_and(|own| Rc::ptr_eq(&own, &target)) && world.read(|d| d.is_connected(node)) {
                    nodes.push(node);
                }
            }
            Kind::Window => window = true,
            Kind::Other => {}
        }
    }
    let written: Vec<NodeId> = world.core.borrow().wheel_attributes().collect();
    nodes.extend(written.into_iter().filter(|node| can_stop(world, *node)));
    (window, nodes.into_iter())
}

/// Las funciones de un nodo pueden pararla, también la de un atributo que aún no ha hecho falta leer.
fn can_stop(world: &World, node: NodeId) -> bool {
    let target = world.known_object(node).and_then(|object| object.data::<Target>());
    if target.as_ref().is_some_and(|target| target.can_stop_wheel()) {
        return true;
    }
    let is_read = |kind: &str| target.as_ref().is_some_and(|target| target.handlers.borrow().contains_key(kind));
    let has = |name: &faro_dom::Name| world.read(|d| d.attr(node, name).is_some());
    let is_waiting = has(&names::ONWHEEL) && !is_read("wheel") || has(&names::ONMOUSEWHEEL) && !is_read(OLD_NAME);
    is_waiting && world.place.is_scripting
}
