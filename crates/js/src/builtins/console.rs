//! `console`. Aquí se prepara lo que hay que escribir, igual que en Node; qué se hace con cada mensaje lo decide el anfitrión.

use faro_base::hash::HashMap;
use std::collections::hash_map::Entry;
use std::time::{Duration, Instant};

use super::map::MapData;
use super::set::SetData;
use crate::inspect::{InspectOptions, width};
use crate::object::{NewObject, Property};
use crate::{Args, Attrs, ConsoleLevel, Context, JsResult, JsString, Object, PropertyKey, Value};

/// Cuentas y cronómetros con nombre que se recuerdan a la vez. Una página que no para de crearlos se queda sin los que no caben.
const MAX_LABELS: usize = 1_000;
/// Grupos dentro de grupos que se notan en el margen.
const MAX_MARGIN: usize = 20;

/// Lo que recuerda la consola de un mundo.
#[derive(Default)]
pub(crate) struct ConsoleState {
    counts: HashMap<JsString, u32>,
    timers: HashMap<JsString, Instant>,
    groups: usize,
}

pub(super) fn install(ctx: &mut Context) {
    let proto = ctx.new_object();
    let console = NewObject::with_proto(ctx.heap(), Some(&proto)).alloc(ctx.heap());
    ctx.define(&console)
        .attrs(Attrs::ALL)
        .method("debug", 0, |ctx, _, args| write(ctx, ConsoleLevel::Debug, args))
        .method("error", 0, |ctx, _, args| write(ctx, ConsoleLevel::Error, args))
        .method("info", 0, |ctx, _, args| write(ctx, ConsoleLevel::Info, args))
        .method("log", 0, |ctx, _, args| write(ctx, ConsoleLevel::Log, args))
        .method("warn", 0, |ctx, _, args| write(ctx, ConsoleLevel::Warn, args))
        .method("dir", 0, dir)
        .method("dirxml", 0, |ctx, _, args| write(ctx, ConsoleLevel::Log, args))
        .method("table", 0, table)
        .method("trace", 0, trace)
        .method("group", 0, group)
        .method("groupCollapsed", 0, group)
        .method("groupEnd", 0, |ctx, _, _| state(ctx, |state| state.groups = state.groups.saturating_sub(1)))
        .method("clear", 0, |ctx, _, _| state(ctx, |state| state.groups = 0))
        .method("count", 0, count)
        .method("countReset", 0, count_reset)
        .method("assert", 0, assert)
        .method("profile", 0, |_, _, _| Ok(Value::Undefined))
        .method("profileEnd", 0, |_, _, _| Ok(Value::Undefined))
        .method("time", 0, time)
        .method("timeLog", 0, |ctx, _, args| elapsed(ctx, args, false))
        .method("timeEnd", 0, |ctx, _, args| elapsed(ctx, args, true))
        .method("timeStamp", 0, |_, _, _| Ok(Value::Undefined))
        .tag("console");
    ctx.publish("console", console);
}

fn state(ctx: &Context, action: impl FnOnce(&mut ConsoleState)) -> JsResult {
    action(&mut ctx.current_realm().inner().console.borrow_mut());
    Ok(Value::Undefined)
}

/// Escribe un mensaje, con el margen de los grupos que hay abiertos.
fn write(ctx: &mut Context, level: ConsoleLevel, args: &[Value]) -> JsResult {
    let groups = ctx.current_realm().inner().console.borrow().groups;
    if groups == 0 {
        ctx.host().console(ctx, level, args)?;
    } else {
        let margin = "  ".repeat(groups.min(MAX_MARGIN));
        let text = margin.clone() + &ctx.format_log(args)?.replace('\n', &format!("\n{margin}"));
        ctx.host().console(ctx, level, &[text.into()])?;
    }
    Ok(Value::Undefined)
}

fn write_one(ctx: &mut Context, level: ConsoleLevel, said: impl Into<Value>) -> JsResult {
    write(ctx, level, &[said.into()])
}

fn dir(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let options = InspectOptions::read(ctx, args.arg(1))?;
    let text = ctx.inspect_with(args.arg(0), options)?;
    write_one(ctx, ConsoleLevel::Log, text)
}

fn trace(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let message = ctx.format_log(args)?;
    let head = if args.is_empty() { "Trace".to_owned() } else { format!("Trace: {message}") };
    let holder = ctx.new_object();
    let own = ctx.frames.last().and_then(|frame| frame.function.clone());
    ctx.attach_stack(&holder, own.as_ref());
    // La primera línea de la traza es la del objeto: aquí va el mensaje.
    let stack = holder.get(ctx, "stack")?.to_std_string(ctx)?;
    let calls = stack.find("\n    at ").map_or("", |start| &stack[start..]);
    write_one(ctx, ConsoleLevel::Log, head + calls)
}

