//! `Set`.

use std::cell::RefCell;
use std::rc::Rc;

use super::map::{CollectionIterator, Wanted};
use super::table::{Cursor, Table};
use crate::iteration::IteratorRecord;
use crate::object::{NativeData, Object};
use crate::{Args, Context, Forker, JsResult, Trace, Tracer, Value};

/// Contenido de un `Set`: una tabla en la que cada valor es también su clave.
#[derive(Default)]
pub(crate) struct SetData(pub(crate) RefCell<Table>);

impl Trace for SetData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for SetData {
    fn class_name(&self) -> &'static str {
        "Set"
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        Some(Rc::new(SetData(RefCell::new(self.0.borrow().fork(forker)))))
    }
}

fn insert(table: &mut Table, value: &Value) {
    if !table.has(value) {
        let value = if value.as_number() == Some(0.0) { Value::Int(0) } else { value.clone() };
        table.set(value.clone(), value);
    }
}

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.set, &intrinsics.set_prototype, "Set", 0, construct);
    super::install_species(ctx, &intrinsics.set);
    let iterator_key = ctx.names().symbol_iterator.clone();
    ctx.define(&intrinsics.set_prototype)
        .method("has", 1, |ctx, this, args| {
            let set = ctx.this_data::<SetData>(this, "Set.prototype.has")?;
            let found = set.0.borrow().has(args.arg(0));
            Ok(Value::Bool(found))
        })
        .method("add", 1, |ctx, this, args| {
            let set = ctx.this_data::<SetData>(this, "Set.prototype.add")?;
            insert(&mut set.0.borrow_mut(), args.arg(0));
            Ok(this.clone())
        })
        .method("delete", 1, |ctx, this, args| {
            let set = ctx.this_data::<SetData>(this, "Set.prototype.delete")?;
            let old = set.0.borrow_mut().remove(args.arg(0));
            Ok(Value::Bool(old.is_some()))
        })
        .method("difference", 1, difference)
        .method("clear", 0, |ctx, this, _| {
            let set = ctx.this_data::<SetData>(this, "Set.prototype.clear")?;
            let old = set.0.borrow_mut().clear();
            drop(old);
            Ok(Value::Undefined)
        })
        .method("entries", 0, |ctx, this, _| iterator(ctx, this, Wanted::Entries, "Set.prototype.entries"))
        .method("forEach", 1, for_each)
        .method("intersection", 1, intersection)
        .method("isSubsetOf", 1, is_subset_of)
        .method("isSupersetOf", 1, is_superset_of)
        .method("isDisjointFrom", 1, is_disjoint_from)
        .getter("size", |ctx, this, _| {
            let set = ctx.this_data::<SetData>(this, "get Set.prototype.size")?;
            let size = set.0.borrow().len();
            Ok(Value::from(size))
        })
        .method("symmetricDifference", 1, symmetric_difference)
        .method("union", 1, union)
        .method("values", 0, |ctx, this, _| iterator(ctx, this, Wanted::Values, "Set.prototype.values"))
        .alias("keys", "values")
        .tag("Set")
        .alias(&iterator_key, "values");
    let iterator = &intrinsics.set_iterator_prototype;
    iterator.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(iterator).intrinsic("next", &intrinsics.set_iterator_next, 0, next).tag("Set Iterator");
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new("Set")?;
    let object = ctx.construct_with(|i| &i.set_prototype, SetData::default())?;
    if args.arg(0).is_nullish() {
        return Ok(Value::Object(object));
    }
    let this = Value::Object(object.clone());
    let key = ctx.names().add.clone();
    let adder = this.required_method(ctx, &key)?;
    let original = ctx.realm().intrinsics().set_prototype.get(ctx, &key)?;
    let is_original = matches!(&original, Value::Object(original) if *original == adder);
    let set = object.data::<SetData>();
    ctx.iterate(args.arg(0), |ctx, item| {
        if let (true, Some(set)) = (is_original, &set) {
            insert(&mut set.0.borrow_mut(), &item);
            return Ok(());
        }
        adder.call(ctx, &this, &[item]).map(drop)
    })?;
    Ok(this)
}

