//! El documento: crear, recorrer, analizar y escribir.

use super::*;
use crate::js::canvas::{link, matrix, measure, open, pixels, sheet_of, show, written};

/// El `<canvas>` del primer argumento.
fn canvas(ctx: &mut Context, args: &[Value]) -> JsResult<NodeId> {
    let node = as_node(ctx, args.arg(0)).filter(|node| world(ctx).read(|d| d.is_html(*node, &names::CANVAS)));
    node.ok_or_else(|| ctx.type_error("Illegal invocation"))
}

pub(super) const DOCUMENT: &[(&str, NativeFn)] = &[
    ("followTree", |ctx, _, args| {
        // Hay o deja de haber rangos o recorridos a los que contar lo que cambia.
        world(ctx).core.borrow_mut().is_followed = args.arg(0).to_boolean();
        Ok(Value::Undefined)
    }),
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
    ("isAsync", |ctx, _, args| {
        let script = node(ctx, args, 0);
        Ok(world(ctx)
            .read(|d| d.element(script).is_some_and(|e| e.force_async() || e.attr(&names::ASYNC).is_some()))
            .into())
    }),
    ("unforceAsync", |ctx, _, args| {
        // Se ha tocado `script.async`: desde ahora manda el atributo.
        let script = node(ctx, args, 0);
        world(ctx).write(|d| d.set_force_async(script, false));
        Ok(Value::Undefined)
    }),
    ("renewScripts", |ctx, _, args| {
        // Los de `createContextualFragment` se ejecutan al ponerlos, no como los de `innerHTML`.
        let root = node(ctx, args, 0);
        let world = world(ctx);
        let scripts = world.read(|d| d.descendants(root).filter(|n| script::is_script(d, *n)).collect::<Vec<_>>());
        for node in scripts {
            world.write(|d| d.set_already_started(node, false));
        }
        Ok(Value::Undefined)
    }),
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
    // Lo mismo en uno sin ventana.
    ("openApart", |ctx, _, args| {
        script::open_apart(ctx, node(ctx, args, 0));
        Ok(Value::Undefined)
    }),
    ("writeApart", |ctx, _, args| {
        let html = text(ctx, args, 1)?;
        script::write_apart(ctx, node(ctx, args, 0), &html);
        Ok(Value::Undefined)
    }),
    ("closeApart", |ctx, _, args| {
        script::close_apart(ctx, node(ctx, args, 0));
        Ok(Value::Undefined)
    }),
    ("isOpenApart", |ctx, _, args| {
        let document = node(ctx, args, 0);
        Ok(script::is_open_apart(&world(ctx), document).into())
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
            let declarative_shadow_roots = args.arg(1).to_boolean();
            let options = faro_html::Options { declarative_shadow_roots, ..faro_html::Options::default() };
            let mut parser = faro_html::Parser::new(root, options);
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
        let list: Vec<NodeId> = items(ctx, args.arg(1))?.iter().filter_map(|v| as_node(ctx, v)).collect();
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
    ("windowNames", |ctx, _, args| {
        // `windowNames(prototipo)`: el objeto en el que se ven los nombres desde la ventana.
        let proto = args.arg(0).to_object(ctx)?;
        Ok(window_names(ctx, &proto)?.into())
    }),
    ("documentOf", |ctx, _, args| document_of(ctx, args.arg(0))),
    ("needCanvas", |ctx, _, args| canvas(ctx, args).map(|_| Value::Undefined)),
    ("canvas2d", |ctx, _, args| {
        // (lienzo, de quién es el contexto)
        let node = canvas(ctx, args)?;
        let owner = args.arg(1).to_object(ctx)?;
        Ok(open(ctx, node, owner))
    }),
    ("canvasPng", |ctx, _, args| {
        // Lo dibujado en un lienzo, como un archivo PNG.
        let node = canvas(ctx, args)?;
        let sheet = world(ctx).core.borrow_mut().canvas(node);
        let sheet = sheet.borrow();
        if sheet.width == 0 || sheet.height == 0 || sheet.surface().width() == 0 {
            return Ok(Value::Null);
        }
        Ok(JsString::from_latin1(&faro_image::png::encode(&sheet.surface().to_image())).into())
    }),
    ("canvasRead", |ctx, _, args| {
        // (contexto, x, y, ancho, alto): un `ImageData`
        let mut n = [0; 4];
        for (i, n) in n.iter_mut().enumerate() {
            *n = args.arg(i + 1).to_int32(ctx)?;
        }
        let image = sheet_of(ctx, args.arg(0))?.borrow().surface().read(Rect::new(n[0], n[1], n[2], n[3]));
        match image {
            Some(image) => {
                let pixels = ctx.new_uint8_clamped_array(image.data().to_vec()).into();
                world(ctx).hook(ctx, "imageData", &[pixels, n[2].into(), n[3].into()])
            }
            None => Err(ctx.range_error("Out of memory at ImageData creation")),
        }
    }),
    ("canvasWrite", |ctx, _, args| {
        // (contexto, píxeles, ancho y alto de la imagen, dónde va, y qué parte: x, y, ancho y alto)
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
        let sheet = sheet_of(ctx, args.arg(0))?;
        sheet.borrow_mut().surface_mut().write(&image, Point::new(x, y), Some(Rect::new(left, top, wide, high)));
        written(ctx, args.arg(0)).map(|()| Value::Undefined)
    }),
    ("measureText", |ctx, _, args| measure(ctx, args)),
    ("contextMatrix", |ctx, _, args| matrix(ctx, args.arg(0))),
    ("linkContext", |ctx, _, args| link(ctx, args.arg(0)).map(|()| Value::Undefined)),
    ("contextPixels", |ctx, _, args| pixels(ctx, args.arg(0))),
    ("showPixels", |ctx, _, args| {
        // (contexto, ancho, alto, píxeles)
        let (width, height) = (args.arg(1).to_uint32(ctx)?, args.arg(2).to_uint32(ctx)?);
        let data = bytes_arg(ctx, args, 3)?;
        let mut image = Image::new(width, height);
        if data.len() == image.data().len() {
            image.data_mut().copy_from_slice(&data);
            show(ctx, args.arg(0), &image)?;
        }
        Ok(Value::Undefined)
    }),
    ("tokens", |ctx, _, args| {
        let name = text(ctx, args, 1)?;
        let supported = if args.arg(2).is_undefined() { None } else { Some(text(ctx, args, 2)?) };
        crate::js::tokens::tokens(ctx, args.arg(0), Name::from(name.as_str()), supported)
    }),
    ("fixedList", |ctx, _, args| {
        // Una `NodeList` que no cambia, con los nodos que se dan.
        let mut nodes = Vec::new();
        for item in crate::js::items(ctx, args.arg(0))? {
            nodes.extend(crate::js::as_node(ctx, &item));
        }
        Ok(crate::js::list::fixed_list(ctx, nodes))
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
        Ok(collection(ctx, top, Source::Matching(condition)))
    }),
    ("optionList", |ctx, _, args| {
        let top = node(ctx, args, 0);
        Ok(crate::js::list::options(ctx, top, Source::Matching(|d, _, n| d.is_html(n, &names::OPTION))))
    }),
    ("formControls", |ctx, _, args| {
        let form = node(ctx, args, 0);
        let list = world(ctx).read(|d| form_controls(d, form));
        Ok(nodes(ctx, &list))
    }),
    ("formLength", |ctx, _, args| {
        let count = args.arg(0).as_object().and_then(control_count);
        count.map(Value::from).ok_or_else(|| ctx.type_error("Illegal invocation"))
    }),
    ("formField", |ctx, _, args| {
        // `formField(formulario, nombre)`: el campo que se llama así, una lista si hay varios, o `null`.
        let (form, name) = (args.arg(0).to_object(ctx)?, text(ctx, args, 1)?);
        control_called(ctx, &form, &name)
    }),
    ("watchFrames", |ctx, _, args| {
        let world = world(ctx);
        world.watches_frames.set(args.arg(0).to_boolean());
        world.seen_moves.set(None);
        world.seen_layouts.set(None);
        Ok(Value::Undefined)
    }),
    ("watchOthers", |ctx, _, _| {
        world(ctx).watches_others.set(true);
        Ok(Value::Undefined)
    }),
    ("hasCustoms", |ctx, _, _| {
        world(ctx).has_customs.set(true);
        Ok(Value::Undefined)
    }),
    ("customs", |ctx, _, args| {
        // (desde dónde, cómo se llama, lo que dice su atributo `is`). Sin nombre, todos los que puede definir la página.
        let top = node(ctx, args, 0);
        let mut name = |at| if args.arg(at).is_nullish() { Ok(None) } else { text(ctx, args, at).map(Some) };
        let (tag, is) = (name(1)?, name(2)?);
        let found = world(ctx).read(|d| customs(d, top, tag.as_deref(), is.as_deref()));
        Ok(nodes(ctx, &found))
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
        let list: Vec<NodeId> = items(ctx, args.arg(0))?.iter().filter_map(|v| as_node(ctx, v)).collect();
        world(ctx).core.borrow_mut().set_top_layer(list);
        Ok(Value::Undefined)
    }),
    ("setOpener", |ctx, _, args| {
        // (un `popover`, lo que lo ha abierto o null)
        let (popover, opener) = (node(ctx, args, 0), as_node(ctx, args.arg(1)));
        world(ctx).core.borrow_mut().set_opener(popover, opener);
        Ok(Value::Undefined)
    }),
    ("focused", |ctx, _, _| {
        let world = world(ctx);
        let focused = world.focused.get();
        Ok(world.object_or_null(ctx, focused))
    }),
    ("setFocused", |ctx, _, args| {
        // (elemento o null, se llegó con el teclado, para quién va si aún no lo tiene)
        let (new, next) = (as_node(ctx, args.arg(0)), as_node(ctx, args.arg(2)));
        world(ctx).set_focused(new, args.arg(1).to_boolean(), next);
        Ok(Value::Undefined)
    }),
    ("missFocus", |ctx, _, args| {
        world(ctx).miss_focus(node(ctx, args, 0));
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
