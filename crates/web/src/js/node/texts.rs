//! Los nodos de texto, los comentarios y el tipo de documento.

use super::*;

pub(super) fn define_texts(ctx: &mut Context) {
    let node = parent_class(ctx, "Node");
    publish(
        ctx,
        "CharacterData",
        |class| {
            child_node(class.extends(&node))
                .accessor("data", node_value, set_node_value)
                .getter("length", |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    Ok(Value::from(world(ctx).read(|d| d.data_length(node)) as f64))
                })
                .getter("previousElementSibling", |ctx, this, _| {
                    relative(ctx, this, Document::previous_element_sibling)
                })
                .getter("nextElementSibling", |ctx, this, _| relative(ctx, this, Document::next_element_sibling))
                .method("substringData", 2, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let (from, count) = (args.arg(0).to_uint32(ctx)?, args.arg(1).to_uint32(ctx)?);
                    let text = world(ctx).read(|d| d.substring_data(node, from as usize, count as usize));
                    text.map(Value::from).map_err(|e| throw(ctx, &e, "'substringData' on 'CharacterData'"))
                })
                .method("appendData", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let text = args.arg(0).to_std_string(ctx)?;
                    world(ctx).write(|d| d.append_data(node, &text));
                    settle(ctx);
                    Ok(Value::Undefined)
                })
                .method("insertData", 2, |ctx, this, args| {
                    let from = args.arg(0).to_uint32(ctx)?;
                    let text = args.arg(1).to_std_string(ctx)?;
                    replace_data(ctx, this, from, 0, &text, "'insertData' on 'CharacterData'")
                })
                .method("deleteData", 2, |ctx, this, args| {
                    let (from, count) = (args.arg(0).to_uint32(ctx)?, args.arg(1).to_uint32(ctx)?);
                    replace_data(ctx, this, from, count, "", "'deleteData' on 'CharacterData'")
                })
                .method("replaceData", 3, |ctx, this, args| {
                    let (from, count) = (args.arg(0).to_uint32(ctx)?, args.arg(1).to_uint32(ctx)?);
                    let text = args.arg(2).to_std_string(ctx)?;
                    replace_data(ctx, this, from, count, &text, "'replaceData' on 'CharacterData'")
                })
        },
        None,
    );
    let data = parent_class(ctx, "CharacterData");
    publish(
        ctx,
        "Text",
        |class| {
            class
                .extends(&data)
                .getter("wholeText", |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    Ok(Value::from(world(ctx).read(|d| {
                        let is_text = |n: &NodeId| d.text(*n).is_some();
                        let first =
                            std::iter::successors(Some(node), |n| d.previous_sibling(*n)).take_while(is_text).last();
                        let all = std::iter::successors(first, |n| d.next_sibling(*n)).take_while(is_text);
                        all.filter_map(|n| d.text(n)).collect::<String>()
                    })))
                })
                .method("splitText", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let at = args.arg(0).to_uint32(ctx)?;
                    let world = world(ctx);
                    let new = world.write(|d| d.split_text(node, at as usize));
                    let new = new.map_err(|e| throw(ctx, &e, "'splitText' on 'Text'"))?;
                    settle(ctx);
                    let half = world.object(ctx, new).into();
                    follow(ctx, "textSplit", node, &[at.into(), half]);
                    Ok(world.object(ctx, new).into())
                })
        },
        Some(|ctx, _, args| {
            let text = if args.arg(0).is_undefined() { String::new() } else { args.arg(0).to_std_string(ctx)? };
            let node = world(ctx).write(|d| d.create_text(text));
            construct_node(ctx, node)
        }),
    );
    publish(
        ctx,
        "Comment",
        |class| class.extends(&data),
        Some(|ctx, _, args| {
            let text = if args.arg(0).is_undefined() { String::new() } else { args.arg(0).to_std_string(ctx)? };
            let node = world(ctx).write(|d| d.create_comment(text));
            construct_node(ctx, node)
        }),
    );
    publish(
        ctx,
        "ProcessingInstruction",
        |class| {
            class.extends(&data).getter("target", |ctx, this, _| {
                let node = this_node(ctx, this)?;
                Ok(Value::from(world(ctx).read(|d| d.node_name(node))))
            })
        },
        None,
    );
    publish(
        ctx,
        "DocumentType",
        |class| {
            child_node(class.extends(&node))
                .getter("name", |ctx, this, _| doctype(ctx, this, |d| d.name.clone()))
                .getter("publicId", |ctx, this, _| doctype(ctx, this, |d| d.public_id.clone()))
                .getter("systemId", |ctx, this, _| doctype(ctx, this, |d| d.system_id.clone()))
        },
        None,
    );
}

pub(super) fn doctype(ctx: &mut Context, this: &Value, get: fn(&faro_dom::Doctype) -> String) -> JsResult {
    let node = this_node(ctx, this)?;
    Ok(Value::from(world(ctx).read(|d| match d.kind(node) {
        Some(NodeKind::Doctype(doctype)) => get(doctype),
        _ => String::new(),
    })))
}

pub(super) fn replace_data(ctx: &mut Context, this: &Value, from: u32, count: u32, text: &str, what: &str) -> JsResult {
    let node = this_node(ctx, this)?;
    let result = world(ctx).write(|d| d.replace_data(node, from as usize, count as usize, text));
    result.map_err(|error| throw(ctx, &error, what))?;
    data_replaced(ctx, node, from, count, text);
    settle(ctx);
    Ok(Value::Undefined)
}

/// Los rangos que señalaban a dentro de un texto se recolocan según el trozo que ha cambiado.
pub(super) fn data_replaced(ctx: &mut Context, node: NodeId, from: u32, count: u32, text: &str) {
    let length = text.encode_utf16().count() as f64;
    follow(ctx, "dataReplaced", node, &[from.into(), count.into(), length.into()]);
}