fn for_each(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let set = ctx.this_data::<SetData>(this, "Set.prototype.forEach")?;
    let callback = ctx.callable(args.arg(0))?;
    let mut cursor = Cursor::default();
    loop {
        let entry = set.0.borrow().next(&mut cursor);
        let Some((key, value)) = entry else { return Ok(Value::Undefined) };
        callback.call(ctx, args.arg(1), &[value, key, this.clone()])?;
    }
}

fn iterator(ctx: &mut Context, this: &Value, wanted: Wanted, method: &str) -> JsResult {
    ctx.this_data::<SetData>(this, method)?;
    let Value::Object(set) = this else { return Ok(Value::Undefined) };
    let proto = ctx.realm().intrinsics().set_iterator_prototype.clone();
    Ok(Value::Object(ctx.new_object_with(&proto, CollectionIterator::new(set, wanted, "Set Iterator"))))
}

/// El siguiente elemento de un `Set`, para sus iteradores.
pub(crate) fn next_entry(set: &Object, cursor: &mut Cursor) -> Option<(Value, Value)> {
    set.data::<SetData>()?.0.borrow().next(cursor)
}

/// Avanza un iterador de `Set` sin crear `{value, done}`.
pub(crate) fn step(ctx: &mut Context, iterator: &Object) -> Option<JsResult<Option<Value>>> {
    let data = iterator.data::<CollectionIterator>().filter(|data| data.class_name() == "Set Iterator")?;
    Some(Ok(data.advance(ctx, next_entry)))
}

fn next(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let Some(step) = this.as_object().and_then(|iterator| step(ctx, iterator)) else {
        let what = ctx.describe(this);
        return Err(
            ctx.type_error(format!("Method Set Iterator.prototype.next called on incompatible receiver {what}"))
        );
    };
    let value = step?;
    let done = value.is_none();
    Ok(ctx.iter_result_object(value.unwrap_or_default(), done))
}

// ---------------------------------------------------------------------- operaciones entre conjuntos

/// El otro conjunto de una operación: cualquier objeto con `size`, `has` y `keys`.
struct Other {
    object: Value,
    size: f64,
    has: Object,
    keys: Object,
}

impl Other {
    /// `GetSetRecord`. `method` es el nombre de quien lo pide.
    fn new(ctx: &mut Context, value: &Value, method: &str) -> JsResult<Other> {
        let Value::Object(object) = value else {
            return Err(ctx.type_error(format!("{method} argument must be an object")));
        };
        let names = ctx.names();
        let size = object.get(ctx, &names.size)?.to_number(ctx)?;
        if size.is_nan() {
            return Err(ctx.type_error("The .size property is NaN"));
        }
        let size = size.trunc();
        if size < 0.0 {
            return Err(ctx.range_error(format!("'{size}' is an invalid size")));
        }
        let has = object.get(ctx, &names.has)?;
        let has = function_or(ctx, has, "has")?;
        let keys = object.get(ctx, &names.keys)?;
        let keys = function_or(ctx, keys, "keys")?;
        Ok(Other { object: value.clone(), size, has, keys })
    }

    fn contains(&self, ctx: &mut Context, value: &Value) -> JsResult<bool> {
        Ok(self.has.call(ctx, &self.object, std::slice::from_ref(value))?.to_boolean())
    }

    fn iterate(&self, ctx: &mut Context) -> JsResult<IteratorRecord> {
        match self.keys.call(ctx, &self.object, &[])? {
            Value::Object(iterator) => {
                let record = IteratorRecord::direct(ctx, iterator)?;
                function_or(ctx, record.next.clone(), "next")?;
                Ok(record)
            }
            _ => Err(ctx.type_error("Result of the keys method is not an object")),
        }
    }
}

/// Lo que se ha leído de la propiedad `name`, que tiene que ser una función.
fn function_or(ctx: &mut Context, found: Value, name: &str) -> JsResult<Object> {
    match found {
        Value::Object(function) if function.is_callable() => Ok(function),
        _ => Err(ctx.type_error(format!("string \"{name}\" is not a function"))),
    }
}

/// Los dos conjuntos de una operación.
fn operands(ctx: &mut Context, this: &Value, args: &[Value], method: &str) -> JsResult<(Rc<SetData>, Other)> {
    let set = ctx.this_data::<SetData>(this, method)?;
    let other = Other::new(ctx, args.arg(0), method)?;
    Ok((set, other))
}

