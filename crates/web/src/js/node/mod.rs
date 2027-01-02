//! `Node` y lo que hereda de él: el árbol, los textos y los atributos (DOM §4).

mod documents;
mod texts;

use faro_css::SelectorList;
use faro_dom::{Attr, Document, DocumentKind, DomError, Element, Name, Namespace, NodeId, NodeKind, QualName, names};
use faro_html::{Options as HtmlOptions, Serializer};
use faro_js::{Args, ClassBuilder, Context, JsResult, JsString, NativeFn, Object, Value};

use super::adoption::{bring, import};
use super::list::{Source, collection, fixed_list, node_list};
use super::mutation::{follow, settle, upgrade_new};
use super::target::Target;
use super::world::{World, world};
use super::{as_node, as_text, exception, newcomer_arg, node_arg, require, text_or_null, this_node, throw};
use documents::*;
use texts::*;

/// Termina una clase cuyas instancias son nodos y la publica.
fn publish(
    ctx: &mut Context,
    name: &str,
    build: impl FnOnce(ClassBuilder<'_>) -> ClassBuilder<'_>,
    construct: Option<NativeFn>,
) {
    let builder = match construct {
        Some(construct) => ctx.class::<Target>(name, 0, construct),
        None => ctx.abstract_class::<Target>(name),
    };
    let builder = build(builder);
    let prototype = builder.prototype().clone();
    let constructor = builder.finish();
    world(ctx).register(name, prototype);
    let global = ctx.global();
    drop(ctx.define(&global).value(name, constructor));
}

fn parent_class(ctx: &mut Context, name: &str) -> Object {
    let global = ctx.global();
    match global.get(ctx, name) {
        Ok(Value::Object(class)) => class,
        _ => unreachable!("las clases se definen de la más general a la más concreta"),
    }
}

/// El objeto de un nodo recién creado por un constructor, con el prototipo de la subclase si la hay.
pub(super) fn construct_node(ctx: &mut Context, node: NodeId) -> JsResult {
    let target = world(ctx).target(ctx, node);
    let object = ctx.construct_instance(target)?;
    world(ctx).adopt_object(node, object.clone());
    Ok(object.into())
}

// ---------------------------------------------------------------------- Node

fn relative(ctx: &mut Context, this: &Value, find: impl FnOnce(&Document, NodeId) -> Option<NodeId>) -> JsResult {
    let node = this_node(ctx, this)?;
    let world = world(ctx);
    let found = world.read(|d| find(d, node));
    Ok(world.object_or_null(ctx, found))
}

fn change(ctx: &mut Context, what: &str, work: impl FnOnce(&mut Document) -> Result<(), DomError>) -> JsResult<()> {
    let result = world(ctx).write(work);
    result.map_err(|error| throw(ctx, &error, what))?;
    settle(ctx);
    Ok(())
}

/// `nodeName` y `tagName`.
fn node_name(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let world = world(ctx);
    Ok(world.read(|d| {
        let Some(element) = d.element(node).filter(|e| e.name().prefix.is_none()) else {
            return Value::from(d.node_name(node));
        };
        let owner = d.owner_document(node).unwrap_or(d.root());
        let is_upper = *element.namespace() == Namespace::Html && d.document_info(owner).kind == DocumentKind::Html;
        let name = element.local_name().as_str();
        if is_upper { world.words.upper(name) } else { world.words.get(name) }.into()
    }))
}

/// El espacio de nombres de un elemento, o `null`.
fn namespace_url(world: &World, element: &Element) -> Value {
    element.namespace().url().map_or(Value::Null, |url| world.words.get(url).into())
}

/// A qué espacio de nombres se refiere un prefijo desde un nodo (DOM §4.4, «locate a namespace»).
fn lookup_namespace(ctx: &mut Context, this: &Value, prefix: Option<&str>) -> JsResult {
    let node = this_node(ctx, this)?;
    let world = world(ctx);
    Ok(world.read(|d| {
        let from = match d.kind(node) {
            Some(NodeKind::Element(_)) => Some(node),
            Some(NodeKind::Document(_)) => d.first_element_child(node),
            _ => d.parent_element(node),
        };
        // Estos dos no los declara nadie.
        match prefix.filter(|_| from.is_some()) {
            Some("xml") => return Value::from(Namespace::Xml.url().unwrap_or_default()),
            Some("xmlns") => return Value::from(Namespace::Xmlns.url().unwrap_or_default()),
            _ => {}
        }
        let mut around = std::iter::successors(from, |at| d.parent_element(*at));
        let is_default = |attr: &&Attr| attr.prefix().is_none() && attr.local_name().as_str() == "xmlns";
        let found = around.find_map(|at| {
            let element = d.element(at)?;
            if element.name().prefix.as_ref().map(Name::as_str) == prefix && *element.namespace() != Namespace::None {
                return Some(namespace_url(&world, element));
            }
            let declared = match prefix {
                Some(prefix) => element.attr_ns(&Namespace::Xmlns, prefix),
                None => element.attrs().iter().find(is_default).map(Attr::value),
            };
            declared.map(|url| if url.is_empty() { Value::Null } else { Value::from(url) })
        });
        found.unwrap_or(Value::Null)
    }))
}

/// Un argumento que es un texto o nada: el vacío tampoco es nada.
fn optional_text(ctx: &mut Context, value: &Value) -> JsResult<Option<String>> {
    Ok(if value.is_nullish() { None } else { Some(value.to_std_string(ctx)?).filter(|text| !text.is_empty()) })
}

/// Un argumento que tiene que ser un hijo de este nodo. Uno de otro documento es un nodo, pero no puede serlo.
fn child_arg(ctx: &mut Context, args: &[Value], index: usize, what: &str, role: &str) -> JsResult<NodeId> {
    let is_node = args.arg(index).as_object().and_then(|o| o.data::<Target>()).is_some_and(|t| t.node().is_some());
    if is_node && as_node(ctx, args.arg(index)).is_none() {
        let message = format!("Failed to execute {what}: {role} is not a child of this node.");
        return Err(exception(ctx, "NotFoundError", &message));
    }
    node_arg(ctx, args, index, what)
}

fn append_child(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let what = "'appendChild' on 'Node'";
    let parent = this_node(ctx, this)?;
    let child = newcomer_arg(ctx, args, 0, what)?;
    change(ctx, what, |d| d.append_child(parent, child))?;
    Ok(args.arg(0).clone())
}

fn insert_before(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let what = "'insertBefore' on 'Node'";
    let parent = this_node(ctx, this)?;
    require(ctx, args, 2, what)?;
    let before = match args.arg(1) {
        reference if reference.is_nullish() => None,
        _ => Some(child_arg(ctx, args, 1, what, "The node before which the new node is to be inserted")?),
    };
    let child = newcomer_arg(ctx, args, 0, what)?;
    change(ctx, what, |d| d.insert_before(parent, child, before))?;
    Ok(args.arg(0).clone())
}

/// `moveBefore`: cambia de sitio sin desmontar. Los marcos no vuelven a cargar, las animaciones siguen y no se pierde el foco.
fn move_before(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let what = "'moveBefore' on 'Element'";
    let parent = this_node(ctx, this)?;
    require(ctx, args, 2, what)?;
    let before = match args.arg(1) {
        reference if reference.is_nullish() => None,
        _ => Some(child_arg(ctx, args, 1, what, "The node before which the new node is to be moved")?),
    };
    let is_node = args.arg(0).as_object().and_then(|o| o.data::<Target>()).is_some_and(|t| t.node().is_some());
    let node = match as_node(ctx, args.arg(0)) {
        Some(node) => Some(node),
        // Uno de otro documento es un nodo, pero no está en el mismo árbol.
        None if is_node => None,
        None => Some(node_arg(ctx, args, 0, what)?),
    };
    let world = world(ctx);
    let can_move = node.filter(|node| {
        world.read(|d| {
            let top = |mut n: NodeId| {
                while let Some(up) = d.parent(n).or_else(|| d.host(n)) {
                    n = up;
                }
                n
            };
            // Solo los elementos y lo que lleva texto.
            let is_movable = d.element(*node).is_some() || d.data(*node).is_some();
            is_movable && top(*node) == top(parent)
        })
    });
    let Some(node) = can_move else {
        let message =
            format!("Failed to execute {what}: State-preserving atomic move cannot be performed on the given nodes.");
        return Err(exception(ctx, "HierarchyRequestError", &message));
    };
    // Con los estilos al día, para saber cómo iba todo antes de moverlo.
    let mut inside: Vec<NodeId> = world.read(|d| d.inclusive_descendants(node).collect());
    let mut at = 0;
    while let Some(next) = inside.get(at).copied() {
        if let Some(root) = world.read(|d| d.shadow_root(next)) {
            let below: Vec<NodeId> = world.read(|d| d.inclusive_descendants(root).collect());
            inside.extend(below);
        }
        at += 1;
    }
    world.core.borrow_mut().current_animations().move_along(inside.into_iter());
    world.moving.set(true);
    let moved = change(ctx, what, |d| d.insert_before(parent, node, before));
    world.moving.set(false);
    moved.map(|()| Value::Undefined)
}

fn replace_child(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let what = "'replaceChild' on 'Node'";
    let parent = this_node(ctx, this)?;
    let old = child_arg(ctx, args, 1, what, "The node to be replaced")?;
    let new = newcomer_arg(ctx, args, 0, what)?;
    change(ctx, what, |d| d.replace_child(parent, new, old))?;
    Ok(args.arg(1).clone())
}

fn remove_child(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let what = "'removeChild' on 'Node'";
    let parent = this_node(ctx, this)?;
    let child = child_arg(ctx, args, 0, what, "The node to be removed")?;
    change(ctx, what, |d| d.remove_child(parent, child))?;
    Ok(args.arg(0).clone())
}

fn get_text(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    Ok(text_or_null(world(ctx).read(|d| d.text_content(node))))
}

fn set_text(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let text = if args.arg(0).is_nullish() { String::new() } else { args.arg(0).to_std_string(ctx)? };
    let world = world(ctx);
    let is_data = world.read(|d| d.data(node).is_some());
    world.write(|d| d.set_text_content(node, &text));
    if is_data {
        texts::data_replaced(ctx, node, 0, u32::MAX, &text);
    }
    settle(ctx);
    Ok(Value::Undefined)
}

fn node_value(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    Ok(text_or_null(world(ctx).read(|d| d.data(node).map(str::to_owned))))
}

fn set_node_value(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let text = if matches!(args.arg(0), Value::Null) { String::new() } else { args.arg(0).to_std_string(ctx)? };
    let world = world(ctx);
    if world.read(|d| d.data(node).is_some()) {
        world.write(|d| d.set_data(node, text.as_str()));
        texts::data_replaced(ctx, node, 0, u32::MAX, &text);
        settle(ctx);
    }
    Ok(Value::Undefined)
}

fn define_node(ctx: &mut Context) {
    let parent = parent_class(ctx, "EventTarget");
    publish(
        ctx,
        "Node",
        |class| {
            let class = class.extends(&parent);
            let constants = [
                ("ELEMENT_NODE", 1),
                ("ATTRIBUTE_NODE", 2),
                ("TEXT_NODE", 3),
                ("CDATA_SECTION_NODE", 4),
                ("ENTITY_REFERENCE_NODE", 5),
                ("ENTITY_NODE", 6),
                ("PROCESSING_INSTRUCTION_NODE", 7),
                ("COMMENT_NODE", 8),
                ("DOCUMENT_NODE", 9),
                ("DOCUMENT_TYPE_NODE", 10),
                ("DOCUMENT_FRAGMENT_NODE", 11),
                ("NOTATION_NODE", 12),
                ("DOCUMENT_POSITION_DISCONNECTED", 1),
                ("DOCUMENT_POSITION_PRECEDING", 2),
                ("DOCUMENT_POSITION_FOLLOWING", 4),
                ("DOCUMENT_POSITION_CONTAINS", 8),
                ("DOCUMENT_POSITION_CONTAINED_BY", 16),
                ("DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC", 32),
            ];
            let class = constants.into_iter().fold(class, |class, (name, value)| class.constant(name, value));
            class
                .getter("nodeType", |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    Ok(Value::from(world(ctx).read(|d| d.get(node).map_or(0, |n| u32::from(n.node_type())))))
                })
                .getter("nodeName", node_name)
                .getter("baseURI", |ctx, this, _| {
                    this_node(ctx, this)?;
                    Ok(Value::from(world(ctx).core.borrow().base().href()))
                })
                .getter("isConnected", |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    Ok(world(ctx).read(|d| d.is_connected(node)).into())
                })
                .getter("ownerDocument", |ctx, this, _| {
                    relative(ctx, this, |d, n| d.owner_document(n).filter(|owner| *owner != n))
                })
                .getter("parentNode", |ctx, this, _| relative(ctx, this, Document::parent))
                .getter("parentElement", |ctx, this, _| relative(ctx, this, Document::parent_element))
                .getter("firstChild", |ctx, this, _| relative(ctx, this, Document::first_child))
                .getter("lastChild", |ctx, this, _| relative(ctx, this, Document::last_child))
                .getter("previousSibling", |ctx, this, _| relative(ctx, this, Document::previous_sibling))
                .getter("nextSibling", |ctx, this, _| relative(ctx, this, Document::next_sibling))
                .getter("childNodes", |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    Ok(node_list(ctx, node, Source::Children))
                })
                .accessor("nodeValue", node_value, set_node_value)
                .accessor("textContent", get_text, set_text)
                .method("hasChildNodes", 0, |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    Ok(world(ctx).read(|d| d.first_child(node).is_some()).into())
                })
                .method("getRootNode", 0, |ctx, this, args| {
                    let is_composed = match args.arg(0).as_object() {
                        Some(options) => options.get(ctx, "composed")?.to_boolean(),
                        None => false,
                    };
                    relative(ctx, this, |d, n| {
                        Some(if is_composed { d.shadow_including_root(n) } else { d.tree_root(n) })
                    })
                })
                .method("normalize", 0, |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    follow(ctx, "normalizing", node, &[]);
                    world(ctx).write(|d| d.normalize(node));
                    settle(ctx);
                    Ok(Value::Undefined)
                })
                .method("cloneNode", 0, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let world = world(ctx);
                    let copy = world.write(|d| d.clone_node(node, args.arg(0).to_boolean()));
                    let copy = copy.map_err(|error| throw(ctx, &error, "'cloneNode' on 'Node'"))?;
                    upgrade_new(ctx, &[copy]);
                    Ok(world.object(ctx, copy).into())
                })
                .method("isEqualNode", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let other = as_node(ctx, args.arg(0));
                    Ok(other.is_some_and(|o| world(ctx).read(|d| d.is_equal_node(node, o))).into())
                })
                .method("isSameNode", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    Ok((as_node(ctx, args.arg(0)) == Some(node)).into())
                })
                .method("lookupNamespaceURI", 1, |ctx, this, args| {
                    require(ctx, args, 1, "'lookupNamespaceURI' on 'Node'")?;
                    let prefix = optional_text(ctx, args.arg(0))?;
                    lookup_namespace(ctx, this, prefix.as_deref())
                })
                .method("isDefaultNamespace", 1, |ctx, this, args| {
                    require(ctx, args, 1, "'isDefaultNamespace' on 'Node'")?;
                    let asked = optional_text(ctx, args.arg(0))?;
                    let found = lookup_namespace(ctx, this, None)?;
                    Ok((found.as_string().map(|url| url.to_std_string()) == asked).into())
                })
                .method("compareDocumentPosition", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let is_foreign = args.arg(0).as_object().is_some_and(|o| o.is::<Target>())
                        && as_node(ctx, args.arg(0)).is_none();
                    if is_foreign {
                        // Está en otro documento: sin conexión, y delante por poner un orden.
                        return Ok(35.into());
                    }
                    let other = node_arg(ctx, args, 0, "'compareDocumentPosition' on 'Node'")?;
                    Ok(Value::from(u32::from(world(ctx).read(|d| d.compare_position(node, other)).bits())))
                })
                .method("contains", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    Ok(as_node(ctx, args.arg(0)).is_some_and(|o| world(ctx).read(|d| d.contains(node, o))).into())
                })
                .method("insertBefore", 2, insert_before)
                .method("appendChild", 1, append_child)
                .method("replaceChild", 2, replace_child)
                .method("removeChild", 1, remove_child)
        },
        None,
    );
}

