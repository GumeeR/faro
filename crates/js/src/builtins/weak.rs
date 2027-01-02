//! `WeakMap`, `WeakSet`, `WeakRef` y `FinalizationRegistry`: referencias que no mantienen vivo a nada.
//!
//! Los valores de un `WeakMap` no están en el mapa, sino en cada clave, apuntados con el número del mapa. Así una clave que
//! muere se lleva los suyos, y el recolector sabe que un valor solo vive si viven su clave y su mapa.

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::object::for_each_entry;
use crate::jobs::Job;
use crate::memory::Reservation;
use crate::object::{NativeData, Object, WeakObject};
use crate::symbol::{SymbolInner, SymbolKind};
use crate::{Args, Context, Forker, JsResult, Symbol, Trace, Tracer, Value};

/// Un `WeakMap` o un `WeakSet`.
struct WeakTable {
    id: u64,
    is_set: bool,
}

impl Trace for WeakTable {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.weak_map(self.id);
    }
}

impl NativeData for WeakTable {
    fn class_name(&self) -> &'static str {
        if self.is_set { "WeakSet" } else { "WeakMap" }
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        Some(Rc::new(WeakTable { id: forker.weak_map(self.id), is_set: self.is_set }))
    }
}

/// `CanBeHeldWeakly`: objetos y símbolos que no se puedan volver a crear con el mismo texto.
fn can_be_weak(value: &Value) -> bool {
    match value {
        Value::Object(_) => true,
        Value::Symbol(symbol) => symbol.kind() != SymbolKind::Registered,
        _ => false,
    }
}

/// Hace algo con los valores que tiene apuntados una clave.
fn with_entries<T>(key: &Value, create: bool, action: impl FnOnce(&mut HashMap<u64, Value>) -> T) -> Option<T> {
    match key {
        Value::Object(object) => {
            let rare = if create { object.rare() } else { object.existing_rare()? };
            Some(action(&mut rare.borrow_mut().weak_entries))
        }
        Value::Symbol(symbol) => Some(action(&mut symbol.inner().weak_entries.borrow_mut())),
        _ => None,
    }
}

impl WeakTable {
    fn get(&self, key: &Value) -> Option<Value> {
        with_entries(key, false, |entries| entries.get(&self.id).cloned()).flatten()
    }

    fn set(&self, key: &Value, value: Value) {
        let old = with_entries(key, true, |entries| entries.insert(self.id, value));
        drop(old);
    }

    fn remove(&self, key: &Value) -> bool {
        with_entries(key, false, |entries| entries.remove(&self.id)).flatten().is_some()
    }
}

pub(super) fn install(ctx: &mut Context) {
    install_map(ctx);
    install_set(ctx);
    install_ref(ctx);
    install_registry(ctx);
}

fn install_map(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.weak_map, &intrinsics.weak_map_prototype, "WeakMap", 0, |ctx, _, args| {
        ctx.require_new("WeakMap")?;
        let id = ctx.heap().unique_id();
        let map = ctx.construct_with(|i| &i.weak_map_prototype, WeakTable { id, is_set: false })?;
        if !args.arg(0).is_nullish() {
            let this = Value::Object(map.clone());
            let key = ctx.names().set.clone();
            let adder = this.required_method(ctx, &key)?;
            for_each_entry(ctx, args.arg(0), |ctx, key, value| adder.call(ctx, &this, &[key, value]).map(drop))?;
        }
        Ok(Value::Object(map))
    });
    ctx.define(&intrinsics.weak_map_prototype)
        .method("delete", 1, |ctx, this, args| {
            let map = table(ctx, this, false, "WeakMap.prototype.delete")?;
            Ok(Value::Bool(map.remove(args.arg(0))))
        })
        .method("get", 1, |ctx, this, args| {
            let map = table(ctx, this, false, "WeakMap.prototype.get")?;
            Ok(map.get(args.arg(0)).unwrap_or_default())
        })
        .method("set", 2, |ctx, this, args| {
            let map = table(ctx, this, false, "WeakMap.prototype.set")?;
            check_key(ctx, args.arg(0), "Invalid value used as weak map key")?;
            map.set(args.arg(0), args.arg(1).clone());
            Ok(this.clone())
        })
        .method("has", 1, |ctx, this, args| {
            let map = table(ctx, this, false, "WeakMap.prototype.has")?;
            Ok(Value::Bool(map.get(args.arg(0)).is_some()))
        })
        .method("getOrInsert", 2, |ctx, this, args| {
            let map = table(ctx, this, false, "WeakMap.prototype.getOrInsert")?;
            check_key(ctx, args.arg(0), "Invalid value used as weak map key")?;
            Ok(map.get(args.arg(0)).unwrap_or_else(|| {
                map.set(args.arg(0), args.arg(1).clone());
                args.arg(1).clone()
            }))
        })
        .method("getOrInsertComputed", 2, |ctx, this, args| {
            let map = table(ctx, this, false, "WeakMap.prototype.getOrInsertComputed")?;
            check_key(ctx, args.arg(0), "Invalid value used as weak map key")?;
            let compute = ctx.callable(args.arg(1))?;
            if let Some(value) = map.get(args.arg(0)) {
                return Ok(value);
            }
            let value = compute.call(ctx, &Value::Undefined, std::slice::from_ref(args.arg(0)))?;
            map.set(args.arg(0), value.clone());
            Ok(value)
        })
        .tag("WeakMap");
}