fn group(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    if !args.is_empty() {
        write(ctx, ConsoleLevel::Log, args)?;
    }
    state(ctx, |state| state.groups = state.groups.saturating_add(1))
}

fn assert(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    if args.arg(0).to_boolean() {
        return Ok(Value::Undefined);
    }
    let mut said = args.get(1..).unwrap_or_default().to_vec();
    match said.first_mut() {
        Some(first @ Value::String(_)) => *first = format!("Assertion failed: {}", first.to_std_string(ctx)?).into(),
        _ => said.insert(0, "Assertion failed".into()),
    }
    write(ctx, ConsoleLevel::Error, &said)
}

/// El nombre de una cuenta o de un cronómetro.
fn label(ctx: &mut Context, args: &[Value]) -> JsResult<JsString> {
    match args.arg(0) {
        Value::Undefined => Ok(JsString::new("default")),
        Value::Symbol(symbol) => Ok(JsString::new(&symbol.to_string())),
        value => value.to_js_string(ctx),
    }
}

fn count(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let label = label(ctx, args)?;
    let mut times = 1;
    state(ctx, |state| {
        let is_full = state.counts.len() >= MAX_LABELS;
        match state.counts.entry(label.clone()) {
            Entry::Occupied(mut entry) => {
                times = entry.get().saturating_add(1);
                entry.insert(times);
            }
            Entry::Vacant(entry) if !is_full => drop(entry.insert(times)),
            Entry::Vacant(_) => {}
        }
    })?;
    write_one(ctx, ConsoleLevel::Log, format!("{}: {times}", label.to_std_string()))
}

fn count_reset(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let label = label(ctx, args)?;
    let mut known = None;
    state(ctx, |state| known = state.counts.remove(&label))?;
    match known {
        Some(_) => Ok(Value::Undefined),
        None => write_one(ctx, ConsoleLevel::Warn, format!("Count for '{}' does not exist", label.to_std_string())),
    }
}

fn time(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let label = label(ctx, args)?;
    let mut is_new = true;
    state(ctx, |state| {
        is_new = !state.timers.contains_key(&label);
        if is_new && state.timers.len() < MAX_LABELS {
            state.timers.insert(label.clone(), Instant::now());
        }
    })?;
    match is_new {
        true => Ok(Value::Undefined),
        false => write_one(ctx, ConsoleLevel::Warn, format!("Timer '{}' already exists", label.to_std_string())),
    }
}

/// `timeLog` y `timeEnd`.
fn elapsed(ctx: &mut Context, args: &[Value], is_last: bool) -> JsResult {
    let label = label(ctx, args)?;
    let mut start = None;
    state(ctx, |state| {
        start = if is_last { state.timers.remove(&label) } else { state.timers.get(&label).copied() };
    })?;
    let Some(start) = start else {
        return write_one(ctx, ConsoleLevel::Warn, format!("Timer '{}' does not exist", label.to_std_string()));
    };
    let mut said = vec!["%s: %s".into(), label.into(), duration(start.elapsed()).into()];
    if !is_last {
        said.extend(args.iter().skip(1).cloned());
    }
    write(ctx, ConsoleLevel::Log, &said)
}

fn duration(time: Duration) -> String {
    let (seconds, millis) = (time.as_secs_f64(), time.as_secs_f64() * 1e3);
    match time.as_secs() {
        0 => format!("{}ms", (millis * 1e3).round() / 1e3),
        1..60 => format!("{seconds:.3}s"),
        whole @ 60..3600 => format!("{}:{:06.3} (m:ss.mmm)", whole / 60, seconds % 60.0),
        whole => format!("{}:{:02}:{:06.3} (h:mm:ss.mmm)", whole / 3600, whole / 60 % 60, seconds % 60.0),
    }
}

/// Filas y columnas: la primera son los índices, y cada una tiene su título.
struct Grid(Vec<(String, Vec<String>)>);

fn table(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let Value::Object(data) = args.arg(0) else { return write_one(ctx, ConsoleLevel::Log, args.arg(0).clone()) };
    let wanted = match args.arg(1) {
        Value::Object(list) if list.is_array() => Some(ctx.list_from_array_like(&list.clone().into())?),
        _ => None,
    };
    let grid = Grid::read(ctx, data, wanted.as_deref())?;
    write_one(ctx, ConsoleLevel::Log, grid.draw())
}

