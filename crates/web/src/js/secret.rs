//! Lo que guarda cada objeto del navegador sin que la página lo vea ni lo pueda cambiar.
//!
//! Va en el propio objeto y dice de qué clase es, así que vale igual para uno de otro marco, que es de otra clase, y se va con él.

use std::cell::RefCell;
use std::rc::Rc;

use faro_js::{
    Args, Attrs, Context, Forker, JsResult, JsString, NativeData, NativeFn, Object, Property, StrView, Trace, Tracer,
    Value,
};

use super::event::Event;
use super::listing::Listing;
use super::target::Target;
use super::world::world;

/// Lo guardado, y las clases de las que es su dueño: la suya y las de las que hereda, separadas por espacios.
#[derive(Clone)]
pub(super) struct Secret {
    brand: JsString,
    values: Rc<[Value]>,
}

impl Secret {
    pub fn new(brand: &str, values: impl Into<Rc<[Value]>>) -> Secret {
        Secret { brand: JsString::new(brand), values: values.into() }
    }

    fn is_of(&self, brand: &JsString) -> bool {
        // Se mira en cada propiedad que se lee: sin copiar ninguno de los dos.
        self.brand == *brand
            || match (self.brand.view(), brand.view()) {
                (StrView::Latin1(all), StrView::Latin1(wanted)) => all.split(|c| *c == b' ').any(|own| own == wanted),
                _ => false,
            }
    }

    pub fn fork(&self, forker: &mut Forker) -> Secret {
        Secret { brand: self.brand.clone(), values: self.values.iter().map(|value| forker.value(value)).collect() }
    }
}

impl Trace for Secret {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.values.iter().for_each(|value| value.trace(tracer));
    }
}

/// Un objeto que no lleva dentro nada más que eso. Los que reciben sucesos y los propios sucesos lo guardan con lo suyo.
pub(super) struct Record(RefCell<Secret>);

impl Trace for Record {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.borrow().trace(tracer);
    }
}

impl NativeData for Record {
    fn class_name(&self) -> &'static str {
        "Object"
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        Some(Rc::new(Record(RefCell::new(self.0.borrow().fork(forker)))))
    }
}

/// Un objeto con ese prototipo y esos datos.
pub(super) fn record(ctx: &mut Context, prototype: &Object, secret: Secret) -> Object {
    ctx.new_object_with(prototype, Record(RefCell::new(secret)))
}

fn put(object: &Object, secret: Secret) {
    if let Some(target) = object.data::<Target>() {
        target.set_secret(secret);
    } else if let Some(event) = object.data::<Event>() {
        let old = event.secret.replace(Some(secret));
        drop(old);
    } else if let Some(record) = object.data::<Record>() {
        let old = record.0.replace(secret);
        drop(old);
    } else if let Some(listing) = object.data::<Listing>() {
        let old = listing.secret.replace(Some(secret));
        drop(old);
    } else {
        debug_assert_eq!(object.class_name(), "Object", "lo que llevaba dentro se perdería");
        object.set_data(Record(RefCell::new(secret)));
    }
}

/// Hace algo con lo que guarda un objeto.
fn with<T>(object: &Object, action: impl FnOnce(&mut Secret) -> T) -> Option<T> {
    if let Some(record) = object.data::<Record>() {
        return Some(action(&mut record.0.borrow_mut()));
    }
    if let Some(event) = object.data::<Event>() {
        return event.secret.borrow_mut().as_mut().map(action);
    }
    if let Some(listing) = object.data::<Listing>() {
        return listing.secret.borrow_mut().as_mut().map(action);
    }
    object.data::<Target>()?.with_secret(action)
}

/// Todo lo que guarda un objeto.
fn all(object: &Object) -> Option<Secret> {
    with(object, |secret| secret.clone())
}

/// Lo guardado en el puesto `index`, si el objeto es de esa clase y tiene tantos.
fn find(value: &Value, brand: &JsString, index: usize) -> Option<Value> {
    with(value.as_object()?, |secret| secret.values.get(index).filter(|_| secret.is_of(brand)).cloned())?
}

/// Lo mismo, para Rust.
pub(super) fn read(value: &Value, class: &str, index: usize) -> Option<Value> {
    // Casi todo lo que se mira es un nodo, que no guarda nada de esto.
    let object = value.as_object()?;
    if object.data::<Target>().is_some_and(|target| target.node().is_some()) {
        return None;
    }
    find(value, &JsString::new(class), index)
}

/// Lo mismo, si son números.
fn numbers<const N: usize>(value: &Value, brand: &JsString) -> Option<[f64; N]> {
    let mut out = [0.0; N];
    for (i, number) in out.iter_mut().enumerate() {
        *number = find(value, brand, i)?.as_number()?;
    }
    Some(out)
}

