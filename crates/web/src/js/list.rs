//! `NodeList` y `HTMLCollection`: listas que siguen al documento.

use std::cell::RefCell;
use std::rc::Rc;

use faro_base::hash::HashMap;
use faro_dom::{Document, Name, Namespace, NodeId, names};
use faro_js::{
    Args, Attrs, Context, Group, IndexedAccess, JsResult, JsString, NamedAccess, NativeData, Object, Property, Trace,
    Tracer, Value, WellKnownSymbol,
};

use super::held::Held;
use super::world::world;

/// Qué nodos salen en una lista que sigue al documento, contando desde otro.
pub(super) enum Source {
    /// Los hijos.
    Children,
    /// Los hijos que son elementos.
    Elements,
    /// Los descendientes con esa etiqueta, o todos con `*`.
    Tag(String),
    /// Lo mismo, en un espacio de nombres.
    TagIn(Option<Namespace>, String),
    /// Los que tienen todas esas clases.
    Class(Vec<String>),
    /// Los que se ven con ese nombre desde `window`.
    Window(String),
    /// O desde `document`.
    Document(String),
    /// Los campos de un formulario que se llaman así. El nodo es él.
    Fields(String),
    /// Los que cumplen una condición.
    Matching(fn(&Document, NodeId, NodeId) -> bool),
}

/// La versión del documento para la que valen unos nodos, y los nodos.
type Known = Option<(u64, Rc<[NodeId]>)>;

/// Una lista que sigue al documento.
struct Live {
    top: Held,
    source: Source,
    /// Lo que salió la última vez, y la versión del documento para la que vale.
    known: RefCell<Known>,
}

/// Una lista que no cambia, como la de `querySelectorAll`.
///
/// Solo tiene los números: crear los objetos al pedirla costaría más que buscar, y casi nunca se usan todos. Así que el mundo lleva la cuenta de las que
/// hay, y mientras exista una no suelta sus nodos.
struct Fixed {
    nodes: Vec<NodeId>,
    /// Los que se han ido a otro documento, donde su número es otro.
    moved: RefCell<HashMap<NodeId, Object>>,
    /// Los árboles sueltos en los que están los demás. Los pone el mundo antes de cada recolección a fondo.
    groups: RefCell<Vec<Group>>,
}

enum List {
    Live(Live),
    Fixed(Fixed),
}

impl Trace for List {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            List::Live(list) => list.top.trace(tracer),
            List::Fixed(list) => {
                list.moved.trace(tracer);
                list.groups.borrow().iter().for_each(|group| tracer.reaches(*group));
            }
        }
    }
}

impl List {
    /// Hace algo con los nodos de ahora, en el documento en el que están.
    fn with<T: Default>(&self, ctx: &mut Context, action: impl FnOnce(&mut Context, &[NodeId]) -> T) -> T {
        match self {
            List::Live(list) => list.top.with(ctx, |ctx, top| {
                let nodes = list.nodes(ctx, top);
                action(ctx, &nodes)
            }),
            List::Fixed(list) => action(ctx, &list.nodes),
        }
    }

    fn item(&self, ctx: &mut Context, index: u32) -> Option<Object> {
        self.with(ctx, |ctx, nodes| {
            let node = *nodes.get(index as usize)?;
            if let List::Fixed(list) = self
                && let Some(object) = list.moved.borrow().get(&node)
            {
                return Some(object.clone());
            }
            let world = world(ctx);
            Some(world.object(ctx, node))
        })
    }
}

impl Live {
    fn nodes(&self, ctx: &Context, top: NodeId) -> Rc<[NodeId]> {
        let world = world(ctx);
        world.read(|document| {
            let version = document.version();
            if let Some((_, nodes)) = self.known.borrow().as_ref().filter(|(of, _)| *of == version) {
                return nodes.clone();
            }
            let nodes: Rc<[NodeId]> = self.source.find(document, top).into();
            *self.known.borrow_mut() = Some((version, nodes.clone()));
            nodes
        })
    }
}

impl Source {
    fn find(&self, document: &Document, top: NodeId) -> Vec<NodeId> {
        match self {
            Source::Children => document.children(top).collect(),
            Source::Elements => document.element_children(top).collect(),
            Source::Tag(name) => {
                let lower = Name::from(name.to_ascii_lowercase().as_str());
                let exact = Name::from(name.as_str());
                let is_wanted = |id: &NodeId| {
                    let Some(element) = document.element(*id) else { return false };
                    let wanted = if *element.namespace() == Namespace::Html { &lower } else { &exact };
                    name == "*" || element.local_name() == wanted
                };
                document.descendants(top).filter(is_wanted).collect()
            }
            Source::TagIn(namespace, name) => {
                let is_wanted = |id: &NodeId| {
                    document.element(*id).is_some_and(|e| {
                        namespace.as_ref().is_none_or(|n| e.namespace() == n)
                            && (name == "*" || e.local_name().as_str() == name)
                    })
                };
                document.descendants(top).filter(is_wanted).collect()
            }
            Source::Class(classes) => {
                let has_all = |id: &NodeId| {
                    document.element(*id).is_some_and(|e| !classes.is_empty() && classes.iter().all(|c| e.has_class(c)))
                };
                document.descendants(top).filter(has_all).collect()
            }
            Source::Window(name) => document.elements_named(name),
            Source::Document(name) => document.elements_shown_as(name),
            Source::Fields(name) => super::named::fields_called(document, top, name),
            Source::Matching(is_wanted) => {
                document.descendants(top).filter(|id| is_wanted(document, top, *id)).collect()
            }
        }
    }
}

