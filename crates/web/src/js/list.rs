//! `NodeList` y `HTMLCollection`: listas que siguen al documento.

use std::cell::RefCell;
use std::rc::Rc;

use faro_dom::{Document, Name, Namespace, NodeId, names};
use faro_js::{
    Args, Attrs, Context, IndexedAccess, JsResult, JsString, NamedAccess, NativeData, Object, Property, Value,
    WellKnownSymbol,
};

use super::world::world;

/// De dónde salen los nodos de una lista.
pub(super) enum Source {
    /// Los que había al crearla: no cambia.
    Fixed(Vec<NodeId>),
    /// Los hijos.
    Children(NodeId),
    /// Los hijos que son elementos.
    Elements(NodeId),
    /// Los descendientes con esa etiqueta, o todos con `*`.
    Tag(NodeId, String),
    /// Lo mismo, en un espacio de nombres.
    TagIn(NodeId, Option<Namespace>, String),
    /// Los que tienen todas esas clases.
    Class(NodeId, Vec<String>),
    /// Los que cumplen una condición.
    Matching(NodeId, fn(&Document, NodeId, NodeId) -> bool),
}

/// La versión del documento para la que valen unos nodos, y los nodos.
type Known = Option<(u64, Rc<[NodeId]>)>;

struct List {
    source: Source,
    /// Lo que salió la última vez, y la versión del documento para la que vale.
    known: RefCell<Known>,
}

impl List {
    fn nodes(&self, ctx: &Context) -> Rc<[NodeId]> {
        let world = world(ctx);
        world.read(|document| {
            let version = document.version();
            if let Some((_, nodes)) = self.known.borrow().as_ref().filter(|(of, _)| *of == version) {
                return nodes.clone();
            }
            let nodes: Rc<[NodeId]> = self.source.find(document).into();
            *self.known.borrow_mut() = Some((version, nodes.clone()));
            nodes
        })
    }
}

impl Source {
    fn find(&self, document: &Document) -> Vec<NodeId> {
        match self {
            Source::Fixed(nodes) => nodes.clone(),
            Source::Children(node) => document.children(*node).collect(),
            Source::Elements(node) => document.element_children(*node).collect(),
            Source::Tag(top, name) => {
                let lower = Name::from(name.to_ascii_lowercase().as_str());
                let exact = Name::from(name.as_str());
                let is_wanted = |id: &NodeId| {
                    let Some(element) = document.element(*id) else { return false };
                    let wanted = if *element.namespace() == Namespace::Html { &lower } else { &exact };
                    name == "*" || element.local_name() == wanted
                };
                document.descendants(*top).filter(is_wanted).collect()
            }
            Source::TagIn(top, namespace, name) => {
                let is_wanted = |id: &NodeId| {
                    document.element(*id).is_some_and(|e| {
                        namespace.as_ref().is_none_or(|n| e.namespace() == n)
                            && (name == "*" || e.local_name().as_str() == name)
                    })
                };
                document.descendants(*top).filter(is_wanted).collect()
            }
            Source::Class(top, classes) => {
                let has_all = |id: &NodeId| {
                    document.element(*id).is_some_and(|e| !classes.is_empty() && classes.iter().all(|c| e.has_class(c)))
                };
                document.descendants(*top).filter(has_all).collect()
            }
            Source::Matching(top, is_wanted) => {
                document.descendants(*top).filter(|id| is_wanted(document, *top, *id)).collect()
            }
        }
    }
}

struct NodeList(List);
struct Collection(List);
faro_js::no_trace!(NodeList);
faro_js::no_trace!(Collection);

fn nodes(ctx: &Context, object: &Object) -> Rc<[NodeId]> {
    if let Some(list) = object.data::<NodeList>() {
        return list.0.nodes(ctx);
    }
    object.data::<Collection>().map_or_else(|| Rc::from([]), |list| list.0.nodes(ctx))
}

static INDEXED: IndexedAccess = IndexedAccess {
    length: |ctx, list| Ok(nodes(ctx, list).len() as u32),
    get: |ctx, list, index| {
        let node = nodes(ctx, list).get(index as usize).copied();
        let world = world(ctx);
        Ok(node.map_or(Value::Undefined, |node| world.object(ctx, node).into()))
    },
    set: None,
};

