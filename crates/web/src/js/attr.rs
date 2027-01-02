//! `Attr` y `element.attributes`.

use std::cell::RefCell;

use faro_dom::{Name, QualName};
use faro_js::{
    Args, Attrs, Context, IndexedAccess, JsResult, JsString, NamedAccess, NativeData, Object, Property, Trace, Tracer,
    Value, WellKnownSymbol,
};

use super::held::Held;
use super::mutation::settle;
use super::world::world;
use super::{exception, text_or_null, this_node};

/// Un atributo como objeto. Mientras tiene dueño, su valor es el del elemento.
struct Attr {
    name: QualName,
    owner: RefCell<Option<Held>>,
    value: RefCell<String>,
}

impl Trace for Attr {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.owner.trace(tracer);
    }
}

impl NativeData for Attr {
    fn class_name(&self) -> &'static str {
        "Attr"
    }
}

impl Attr {
    /// El objeto de su elemento, si tiene.
    fn owner(&self) -> Option<Object> {
        self.owner.borrow().as_ref().map(|owner| owner.object().clone())
    }

    fn value(&self, ctx: &mut Context) -> String {
        let own = self.owner.borrow().as_ref().and_then(|owner| {
            owner.with(ctx, |ctx, node| {
                world(ctx).read(|d| d.attr_ns(node, &self.name.namespace, &self.name.local).map(str::to_owned))
            })
        });
        own.unwrap_or_else(|| self.value.borrow().clone())
    }

    fn set_value(&self, ctx: &mut Context, text: String) {
        self.value.borrow_mut().clone_from(&text);
        if let Some(owner) = &*self.owner.borrow() {
            owner.with(ctx, |ctx, node| world(ctx).write(|d| d.set_attr_ns(node, self.name.clone(), text)));
        }
    }
}

/// `element.attributes`
struct Map(Held);