pub(super) struct NodeList(List);
/// El segundo dato dice si es la de opciones de un `<select>`, en la que se puede escribir.
struct Collection(List, bool);

impl NodeList {
    /// Los nodos de una que no cambia. De las demás, ninguno.
    pub fn fixed(&self) -> &[NodeId] {
        if let List::Fixed(list) = &self.0 { &list.nodes } else { &[] }
    }

    /// Dice en qué árboles sueltos están.
    pub fn set_groups(&self, groups: Vec<Group>) {
        if let List::Fixed(list) = &self.0 {
            list.groups.replace(groups);
        }
    }

    /// Uno de sus nodos se ha ido a otro documento: se queda con su objeto.
    pub fn note_moved(&self, node: NodeId, object: Object) {
        if let List::Fixed(list) = &self.0 {
            list.moved.borrow_mut().insert(node, object);
        }
    }
}

impl Trace for NodeList {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl Trace for Collection {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

/// Hace algo con lo que lleva dentro una lista. Con otra cosa, nada.
fn within<T: Default>(ctx: &mut Context, object: &Object, action: impl FnOnce(&mut Context, &List) -> T) -> T {
    if let Some(list) = object.data::<NodeList>() {
        return action(ctx, &list.0);
    }
    object.data::<Collection>().map_or_else(T::default, |list| action(ctx, &list.0))
}

fn count(ctx: &mut Context, object: &Object) -> u32 {
    within(ctx, object, |ctx, list| list.with(ctx, |_, nodes| nodes.len() as u32))
}

fn item_at(ctx: &mut Context, object: &Object, index: u32) -> Option<Object> {
    within(ctx, object, |ctx, list| list.item(ctx, index))
}

static INDEXED: IndexedAccess = IndexedAccess {
    length: |ctx, list| Ok(count(ctx, list)),
    get: |ctx, list, index| Ok(item_at(ctx, list, index).map_or(Value::Undefined, Value::from)),
    set: None,
};

/// `select.options[i] = opción`: lo hace la parte de JavaScript.
static OPTIONS: IndexedAccess = IndexedAccess {
    length: INDEXED.length,
    get: INDEXED.get,
    set: Some(|ctx, list, index, value| {
        let args = [list.clone().into(), index.into(), value.clone()];
        world(ctx).hook(ctx, "setOption", &args).map(drop)
    }),
};

/// Los nombres por los que se llega a un elemento de una colección.
fn names_of(document: &Document, node: NodeId) -> impl Iterator<Item = &str> {
    let name = document.html_name(node).and_then(|_| document.attr(node, &names::NAME));
    let id = document.attr(node, &names::ID);
    id.into_iter().chain(name.filter(|n| id != Some(n))).filter(|n| !n.is_empty())
}

fn named(ctx: &mut Context, list: &Object, name: &str) -> Option<Object> {
    within(ctx, list, |ctx, list| {
        list.with(ctx, |ctx, nodes| {
            let world = world(ctx);
            let found = world.read(|d| nodes.iter().copied().find(|n| names_of(d, *n).any(|own| own == name)));
            found.map(|node| world.object(ctx, node))
        })
    })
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
        Some(if self.1 { &OPTIONS } else { &INDEXED })
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static ACCESS: NamedAccess = NamedAccess {
            names: |ctx, list| {
                let mut found: Vec<String> = Vec::new();
                within(ctx, list, |ctx, list| {
                    list.with(ctx, |ctx, nodes| {
                        world(ctx).read(|d| {
                            for name in nodes.iter().flat_map(|n| names_of(d, *n)) {
                                if !found.iter().any(|known| known == name) {
                                    found.push(name.to_owned());
                                }
                            }
                        });
                    });
                });
                Ok(found.iter().map(|name| JsString::new(name)).collect())
            },
            get: |ctx, list, name| Ok(named(ctx, list, &name.to_std_string()).map(Value::from)),
            set: None,
            delete: None,
            handles: |_| true,
            overrides: false,
            knows: None,
            enumerable: false,
        };
        Some(&ACCESS)
    }
}

fn live(ctx: &mut Context, top: NodeId, source: Source) -> List {
    List::Live(Live { top: Held::new(ctx, top), source, known: RefCell::default() })
}

pub(super) fn node_list(ctx: &mut Context, top: NodeId, source: Source) -> Value {
    let list = live(ctx, top, source);
    ctx.new_instance(NodeList(list)).into()
}

pub(super) fn collection(ctx: &mut Context, top: NodeId, source: Source) -> Value {
    let list = live(ctx, top, source);
    ctx.new_instance(Collection(list, false)).into()
}

pub(super) fn options(ctx: &mut Context, top: NodeId, source: Source) -> Value {
    let list = live(ctx, top, source);
    ctx.new_instance(Collection(list, true)).into()
}

/// Una lista con los nodos que se dan, que no cambia.
pub(super) fn fixed_list(ctx: &mut Context, nodes: Vec<NodeId>) -> Value {
    let is_empty = nodes.is_empty();
    let list = Fixed { nodes, moved: RefCell::default(), groups: RefCell::default() };
    let object = ctx.new_instance(NodeList(List::Fixed(list)));
    if !is_empty {
        world(ctx).watch_list(&object);
    }
    object.into()
}

fn length(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    match this.as_object().filter(|o| o.is::<NodeList>() || o.is::<Collection>()) {
        Some(list) => Ok(count(ctx, list).into()),
        None => Err(ctx.type_error("Illegal invocation")),
    }
}

fn item(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let Some(list) = this.as_object() else { return Err(ctx.type_error("Illegal invocation")) };
    let index = args.arg(0).to_uint32(ctx)?;
    Ok(item_at(ctx, list, index).map_or(Value::Null, Value::from))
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