fn install_set(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.weak_set, &intrinsics.weak_set_prototype, "WeakSet", 0, |ctx, _, args| {
        ctx.require_new("WeakSet")?;
        let id = ctx.heap().unique_id();
        let set = ctx.construct_with(|i| &i.weak_set_prototype, WeakTable { id, is_set: true })?;
        if !args.arg(0).is_nullish() {
            let this = Value::Object(set.clone());
            let key = ctx.names().add.clone();
            let adder = this.required_method(ctx, &key)?;
            ctx.iterate(args.arg(0), |ctx, item| adder.call(ctx, &this, &[item]).map(drop))?;
        }
        Ok(Value::Object(set))
    });
    ctx.define(&intrinsics.weak_set_prototype)
        .method("delete", 1, |ctx, this, args| {
            let set = table(ctx, this, true, "WeakSet.prototype.delete")?;
            Ok(Value::Bool(set.remove(args.arg(0))))
        })
        .method("has", 1, |ctx, this, args| {
            let set = table(ctx, this, true, "WeakSet.prototype.has")?;
            Ok(Value::Bool(set.get(args.arg(0)).is_some()))
        })
        .method("add", 1, |ctx, this, args| {
            let set = table(ctx, this, true, "WeakSet.prototype.add")?;
            check_key(ctx, args.arg(0), "Invalid value used in weak set")?;
            set.set(args.arg(0), Value::Bool(true));
            Ok(this.clone())
        })
        .tag("WeakSet");
}

fn table(ctx: &mut Context, this: &Value, is_set: bool, method: &str) -> JsResult<Rc<WeakTable>> {
    match this.as_object().and_then(Object::data::<WeakTable>).filter(|table| table.is_set == is_set) {
        Some(table) => Ok(table),
        None => {
            let what = ctx.describe(this);
            Err(ctx.type_error(format!("Method {method} called on incompatible receiver {what}")))
        }
    }
}

fn check_key(ctx: &mut Context, key: &Value, message: &str) -> JsResult<()> {
    if can_be_weak(key) { Ok(()) } else { Err(ctx.type_error(message)) }
}

/// Referencia débil a un objeto o a un símbolo.
enum WeakValue {
    Object(WeakObject),
    Symbol(Weak<SymbolInner>),
}

impl WeakValue {
    fn new(value: &Value) -> Option<WeakValue> {
        match value {
            Value::Object(object) => Some(WeakValue::Object(object.downgrade())),
            Value::Symbol(symbol) if can_be_weak(value) => Some(WeakValue::Symbol(symbol.downgrade())),
            _ => None,
        }
    }

    fn upgrade(&self) -> Option<Value> {
        match self {
            WeakValue::Object(object) => object.upgrade().map(Value::Object),
            WeakValue::Symbol(symbol) => Symbol::upgrade(symbol).map(Value::Symbol),
        }
    }

    fn is(&self, value: &Value) -> bool {
        self.upgrade().is_some_and(|own| own.strict_equals(value))
    }
}

/// Un `WeakRef`.
pub(crate) struct WeakRefData(WeakValue);

impl Trace for WeakRefData {
    fn trace(&self, _: &mut Tracer<'_>) {}
}

impl NativeData for WeakRefData {
    fn class_name(&self) -> &'static str {
        "WeakRef"
    }
}

impl WeakRefData {
    pub(crate) fn target(&self) -> Option<Value> {
        self.0.upgrade()
    }
}