impl Trace for Map {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

fn all(ctx: &mut Context, map: &Object) -> Vec<QualName> {
    let Some(map) = map.data::<Map>() else { return Vec::new() };
    map.0.with(ctx, |ctx, node| {
        world(ctx)
            .read(|d| d.element(node).map_or(Vec::new(), |e| e.attrs().iter().map(faro_dom::Attr::name).collect()))
    })
}

fn attr_object(ctx: &mut Context, map: &Map, name: QualName) -> Value {
    map.0.with(ctx, |ctx, node| {
        let value = world(ctx).read(|d| d.attr_ns(node, &name.namespace, &name.local).unwrap_or("").to_owned());
        let owner = RefCell::new(Some(Held::new(ctx, node)));
        ctx.new_instance(Attr { name, owner, value: RefCell::new(value) }).into()
    })
}

fn at(ctx: &mut Context, map: &Object, index: usize) -> Option<Value> {
    let name = all(ctx, map).into_iter().nth(index)?;
    Some(attr_object(ctx, &*map.data::<Map>()?, name))
}

/// El atributo con ese espacio de nombres y ese nombre. Sin espacio es `null` o la cadena vacía.
fn find_ns(ctx: &mut Context, map: &Object, namespace: &str, local: &str) -> Option<Value> {
    let own = map.data::<Map>()?;
    let found = all(ctx, map)
        .into_iter()
        .find(|n| n.namespace.url().unwrap_or("") == namespace && n.local.as_str() == local)?;
    Some(attr_object(ctx, &own, found))
}

/// El espacio de nombres y el nombre que dan dos argumentos.
fn name_ns(ctx: &mut Context, args: &[Value]) -> JsResult<(String, String)> {
    let namespace = if args.arg(0).is_nullish() { String::new() } else { args.arg(0).to_std_string(ctx)? };
    Ok((namespace, args.arg(1).to_std_string(ctx)?))
}

pub(super) fn get_node_ns(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let map = attributes(ctx, this, args)?.to_object(ctx)?;
    let (namespace, local) = name_ns(ctx, args)?;
    Ok(find_ns(ctx, &map, &namespace, &local).unwrap_or(Value::Null))
}

fn find(ctx: &mut Context, map: &Object, name: &str) -> Option<Value> {
    let own = map.data::<Map>()?;
    let is_html = own.0.with(ctx, |ctx, node| world(ctx).read(|d| d.html_name(node).is_some()));
    let wanted = if is_html { name.to_ascii_lowercase() } else { name.to_owned() };
    let found = all(ctx, map).into_iter().find(|n| n.qualified() == wanted.as_str())?;
    Some(attr_object(ctx, &own, found))
}

impl NativeData for Map {
    fn class_name(&self) -> &'static str {
        "NamedNodeMap"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        static ACCESS: IndexedAccess = IndexedAccess {
            length: |ctx, map| Ok(all(ctx, map).len() as u32),
            get: |ctx, map, index| Ok(at(ctx, map, index as usize).unwrap_or_default()),
            set: None,
        };
        Some(&ACCESS)
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static ACCESS: NamedAccess = NamedAccess {
            names: |ctx, map| Ok(all(ctx, map).iter().map(|n| JsString::new(&n.qualified())).collect()),
            get: |ctx, map, name| Ok(find(ctx, map, &name.to_std_string())),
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

pub(super) fn attributes(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let map = Map(Held::new(ctx, node));
    Ok(ctx.new_instance(map).into())
}

pub(super) fn get_node(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let map = attributes(ctx, this, args)?.to_object(ctx)?;
    let name = args.arg(0).to_std_string(ctx)?;
    Ok(find(ctx, &map, &name).unwrap_or(Value::Null))
}

pub(super) fn set_node(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let attr = ctx.receiver::<Attr>(args.arg(0))?;
    if attr.owner().is_some_and(|owner| Some(&owner) != this.as_object()) {
        let message = "Failed to execute 'setAttributeNode' on 'Element': The node provided is an attribute node that is already an attribute of another Element; attribute nodes must be explicitly cloned.";
        return Err(exception(ctx, "InUseAttributeError", message));
    }
    // El que sustituye es el que tenga su espacio de nombres y su nombre, se llame como se llame con el prefijo.
    let namespace = attr.name.namespace.url().unwrap_or("");
    let old = get_node_ns(ctx, this, &[namespace.into(), attr.name.local.as_str().into()])?;
    let value = attr.value(ctx);
    // El que se sustituye se queda suelto, con lo que valía.
    if let Some(replaced) = old.as_object().and_then(|old| old.data::<Attr>())
        && replaced.name.local == attr.name.local
    {
        let last = replaced.value(ctx);
        *replaced.value.borrow_mut() = last;
        replaced.owner.take();
        // Con otro prefijo cambia también el nombre, que no se puede cambiar en su sitio.
        if replaced.name.prefix != attr.name.prefix {
            world(ctx).write(|d| d.remove_attr_ns(node, &replaced.name.namespace, &replaced.name.local));
        }
    }
    world(ctx).write(|d| d.set_attr_ns(node, attr.name.clone(), value));
    let owner = Held::new(ctx, node);
    attr.owner.replace(Some(owner));
    settle(ctx);
    Ok(old)
}

pub(super) fn remove_node(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let attr = ctx.receiver::<Attr>(args.arg(0))?;
    let value = attr.value(ctx);
    *attr.value.borrow_mut() = value;
    world(ctx).write(|d| d.remove_attr_ns(node, &attr.name.namespace, &attr.name.local));
    attr.owner.take();
    settle(ctx);
    Ok(args.arg(0).clone())
}

/// `document.createAttribute`
pub(super) fn create(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let name = args.arg(0).to_std_string(ctx)?.to_ascii_lowercase();
    let name = QualName::plain(Name::from(name.as_str()));
    Ok(ctx.new_instance(Attr { name, owner: RefCell::default(), value: RefCell::default() }).into())
}

pub(super) fn define(ctx: &mut Context) {
    let node = match ctx.eval("Node") {
        Ok(Value::Object(node)) => node,
        _ => unreachable!("Node se define antes"),
    };
    let value: faro_js::NativeFn = |ctx, this, _| {
        let attr = ctx.receiver::<Attr>(this)?;
        Ok(attr.value(ctx).into())
    };
    let set: faro_js::NativeFn = |ctx, this, args| {
        let attr = ctx.receiver::<Attr>(this)?;
        let text = args.arg(0).to_std_string(ctx)?;
        attr.set_value(ctx, text);
        // El cambio se atiende donde esté el elemento, y sin nada prestado: puede llamar a la página.
        if let Some(owner) = attr.owner() {
            ctx.at_home(&owner, settle);
        }
        Ok(Value::Undefined)
    };
    let attr = ctx
        .abstract_class::<Attr>("Attr")
        .extends(&node)
        .getter("name", |ctx, this, _| Ok(Value::from(&*ctx.receiver::<Attr>(this)?.name.qualified())))
        .getter("nodeName", |ctx, this, _| Ok(Value::from(&*ctx.receiver::<Attr>(this)?.name.qualified())))
        .getter("localName", |ctx, this, _| Ok(Value::from(ctx.receiver::<Attr>(this)?.name.local.as_str())))
        .getter("prefix", |ctx, this, _| {
            Ok(text_or_null(ctx.receiver::<Attr>(this)?.name.prefix.as_ref().map(|p| p.as_str())))
        })
        .getter("namespaceURI", |ctx, this, _| Ok(text_or_null(ctx.receiver::<Attr>(this)?.name.namespace.url())))
        .getter("nodeType", |_, _, _| Ok(2.into()))
        .getter("specified", |_, _, _| Ok(true.into()))
        .getter("ownerElement", |ctx, this, _| Ok(ctx.receiver::<Attr>(this)?.owner().map_or(Value::Null, Value::from)))
        .accessor("value", value, set)
        .accessor("nodeValue", value, set)
        .accessor("textContent", value, set)
        .finish();
    let values = ctx.eval("Array.prototype.values").expect("es una función predefinida");
    let map = ctx
        .abstract_class::<Map>("NamedNodeMap")
        .getter("length", |ctx, this, _| {
            ctx.receiver::<Map>(this)?;
            Ok(this.as_object().map_or(0, |map| all(ctx, map).len()).into())
        })
        .method("item", 1, |ctx, this, args| {
            let index = args.arg(0).to_uint32(ctx)?;
            ctx.receiver::<Map>(this)?;
            Ok(this.as_object().and_then(|map| at(ctx, map, index as usize)).unwrap_or(Value::Null))
        })
        .method("getNamedItem", 1, |ctx, this, args| {
            let name = args.arg(0).to_std_string(ctx)?;
            ctx.receiver::<Map>(this)?;
            Ok(this.as_object().and_then(|map| find(ctx, map, &name)).unwrap_or(Value::Null))
        })
        .method("setNamedItem", 1, |ctx, this, args| {
            let element = ctx.receiver::<Map>(this)?.0.object().clone();
            ctx.at_home(&element, |ctx| set_node(ctx, &element.clone().into(), args))
        })
        .method("removeNamedItem", 1, |ctx, this, args| {
            let element = ctx.receiver::<Map>(this)?.0.object().clone();
            let name = args.arg(0).to_std_string(ctx)?;
            let Some(found) = this.as_object().and_then(|map| find(ctx, map, &name)) else {
                let message = format!(
                    "Failed to execute 'removeNamedItem' on 'NamedNodeMap': No item with name '{name}' was found."
                );
                return Err(exception(ctx, "NotFoundError", &message));
            };
            ctx.at_home(&element, |ctx| remove_node(ctx, &element.clone().into(), &[found]))
        })
        .method("getNamedItemNS", 2, |ctx, this, args| {
            let (namespace, local) = name_ns(ctx, args)?;
            ctx.receiver::<Map>(this)?;
            let found = this.as_object().and_then(|map| find_ns(ctx, map, &namespace, &local));
            Ok(found.unwrap_or(Value::Null))
        })
        .method("setNamedItemNS", 1, |ctx, this, args| {
            let element = ctx.receiver::<Map>(this)?.0.object().clone();
            ctx.at_home(&element, |ctx| set_node(ctx, &element.clone().into(), args))
        })
        .method("removeNamedItemNS", 2, |ctx, this, args| {
            let element = ctx.receiver::<Map>(this)?.0.object().clone();
            let (namespace, local) = name_ns(ctx, args)?;
            let Some(found) = this.as_object().and_then(|map| find_ns(ctx, map, &namespace, &local)) else {
                let message = format!(
                    "Failed to execute 'removeNamedItemNS' on 'NamedNodeMap': No item with name '{namespace}::{local}' was found."
                );
                return Err(exception(ctx, "NotFoundError", &message));
            };
            ctx.at_home(&element, |ctx| remove_node(ctx, &element.clone().into(), &[found]))
        })
        .property(WellKnownSymbol::Iterator, Property::data(values, Attrs::HIDDEN))
        .finish();
    let global = ctx.global();
    drop(ctx.define(&global).value("Attr", attr).value("NamedNodeMap", map));
}
