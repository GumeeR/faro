//! `Map`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::object::{for_each_entry, group_into};
use super::table::{Cursor, Table};
use crate::object::{NativeData, Object};
use crate::{Args, Context, Forker, JsResult, Trace, Tracer, Value};

/// Contenido de un `Map`.
#[derive(Default)]
pub(crate) struct MapData(pub(crate) RefCell<Table>);

impl Trace for MapData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for MapData {
    fn class_name(&self) -> &'static str {
        "Map"
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        Some(Rc::new(MapData(RefCell::new(self.0.borrow().fork(forker)))))
    }
}

/// Qué entrega un iterador de una colección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    Keys,
    Values,
    Entries,
}

/// Iterador de un `Map` o de un `Set`. Suelta la colección al terminar: a partir de ahí no vuelve a dar nada.
pub(crate) struct CollectionIterator {
    pub(super) target: RefCell<Option<Object>>,
    pub(super) cursor: Cell<Cursor>,
    pub(crate) wanted: Wanted,
    name: &'static str,
}

impl CollectionIterator {
    pub(super) fn new(target: &Object, wanted: Wanted, name: &'static str) -> CollectionIterator {
        let target = RefCell::new(Some(target.clone()));
        CollectionIterator { target, cursor: Cell::default(), wanted, name }
    }

    /// Avanza. `table` da la tabla de la colección.
    pub(super) fn advance(
        &self,
        ctx: &mut Context,
        next: impl FnOnce(&Object, &mut Cursor) -> Option<(Value, Value)>,
    ) -> Option<Value> {
        let target = self.target.borrow().clone()?;
        let mut cursor = self.cursor.get();
        let entry = next(&target, &mut cursor);
        self.cursor.set(cursor);
        let Some((key, value)) = entry else {
            let old = self.target.take();
            drop(old);
            return None;
        };
        Some(match self.wanted {
            Wanted::Keys => key,
            Wanted::Values => value,
            Wanted::Entries => Value::Object(ctx.new_array_of([key, value].into_iter())),
        })
    }

    /// Lo que queda por entregar, sin avanzar. Es para el inspector.
    pub(crate) fn peek(&self, next: impl Fn(&Object, &mut Cursor) -> Option<(Value, Value)>) -> Vec<(Value, Value)> {
        let Some(target) = self.target.borrow().clone() else { return Vec::new() };
        let mut cursor = self.cursor.get();
        std::iter::from_fn(|| next(&target, &mut cursor)).collect()
    }
}

impl Trace for CollectionIterator {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.target.trace(tracer);
    }
}

impl NativeData for CollectionIterator {
    fn class_name(&self) -> &'static str {
        self.name
    }
}

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.map, &intrinsics.map_prototype, "Map", 0, construct);
    ctx.define(&intrinsics.map).method("groupBy", 2, group_by);
    super::install_species(ctx, &intrinsics.map);
    let iterator_key = ctx.names().symbol_iterator.clone();
    ctx.define(&intrinsics.map_prototype)
        .method("get", 1, |ctx, this, args| {
            let map = ctx.this_data::<MapData>(this, "Map.prototype.get")?;
            let value = map.0.borrow().get(args.arg(0)).cloned();
            Ok(value.unwrap_or_default())
        })
        .method("set", 2, |ctx, this, args| {
            let map = ctx.this_data::<MapData>(this, "Map.prototype.set")?;
            let old = map.0.borrow_mut().set(args.arg(0).clone(), args.arg(1).clone());
            drop(old);
            Ok(this.clone())
        })
        .method("has", 1, |ctx, this, args| {
            let map = ctx.this_data::<MapData>(this, "Map.prototype.has")?;
            let found = map.0.borrow().has(args.arg(0));
            Ok(Value::Bool(found))
        })
        .method("delete", 1, |ctx, this, args| {
            let map = ctx.this_data::<MapData>(this, "Map.prototype.delete")?;
            let old = map.0.borrow_mut().remove(args.arg(0));
            Ok(Value::Bool(old.is_some()))
        })
        .method("clear", 0, |ctx, this, _| {
            let map = ctx.this_data::<MapData>(this, "Map.prototype.clear")?;
            let old = map.0.borrow_mut().clear();
            drop(old);
            Ok(Value::Undefined)
        })
        .method("entries", 0, |ctx, this, _| iterator(ctx, this, Wanted::Entries, "Map.prototype.entries"))
        .method("forEach", 1, for_each)
        .method("keys", 0, |ctx, this, _| iterator(ctx, this, Wanted::Keys, "Map.prototype.keys"))
        .getter("size", |ctx, this, _| {
            let map = ctx.this_data::<MapData>(this, "get Map.prototype.size")?;
            let size = map.0.borrow().len();
            Ok(Value::from(size))
        })
        .method("values", 0, |ctx, this, _| iterator(ctx, this, Wanted::Values, "Map.prototype.values"))
        .method("getOrInsert", 2, |ctx, this, args| {
            let map = ctx.this_data::<MapData>(this, "Map.prototype.getOrInsert")?;
            let found = map.0.borrow().get(args.arg(0)).cloned();
            Ok(found.unwrap_or_else(|| {
                map.0.borrow_mut().set(args.arg(0).clone(), args.arg(1).clone());
                args.arg(1).clone()
            }))
        })
        .method("getOrInsertComputed", 2, get_or_insert_computed)
        .tag("Map")
        .alias(&iterator_key, "entries");
    let iterator = &intrinsics.map_iterator_prototype;
    iterator.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(iterator).intrinsic("next", &intrinsics.map_iterator_next, 0, next).tag("Map Iterator");
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new("Map")?;
    let object = ctx.construct_with(|i| &i.map_prototype, MapData::default())?;
    if args.arg(0).is_nullish() {
        return Ok(Value::Object(object));
    }
    let this = Value::Object(object.clone());
    let key = ctx.names().set.clone();
    let adder = this.required_method(ctx, &key)?;
    let original = ctx.realm().intrinsics().map_prototype.get(ctx, &key)?;
    let is_original = matches!(&original, Value::Object(original) if *original == adder);
    let map = object.data::<MapData>();
    for_each_entry(ctx, args.arg(0), |ctx, key, value| {
        // Lo normal es que nadie haya cambiado `set`.
        if let (true, Some(map)) = (is_original, &map) {
            let old = map.0.borrow_mut().set(key, value);
            drop(old);
            return Ok(());
        }
        adder.call(ctx, &this, &[key, value]).map(drop)
    })?;
    Ok(this)
}

