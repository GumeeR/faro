//! `Attr` y `element.attributes`.

use std::cell::{Cell, RefCell};

use faro_dom::{Name, NodeId, QualName};
use faro_js::{
    Args, Attrs, Context, IndexedAccess, JsResult, JsString, NamedAccess, NativeData, Object, Property, Value,
    WellKnownSymbol,
};

use super::mutation::settle;
use super::world::world;
use super::{exception, text_or_null, this_node};

/// Un atributo como objeto. Mientras tiene dueño, su valor es el del elemento.
struct Attr {
    name: QualName,
    owner: Cell<Option<NodeId>>,
    value: RefCell<String>,
}
faro_js::no_trace!(Attr);

impl NativeData for Attr {
    fn class_name(&self) -> &'static str {
        "Attr"
    }
}

impl Attr {
    fn value(&self, ctx: &Context) -> String {
        let Some(owner) = self.owner.get() else { return self.value.borrow().clone() };
        let value = world(ctx).read(|d| d.attr_ns(owner, &self.name.namespace, &self.name.local).map(str::to_owned));
        value.unwrap_or_else(|| self.value.borrow().clone())
    }
}

/// `element.attributes`
struct Map(NodeId);
faro_js::no_trace!(Map);

fn all(ctx: &Context, map: &Object) -> Vec<QualName> {
    let Some(map) = map.data::<Map>() else { return Vec::new() };
    world(ctx).read(|d| d.element(map.0).map_or(Vec::new(), |e| e.attrs().iter().map(faro_dom::Attr::name).collect()))
}

fn attr_object(ctx: &mut Context, owner: NodeId, name: QualName) -> Value {
    let value = world(ctx).read(|d| d.attr_ns(owner, &name.namespace, &name.local).unwrap_or("").to_owned());
    ctx.new_instance(Attr { name, owner: Cell::new(Some(owner)), value: RefCell::new(value) }).into()
}

fn find(ctx: &mut Context, map: &Object, name: &str) -> Option<Value> {
    let owner = map.data::<Map>()?.0;
    let is_html = world(ctx).read(|d| d.html_name(owner).is_some());
    let wanted = if is_html { name.to_ascii_lowercase() } else { name.to_owned() };
    let found = all(ctx, map).into_iter().find(|n| n.qualified() == wanted.as_str())?;
    Some(attr_object(ctx, owner, found))
}

impl NativeData for Map {
    fn class_name(&self) -> &'static str {
        "NamedNodeMap"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        static ACCESS: IndexedAccess = IndexedAccess {
            length: |ctx, map| Ok(all(ctx, map).len() as u32),
            get: |ctx, map, index| {
                let name = all(ctx, map).into_iter().nth(index as usize);
                let owner = map.data::<Map>().map(|m| m.0);
                Ok(match (owner, name) {
                    (Some(owner), Some(name)) => attr_object(ctx, owner, name),
                    _ => Value::Undefined,
                })
            },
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
            enumerable: false,
        };
        Some(&ACCESS)
    }
}

pub(super) fn attributes(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    Ok(ctx.new_instance(Map(node)).into())
}

pub(super) fn get_node(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let map = attributes(ctx, this, args)?.to_object(ctx)?;
    let name = args.arg(0).to_std_string(ctx)?;
    Ok(find(ctx, &map, &name).unwrap_or(Value::Null))
}

pub(super) fn set_node(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let attr = ctx.receiver::<Attr>(args.arg(0))?;
    if attr.owner.get().is_some_and(|owner| owner != node) {
        let message = "Failed to execute 'setAttributeNode' on 'Element': The node provided is an attribute node that is already an attribute of another Element; attribute nodes must be explicitly cloned.";
        return Err(exception(ctx, "InUseAttributeError", message));
    }
    let name = attr.name.qualified().into_owned();
    let old = get_node(ctx, this, &[name.as_str().into()])?;
    let value = attr.value(ctx);
    world(ctx).write(|d| d.set_attr_ns(node, attr.name.clone(), value));
    attr.owner.set(Some(node));
    settle(ctx);
    Ok(old)
}

pub(super) fn remove_node(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = this_node(ctx, this)?;
    let attr = ctx.receiver::<Attr>(args.arg(0))?;
    let value = attr.value(ctx);
    *attr.value.borrow_mut() = value;
    world(ctx).write(|d| d.remove_attr_ns(node, &attr.name.namespace, &attr.name.local));
    attr.owner.set(None);
    settle(ctx);
    Ok(args.arg(0).clone())
}

/// `document.createAttribute`
pub(super) fn create(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let name = args.arg(0).to_std_string(ctx)?.to_ascii_lowercase();
    let name = QualName::plain(Name::from(name.as_str()));
    Ok(ctx.new_instance(Attr { name, owner: Cell::new(None), value: RefCell::default() }).into())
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
        *attr.value.borrow_mut() = text.clone();
        if let Some(owner) = attr.owner.get() {
            world(ctx).write(|d| d.set_attr_ns(owner, attr.name.clone(), text));
            settle(ctx);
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
        .getter("ownerElement", |ctx, this, _| {
            let owner = ctx.receiver::<Attr>(this)?.owner.get();
            Ok(world(ctx).object_or_null(ctx, owner))
        })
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
            let owner = ctx.receiver::<Map>(this)?.0;
            let name = this.as_object().and_then(|map| all(ctx, map).into_iter().nth(index as usize));
            Ok(name.map_or(Value::Null, |name| attr_object(ctx, owner, name)))
        })
        .method("getNamedItem", 1, |ctx, this, args| {
            let name = args.arg(0).to_std_string(ctx)?;
            ctx.receiver::<Map>(this)?;
            Ok(this.as_object().and_then(|map| find(ctx, map, &name)).unwrap_or(Value::Null))
        })
        .method("setNamedItem", 1, |ctx, this, args| {
            let owner = ctx.receiver::<Map>(this)?.0;
            let element = world(ctx).object(ctx, owner).into();
            set_node(ctx, &element, args)
        })
        .method("removeNamedItem", 1, |ctx, this, args| {
            let owner = ctx.receiver::<Map>(this)?.0;
            let name = args.arg(0).to_std_string(ctx)?;
            let Some(found) = this.as_object().and_then(|map| find(ctx, map, &name)) else {
                let message = format!(
                    "Failed to execute 'removeNamedItem' on 'NamedNodeMap': No item with name '{name}' was found."
                );
                return Err(exception(ctx, "NotFoundError", &message));
            };
            let element = world(ctx).object(ctx, owner).into();
            remove_node(ctx, &element, &[found])
        })
        .property(WellKnownSymbol::Iterator, Property::data(values, Attrs::HIDDEN))
        .finish();
    let global = ctx.global();
    drop(ctx.define(&global).value("Attr", attr).value("NamedNodeMap", map));
}