/// Los nombres por los que se llega a un elemento de una colección.
fn names_of(document: &Document, node: NodeId) -> impl Iterator<Item = &str> {
    let name = document.html_name(node).and_then(|_| document.attr(node, &names::NAME));
    let id = document.attr(node, &names::ID);
    id.into_iter().chain(name.filter(|n| id != Some(n))).filter(|n| !n.is_empty())
}

fn named(ctx: &mut Context, list: &Object, name: &str) -> Option<Object> {
    let nodes = nodes(ctx, list);
    let world = world(ctx);
    let found = world.read(|d| nodes.iter().copied().find(|n| names_of(d, *n).any(|own| own == name)));
    found.map(|node| world.object(ctx, node))
}

impl NativeData for NodeList {
    fn class_name(&self) -> &'static str {
        "NodeList"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        Some(&INDEXED)
    }
}

impl NativeData for Collection {
    fn class_name(&self) -> &'static str {
        "HTMLCollection"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        Some(&INDEXED)
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static ACCESS: NamedAccess = NamedAccess {
            names: |ctx, list| {
                let nodes = nodes(ctx, list);
                let mut found: Vec<String> = Vec::new();
                world(ctx).read(|d| {
                    for name in nodes.iter().flat_map(|n| names_of(d, *n)) {
                        if !found.iter().any(|known| known == name) {
                            found.push(name.to_owned());
                        }
                    }
                });
                Ok(found.iter().map(|name| JsString::new(name)).collect())
            },
            get: |ctx, list, name| Ok(named(ctx, list, &name.to_std_string()).map(Value::from)),
            set: None,
            delete: None,
            handles: |_| true,
            overrides: false,
            enumerable: false,
        };
        Some(&ACCESS)
    }
}

pub(super) fn node_list(ctx: &mut Context, source: Source) -> Value {
    ctx.new_instance(NodeList(List { source, known: RefCell::default() })).into()
}

pub(super) fn collection(ctx: &mut Context, source: Source) -> Value {
    ctx.new_instance(Collection(List { source, known: RefCell::default() })).into()
}

fn length(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    match this.as_object().filter(|o| o.is::<NodeList>() || o.is::<Collection>()) {
        Some(list) => Ok(nodes(ctx, list).len().into()),
        None => Err(ctx.type_error("Illegal invocation")),
    }
}

fn item(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let Some(list) = this.as_object() else { return Err(ctx.type_error("Illegal invocation")) };
    let index = args.arg(0).to_uint32(ctx)?;
    let node = nodes(ctx, list).get(index as usize).copied();
    let world = world(ctx);
    Ok(world.object_or_null(ctx, node))
}

pub(super) fn define(ctx: &mut Context) {
    let array = |ctx: &mut Context, name: &str| {
        ctx.eval(&format!("Array.prototype.{name}")).expect("es una función predefinida")
    };
    let [values, keys, entries, for_each] = ["values", "keys", "entries", "forEach"].map(|name| array(ctx, name));
    let list = ctx
        .abstract_class::<NodeList>("NodeList")
        .getter("length", length)
        .method("item", 1, item)
        .property("forEach", Property::data(for_each, Attrs::ALL))
        .property("keys", Property::data(keys, Attrs::ALL))
        .property("entries", Property::data(entries, Attrs::ALL))
        .property("values", Property::data(&values, Attrs::ALL))
        .property(WellKnownSymbol::Iterator, Property::data(&values, Attrs::HIDDEN))
        .finish();
    let collection = ctx
        .abstract_class::<Collection>("HTMLCollection")
        .getter("length", length)
        .method("item", 1, item)
        .method("namedItem", 1, |ctx, this, args| {
            let Some(list) = this.as_object() else { return Err(ctx.type_error("Illegal invocation")) };
            let name = args.arg(0).to_std_string(ctx)?;
            Ok(named(ctx, list, &name).map_or(Value::Null, Value::from))
        })
        .property(WellKnownSymbol::Iterator, Property::data(&values, Attrs::HIDDEN))
        .finish();
    let global = ctx.global();
    drop(ctx.define(&global).value("NodeList", list).value("HTMLCollection", collection));
}
