//! `indexedDB` y `caches`: lleva lo que pide la parte de JavaScript al almacén ([`crate::database`]) y trae sus noticias.
//!
//! Las claves y los nombres van como octetos: textos en los que cada unidad es uno. Lo que no se puede hacer se devuelve como un texto con el motivo
//! (`gone`, `exists`, `repeated`, `full`, `disk`) y quien llama decide qué error es.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use faro_js::Object;

use super::*;
use crate::database::{Desk, IndexPlan, Mode, News, Plan, Range, Trouble, Walk};
use crate::js::World;
use crate::js::parcel::Parcel;
use crate::workers::Mail;

/// Lo que puede medir un valor, ya copiado. Es lo mismo que admite Chromium.
const MAX_VALUE: usize = 127 << 20;

/// Lo que se lee de una vez, más o menos.
const MAX_READ: usize = 16 << 20;

/// El nombre de la base donde guarda `caches`. Los de las páginas miden siempre un número par.
const CACHES: &[u8] = b"c";

/// El mostrador de un documento, con un número: a un marco le pueden llegar noticias para el documento que había antes.
pub(crate) struct OwnDesk {
    id: u64,
    desk: Desk,
}

static LAST_DESK: AtomicU64 = AtomicU64::new(0);

/// El mostrador de este documento. Nada si no puede guardar.
fn desk(world: &World) -> Option<Rc<OwnDesk>> {
    if let Some(desk) = &*world.desk.borrow() {
        return Some(desk.clone());
    }
    let site = site_name(world)?;
    let tree = &world.place.tree;
    let (inbox, frame) = (tree.inbox.clone(), world.place.frame.id);
    let id = LAST_DESK.fetch_add(1, Ordering::Relaxed);
    let listener = Arc::new(move |news| inbox.post(Mail::Database { frame, desk: id, news }));
    let own = Rc::new(OwnDesk { id, desk: Desk::new(&tree.vault(), &site, listener) });
    *world.desk.borrow_mut() = Some(own.clone());
    Some(own)
}