// ---------------------------------------------------------------------- ParentNode, ChildNode

/// Junta los argumentos de `append` y compañía en un solo nodo: los textos se convierten en nodos, y si hay varios van en un fragmento.
fn gather(ctx: &mut Context, args: &[Value]) -> JsResult<Option<NodeId>> {
    enum Part {
        Node(NodeId),
        Text(String),
    }
    let mut parts = Vec::with_capacity(args.len());
    for arg in args {
        parts.push(match arg.as_object().cloned().and_then(|object| bring(ctx, &object)) {
            Some(node) => Part::Node(node),
            None => Part::Text(arg.to_std_string(ctx)?),
        });
    }
    let result = world(ctx).write(|d| {
        let mut nodes = Vec::with_capacity(parts.len());
        for part in parts {
            nodes.push(match part {
                Part::Node(node) => node,
                Part::Text(text) => d.create_text(text),
            });
        }
        if let [] | [_] = nodes[..] {
            return Ok(nodes.first().copied());
        }
        let fragment = d.create_fragment();
        for node in nodes {
            d.append_child(fragment, node)?;
        }
        Ok(Some(fragment))
    });
    result.map_err(|error| throw(ctx, &error, "'append' on 'Element'"))
}

/// El primer hermano, hacia un lado, que no está entre los argumentos.
fn viable(
    ctx: &Context,
    document: &Document,
    node: NodeId,
    args: &[Value],
    step: fn(&Document, NodeId) -> Option<NodeId>,
) -> Option<NodeId> {
    let given: Vec<NodeId> = args.iter().filter_map(|v| as_node(ctx, v)).collect();
    let mut next = step(document, node);
    while let Some(id) = next.filter(|id| given.contains(id)) {
        next = step(document, id);
    }
    next
}