fn install_ref(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.weak_ref, &intrinsics.weak_ref_prototype, "WeakRef", 1, |ctx, _, args| {
        ctx.require_new("WeakRef")?;
        let Some(target) = WeakValue::new(args.arg(0)) else {
            return Err(ctx.type_error("WeakRef: invalid target"));
        };
        ctx.jobs.keep(args.arg(0));
        ctx.construct_with(|i| &i.weak_ref_prototype, WeakRefData(target)).map(Value::Object)
    });
    ctx.define(&intrinsics.weak_ref_prototype)
        .method("deref", 0, |ctx, this, _| {
            let target = ctx.this_data::<WeakRefData>(this, "WeakRef.prototype.deref")?.target();
            if let Some(target) = &target {
                ctx.jobs.keep(target);
            }
            Ok(target.unwrap_or_default())
        })
        .tag("WeakRef");
}

/// Un `FinalizationRegistry`.
struct Registry {
    cleanup: Object,
    cells: RefCell<HashMap<u64, Cell>>,
}

/// Lo que hay que hacer cuando muera un objeto.
struct Cell {
    held: Value,
    token: Option<WeakValue>,
    _memory: Reservation,
}

impl Trace for Registry {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.cleanup.trace(tracer);
        if let Ok(cells) = self.cells.try_borrow() {
            cells.values().for_each(|cell| cell.held.trace(tracer));
        }
    }
}

impl NativeData for Registry {
    fn class_name(&self) -> &'static str {
        "FinalizationRegistry"
    }
}

fn install_registry(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    let (constructor, prototype) = (&intrinsics.finalization_registry, &intrinsics.finalization_registry_prototype);
    ctx.install_constructor(constructor, prototype, "FinalizationRegistry", 1, |ctx, _, args| {
        ctx.require_new("FinalizationRegistry")?;
        let Some(cleanup) = args.arg(0).as_callable().cloned() else {
            return Err(ctx.type_error("FinalizationRegistry: cleanup must be callable"));
        };
        let registry = Registry { cleanup, cells: RefCell::default() };
        ctx.construct_with(|i| &i.finalization_registry_prototype, registry).map(Value::Object)
    });
    ctx.define(prototype)
        .method("register", 2, register)
        .method("unregister", 1, |ctx, this, args| {
            let registry = ctx.this_data::<Registry>(this, "FinalizationRegistry.prototype.unregister")?;
            let token = args.arg(0);
            if !can_be_weak(token) {
                let what = ctx.describe(token);
                return Err(ctx.type_error(format!("Invalid unregisterToken ('{what}')")));
            }
            let mut removed = Vec::new();
            registry.cells.borrow_mut().retain(|_, cell| {
                let matches = cell.token.as_ref().is_some_and(|own| own.is(token));
                if matches {
                    removed.push(std::mem::take(&mut cell.held));
                }
                !matches
            });
            Ok(Value::Bool(!removed.is_empty()))
        })
        .tag("FinalizationRegistry");
}

fn register(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let registry = ctx.this_data::<Registry>(this, "FinalizationRegistry.prototype.register")?;
    let (target, held, token) = (args.arg(0), args.arg(1), args.arg(2));
    if !can_be_weak(target) {
        return Err(ctx.type_error("FinalizationRegistry.prototype.register: invalid target"));
    }
    if target.same_value(held) {
        return Err(ctx.type_error("FinalizationRegistry.prototype.register: target and holdings must not be same"));
    }
    if !token.is_undefined() && !can_be_weak(token) {
        let what = ctx.describe(token);
        return Err(ctx.type_error(format!("Invalid unregisterToken ('{what}')")));
    }
    let id = ctx.heap().unique_id();
    let Value::Object(registry_object) = this else { return Ok(Value::Undefined) };
    match target {
        Value::Object(target) => {
            target.rare().borrow_mut().finalizers.push(registry_object, id);
        }
        Value::Symbol(target) => target.inner().finalizers.borrow_mut().push(registry_object, id),
        _ => {}
    }
    let _memory = Reservation::new(4 * size_of::<Cell>());
    registry.cells.borrow_mut().insert(id, Cell { held: held.clone(), token: WeakValue::new(token), _memory });
    Ok(Value::Undefined)
}

/// Pone en cola las llamadas a los `FinalizationRegistry` cuyos objetos han muerto.
pub(crate) fn queue_finalizers(ctx: &mut Context) {
    let finalized = ctx.heap().finalized.take();
    for (registry, id) in finalized {
        let Some(object) = registry.upgrade() else { continue };
        let Some(registry) = object.data::<Registry>() else { continue };
        let cell = registry.cells.borrow_mut().remove(&id);
        if let Some(Cell { held, .. }) = cell {
            let cleanup = registry.cleanup.clone();
            let job = Job::Native(Box::new(move |ctx| cleanup.call(ctx, &Value::Undefined, &[held]).map(drop)));
            let realm = ctx.realm();
            ctx.jobs.push(job, realm);
        }
    }
}