fn group_by(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let mut places = Table::default();
    let mut groups: Vec<Vec<Value>> = Vec::new();
    group_into(ctx, args, "Map.groupBy", |_, key, item| {
        let at = match places.get(&key) {
            Some(Value::Int(at)) => *at as usize,
            _ => {
                places.set(key, Value::Int(groups.len() as i32));
                groups.push(Vec::new());
                groups.len() - 1
            }
        };
        groups[at].push(item);
        Ok(())
    })?;
    let map = MapData::default();
    for (key, items) in places.keys().into_iter().zip(groups) {
        let items = ctx.new_array(items);
        map.0.borrow_mut().set(key, Value::Object(items));
    }
    let proto = ctx.realm().intrinsics().map_prototype.clone();
    Ok(Value::Object(ctx.new_object_with(&proto, map)))
}

fn get_or_insert_computed(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let map = ctx.this_data::<MapData>(this, "Map.prototype.getOrInsertComputed")?;
    let compute = ctx.callable(args.arg(1))?;
    let key = if args.arg(0).as_number() == Some(0.0) { Value::Int(0) } else { args.arg(0).clone() };
    let found = map.0.borrow().get(&key).cloned();
    if let Some(found) = found {
        return Ok(found);
    }
    let value = compute.call(ctx, &Value::Undefined, std::slice::from_ref(&key))?;
    let old = map.0.borrow_mut().set(key, value.clone());
    drop(old);
    Ok(value)
}

fn for_each(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let map = ctx.this_data::<MapData>(this, "Map.prototype.forEach")?;
    let callback = ctx.callable(args.arg(0))?;
    let mut cursor = Cursor::default();
    loop {
        let entry = map.0.borrow().next(&mut cursor);
        let Some((key, value)) = entry else { return Ok(Value::Undefined) };
        callback.call(ctx, args.arg(1), &[value, key, this.clone()])?;
    }
}

fn iterator(ctx: &mut Context, this: &Value, wanted: Wanted, method: &str) -> JsResult {
    ctx.this_data::<MapData>(this, method)?;
    let Value::Object(map) = this else { return Ok(Value::Undefined) };
    let proto = ctx.realm().intrinsics().map_iterator_prototype.clone();
    Ok(Value::Object(ctx.new_object_with(&proto, CollectionIterator::new(map, wanted, "Map Iterator"))))
}

/// El siguiente elemento de un `Map`, para sus iteradores.
pub(crate) fn next_entry(map: &Object, cursor: &mut Cursor) -> Option<(Value, Value)> {
    map.data::<MapData>()?.0.borrow().next(cursor)
}

/// Avanza un iterador de `Map` sin crear `{value, done}`.
pub(crate) fn step(ctx: &mut Context, iterator: &Object) -> Option<JsResult<Option<Value>>> {
    let data = iterator.data::<CollectionIterator>().filter(|data| data.name == "Map Iterator")?;
    Some(Ok(data.advance(ctx, next_entry)))
}

fn next(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let Some(step) = this.as_object().and_then(|iterator| step(ctx, iterator)) else {
        let what = ctx.describe(this);
        return Err(
            ctx.type_error(format!("Method Map Iterator.prototype.next called on incompatible receiver {what}"))
        );
    };
    let value = step?;
    let done = value.is_none();
    Ok(ctx.iter_result_object(value.unwrap_or_default(), done))
}
