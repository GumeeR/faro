//! `Document`, `DocumentFragment` y `ShadowRoot`.

use super::*;

pub(super) fn define_documents(ctx: &mut Context) {
    let node = parent_class(ctx, "Node");
    publish(
        ctx,
        "DocumentFragment",
        |class| parent_node(class.extends(&node)).method("getElementById", 1, by_id),
        Some(|ctx, _, _| {
            let node = world(ctx).write(Document::create_fragment);
            construct_node(ctx, node)
        }),
    );
    let fragment = parent_class(ctx, "DocumentFragment");
    publish(
        ctx,
        "ShadowRoot",
        |class| {
            class
                .extends(&fragment)
                .getter("host", |ctx, this, _| {
                    relative(ctx, this, |d, n| match d.kind(n) {
                        Some(NodeKind::ShadowRoot(shadow)) => Some(shadow.host),
                        _ => None,
                    })
                })
                .getter("mode", |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    let is_open =
                        world(ctx).read(|d| matches!(d.kind(node), Some(NodeKind::ShadowRoot(s)) if s.init.open));
                    Ok(Value::from(if is_open { "open" } else { "closed" }))
                })
                .accessor(
                    "innerHTML",
                    |ctx, this, _| {
                        let node = this_node(ctx, this)?;
                        Ok(Value::from(world(ctx).read(|d| faro_html::serialize(d, node))))
                    },
                    set_inner_html,
                )
        },
        None,
    );
    publish(
        ctx,
        "Document",
        |class| {
            parent_node(class.extends(&node))
                .getter("doctype", |ctx, this, _| {
                    relative(ctx, this, |d, n| d.children(n).find(|c| matches!(d.kind(*c), Some(NodeKind::Doctype(_)))))
                })
                .getter("documentElement", |ctx, this, _| relative(ctx, this, Document::document_element))
                .getter("head", |ctx, this, _| relative(ctx, this, Document::head))
                .getter("compatMode", |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    let is_quirky = world(ctx).read(|d| d.document_info(node).quirks == faro_dom::QuirksMode::Quirks);
                    Ok(Value::from(if is_quirky { "BackCompat" } else { "CSS1Compat" }))
                })
                .getter("contentType", |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    let is_html = world(ctx).read(|d| d.document_info(node).kind == DocumentKind::Html);
                    Ok(Value::from(if is_html { "text/html" } else { "application/xml" }))
                })
                .method("getElementById", 1, by_id)
                .method("getElementsByTagName", 1, by_tag)
                .method("getElementsByTagNameNS", 2, by_tag_ns)
                .method("getElementsByClassName", 1, by_class)
                .method("createElement", 1, |ctx, this, args| {
                    let document = this_node(ctx, this)?;
                    let what = "'createElement' on 'Document'";
                    require(ctx, args, 1, what)?;
                    let name = args.arg(0).to_std_string(ctx)?;
                    let world = world(ctx);
                    let name = world.read(|d| d.element_name(&name)).map_err(|e| throw(ctx, &e, what))?;
                    if name.local.as_str().contains('-') {
                        let made = world.hook(ctx, "createCustom", &[name.local.as_str().into()])?;
                        if made.is_object() {
                            return Ok(made);
                        }
                    }
                    let node = world.write(|d| d.create_element_in(document, name, Vec::new()));
                    Ok(world.object(ctx, node).into())
                })
                .method("createElementNS", 2, |ctx, this, args| {
                    let document = this_node(ctx, this)?;
                    let space = if args.arg(0).is_nullish() { None } else { Some(args.arg(0).to_std_string(ctx)?) };
                    let name = args.arg(1).to_std_string(ctx)?;
                    let name = QualName::for_element(space.as_deref().unwrap_or(""), &name)
                        .map_err(|e| throw(ctx, &e, "'createElementNS' on 'Document'"))?;
                    let world = world(ctx);
                    let node = world.write(|d| d.create_element_in(document, name, Vec::new()));
                    Ok(world.object(ctx, node).into())
                })
                .method("createAttribute", 1, crate::js::attr::create)
                .method("createTextNode", 1, |ctx, this, args| {
                    this_node(ctx, this)?;
                    let text = args.arg(0).to_std_string(ctx)?;
                    let world = world(ctx);
                    let node = world.write(|d| d.create_text(text));
                    Ok(world.object(ctx, node).into())
                })
                .method("createComment", 1, |ctx, this, args| {
                    this_node(ctx, this)?;
                    let text = args.arg(0).to_std_string(ctx)?;
                    let world = world(ctx);
                    let node = world.write(|d| d.create_comment(text));
                    Ok(world.object(ctx, node).into())
                })
                .method("createDocumentFragment", 0, |ctx, this, _| {
                    let document = this_node(ctx, this)?;
                    let world = world(ctx);
                    let node = world.write(|d| d.create_fragment_in(document));
                    Ok(world.object(ctx, node).into())
                })
                .method("importNode", 1, |ctx, this, args| {
                    let document = this_node(ctx, this)?;
                    let what = "'importNode' on 'Document'";
                    let foreign = args.arg(0).as_object().cloned();
                    if let Some(copy) = foreign.and_then(|object| import(ctx, &object, args.arg(1).to_boolean())) {
                        let copy = copy.map_err(|e| throw(ctx, &e, what))?;
                        return Ok(world(ctx).object(ctx, copy).into());
                    }
                    let node = node_arg(ctx, args, 0, what)?;
                    let world = world(ctx);
                    let copy = world.write(|d| {
                        let copy = d.clone_node(node, args.arg(1).to_boolean())?;
                        d.adopt(document, copy)?;
                        Ok(copy)
                    });
                    let copy = copy.map_err(|e: DomError| throw(ctx, &e, what))?;
                    settle(ctx);
                    upgrade_new(ctx, &[copy]);
                    Ok(world.object(ctx, copy).into())
                })
                .method("adoptNode", 1, |ctx, this, args| {
                    let document = this_node(ctx, this)?;
                    let what = "'adoptNode' on 'Document'";
                    let node = newcomer_arg(ctx, args, 0, what)?;
                    change(ctx, what, |d| d.adopt(document, node))?;
                    Ok(args.arg(0).clone())
                })
        },
        None,
    );
    let document = parent_class(ctx, "Document");
    publish(ctx, "HTMLDocument", |class| class.extends(&document), None);
    publish(ctx, "XMLDocument", |class| class.extends(&document), None);
}
