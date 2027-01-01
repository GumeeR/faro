//! Campos y formularios.

use super::*;

/// Los campos de un formulario, en orden: los que lleva dentro y los que lo nombran con `form`.
pub(super) fn form_controls(document: &faro_dom::Document, form: NodeId) -> Vec<NodeId> {
    let is_control = |n: NodeId| {
        let known = [
            &names::BUTTON,
            &names::FIELDSET,
            &names::INPUT,
            &names::OBJECT,
            &names::OUTPUT,
            &names::SELECT,
            &names::TEXTAREA,
        ];
        let is_known = known.iter().any(|name| document.is_html(n, name));
        is_known && !(document.is_html(n, &names::INPUT) && fields::input_type(document, n) == "image")
    };
    let top = document.tree_root(form);
    document.descendants(top).filter(|n| is_control(*n) && document.form_owner(*n) == Some(form)).collect()
}

// ---------------------------------------------------------------------- formularios

pub(super) const FORMS: &[(&str, NativeFn)] = &[
    ("value", |ctx, _, args| {
        let world = world(ctx);
        let core = world.core.borrow();
        Ok(core.fields.value(&core.document, node(ctx, args, 0)).into())
    }),
    ("setValue", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let value = text(ctx, args, 1)?;
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        let core = &mut *core;
        core.fields.set_value(&core.document, node, value);
        core.note_field(node);
        Ok(Value::Undefined)
    }),
    ("checked", |ctx, _, args| {
        let world = world(ctx);
        let core = world.core.borrow();
        Ok(core.fields.is_checked(&core.document, node(ctx, args, 0)).into())
    }),
    ("setChecked", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        let core = &mut *core;
        for changed in core.fields.set_checked(&core.document, node, args.arg(1).to_boolean()) {
            core.note_field(changed);
        }
        Ok(Value::Undefined)
    }),
    ("indeterminate", |ctx, _, args| Ok(world(ctx).core.borrow().fields.is_indeterminate(node(ctx, args, 0)).into())),
    ("setIndeterminate", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        core.fields.set_indeterminate(node, args.arg(1).to_boolean());
        core.note_field(node);
        Ok(Value::Undefined)
    }),
    ("selected", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let option = {
            let core = world.core.borrow();
            core.fields.selected(&core.document, node)
        };
        Ok(world.object_or_null(ctx, option))
    }),
    ("select", |ctx, _, args| {
        let (node, option) = (node(ctx, args, 0), as_node(ctx, args.arg(1)));
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        let core = &mut *core;
        for changed in core.fields.select(&core.document, node, option) {
            core.note_field(changed);
        }
        Ok(Value::Undefined)
    }),
    ("revealOption", |ctx, _, args| {
        let (select, option) = (node(ctx, args, 0), node(ctx, args, 1));
        world(ctx).core.borrow_mut().reveal_option(select, option);
        Ok(Value::Undefined)
    }),
    ("resetField", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        let core = &mut *core;
        core.fields.reset(&core.document, node);
        core.note_field(node);
        Ok(Value::Undefined)
    }),
    ("selection", |ctx, _, args| {
        let (from, to) = world(ctx).core.borrow().fields.selection(node(ctx, args, 0));
        Ok(numbers(ctx, [from as f64, to as f64]))
    }),
    ("setSelection", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let (from, to) = (args.arg(1).to_uint32(ctx)? as usize, args.arg(2).to_uint32(ctx)? as usize);
        world(ctx).core.borrow_mut().fields.entry(node).selection = Some((from.min(to), to));
        Ok(Value::Undefined)
    }),
    ("isTextField", |ctx, _, args| Ok(world(ctx).read(|d| fields::is_text(d, node(ctx, args, 0))).into())),
    ("radioGroup", |ctx, _, args| {
        let list = world(ctx).read(|d| fields::radio_group(d, node(ctx, args, 0)));
        Ok(nodes(ctx, &list))
    }),
    ("form", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let form = world.read(|d| d.form_owner(node));
        Ok(world.object_or_null(ctx, form))
    }),
    ("isKind", |ctx, _, args| {
        // Qué es un nodo, sin crear su nombre: "document", "element", "shadow"…
        let node = node(ctx, args, 0);
        let is_kind = world(ctx).read(|d| match d.kind(node) {
            Some(NodeKind::Document(_)) => "document",
            Some(NodeKind::Element(_)) => "element",
            Some(NodeKind::Text(_)) => "text",
            Some(NodeKind::ShadowRoot(_)) => "shadow",
            Some(NodeKind::Fragment(_)) => "fragment",
            _ => "other",
        });
        Ok(is_kind.into())
    }),
];