fn new_set(ctx: &mut Context, table: Table) -> Value {
    let proto = ctx.realm().intrinsics().set_prototype.clone();
    Value::Object(ctx.new_object_with(&proto, SetData(RefCell::new(table))))
}

fn union(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (set, other) = operands(ctx, this, args, "Set.prototype.union")?;
    let mut keys = other.iterate(ctx)?;
    let mut result = set.0.borrow().clone();
    while let Some(key) = keys.next(ctx)? {
        insert(&mut result, &key);
    }
    Ok(new_set(ctx, result))
}

fn intersection(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (set, other) = operands(ctx, this, args, "Set.prototype.intersection")?;
    let mut result = Table::default();
    let size = set.0.borrow().len();
    if size as f64 <= other.size {
        let mut cursor = Cursor::default();
        loop {
            let entry = set.0.borrow().next(&mut cursor);
            let Some((key, _)) = entry else { break };
            if other.contains(ctx, &key)? {
                insert(&mut result, &key);
            }
        }
    } else {
        let mut keys = other.iterate(ctx)?;
        while let Some(key) = keys.next(ctx)? {
            if set.0.borrow().has(&key) {
                insert(&mut result, &key);
            }
        }
    }
    Ok(new_set(ctx, result))
}

fn difference(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (set, other) = operands(ctx, this, args, "Set.prototype.difference")?;
    let mut result = set.0.borrow().clone();
    if result.len() as f64 <= other.size {
        // `has` puede cambiar este conjunto, pero aquí la norma recorre la copia.
        let mut cursor = Cursor::default();
        loop {
            let entry = result.next(&mut cursor);
            let Some((key, _)) = entry else { break };
            if other.contains(ctx, &key)? {
                result.remove(&key);
            }
        }
    } else {
        let mut keys = other.iterate(ctx)?;
        while let Some(key) = keys.next(ctx)? {
            result.remove(&key);
        }
    }
    Ok(new_set(ctx, result))
}

fn symmetric_difference(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (set, other) = operands(ctx, this, args, "Set.prototype.symmetricDifference")?;
    let mut keys = other.iterate(ctx)?;
    let mut result = set.0.borrow().clone();
    while let Some(key) = keys.next(ctx)? {
        // Lo que cuenta es si está en el conjunto original, no en el resultado: `keys` puede repetir.
        if set.0.borrow().has(&key) {
            result.remove(&key);
        } else {
            insert(&mut result, &key);
        }
    }
    Ok(new_set(ctx, result))
}

fn is_subset_of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (set, other) = operands(ctx, this, args, "Set.prototype.isSubsetOf")?;
    let size = set.0.borrow().len();
    if size as f64 > other.size {
        return Ok(Value::Bool(false));
    }
    let mut cursor = Cursor::default();
    loop {
        let entry = set.0.borrow().next(&mut cursor);
        let Some((key, _)) = entry else { return Ok(Value::Bool(true)) };
        if !other.contains(ctx, &key)? {
            return Ok(Value::Bool(false));
        }
    }
}

fn is_superset_of(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (set, other) = operands(ctx, this, args, "Set.prototype.isSupersetOf")?;
    let size = set.0.borrow().len();
    if (size as f64) < other.size {
        return Ok(Value::Bool(false));
    }
    let mut keys = other.iterate(ctx)?;
    while let Some(key) = keys.next(ctx)? {
        if !set.0.borrow().has(&key) {
            return keys.close(ctx, Ok(Value::Bool(false)));
        }
    }
    Ok(Value::Bool(true))
}

fn is_disjoint_from(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let (set, other) = operands(ctx, this, args, "Set.prototype.isDisjointFrom")?;
    let size = set.0.borrow().len();
    if size as f64 <= other.size {
        let mut cursor = Cursor::default();
        loop {
            let entry = set.0.borrow().next(&mut cursor);
            let Some((key, _)) = entry else { return Ok(Value::Bool(true)) };
            if other.contains(ctx, &key)? {
                return Ok(Value::Bool(false));
            }
        }
    }
    let mut keys = other.iterate(ctx)?;
    while let Some(key) = keys.next(ctx)? {
        if set.0.borrow().has(&key) {
            return keys.close(ctx, Ok(Value::Bool(false)));
        }
    }
    Ok(Value::Bool(true))
}