impl Grid {
    fn read(ctx: &mut Context, data: &Object, wanted: Option<&[Value]>) -> JsResult<Grid> {
        if let Some(map) = data.data::<MapData>() {
            let mut cursor = Default::default();
            let entries: Vec<_> = std::iter::from_fn(|| map.0.borrow().next(&mut cursor)).collect();
            let (mut keys, mut values) = (Vec::new(), Vec::new());
            for (key, value) in &entries {
                keys.push(cell(ctx, key)?);
                values.push(cell(ctx, value)?);
            }
            let order = (0..entries.len()).map(|at| at.to_string()).collect();
            return Ok(Grid(vec![
                ("(iteration index)".into(), order),
                ("Key".into(), keys),
                ("Values".into(), values),
            ]));
        }
        if let Some(set) = data.data::<SetData>() {
            let items = set.0.borrow().keys();
            let values = items.iter().map(|item| cell(ctx, item)).collect::<JsResult<Vec<_>>>()?;
            let order = (0..items.len()).map(|at| at.to_string()).collect();
            return Ok(Grid(vec![("(iteration index)".into(), order), ("Values".into(), values)]));
        }
        let rows = names(ctx, data)?;
        let mut columns: Vec<(PropertyKey, Vec<String>)> = Vec::new();
        let mut places = HashMap::default();
        let mut plain = Vec::new();
        for (at, row) in rows.iter().enumerate() {
            let Value::Object(item) = data.get(ctx, row)? else {
                plain.resize(at, String::new());
                let value = data.get(ctx, row)?;
                plain.push(cell(ctx, &value)?);
                continue;
            };
            let keys = match wanted {
                Some(wanted) => wanted.iter().map(|key| key.to_property_key(ctx)).collect::<JsResult<Vec<_>>>()?,
                None => names(ctx, &item)?,
            };
            for key in keys {
                let place = *places.entry(key.clone()).or_insert_with(|| {
                    columns.push((key.clone(), Vec::new()));
                    columns.len() - 1
                });
                if item.own_property(ctx, &key)?.is_some() {
                    let value = item.get(ctx, &key)?;
                    let text = cell(ctx, &value)?;
                    let cells = &mut columns[place].1;
                    cells.resize(at, String::new());
                    cells.push(text);
                }
            }
        }
        // Como en cualquier objeto: primero los índices, por orden, y luego los nombres.
        columns.sort_by_key(|(key, _)| if let PropertyKey::Index(index) = key { u64::from(*index) } else { u64::MAX });
        let mut grid = vec![("(index)".to_owned(), rows.iter().map(PropertyKey::to_string).collect())];
        grid.extend(columns.into_iter().map(|(key, cells)| (key.to_string(), cells)));
        if !plain.is_empty() {
            grid.push(("Values".into(), plain));
        }
        Ok(Grid(grid))
    }

    fn draw(&self) -> String {
        let widths: Vec<_> = (self.0.iter())
            .map(|(title, cells)| cells.iter().chain([title]).map(|text| width(text)).max().unwrap_or(0))
            .collect();
        let rule = |ends: [&str; 3]| {
            let lines: Vec<_> = widths.iter().map(|width| "─".repeat(width + 2)).collect();
            format!("{}{}{}", ends[0], lines.join(ends[1]), ends[2])
        };
        let row = |texts: &mut dyn Iterator<Item = &str>| {
            let cells: Vec<_> = (texts.zip(&widths))
                .map(|(text, wanted)| format!(" {text}{} ", " ".repeat(wanted - width(text))))
                .collect();
            format!("│{}│", cells.join("│"))
        };
        let mut lines =
            vec![rule(["┌", "┬", "┐"]), row(&mut self.0.iter().map(|(title, _)| &**title)), rule(["├", "┼", "┤"])];
        let count = self.0.iter().map(|(_, cells)| cells.len()).max().unwrap_or(0);
        for at in 0..count {
            lines.push(row(&mut self.0.iter().map(|(_, cells)| cells.get(at).map_or("", |text| text))));
        }
        lines.push(rule(["└", "┴", "┘"]));
        lines.join("\n")
    }
}

/// Los nombres de las propiedades propias que se enumeran.
fn names(ctx: &mut Context, object: &Object) -> JsResult<Vec<PropertyKey>> {
    let mut names = Vec::new();
    for key in object.own_keys(ctx)? {
        if !matches!(key, PropertyKey::Symbol(_))
            && object.own_property(ctx, &key)?.as_ref().map(Property::attrs).is_some_and(Attrs::is_enumerable)
        {
            names.push(key);
        }
    }
    Ok(names)
}

/// Lo que se ve de un valor en una casilla: de un objeto con más de dos cosas, solo que lo es.
fn cell(ctx: &mut Context, value: &Value) -> JsResult<String> {
    let is_big = match value {
        Value::Object(object) if !object.is_array() && !object.is_callable() => names(ctx, object)?.len() > 2,
        _ => false,
    };
    let text = ctx.inspect_with(value, InspectOptions { depth: if is_big { -1 } else { 0 }, ..Default::default() })?;
    Ok(text.replace('\n', " "))
}