fn parent_node(class: ClassBuilder<'_>) -> ClassBuilder<'_> {
    class
        .getter("children", |ctx, this, _| {
            let node = this_node(ctx, this)?;
            Ok(collection(ctx, node, Source::Elements))
        })
        .getter("firstElementChild", |ctx, this, _| relative(ctx, this, Document::first_element_child))
        .getter("lastElementChild", |ctx, this, _| relative(ctx, this, Document::last_element_child))
        .getter("childElementCount", |ctx, this, _| {
            let node = this_node(ctx, this)?;
            Ok(Value::from(world(ctx).read(|d| d.element_children(node).count()) as f64))
        })
        .method("moveBefore", 2, move_before)
        .method("append", 0, |ctx, this, args| {
            let parent = this_node(ctx, this)?;
            if let Some(child) = gather(ctx, args)? {
                change(ctx, "'append' on 'Element'", |d| d.append_child(parent, child))?;
            }
            Ok(Value::Undefined)
        })
        .method("prepend", 0, |ctx, this, args| {
            let parent = this_node(ctx, this)?;
            if let Some(child) = gather(ctx, args)? {
                change(ctx, "'prepend' on 'Element'", |d| {
                    let first = d.first_child(parent);
                    d.insert_before(parent, child, first)
                })?;
            }
            Ok(Value::Undefined)
        })
        .method("replaceChildren", 0, |ctx, this, args| {
            let parent = this_node(ctx, this)?;
            let child = gather(ctx, args)?;
            change(ctx, "'replaceChildren' on 'Element'", |d| d.replace_children(parent, child))?;
            Ok(Value::Undefined)
        })
        .method("querySelector", 1, |ctx, this, args| {
            let node = this_node(ctx, this)?;
            let list = selectors(ctx, node, args, "querySelector")?;
            let world = world(ctx);
            let found = world.core.borrow().select(node, &list, true).first().copied();
            Ok(world.object_or_null(ctx, found))
        })
        .method("querySelectorAll", 1, |ctx, this, args| {
            let node = this_node(ctx, this)?;
            let list = selectors(ctx, node, args, "querySelectorAll")?;
            let found = world(ctx).core.borrow().select(node, &list, false);
            Ok(fixed_list(ctx, found))
        })
}

fn child_node(class: ClassBuilder<'_>) -> ClassBuilder<'_> {
    class
        .method("remove", 0, |ctx, this, _| {
            let node = this_node(ctx, this)?;
            world(ctx).write(|d| d.detach(node));
            settle(ctx);
            Ok(Value::Undefined)
        })
        .method("before", 0, |ctx, this, args| {
            let node = this_node(ctx, this)?;
            let world = world(ctx);
            let Some(parent) = world.read(|d| d.parent(node)) else { return Ok(Value::Undefined) };
            let previous = world.read(|d| viable(ctx, d, node, args, Document::previous_sibling));
            if let Some(new) = gather(ctx, args)? {
                change(ctx, "'before' on 'ChildNode'", |d| {
                    let before = previous.map_or(d.first_child(parent), |p| d.next_sibling(p));
                    d.insert_before(parent, new, before)
                })?;
            }
            Ok(Value::Undefined)
        })
        .method("after", 0, |ctx, this, args| {
            let node = this_node(ctx, this)?;
            let world = world(ctx);
            let Some(parent) = world.read(|d| d.parent(node)) else { return Ok(Value::Undefined) };
            let next = world.read(|d| viable(ctx, d, node, args, Document::next_sibling));
            if let Some(new) = gather(ctx, args)? {
                change(ctx, "'after' on 'ChildNode'", |d| d.insert_before(parent, new, next))?;
            }
            Ok(Value::Undefined)
        })
        .method("replaceWith", 0, |ctx, this, args| {
            let node = this_node(ctx, this)?;
            let world = world(ctx);
            let Some(parent) = world.read(|d| d.parent(node)) else { return Ok(Value::Undefined) };
            let next = world.read(|d| viable(ctx, d, node, args, Document::next_sibling));
            let new = gather(ctx, args)?;
            change(ctx, "'replaceWith' on 'ChildNode'", |d| {
                // Puede que el propio nodo esté dentro de lo nuevo.
                match new {
                    Some(new) if d.parent(node) == Some(parent) => d.replace_child(parent, new, node),
                    Some(new) => d.insert_before(parent, new, next),
                    None => {
                        d.detach(node);
                        Ok(())
                    }
                }
            })?;
            Ok(Value::Undefined)
        })
}

/// Los selectores que se recuerdan ya leídos, y lo más largo que puede ser uno para recordarlo. Una web repite unas decenas.
const MAX_SELECTORS: usize = 256;
const MAX_SELECTOR_LENGTH: usize = 1024;

/// Lee un selector, o lanza el `SyntaxError` de los navegadores. Lo que significa un texto no depende de nada más, así que se recuerda.
fn selectors(ctx: &mut Context, node: NodeId, args: &[Value], method: &str) -> JsResult<SelectorList> {
    let what = |ctx: &Context| {
        let class = world(ctx).read(|d| match d.kind(node) {
            Some(NodeKind::Element(_)) => "Element",
            Some(NodeKind::Document(_)) => "Document",
            _ => "DocumentFragment",
        });
        format!("'{method}' on '{class}'")
    };
    if args.is_empty() {
        let what = what(ctx);
        require(ctx, args, 1, &what)?;
    }
    let written = args.arg(0).to_js_string(ctx)?;
    let world = world(ctx);
    if let Some(list) = world.selectors.borrow().get(&written) {
        return Ok(list.clone());
    }
    let text = written.to_std_string();
    let Ok(list) = SelectorList::parse(&text) else {
        let what = what(ctx);
        let message = match &*text {
            "" => format!("Failed to execute {what}: The provided selector is empty."),
            _ => format!("Failed to execute {what}: '{text}' is not a valid selector."),
        };
        return Err(exception(ctx, "SyntaxError", &message));
    };
    if text.len() <= MAX_SELECTOR_LENGTH {
        let mut known = world.selectors.borrow_mut();
        if known.len() >= MAX_SELECTORS {
            known.clear();
        }
        // Una copia: lo escrito puede ser un trozo de un texto mucho más largo.
        known.insert(JsString::new(&text), list.clone());
    }
    Ok(list)
}

// ---------------------------------------------------------------------- textos

// ---------------------------------------------------------------------- Element

fn attribute_value(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let name = args.arg(0).to_js_string(ctx)?;
    let name = as_text(&name);
    Ok(world(ctx).read(|d| text_or_null(d.get_attribute(node, &name))))
}

fn set_attribute(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let what = "'setAttribute' on 'Element'";
    let node = this_node(ctx, this)?;
    require(ctx, args, 2, what)?;
    let (name, value) = (args.arg(0).to_std_string(ctx)?, args.arg(1).to_std_string(ctx)?);
    change(ctx, what, |d| d.set_attribute(node, &name, value))?;
    Ok(Value::Undefined)
}

/// Un atributo que se lee y se escribe tal cual, como `id`.
macro_rules! reflected {
    ($class:expr, $($property:literal = $attribute:expr),* $(,)?) => {
        $class$(.accessor(
            $property,
            |ctx, this, _| {
                let node = this_node(ctx, this)?;
                Ok(world(ctx).read(|d| Value::from(d.attr(node, &$attribute).unwrap_or(""))))
            },
            |ctx, this, args| {
                let node = this_node(ctx, this)?;
                let value = args.arg(0).to_std_string(ctx)?;
                world(ctx).write(|d| d.set_attr(node, $attribute, value));
                settle(ctx);
                Ok(Value::Undefined)
            },
        ))*
    };
}

/// El espacio de nombres de un argumento.
fn namespace_arg(ctx: &mut Context, value: &Value) -> JsResult<Namespace> {
    if value.is_nullish() {
        return Ok(Namespace::None);
    }
    Ok(Namespace::from_url(&value.to_std_string(ctx)?))
}

fn define_element(ctx: &mut Context) {
    let node = parent_class(ctx, "Node");
    publish(
        ctx,
        "Element",
        |class| {
            let class = reflected!(
                child_node(parent_node(class.extends(&node))),
                "id" = names::ID,
                "className" = names::CLASS,
                "slot" = names::SLOT,
            );
            class
                .getter("namespaceURI", |ctx, this, _| {
                    let (node, world) = (this_node(ctx, this)?, world(ctx));
                    Ok(world.read(|d| d.element(node).map_or(Value::Null, |e| namespace_url(&world, e))))
                })
                .getter("prefix", |ctx, this, _| {
                    let (node, world) = (this_node(ctx, this)?, world(ctx));
                    let prefix = |d: &Document| Some(world.words.get(d.element(node)?.name().prefix.as_ref()?).into());
                    Ok(world.read(prefix).unwrap_or(Value::Null))
                })
                .getter("localName", |ctx, this, _| {
                    let (node, world) = (this_node(ctx, this)?, world(ctx));
                    Ok(world.read(|d| world.words.get(d.element(node).map_or("", |e| e.local_name()))).into())
                })
                .getter("tagName", node_name)
                .getter("previousElementSibling", |ctx, this, _| relative(ctx, this, Document::previous_element_sibling))
                .getter("nextElementSibling", |ctx, this, _| relative(ctx, this, Document::next_element_sibling))
                .getter("assignedSlot", |ctx, this, _| relative(ctx, this, Document::assigned_slot))
                .getter("shadowRoot", |ctx, this, _| {
                    relative(ctx, this, |d, n| {
                        d.shadow_root(n).filter(|r| matches!(d.kind(*r), Some(NodeKind::ShadowRoot(s)) if s.init.open))
                    })
                })
                .accessor(
                    "innerHTML",
                    |ctx, this, _| {
                        let node = this_node(ctx, this)?;
                        Ok(writer(&world(ctx), node, |d, writer| writer.inner(d, node)))
                    },
                    set_inner_html,
                )
                .accessor(
                    "outerHTML",
                    |ctx, this, _| {
                        let node = this_node(ctx, this)?;
                        Ok(writer(&world(ctx), node, |d, writer| writer.outer(d, node)))
                    },
                    |ctx, this, args| {
                        let node = this_node(ctx, this)?;
                        let html = if args.arg(0).is_nullish() { String::new() } else { args.arg(0).to_std_string(ctx)? };
                        let world = world(ctx);
                        let Some(parent) = world.read(|d| d.parent(node)) else { return Ok(Value::Undefined) };
                        let context = if world.read(|d| d.element(parent).is_some()) { parent } else { node };
                        let fragment = parse_into(&world, context, &html, false);
                        let new = world.read(|d| d.children(fragment).collect::<Vec<_>>());
                        change(ctx, "'outerHTML' on 'Element'", |d| d.replace_child(parent, fragment, node))?;
                        upgrade_new(ctx, &new);
                        Ok(Value::Undefined)
                    },
                )
                .method("getAttribute", 1, attribute_value)
                .method("setAttribute", 2, set_attribute)
                .method("hasAttribute", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let name = args.arg(0).to_js_string(ctx)?;
                    let name = as_text(&name);
                    Ok(world(ctx).read(|d| d.get_attribute(node, &name).is_some()).into())
                })
                .method("removeAttribute", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let name = args.arg(0).to_std_string(ctx)?;
                    if world(ctx).write(|d| d.remove_attribute(node, &name)) {
                        settle(ctx);
                    }
                    Ok(Value::Undefined)
                })
                .method("toggleAttribute", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let name = args.arg(0).to_std_string(ctx)?;
                    let force = (!args.arg(1).is_undefined()).then(|| args.arg(1).to_boolean());
                    let result = world(ctx).write(|d| d.toggle_attribute(node, &name, force));
                    let is_set = result.map_err(|e| throw(ctx, &e, "'toggleAttribute' on 'Element'"))?;
                    settle(ctx);
                    Ok(is_set.into())
                })
                .method("hasAttributes", 0, |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    Ok(world(ctx).read(|d| d.element(node).is_some_and(|e| !e.attrs().is_empty())).into())
                })
                .getter("attributes", super::attr::attributes)
                .method("getAttributeNode", 1, super::attr::get_node)
                .method("setAttributeNode", 1, super::attr::set_node)
                .method("getAttributeNodeNS", 2, super::attr::get_node_ns)
                .method("setAttributeNodeNS", 1, super::attr::set_node)
                .method("removeAttributeNode", 1, super::attr::remove_node)
                .getter("classList", |ctx, this, _| super::tokens::tokens(ctx, this, names::CLASS, None))
                .method("getAttributeNames", 0, |ctx, this, _| {
                    let node = this_node(ctx, this)?;
                    let list: Vec<String> = world(ctx).read(|d| {
                        d.element(node).map_or(Vec::new(), |e| e.attrs().iter().map(|a| a.name().qualified().into_owned()).collect())
                    });
                    Ok(ctx.new_array(list.into_iter().map(Value::from).collect::<Vec<_>>()).into())
                })
                .method("getAttributeNS", 2, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let (space, name) = (namespace_arg(ctx, args.arg(0))?, args.arg(1).to_std_string(ctx)?);
                    Ok(text_or_null(world(ctx).read(|d| d.attr_ns(node, &space, &name).map(str::to_owned))))
                })
                .method("hasAttributeNS", 2, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let (space, name) = (namespace_arg(ctx, args.arg(0))?, args.arg(1).to_std_string(ctx)?);
                    Ok(world(ctx).read(|d| d.attr_ns(node, &space, &name).is_some()).into())
                })
                .method("setAttributeNS", 3, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let space = if args.arg(0).is_nullish() { None } else { Some(args.arg(0).to_std_string(ctx)?) };
                    let (name, value) = (args.arg(1).to_std_string(ctx)?, args.arg(2).to_std_string(ctx)?);
                    let name = QualName::for_attribute(space.as_deref().unwrap_or(""), &name)
                        .map_err(|e| throw(ctx, &e, "'setAttributeNS' on 'Element'"))?;
                    world(ctx).write(|d| d.set_attr_ns(node, name, value));
                    settle(ctx);
                    Ok(Value::Undefined)
                })
                .method("removeAttributeNS", 2, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let (space, name) = (namespace_arg(ctx, args.arg(0))?, args.arg(1).to_std_string(ctx)?);
                    world(ctx).write(|d| d.remove_attr_ns(node, &space, &name));
                    settle(ctx);
                    Ok(Value::Undefined)
                })
                .method("matches", 1, |ctx, this, args| matches(ctx, this, args, "matches"))
                .method("webkitMatchesSelector", 1, |ctx, this, args| matches(ctx, this, args, "webkitMatchesSelector"))
                .method("closest", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let list = selectors(ctx, node, args, "closest")?;
                    let world = world(ctx);
                    let found = world.core.borrow().closest(node, &list);
                    Ok(world.object_or_null(ctx, found))
                })
                .method("getElementsByTagName", 1, by_tag)
                .method("getElementsByTagNameNS", 2, by_tag_ns)
                .method("getElementsByClassName", 1, by_class)
                .method("insertAdjacentElement", 2, |ctx, this, args| {
                    let what = "'insertAdjacentElement' on 'Element'";
                    let place = args.arg(0).to_std_string(ctx)?;
                    let new = newcomer_arg(ctx, args, 1, what)?;
                    let is_inserted = insert_adjacent(ctx, this, &place, new, what)?;
                    Ok(if is_inserted { args.arg(1).clone() } else { Value::Null })
                })
                .method("insertAdjacentText", 2, |ctx, this, args| {
                    let (place, text) = (args.arg(0).to_std_string(ctx)?, args.arg(1).to_std_string(ctx)?);
                    let new = world(ctx).write(|d| d.create_text(text));
                    insert_adjacent(ctx, this, &place, new, "'insertAdjacentText' on 'Element'")?;
                    Ok(Value::Undefined)
                })
                .method("insertAdjacentHTML", 2, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let (place, html) = (args.arg(0).to_std_string(ctx)?, args.arg(1).to_std_string(ctx)?);
                    let world = world(ctx);
                    let is_outside = matches!(place.to_ascii_lowercase().as_str(), "beforebegin" | "afterend");
                    let parent = world.read(|d| d.parent_element(node));
                    let context = if is_outside { parent.unwrap_or(node) } else { node };
                    let fragment = parse_into(&world, context, &html, false);
                    let new = world.read(|d| d.children(fragment).collect::<Vec<_>>());
                    insert_adjacent(ctx, this, &place, fragment, "'insertAdjacentHTML' on 'Element'")?;
                    upgrade_new(ctx, &new);
                    Ok(Value::Undefined)
                })
                .method("getHTML", 0, get_html)
                .method("setHTMLUnsafe", 1, set_html_unsafe)
                .method("attachShadow", 1, |ctx, this, args| {
                    let node = this_node(ctx, this)?;
                    let what = "'attachShadow' on 'Element'";
                    let Some(options) = args.arg(0).as_object().cloned() else {
                        return Err(ctx.type_error(format!("Failed to execute {what}: The provided value is not of type 'ShadowRootInit'.")));
                    };
                    let mode = options.get(ctx, "mode")?.to_std_string(ctx)?;
                    if mode != "open" && mode != "closed" {
                        return Err(ctx.type_error(format!("Failed to execute {what}: Failed to read the 'mode' property from 'ShadowRootInit': The provided value '{mode}' is not a valid enum value of type ShadowRootMode.")));
                    }
                    let mut flag = |name: &str| options.get(ctx, name).map(|v| v.to_boolean());
                    let init = faro_dom::ShadowInit {
                        open: mode == "open",
                        delegates_focus: flag("delegatesFocus")?,
                        clonable: flag("clonable")?,
                        serializable: flag("serializable")?,
                        manual_slots: false,
                    };
                    let assignment = options.get(ctx, "slotAssignment")?;
                    let init = faro_dom::ShadowInit {
                        manual_slots: assignment.as_string().is_some_and(|s| s.to_std_string() == "manual"),
                        ..init
                    };
                    let world = world(ctx);
                    let root = world.write(|d| d.attach_shadow(node, init)).map_err(|e| throw(ctx, &e, what))?;
                    settle(ctx);
                    Ok(world.object(ctx, root).into())
                })
        },
        None,
    );
    let element = parent_class(ctx, "Element");
    publish(ctx, "HTMLElement", |class| class.extends(&element), Some(super::natives::construct_element));
    publish(ctx, "SVGElement", |class| class.extends(&element), None);
}