/// Un número que ha dado el almacén. Caben de sobra en uno de JavaScript.
fn id(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<u64> {
    Ok(args.arg(index).to_number(ctx)? as u64)
}

fn small(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<u32> {
    args.arg(index).to_uint32(ctx)
}

fn units(text: &JsString) -> Vec<u8> {
    text.view().units().flat_map(u16::to_be_bytes).collect()
}

/// Un nombre: sus unidades, de dos en dos octetos. Así se ordenan como en JavaScript.
fn name(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<Vec<u8>> {
    Ok(units(&args.arg(index).to_js_string(ctx)?))
}

fn name_value(name: &[u8]) -> Value {
    let units: Vec<u16> = name.as_chunks::<2>().0.iter().map(|unit| u16::from_be_bytes(*unit)).collect();
    JsString::from_utf16(&units).into()
}

fn key_value(key: &[u8]) -> Value {
    JsString::from_latin1(key).into()
}

/// (desde, hasta, sin el primero, sin el último), con `undefined` donde no hay límite.
fn range(ctx: &mut Context, args: &[Value], at: usize) -> JsResult<Range> {
    let mut side = |index: usize, open: usize| -> JsResult<Option<(Vec<u8>, bool)>> {
        if args.arg(index).is_undefined() {
            return Ok(None);
        }
        Ok(Some((bytes_arg(ctx, args, index)?, args.arg(open).to_boolean())))
    };
    Ok(Range { lower: side(at, at + 2)?, upper: side(at + 1, at + 3)? })
}

fn trouble_value(ctx: &mut Context, trouble: Trouble) -> Value {
    let (kind, more) = match trouble {
        Trouble::Gone => ("gone", Value::Undefined),
        Trouble::Exists => ("exists", Value::Undefined),
        Trouble::Repeated(name) => ("repeated", name_value(&name)),
        Trouble::Full => ("full", Value::Undefined),
        Trouble::Older(version) => ("older", (version as f64).into()),
        Trouble::Disk(why) => ("disk", why.into()),
    };
    ctx.new_array(vec![kind.into(), more]).into()
}

/// Hace algo en el mostrador. Lo que sale, o el motivo por el que no se puede.
fn attempt<T>(
    ctx: &mut Context,
    work: impl FnOnce(&Desk) -> Result<T, Trouble>,
    show: impl FnOnce(&mut Context, T) -> Value,
) -> JsResult {
    let own = desk(&world(ctx));
    Ok(match own.map_or(Err(Trouble::Gone), |own| work(&own.desk)) {
        Ok(value) => show(ctx, value),
        Err(trouble) => trouble_value(ctx, trouble),
    })
}

fn nothing(_: &mut Context, (): ()) -> Value {
    Value::Undefined
}

/// `[versión, [[número, nombre, ruta, autoincremento, [[número, nombre, ruta, único, múltiple]…]]…]]`.
fn plan_value(ctx: &mut Context, plan: &Plan) -> Value {
    let mut stores = Vec::with_capacity(plan.stores.len());
    for store in &plan.stores {
        let mut indexes = Vec::with_capacity(store.indexes.len());
        for (id, index) in &store.indexes {
            let parts = vec![
                (*id).into(),
                name_value(&index.name),
                index.path.as_str().into(),
                index.is_unique.into(),
                index.is_multiple.into(),
            ];
            indexes.push(ctx.new_array(parts).into());
        }
        let indexes = ctx.new_array(indexes).into();
        let path = store.path.as_str().into();
        let parts = vec![store.id.into(), name_value(&store.name), path, store.is_auto.into(), indexes];
        stores.push(ctx.new_array(parts).into());
    }
    let stores = ctx.new_array(stores).into();
    ctx.new_array(vec![(plan.version as f64).into(), stores]).into()
}

/// Ha pasado algo en el almacén.
pub(crate) fn news(ctx: &mut Context, world: &World, desk: u64, news: News) -> JsResult<()> {
    if world.desk.borrow().as_ref().is_none_or(|own| own.id != desk) {
        return Ok(());
    }
    let number = |id: u64| Value::from(id as f64);
    let version = |version: Option<u64>| version.map_or(Value::Null, number);
    let args = match news {
        News::VersionChange { connection, old, new } => {
            vec!["versionchange".into(), number(connection), number(old), version(new)]
        }
        News::Blocked { request, old, new } => vec!["blocked".into(), number(request), number(old), version(new)],
        News::Opened { request, connection, old, upgrade, plan } => {
            let plan = plan_value(ctx, &plan);
            vec!["opened".into(), number(request), number(connection), number(old), version(upgrade), plan]
        }
        News::Deleted { request, old } => vec!["deleted".into(), number(request), number(old)],
        News::Failed { request, trouble } => {
            vec!["failed".into(), number(request), trouble_value(ctx, trouble)]
        }
        News::Ready { transaction } => vec!["ready".into(), number(transaction)],
        News::Closed { connection } => vec!["closed".into(), number(connection)],
    };
    world.hook(ctx, "databaseNews", &args).map(drop)
}

/// Espera a que no haya nada en marcha, pregunta a `before` qué suceso mandar y a quién, lo manda y le cuenta a `after` cómo ha ido.
fn dispatch_later(world: &World, before: Object, after: Object) {
    world.queue(move |ctx| {
        let pair = before.call(ctx, &Value::Undefined, &[])?;
        let Some(pair) = pair.as_object() else { return Ok(()) };
        let (target, event) = (pair.get(ctx, 0u32)?, pair.get(ctx, 1u32)?);
        let (Some(target), Some(event)) = (target.as_object(), event.as_object()) else { return Ok(()) };
        let world = super::world(ctx);
        let failures = world.failures.get();
        let is_allowed = world.at_rest(ctx, |ctx| event::dispatch_trusted(ctx, target, event));
        let has_failed = world.failures.get() != failures;
        after.call(ctx, &Value::Undefined, &[is_allowed.into(), has_failed.into()]).map(drop)
    });
}

pub(super) const DATABASE: &[(&str, NativeFn)] = &[
    ("dispatchLater", |ctx, _, args| {
        let (before, after) = (ctx.callable(args.arg(0))?, ctx.callable(args.arg(1))?);
        dispatch_later(&world(ctx), before, after);
        Ok(Value::Undefined)
    }),
    ("afterJobs", |ctx, _, args| {
        let work = ctx.callable(args.arg(0))?;
        let world = world(ctx);
        let pulse = world.pulse.clone();
        pulse.endings.borrow_mut().push(Box::new(move |ctx: &mut Context| {
            ctx.at_home(&work, |ctx: &mut Context| {
                let world = super::world(ctx);
                world.call(ctx, &work, &Value::Undefined, &[]);
            });
        }));
        Ok(Value::Undefined)
    }),
    ("setParent", |ctx, _, args| {
        let (child, parent) = (ctx.receiver::<Target>(args.arg(0))?, args.arg(1).as_object().cloned());
        let old = child.parent.replace(parent);
        drop(old);
        Ok(Value::Undefined)
    }),
    ("canStore", |ctx, _, _| Ok(site_name(&world(ctx)).is_some().into())),
    // ------------------------------------------------------------------ claves
    ("numberKey", |ctx, _, args| {
        // Ocho octetos que se ordenan como los números
        let value = args.arg(0).to_number(ctx)? + 0.0;
        let bits = value.to_bits();
        let sorted = if value.is_sign_negative() && value != 0.0 { !bits } else { bits | 1 << 63 };
        Ok(key_value(&sorted.to_be_bytes()))
    }),
    ("keyNumber", |ctx, _, args| {
        let (key, at) = (args.arg(0).to_js_string(ctx)?, small(ctx, args, 1)? as usize);
        let sorted = key.view().units().skip(at).take(8).fold(0u64, |all, unit| all << 8 | u64::from(unit & 255));
        let bits = if sorted >> 63 == 1 { sorted ^ 1 << 63 } else { !sorted };
        Ok(f64::from_bits(bits).into())
    }),
    ("textKey", |ctx, _, args| {
        // Uno, dos o tres octetos por unidad, y un cero al final
        let text = args.arg(0).to_js_string(ctx)?;
        let mut out = Vec::with_capacity(text.view().len() + 1);
        for unit in text.view().units() {
            match unit {
                0..=0x7E => out.push(unit as u8 + 1),
                0x7F..=0x407E => {
                    let rest = unit - 0x7F;
                    out.extend([0x80 | (rest >> 8) as u8, rest as u8]);
                }
                _ => {
                    out.push(0xC0);
                    out.extend(unit.to_be_bytes());
                }
            }
        }
        out.push(0);
        Ok(key_value(&out))
    }),
    ("keyText", |ctx, _, args| {
        // [el texto que empieza ahí, dónde acaba]
        let (key, start) = (args.arg(0).to_js_string(ctx)?, small(ctx, args, 1)? as usize);
        let mut units = key.view().units().skip(start);
        let (mut out, mut at) = (Vec::new(), start);
        loop {
            let first = units.next().unwrap_or(0);
            at += 1;
            let mut next = || {
                at += 1;
                units.next().unwrap_or(0)
            };
            out.push(match first {
                0 => break,
                0x01..=0x7F => first - 1,
                0x80..=0xBF => ((first & 0x3F) << 8 | next()) + 0x7F,
                _ => next() << 8 | next(),
            });
        }
        let text = JsString::from_utf16(&out).into();
        Ok(ctx.new_array(vec![text, (at as f64).into()]).into())
    }),
    // ------------------------------------------------------------------ bases
    ("databaseOpen", |ctx, _, args| {
        // (nombre, versión, si es para borrarla, si es la de `caches`): el número de la petición
        let name = if args.arg(3).to_boolean() { CACHES.to_vec() } else { name(ctx, args, 0)? };
        let version = if args.arg(1).is_undefined() { None } else { Some(id(ctx, args, 1)?) };
        let own = desk(&world(ctx));
        Ok(own.map_or(Value::Undefined, |own| (own.desk.open(&name, version, args.arg(2).to_boolean()) as f64).into()))
    }),
    ("databaseList", |ctx, _, _| {
        let Some(own) = desk(&world(ctx)) else { return Ok(Value::Undefined) };
        let mut list = Vec::new();
        for (name, version) in own.desk.list().into_iter().filter(|(name, _)| **name != *CACHES) {
            list.push(ctx.new_array(vec![name_value(&name), (version as f64).into()]).into());
        }
        Ok(ctx.new_array(list).into())
    }),
    ("databaseClose", |ctx, _, args| {
        let connection = id(ctx, args, 0)?;
        if let Some(own) = desk(&world(ctx)) {
            own.desk.close(connection);
        }
        Ok(Value::Undefined)
    }),
    ("databaseHeard", |ctx, _, args| {
        let connection = id(ctx, args, 0)?;
        if let Some(own) = desk(&world(ctx)) {
            own.desk.heard(connection);
        }
        Ok(Value::Undefined)
    }),
    ("databaseBegin", |ctx, _, args| {
        // (conexión, almacenes, si escribe, si espera al disco): [su número, si puede empezar ya]
        let connection = id(ctx, args, 0)?;
        let mut stores = Vec::new();
        for store in ctx.list_from_iterable(args.arg(1))? {
            stores.push(store.to_uint32(ctx)?);
        }
        let mode = if args.arg(2).to_boolean() { Mode::Write } else { Mode::Read };
        let is_strict = args.arg(3).to_boolean();
        attempt(
            ctx,
            |desk| desk.begin(connection, stores, mode, is_strict).ok_or(Trouble::Gone),
            |ctx, (id, is_ready)| ctx.new_array(vec![(id as f64).into(), is_ready.into()]).into(),
        )
    }),
    ("databaseCommit", |ctx, _, args| {
        let transaction = id(ctx, args, 0)?;
        attempt(ctx, |desk| desk.commit(transaction), nothing)
    }),
    ("databaseAbort", |ctx, _, args| {
        let transaction = id(ctx, args, 0)?;
        if let Some(own) = desk(&world(ctx)) {
            own.desk.abort(transaction);
        }
        Ok(Value::Undefined)
    }),
    // ------------------------------------------------------------------ registros
    ("databasePut", |ctx, _, args| {
        // (transacción, almacén, clave, octetos de la copia, [índice, clave…], si tiene que ser nuevo)
        let (transaction, store, key) = (id(ctx, args, 0)?, small(ctx, args, 1)?, bytes_arg(ctx, args, 2)?);
        let value = bytes_arg(ctx, args, 3)?;
        let mut entries = Vec::new();
        for [index, entry] in ctx.list_from_iterable(args.arg(4))?.as_chunks::<2>().0 {
            entries.push((index.to_uint32(ctx)?, bytes(&entry.to_js_string(ctx)?).into()));
        }
        let is_new = args.arg(5).to_boolean();
        attempt(ctx, |desk| desk.put(transaction, store, &key, value, entries, is_new), nothing)
    }),
    ("databasePack", |ctx, _, args| {
        // Los octetos de una copia o, si son demasiados, cuántos
        let parcel = Parcel::pack(ctx, args.arg(0))?;
        let size = parcel.size();
        Ok(if size > MAX_VALUE { (size as f64).into() } else { key_value(&parcel.to_bytes()) })
    }),
    ("databaseFill", |ctx, _, args| {
        // (transacción, almacén, índice, clave del registro, claves del índice)
        let (transaction, store) = (id(ctx, args, 0)?, small(ctx, args, 1)?);
        let (index, key) = (small(ctx, args, 2)?, bytes_arg(ctx, args, 3)?);
        let mut entries = Vec::new();
        for entry in ctx.list_from_iterable(args.arg(4))? {
            entries.push(bytes(&entry.to_js_string(ctx)?).into());
        }
        attempt(ctx, |desk| desk.fill(transaction, store, index, &key, entries), nothing)
    }),
    ("databaseDelete", |ctx, _, args| {
        let (transaction, store, range) = (id(ctx, args, 0)?, small(ctx, args, 1)?, range(ctx, args, 2)?);
        attempt(ctx, |desk| desk.delete(transaction, store, &range), nothing)
    }),
    ("databaseClear", |ctx, _, args| {
        let (transaction, store) = (id(ctx, args, 0)?, small(ctx, args, 1)?);
        attempt(ctx, |desk| desk.clear(transaction, store), nothing)
    }),
    ("databaseNextKey", |ctx, _, args| {
        let (transaction, store) = (id(ctx, args, 0)?, small(ctx, args, 1)?);
        attempt(
            ctx,
            |desk| desk.next_key(transaction, store),
            |_, next| next.map_or(Value::Null, |next| (next as f64).into()),
        )
    }),
    ("databaseRaiseKey", |ctx, _, args| {
        let (transaction, store, used) = (id(ctx, args, 0)?, small(ctx, args, 1)?, id(ctx, args, 2)?);
        attempt(ctx, |desk| desk.raise_key(transaction, store, used), nothing)
    }),
    ("databaseRows", |ctx, _, args| {
        // (transacción, almacén, índice, límites ×4, al revés | sin repetir ×2 | con valores ×4, clave y registro del último visto, cuántos saltar, cuántos
        // leer): `[clave, registro, copia…]`. Puede devolver menos de los que haya, pero no ninguno.
        let transaction = id(ctx, args, 0)?;
        let (store, index, range) = (small(ctx, args, 1)?, small(ctx, args, 2)?, range(ctx, args, 3)?);
        let flags = small(ctx, args, 7)?;
        let after =
            if args.arg(8).is_undefined() { None } else { Some((bytes_arg(ctx, args, 8)?, bytes_arg(ctx, args, 9)?)) };
        let walk = Walk {
            store,
            index,
            range: &range,
            is_back: flags & 1 != 0,
            is_unique: flags & 2 != 0,
            wants_values: flags & 4 != 0,
            after,
            skip: small(ctx, args, 10)? as usize,
            most: small(ctx, args, 11)? as usize,
            room: MAX_READ,
        };
        attempt(
            ctx,
            |desk| desk.rows(transaction, &walk),
            |ctx, rows| {
                let mut out = Vec::with_capacity(rows.len() * 3);
                for row in rows {
                    let parcel = row.value.and_then(|bytes| Parcel::from_bytes(&bytes));
                    let value = parcel.map_or(Value::Undefined, |parcel| parcel.unpack(ctx).into());
                    out.extend([key_value(&row.key), key_value(&row.primary), value]);
                }
                ctx.new_array(out).into()
            },
        )
    }),
    ("databaseCount", |ctx, _, args| {
        let transaction = id(ctx, args, 0)?;
        let (store, index, range) = (small(ctx, args, 1)?, small(ctx, args, 2)?, range(ctx, args, 3)?);
        attempt(ctx, |desk| desk.count(transaction, store, index, &range), |_, count| (count as f64).into())
    }),
    // ------------------------------------------------------------------ almacenes e índices
    ("databaseCreateStore", |ctx, _, args| {
        let (transaction, name, path) = (id(ctx, args, 0)?, name(ctx, args, 1)?, text(ctx, args, 2)?);
        let is_auto = args.arg(3).to_boolean();
        attempt(ctx, |desk| desk.create_store(transaction, &name, path, is_auto), |_, id| id.into())
    }),
    ("databaseCreateIndex", |ctx, _, args| {
        let (transaction, store) = (id(ctx, args, 0)?, small(ctx, args, 1)?);
        let (name, path) = (name(ctx, args, 2)?.into(), text(ctx, args, 3)?);
        let plan = IndexPlan { name, path, is_unique: args.arg(4).to_boolean(), is_multiple: args.arg(5).to_boolean() };
        attempt(ctx, |desk| desk.create_index(transaction, store, plan), |_, id| id.into())
    }),
    ("databaseRemove", |ctx, _, args| {
        let (transaction, store, index) = (id(ctx, args, 0)?, small(ctx, args, 1)?, small(ctx, args, 2)?);
        attempt(ctx, |desk| desk.remove(transaction, store, Some(index).filter(|index| *index != 0)), nothing)
    }),
    ("databaseRename", |ctx, _, args| {
        let (transaction, store, index) = (id(ctx, args, 0)?, small(ctx, args, 1)?, small(ctx, args, 2)?);
        let name = name(ctx, args, 3)?;
        attempt(ctx, |desk| desk.rename(transaction, store, Some(index).filter(|index| *index != 0), &name), nothing)
    }),
    // ------------------------------------------------------------------ `navigator.storage`
    ("storageEstimate", |ctx, _, _| {
        let Some(own) = desk(&world(ctx)) else { return Ok(Value::Undefined) };
        let found = own.desk.estimate();
        let parts = vec![(found.usage as f64).into(), (found.quota as f64).into(), found.is_persisted.into()];
        let parts = [parts, vec![(own.desk.size_of(CACHES) as f64).into()]].concat();
        Ok(ctx.new_array(parts).into())
    }),
    ("storagePersist", |ctx, _, _| {
        // Lo decide quien enseña la página
        let world = world(ctx);
        let (Some(own), faro_url::Origin::Tuple(..)) = (desk(&world), &world.place.origin) else {
            return Ok(false.into());
        };
        let is_known = own.desk.estimate().is_persisted;
        let may = is_known || world.embedder().is_some_and(|e| e.may_persist(&world.place.origin.to_string()));
        Ok((may && (is_known || own.desk.persist())).into())
    }),
];