fn brand(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<JsString> {
    args.arg(index).to_js_string(ctx)
}

fn place(args: &[Value], index: usize) -> usize {
    args.arg(index).as_number().map_or(0, |n| n as usize)
}

/// Estas no van al mundo de su primer argumento, como las demás: lo guardado se lee igual desde cualquiera.
pub(super) const SECRETS: &[(&str, NativeFn)] = &[
    ("store", |ctx, _, args| {
        // `store(objeto, clases, valor)`: lo guarda, en lugar de lo que hubiera.
        let brand = brand(ctx, args, 1)?;
        if let Some(object) = args.arg(0).as_object() {
            put(object, Secret { brand, values: Rc::new([args.arg(2).clone()]) });
        }
        Ok(args.arg(0).clone())
    }),
    ("peek", |ctx, _, args| {
        // `peek(objeto, clase, puesto)`: lo guardado, o `undefined` si no es de esa clase.
        let brand = brand(ctx, args, 1)?;
        Ok(find(args.arg(0), &brand, place(args, 2)).unwrap_or_default())
    }),
    ("need", |ctx, _, args| {
        // Lo mismo, para el `this` de un método: si no es de esa clase, falla como en los navegadores.
        let brand = brand(ctx, args, 1)?;
        find(args.arg(0), &brand, place(args, 2)).ok_or_else(|| ctx.type_error("Illegal invocation"))
    }),
    ("change", |ctx, _, args| {
        // `change(objeto, clase, puesto, valor)`: cambia uno de los que hay.
        let (brand, index) = (brand(ctx, args, 1)?, place(args, 2));
        let change = |secret: &mut Secret| {
            (index < secret.values.len() && secret.is_of(&brand))
                .then(|| std::mem::replace(&mut Rc::make_mut(&mut secret.values)[index], args.arg(3).clone()))
        };
        if args.arg(0).as_object().and_then(|object| with(object, change)).flatten().is_none() {
            return Err(ctx.type_error("Illegal invocation"));
        }
        Ok(Value::Undefined)
    }),
    ("extend", |ctx, _, args| {
        // `extend(objeto, clases, lista)`: los añade detrás de los que tuviera.
        let brand = brand(ctx, args, 1)?;
        let (Some(object), Some(list)) = (args.arg(0).as_object(), args.arg(2).as_object()) else {
            return Ok(Value::Undefined);
        };
        let mut values = all(object).map(|secret| secret.values.to_vec()).unwrap_or_default();
        for i in 0..list.get(ctx, "length")?.to_uint32(ctx)? {
            values.push(list.get(ctx, i)?);
        }
        put(object, Secret { brand, values: values.into() });
        Ok(Value::Undefined)
    }),
    ("contents", |ctx, _, args| {
        // De qué clase es un objeto y todo lo que guarda, para copiarlo. `undefined` si no guarda nada.
        let Some(secret) = args.arg(0).as_object().and_then(all) else { return Ok(Value::Undefined) };
        let brand = secret.brand.to_std_string();
        let mut list = vec![brand.split(' ').next().unwrap_or_default().into()];
        list.extend(secret.values.iter().cloned());
        Ok(ctx.new_array(list).into())
    }),
    ("record", |ctx, _, args| {
        // `record(prototipo, clases, ...valores)`: un objeto nuevo.
        let brand = brand(ctx, args, 1)?;
        let Some(prototype) = args.arg(0).as_object() else { return Ok(Value::Undefined) };
        let values = args.get(2..).unwrap_or_default().into();
        Ok(record(ctx, prototype, Secret { brand, values }).into())
    }),
    ("fields", |ctx, _, args| {
        // `fields(prototipo, clase, nombres, desde)`: una propiedad de solo leer para cada puesto.
        let (brand, first) = (brand(ctx, args, 1)?, place(args, 3));
        let (Some(prototype), Some(names)) = (args.arg(0).as_object(), args.arg(2).as_object()) else {
            return Ok(Value::Undefined);
        };
        let count = names.get(ctx, "length")?.to_uint32(ctx)?;
        for i in 0..count {
            let name = names.get(ctx, i)?.to_js_string(ctx)?;
            let (brand, index) = (brand.clone(), first + i as usize);
            let get = ctx.new_closure(&format!("get {name}"), 0, move |ctx, this, _| {
                find(this, &brand, index).ok_or_else(|| ctx.type_error("Illegal invocation"))
            });
            prototype.define_property(ctx, &name, getter(get))?;
        }
        Ok(Value::Undefined)
    }),
    ("agentOf", |ctx, _, args| {
        // `agentOf(prototipo, clase)`: su `userAgent`, que se lee mucho.
        let brand = brand(ctx, args, 1)?;
        let Some(prototype) = args.arg(0).as_object() else { return Ok(Value::Undefined) };
        let get = ctx.new_closure("get userAgent", 0, move |ctx, this, _| {
            find(this, &brand, 0).ok_or_else(|| ctx.type_error("Illegal invocation"))?;
            Ok(world(ctx).core.borrow().user_agent().into())
        });
        prototype.define_property(ctx, "userAgent", getter(get))?;
        Ok(Value::Undefined)
    }),
    ("rectEdges", |ctx, _, args| {
        // Los bordes de un `DOMRectReadOnly`, que salen de sus medidas aunque sean negativas.
        let Some(prototype) = args.arg(0).as_object() else { return Ok(Value::Undefined) };
        let brand = JsString::new("DOMRectReadOnly");
        let edges: [(&str, fn([f64; 4]) -> f64); 4] = [
            ("top", |[_, y, _, height]| lesser(y, y + height)),
            ("right", |[x, _, width, _]| -lesser(-x, -(x + width))),
            ("bottom", |[_, y, _, height]| -lesser(-y, -(y + height))),
            ("left", |[x, _, width, _]| lesser(x, x + width)),
        ];
        for (name, edge) in edges {
            let brand = brand.clone();
            let get = ctx.new_closure(&format!("get {name}"), 0, move |ctx, this, _| {
                let sides = numbers(this, &brand).ok_or_else(|| ctx.type_error("Illegal invocation"))?;
                Ok(edge(sides).into())
            });
            prototype.define_property(ctx, name, getter(get))?;
        }
        Ok(Value::Undefined)
    }),
];

/// Una propiedad que solo se lee, como las de las interfaces del navegador.
fn getter(get: Object) -> Property {
    Property::Accessor { get: Some(get), set: None, attrs: Attrs::ENUMERABLE.with(Attrs::CONFIGURABLE) }
}

/// `Math.min`: si alguno no es un número, el resultado tampoco.
fn lesser(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}