fn matches(ctx: &mut Context, this: &Value, args: &[Value], method: &str) -> JsResult {
    let node = this_node(ctx, this)?;
    let list = selectors(ctx, node, args, method)?;
    Ok(world(ctx).core.borrow().matches(node, &list).into())
}

fn insert_adjacent(ctx: &mut Context, this: &Value, place: &str, new: NodeId, what: &str) -> JsResult<bool> {
    let node = this_node(ctx, this)?;
    let world = world(ctx);
    let (parent, before) = world.read(|d| match place.to_ascii_lowercase().as_str() {
        "beforebegin" => (d.parent(node), Some(node)),
        "afterbegin" => (Some(node), d.first_child(node)),
        "beforeend" => (Some(node), None),
        "afterend" => (d.parent(node), d.next_sibling(node)),
        _ => (None, None),
    });
    if !["beforebegin", "afterbegin", "beforeend", "afterend"].contains(&place.to_ascii_lowercase().as_str()) {
        let message = format!(
            "Failed to execute {what}: The value provided ('{place}') is not one of 'beforebegin', 'afterbegin', 'beforeend', or 'afterend'."
        );
        return Err(exception(ctx, "SyntaxError", &message));
    }
    let Some(parent) = parent else { return Ok(false) };
    change(ctx, what, |d| d.insert_before(parent, new, before))?;
    Ok(true)
}

