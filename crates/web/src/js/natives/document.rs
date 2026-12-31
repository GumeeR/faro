//! El documento: crear, recorrer, analizar y escribir.

use super::*;

pub(super) const DOCUMENT: &[(&str, NativeFn)] = &[
    ("documentNode", |ctx, _, _| {
        let world = world(ctx);
        Ok(world.object(ctx, world.root()).into())
    }),
    ("body", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let body = world.read(|d| d.body(node));
        Ok(world.object_or_null(ctx, body))
    }),
    ("readyState", |ctx, _, _| Ok(script::state_name(world(ctx).loader.borrow().state).into())),
    ("currentScript", |ctx, _, _| {
        let world = world(ctx);
        let current = world.loader.borrow().current_script();
        Ok(world.object_or_null(ctx, current))
    }),
    ("orderScript", |ctx, _, args| {
        // `script.async = false` en uno que ha creado un guion.
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let mut ordered = world.ordered_scripts.borrow_mut();
        if args.arg(1).to_boolean() {
            ordered.insert(node)
        } else {
            ordered.remove(&node)
        };
        Ok(Value::Undefined)
    }),
    ("isOrdered", |ctx, _, args| Ok(world(ctx).is_ordered_script(node(ctx, args, 0)).into())),
    ("write", |ctx, _, args| {
        let html = text(ctx, args, 0)?;
        script::write(ctx, &html)?;
        Ok(Value::Undefined)
    }),
    ("openDocument", |ctx, _, _| {
        script::open(ctx);
        Ok(Value::Undefined)
    }),
    ("closeDocument", |ctx, _, _| {
        script::close(ctx);
        Ok(Value::Undefined)
    }),
    ("createDocument", |ctx, _, args| {
        let kind = if args.arg(0).to_boolean() { DocumentKind::Html } else { DocumentKind::Xml };
        let world = world(ctx);
        let node = world.write(|d| d.create_document(kind));
        Ok(world.object(ctx, node).into())
    }),
    ("createDoctype", |ctx, _, args| {
        let doctype =
            Doctype { name: text(ctx, args, 0)?, public_id: text(ctx, args, 1)?, system_id: text(ctx, args, 2)? };
        let world = world(ctx);
        let node = world.write(|d| d.create_doctype(doctype));
        Ok(world.object(ctx, node).into())
    }),
    ("parseHtml", |ctx, _, args| {
        let html = text(ctx, args, 0)?;
        let world = world(ctx);
        let node = world.write(|d| {
            let root = d.create_document(DocumentKind::Html);
            let mut parser = faro_html::Parser::new(root, faro_html::Options::default());
            parser.feed(html);
            parser.close();
            while parser.step(d) != faro_html::Step::Finished {}
            root
        });
        Ok(world.object(ctx, node).into())
    }),
    ("parseXml", |ctx, _, args| {
        // El documento, o el texto del error.
        let xml = text(ctx, args, 0)?;
        let world = world(ctx);
        match faro_html::parse_xml(&xml) {
            Ok(parsed) => {
                let node = world.write(|d| {
                    let root = d.create_document(DocumentKind::Xml);
                    for child in parsed.children(parsed.root()) {
                        if let Ok(copy) = d.import_node(&parsed, child, true) {
                            let _ = d.append_child(root, copy);
                        }
                    }
                    root
                });
                Ok(world.object(ctx, node).into())
            }
            Err(error) => Ok(error.to_string().into()),
        }
    }),
    ("serializeXml", |ctx, _, args| {
        let node = node(ctx, args, 0);
        Ok(world(ctx).read(|d| faro_html::serialize_xml(d, node)).into())
    }),
    ("templateContent", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let content = world.read(|d| d.element(node).and_then(|e| e.template_contents()));
        Ok(world.object_or_null(ctx, content))
    }),
    ("assigned", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let list = world(ctx).read(|d| d.assigned_nodes(node));
        Ok(nodes(ctx, &list))
    }),
    ("changedSlots", |ctx, _, _| {
        // Las ranuras que enseñan otra cosa que la última vez que se preguntó.
        let world = world(ctx);
        let roots = world.slots_due.take();
        let mut known = world.slots.borrow_mut();
        let changed = world.read(|d| {
            // Primero las que pierden algo: es de donde ha salido lo que ganan las otras.
            let (mut changed, mut gained) = (Vec::new(), Vec::new());
            for root in roots.into_iter().filter(|root| d.is_alive(*root)) {
                for slot in d.descendants(root).filter(|n| d.is_html(*n, &names::SLOT)) {
                    let now = d.assigned_nodes(slot);
                    if known.get(&slot).map_or(!now.is_empty(), |old| *old != now) {
                        let before = known.get(&slot).map_or(0, Vec::len);
                        if now.len() < before {
                            changed.push(slot)
                        } else {
                            gained.push(slot)
                        }
                        known.insert(slot, now);
                    }
                }
            }
            known.retain(|slot, _| d.is_alive(*slot));
            changed.append(&mut gained);
            changed
        });
        drop(known);
        Ok(nodes(ctx, &changed))
    }),
    ("assignSlot", |ctx, _, args| {
        let slot = node(ctx, args, 0);
        let list: Vec<NodeId> = ctx.list_from_iterable(args.arg(1))?.iter().filter_map(|v| as_node(ctx, v)).collect();
        world(ctx).write(|d| d.assign_slot(slot, &list));
        settle(ctx);
        Ok(Value::Undefined)
    }),
    ("shadowRoot", |ctx, _, args| {
        // También la de un árbol cerrado.
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let root = world.read(|d| d.shadow_root(node));
        Ok(world.object_or_null(ctx, root))
    }),
    ("named", |ctx, _, args| {
        // El elemento al que se llega como `window.nombre`.
        let name = text(ctx, args, 0)?;
        let world = world(ctx);
        let found = world.read(|d| {
            let tags = [&names::EMBED, &names::FORM, &names::IMG, &names::OBJECT];
            let has_name = |n: &NodeId| {
                tags.iter().any(|tag| d.is_html(*n, tag)) && d.attr(*n, &names::NAME) == Some(name.as_str())
            };
            d.element_by_id(&name).or_else(|| d.descendants(d.root()).find(has_name))
        });
        Ok(world.object_or_null(ctx, found))
    }),
    ("canvas2d", |ctx, _, args| Ok(crate::js::canvas::open(ctx, node(ctx, args, 0)))),
    ("canvasPng", |ctx, _, args| {
        // Lo dibujado en un lienzo, como un archivo PNG.
        let sheet = world(ctx).core.borrow_mut().canvas(node(ctx, args, 0));
        let sheet = sheet.borrow();
        if sheet.width == 0 || sheet.height == 0 || sheet.surface().width() == 0 {
            return Ok(Value::Null);
        }
        Ok(JsString::from_latin1(&faro_image::png::encode(&sheet.surface().to_image())).into())
    }),
    ("canvasRead", |ctx, _, args| {
        // (lienzo, x, y, ancho, alto): los píxeles como los da `getImageData`
        let mut n = [0; 4];
        for (i, n) in n.iter_mut().enumerate() {
            *n = args.arg(i + 1).to_int32(ctx)?;
        }
        let sheet = world(ctx).core.borrow_mut().canvas(node(ctx, args, 0));
        let image = sheet.borrow().surface().read(Rect::new(n[0], n[1], n[2], n[3]));
        match image {
            Some(image) => Ok(ctx.new_uint8_clamped_array(image.data().to_vec()).into()),
            None => Err(ctx.range_error("Out of memory at ImageData creation")),
        }
    }),
    ("canvasWrite", |ctx, _, args| {
        // (lienzo, píxeles, ancho y alto de la imagen, dónde va, y qué parte: x, y, ancho y alto)
        let mut n = [0; 8];
        for (i, n) in n.iter_mut().enumerate() {
            *n = args.arg(i + 2).to_int32(ctx)?;
        }
        let [width, height, x, y, left, top, wide, high] = n;
        let mut image = Image::new(width.max(0) as u32, height.max(0) as u32);
        let Some(view) = args.arg(1).as_object().and_then(faro_js::Object::byte_view) else {
            return Ok(Value::Undefined);
        };
        if view.bytes().len() != image.data().len() {
            return Err(exception(ctx, "InvalidStateError", "The source data has been detached."));
        }
        image.data_mut().copy_from_slice(&view.bytes());
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        let sheet = core.canvas(node(ctx, args, 0));
        sheet.borrow_mut().surface_mut().write(&image, Point::new(x, y), Some(Rect::new(left, top, wide, high)));
        core.canvas_changed(node(ctx, args, 0));
        Ok(Value::Undefined)
    }),
    ("tokens", |ctx, _, args| {
        let name = text(ctx, args, 1)?;
        crate::js::tokens::tokens(ctx, args.arg(0), Name::from(name.as_str()))
    }),
    ("collection", |ctx, _, args| {
        // Colecciones que solo se diferencian en la condición.
        let top = node(ctx, args, 0);
        let kind = text(ctx, args, 1)?;
        let condition: fn(&faro_dom::Document, NodeId, NodeId) -> bool = match kind.as_str() {
            "images" => |d, _, n| d.is_html(n, &names::IMG),
            "forms" => |d, _, n| d.is_html(n, &names::FORM),
            "links" => {
                |d, _, n| (d.is_html(n, &names::A) || d.is_html(n, &names::AREA)) && d.attr(n, &names::HREF).is_some()
            }
            "scripts" => |d, _, n| d.is_html(n, &names::SCRIPT),
            "options" => |d, _, n| d.is_html(n, &names::OPTION),
            "rows" => |d, table, n| {
                let is_part = |p: NodeId| {
                    d.is_html(p, &names::THEAD) || d.is_html(p, &names::TBODY) || d.is_html(p, &names::TFOOT)
                };
                let parent = d.parent(n);
                d.is_html(n, &names::TR)
                    && (parent == Some(table) || parent.is_some_and(|p| is_part(p) && d.parent(p) == Some(table)))
            },
            "cells" => |d, row, n| d.parent(n) == Some(row) && (d.is_html(n, &names::TD) || d.is_html(n, &names::TH)),
            "bodies" => |d, table, n| d.parent(n) == Some(table) && d.is_html(n, &names::TBODY),
            "fields" => |d, _, n| {
                [&names::BUTTON, &names::FIELDSET, &names::INPUT, &names::OUTPUT, &names::SELECT, &names::TEXTAREA]
                    .iter()
                    .any(|name| d.is_html(n, name))
            },
            _ => |_, _, _| false,
        };
        Ok(collection(ctx, Source::Matching(top, condition)))
    }),
    ("formControls", |ctx, _, args| {
        let form = node(ctx, args, 0);
        let list = world(ctx).read(|d| form_controls(d, form));
        Ok(nodes(ctx, &list))
    }),
    ("watchFrames", |ctx, _, args| {
        world(ctx).watches_frames.set(args.arg(0).to_boolean());
        Ok(Value::Undefined)
    }),
    ("hasCustoms", |ctx, _, _| {
        world(ctx).has_customs.set(true);
        Ok(Value::Undefined)
    }),
    ("setState", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let name = text(ctx, args, 1)?;
        if let Some(state) = ElementState::from_name(&name) {
            world(ctx).core.borrow_mut().set_state(node, state, args.arg(2).to_boolean());
        }
        Ok(Value::Undefined)
    }),
    ("setTopLayer", |ctx, _, args| {
        let list: Vec<NodeId> = ctx.list_from_iterable(args.arg(0))?.iter().filter_map(|v| as_node(ctx, v)).collect();
        world(ctx).core.borrow_mut().set_top_layer(list);
        Ok(Value::Undefined)
    }),
    ("focused", |ctx, _, _| {
        let world = world(ctx);
        let focused = world.focused.get();
        Ok(world.object_or_null(ctx, focused))
    }),
    ("setFocused", |ctx, _, args| {
        // (elemento o null, se llegó con el teclado)
        let new = as_node(ctx, args.arg(0));
        world(ctx).set_focused(new, args.arg(1).to_boolean());
        Ok(Value::Undefined)
    }),
    ("image", |ctx, _, args| {
        // [dirección elegida, ancho, alto, ha terminado, ha fallado]
        let node = node(ctx, args, 0);
        let (url, natural, is_done, is_broken) = world(ctx).core.borrow_mut().image_state(node);
        let list = vec![
            url.unwrap_or_default().into(),
            f64::from(natural.width.unwrap_or(0.0)).into(),
            f64::from(natural.height.unwrap_or(0.0)).into(),
            is_done.into(),
            is_broken.into(),
        ];
        Ok(ctx.new_array(list).into())
    }),
    ("keep", |ctx, _, args| {
        // Un objeto que no hace nada salvo mantener vivos a otros.
        let proto = ctx.new_object();
        Ok(ctx.new_object_with(&proto, Holder(args.to_vec())).into())
    }),
];
