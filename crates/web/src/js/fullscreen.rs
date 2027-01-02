//! Lo que la parte de JavaScript necesita para la pantalla completa (`prelude/fullscreen.js`).

use faro_js::{Args, NativeFn, Value};

use super::as_node;
use super::world::world;

pub(super) const FULLSCREEN: &[(&str, NativeFn)] = &[
    ("canFill", |ctx, _, _| {
        // Quien enseña la página sabe hacerlo
        Ok(world(ctx).place.tree.options.borrow().full_screen.into())
    }),
    ("mayFill", |ctx, _, _| {
        // Y a este documento le dejan los de fuera
        Ok(world(ctx).place.filling.is_allowed.into())
    }),
    ("spendGesture", |ctx, _, _| {
        // La persona acaba de hacer algo, y no se ha gastado en otra cosa
        Ok(world(ctx).place.tree.spend_activation().into())
    }),
    ("askScreen", |ctx, _, _| {
        let place = &world(ctx).place;
        place.tree.ask_stage(&place.frame);
        Ok(Value::Undefined)
    }),
    ("leaveScreen", |ctx, _, _| {
        let place = &world(ctx).place;
        place.tree.leave_stage(&place.frame);
        Ok(Value::Undefined)
    }),
    ("screenDepth", |ctx, _, args| {
        // (cuántos hay a pantalla completa en este documento)
        let count = args.arg(0).to_uint32(ctx)?;
        world(ctx).place.frame.filled.set(count);
        Ok(Value::Undefined)
    }),
    ("screenAsked", |ctx, _, args| {
        // (`<iframe>`, lo ha pedido él y no algo de dentro)
        let world = world(ctx);
        let node = as_node(ctx, args.arg(0));
        let children = world.place.frame.children.borrow();
        if let Some(child) = children.iter().find(|child| node.is_some() && child.owner.get() == node) {
            child.is_asked.set(args.arg(1).to_boolean());
        }
        Ok(Value::Undefined)
    }),
    ("oweScreenNews", |ctx, _, _| {
        // En el próximo fotograma hay que llamar a `screenNews`
        world(ctx).owes_screen_news.set(true);
        Ok(Value::Undefined)
    }),
];