/// Analiza HTML como si estuviera dentro de un elemento. Devuelve un fragmento. Las sombras que haya escritas solo valen si se pide.
pub(super) fn parse_into(world: &World, context: NodeId, html: &str, with_shadows: bool) -> NodeId {
    let options = HtmlOptions { scripting: true, declarative_shadow_roots: with_shadows, ..HtmlOptions::default() };
    world.write(|d| faro_html::parse_fragment(d, context, html, options))
}

/// Escribe lo que hay en un nodo. En la página, lo que lleva un `<noscript>` es texto, y va tal cual.
pub(super) fn writer(world: &World, node: NodeId, write: impl FnOnce(&Document, Serializer) -> String) -> Value {
    world.read(|d| {
        let scripting = world.place.is_scripting && d.owner_document(node) == Some(d.root());
        write(d, Serializer { scripting, ..Serializer::default() }).into()
    })
}

/// `getHTML({ serializableShadowRoots, shadowRoots })`.
pub(super) fn get_html(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let (mut serializable_shadow_roots, mut shadow_roots) = (false, Vec::new());
    if let Some(options) = args.arg(0).as_object().cloned() {
        serializable_shadow_roots = options.get(ctx, "serializableShadowRoots")?.to_boolean();
        let list = options.get(ctx, "shadowRoots")?;
        if !matches!(list, Value::Undefined) {
            ctx.iterate(&list, |ctx, root| {
                shadow_roots.extend(as_node(ctx, &root));
                Ok(())
            })?;
        }
    }
    let how = |writer| Serializer { serializable_shadow_roots, shadow_roots, ..writer };
    Ok(writer(&world(ctx), node, |d, writer| how(writer).inner(d, node)))
}

