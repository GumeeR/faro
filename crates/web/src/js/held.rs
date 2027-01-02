//! Un nodo que guarda otro objeto de JavaScript: el de un `classList`, el de un estilo, el de una lista de hijos…

use faro_js::{Context, Object, Trace, Tracer};

use faro_dom::NodeId;

use super::target::Target;
use super::world::{World, world};

/// Un nodo guardado para después. Se guarda su objeto y no su número: así no se libera mientras tanto, y si se lo llevan a otro documento, donde el número
/// es otro, se sabe cuál.
pub(super) struct Held(Object);

impl Held {
    pub fn new(ctx: &mut Context, node: NodeId) -> Held {
        Held(world(ctx).object(ctx, node))
    }

    pub fn object(&self) -> &Object {
        &self.0
    }

    /// El nodo, si está en ese documento.
    pub fn node_in(&self, world: &World) -> Option<NodeId> {
        let target = self.0.data::<Target>().filter(|_| self.0.home() == Some(world.realm))?;
        target.node()
    }

    /// Hace algo con el nodo en el documento en el que está ahora. Si ese documento ya no existe, no hace nada.
    pub fn with<T: Default>(&self, ctx: &mut Context, action: impl FnOnce(&mut Context, NodeId) -> T) -> T {
        ctx.at_home(&self.0, |ctx| match self.node_in(&world(ctx)) {
            Some(node) => action(ctx, node),
            None => T::default(),
        })
    }
}

impl Trace for Held {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}
