//! `localStorage` y `sessionStorage`.
//!
//! Cada uno es una copia de lo guardado, que se vuelve a leer si otro documento del mismo origen ha escrito algo mientras tanto.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use faro_base::hash::HashMap;
use faro_js::{Args, Context, JsResult, JsString, NamedAccess, NativeData, Object, Value};

use super::exception;
use super::natives::storage;
use super::world::{World, world};
use crate::embedder::StorageArea;

/// Lo más que puede guardar un origen, en unidades de texto.
const LIMIT: usize = 5 * 1024 * 1024;

struct Storage {
    world: Weak<World>,
    area: StorageArea,
    /// La versión de lo guardado que se ha leído. Nada hasta la primera vez.
    version: Cell<Option<u32>>,
    items: RefCell<Items>,
}

faro_js::no_trace!(Storage);

#[derive(Default)]
struct Items {
    /// En el orden en que se guardaron.
    keys: Vec<JsString>,
    values: HashMap<JsString, JsString>,
    /// Lo que ocupan entre todos.
    size: usize,
}

impl Items {
    fn insert(&mut self, key: JsString, value: JsString) {
        self.size += value.len();
        match self.values.insert(key.clone(), value) {
            Some(old) => self.size -= old.len(),
            None => {
                self.size += key.len();
                self.keys.push(key);
            }
        }
    }

    fn remove(&mut self, key: &JsString) -> bool {
        let Some(old) = self.values.remove(key) else { return false };
        self.size -= key.len() + old.len();
        self.keys.retain(|known| known != key);
        true
    }
}

impl Storage {
    /// Hace algo con lo que hay guardado ahora.
    fn with<T>(&self, action: impl FnOnce(&mut Items) -> T) -> T {
        let world = self.world.upgrade();
        let version = world.as_ref().map_or(0, |world| world.place.tree.storage_version.get());
        if self.version.replace(Some(version)) != Some(version)
            && let Some((embedder, origin)) = world.as_ref().and_then(|world| storage(world))
        {
            let mut items = Items::default();
            for (key, value) in embedder.load_storage(&origin, self.area) {
                items.insert(JsString::new(&key), JsString::new(&value));
            }
            self.items.replace(items);
        }
        action(&mut self.items.borrow_mut())
    }

    /// Guarda lo que hay, y avisa a los demás documentos del mismo origen de que tienen que volver a leerlo.
    fn save(&self) {
        let Some(world) = self.world.upgrade() else { return };
        let Some((embedder, origin)) = storage(&world) else { return };
        let all = {
            let items = self.items.borrow();
            items.keys.iter().map(|key| (key.to_std_string(), items.values[key].to_std_string())).collect()
        };
        embedder.save_storage(&origin, self.area, all);
        let version = &world.place.tree.storage_version;
        version.set(version.get().wrapping_add(1));
        self.version.set(Some(version.get()));
    }

    fn put(&self, ctx: &mut Context, key: JsString, value: JsString) -> JsResult<()> {
        let fits = self.with(|items| {
            let old = items.values.get(&key).map_or(0, |old| key.len() + old.len());
            items.size - old + key.len() + value.len() <= LIMIT
        });
        if !fits {
            let what =
                format!("Failed to execute 'setItem' on 'Storage': Setting the value of '{key}' exceeded the quota.");
            return Err(exception(ctx, "QuotaExceededError", &what));
        }
        self.items.borrow_mut().insert(key, value);
        self.save();
        Ok(())
    }

    fn remove(&self, key: &JsString) {
        if self.with(|items| items.remove(key)) {
            self.save();
        }
    }
}

static NAMED: NamedAccess = NamedAccess {
    names: |_, object| Ok(object.data::<Storage>().map_or(Vec::new(), |own| own.with(|items| items.keys.clone()))),
    get: |_, object, name| {
        Ok(object.data::<Storage>().and_then(|own| own.with(|items| items.values.get(name).cloned())).map(Value::from))
    },
    set: Some(|ctx, object, name, value| {
        let value = value.to_js_string(ctx)?;
        object.data::<Storage>().map_or(Ok(()), |own| own.put(ctx, name.clone(), value))
    }),
    delete: Some(|_, object, name| {
        if let Some(own) = object.data::<Storage>() {
            own.remove(name);
        }
        Ok(())
    }),
    handles: |_| true,
    overrides: false,
    knows: None,
    enumerable: true,
};

impl NativeData for Storage {
    fn class_name(&self) -> &'static str {
        "Storage"
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        Some(&NAMED)
    }
}

/// Lo que es `localStorage` o `sessionStorage` en este documento.
pub(super) fn storage_object(ctx: &mut Context, area: StorageArea) -> Object {
    let world = Rc::downgrade(&world(ctx));
    ctx.new_instance(Storage { world, area, version: Cell::default(), items: RefCell::default() })
}

/// Falla si faltan argumentos.
fn needs(ctx: &mut Context, method: &str, args: &[Value], count: usize) -> JsResult<()> {
    if args.len() >= count {
        return Ok(());
    }
    let plural = if count == 1 { "" } else { "s" };
    let given = args.len();
    Err(ctx.type_error(format!(
        "Failed to execute '{method}' on 'Storage': {count} argument{plural} required, but only {given} present."
    )))
}

pub(super) fn define(ctx: &mut Context) {
    let class = ctx
        .abstract_class::<Storage>("Storage")
        .getter("length", |ctx, this, _| {
            Ok(ctx.receiver::<Storage>(this)?.with(|items| items.keys.len() as u32).into())
        })
        .method("clear", 0, |ctx, this, _| {
            let own = ctx.receiver::<Storage>(this)?;
            if own.with(|items| !std::mem::take(items).keys.is_empty()) {
                own.save();
            }
            Ok(Value::Undefined)
        })
        .method("getItem", 1, |ctx, this, args| {
            let own = ctx.receiver::<Storage>(this)?;
            needs(ctx, "getItem", args, 1)?;
            let key = args.arg(0).to_js_string(ctx)?;
            Ok(own.with(|items| items.values.get(&key).cloned()).map_or(Value::Null, Value::from))
        })
        .method("key", 1, |ctx, this, args| {
            let own = ctx.receiver::<Storage>(this)?;
            needs(ctx, "key", args, 1)?;
            let index = args.arg(0).to_uint32(ctx)? as usize;
            Ok(own.with(|items| items.keys.get(index).cloned()).map_or(Value::Null, Value::from))
        })
        .method("removeItem", 1, |ctx, this, args| {
            let own = ctx.receiver::<Storage>(this)?;
            needs(ctx, "removeItem", args, 1)?;
            own.remove(&args.arg(0).to_js_string(ctx)?);
            Ok(Value::Undefined)
        })
        .method("setItem", 2, |ctx, this, args| {
            let own = ctx.receiver::<Storage>(this)?;
            needs(ctx, "setItem", args, 2)?;
            let (key, value) = (args.arg(0).to_js_string(ctx)?, args.arg(1).to_js_string(ctx)?);
            own.put(ctx, key, value)?;
            Ok(Value::Undefined)
        })
        .finish();
    let global = ctx.global();
    drop(ctx.define(&global).value("Storage", class));
}