pub(super) fn set_inner_html(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let html = if matches!(args.arg(0), Value::Null) { String::new() } else { args.arg(0).to_std_string(ctx)? };
    set_html(ctx, this, &html, false)
}

/// Lo mismo, y las sombras que haya escritas en el HTML también valen.
pub(super) fn set_html_unsafe(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let is_shadow = world(ctx).read(|d| d.host(node).is_some());
    require(ctx, args, 1, if is_shadow { "'setHTMLUnsafe' on 'ShadowRoot'" } else { "'setHTMLUnsafe' on 'Element'" })?;
    let html = args.arg(0).to_std_string(ctx)?;
    set_html(ctx, this, &html, true)
}

fn set_html(ctx: &mut Context, this: &Value, html: &str, with_shadows: bool) -> JsResult {
    let node = this_node(ctx, this)?;
    let world = world(ctx);
    // El de una raíz de sombra se lee como si fuera el de su anfitrión, y el de una plantilla va a su contenido.
    let (context, into) = world.read(|d| match d.kind(node) {
        Some(NodeKind::ShadowRoot(shadow)) => (shadow.host, node),
        Some(NodeKind::Element(e)) => (node, e.template_contents().unwrap_or(node)),
        _ => (node, node),
    });
    let fragment = parse_into(&world, context, html, with_shadows);
    let new = world.read(|d| d.children(fragment).collect::<Vec<_>>());
    change(ctx, "'innerHTML' on 'Element'", |d| d.replace_children(into, Some(fragment)))?;
    upgrade_new(ctx, &new);
    Ok(Value::Undefined)
}

fn by_tag(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let name = args.arg(0).to_std_string(ctx)?;
    Ok(collection(ctx, node, Source::Tag(name)))
}

fn by_tag_ns(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let space = namespace_arg(ctx, args.arg(0))?;
    let name = args.arg(1).to_std_string(ctx)?;
    let any_space = args.arg(0).as_string().is_some_and(|s| s.to_std_string() == "*");
    Ok(collection(ctx, node, Source::TagIn((!any_space).then_some(space), name)))
}

fn by_class(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let names = args.arg(0).to_std_string(ctx)?;
    Ok(collection(ctx, node, Source::Class(names.split_ascii_whitespace().map(str::to_owned).collect())))
}

fn by_id(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let id = args.arg(0).to_std_string(ctx)?;
    relative(ctx, this, |d, n| if n == d.root() { d.element_by_id(&id) } else { d.element_by_id_in(n, &id) })
}

// ---------------------------------------------------------------------- Document

pub(super) fn define(ctx: &mut Context) {
    define_node(ctx);
    define_texts(ctx);
    define_element(ctx);
    define_documents(ctx);
}
