//! `Symbol.match`, `matchAll`, `replace`, `search` y `split`.
//!
//! Cada uno está dos veces: el algoritmo de la norma, que pregunta todo al objeto, y el directo, para las expresiones corrientes.

use std::cell::Cell;

use faro_regex::Match;

use super::matcher::{self, RegExpData, advance, untouched, untouched_with_species};
use super::receiver;
use crate::builtins::species_constructor;
use crate::builtins::string::pattern::{self, Replacement, expand_replacement};
use crate::memory::{List, Reservation};
use crate::object::{NativeData, Object};
use crate::string::{StrView, StringBuilder};
use crate::{Args, Context, JsResult, JsString, Trace, Tracer, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    let names = ctx.names();
    ctx.define(&intrinsics.regexp_prototype)
        .method(&names.symbol_match, 1, matches)
        .method(&names.symbol_match_all, 1, matches_all)
        .method(&names.symbol_replace, 2, replace)
        .method(&names.symbol_search, 1, search)
        .method(&names.symbol_split, 2, split);
    let iterator = &intrinsics.regexp_string_iterator_prototype;
    iterator.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(iterator)
        .intrinsic("next", &intrinsics.regexp_string_iterator_next, 0, |ctx, this, _| {
            let data = ctx.this_data::<StringIterator>(this, "%RegExpStringIterator%.prototype.next")?;
            let item = data.step(ctx)?;
            let is_done = item.is_none();
            Ok(ctx.iter_result_object(item.unwrap_or_default(), is_done))
        })
        .tag("RegExp String Iterator");
}

/// `regexp.flags`, como texto.
fn read_flags(ctx: &mut Context, regexp: &Object) -> JsResult<JsString> {
    let key = ctx.names().flags.clone();
    regexp.get(ctx, &key)?.to_js_string(ctx)
}

fn has_flag(flags: &JsString, letter: u8) -> bool {
    flags.view().find(StrView::Latin1(&[letter]), 0).is_some()
}

fn is_unicode(flags: &JsString) -> bool {
    has_flag(flags, b'u') || has_flag(flags, b'v')
}

/// Tras una coincidencia vacía hay que mover `lastIndex` a mano, o la siguiente sería la misma.
fn step_over(ctx: &mut Context, regexp: &Object, text: &JsString, is_unicode: bool) -> JsResult<()> {
    let key = ctx.names().last_index.clone();
    let at = regexp.get(ctx, &key)?.to_length(ctx)?;
    // Más allá del final da igual cuánto: no caben más coincidencias.
    match usize::try_from(at) {
        Ok(at) if at < text.len() => regexp.set(ctx, &key, advance(text.view(), at, is_unicode)),
        _ => regexp.set(ctx, &key, at as f64 + 1.0),
    }
}

/// Todas las coincidencias de una expresión corriente con la marca `g`, de principio a fin. Deja `lastIndex` a cero, que es donde
/// acaba cuando ya no encuentra más.
fn for_each_match(
    ctx: &mut Context,
    regexp: &Object,
    data: &RegExpData,
    text: &JsString,
    mut visit: impl FnMut(&mut Context, &Match) -> JsResult<bool>,
) -> JsResult<()> {
    matcher::set_last_index(ctx, regexp, 0)?;
    let compiled = data.compiled();
    let flags = data.flags();
    let mut from = 0;
    let mut last = None;
    while from <= text.len()
        && let Some(found) = matcher::search(ctx, &compiled, text, from)?
    {
        ctx.tick()?;
        let range = found.range();
        from = if range.is_empty() {
            advance(text.view(), range.end, flags.unicode || flags.unicode_sets)
        } else {
            range.end
        };
        let goes_on = visit(ctx, &found)?;
        last = Some(found);
        if !goes_on {
            break;
        }
    }
    if let Some(found) = last {
        matcher::remember(ctx, text, found);
    }
    Ok(())
}

/// `RegExp.prototype[Symbol.match]`
pub(in crate::builtins) fn matches(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let regexp = receiver(ctx, this, "RegExp.prototype.@@match")?;
    let text = args.arg(0).to_js_string(ctx)?;
    let mut items = List::default();
    if let Some(data) = untouched(ctx, &regexp) {
        if !data.flags().global {
            return Ok(matcher::exec(ctx, &regexp, &data, &text)?.map_or(Value::Null, Value::Object));
        }
        for_each_match(ctx, &regexp, &data, &text, |_, found| {
            let range = found.range();
            items.push(Value::String(text.substring(range.start, range.end)));
            Ok(true)
        })?;
    } else {
        let flags = read_flags(ctx, &regexp)?;
        if !has_flag(&flags, b'g') {
            return Ok(matcher::run(ctx, &regexp, &text)?.map_or(Value::Null, Value::Object));
        }
        let key = ctx.names().last_index.clone();
        regexp.set(ctx, &key, 0)?;
        while let Some(result) = matcher::run(ctx, &regexp, &text)? {
            ctx.tick()?;
            let found = result.get(ctx, 0_u32)?.to_js_string(ctx)?;
            if found.is_empty() {
                step_over(ctx, &regexp, &text, is_unicode(&flags))?;
            }
            items.push(Value::String(found));
        }
    }
    Ok(if items.is_empty() { Value::Null } else { Value::Object(ctx.new_array(items.take())) })
}

/// `RegExp.prototype[Symbol.matchAll]`
pub(in crate::builtins) fn matches_all(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let regexp = receiver(ctx, this, "RegExp.prototype.@@matchAll")?;
    let text = args.arg(0).to_js_string(ctx)?;
    let (copy, global, unicode) = if let Some(data) = untouched_with_species(ctx, &regexp) {
        let flags = data.flags();
        let proto = ctx.current_realm().intrinsics().regexp_prototype.clone();
        let copy = matcher::new_regexp(ctx, &proto, (*data).clone());
        (copy, flags.global, flags.unicode || flags.unicode_sets)
    } else {
        let default = ctx.current_realm().intrinsics().regexp.clone();
        let constructor = species_constructor(ctx, &regexp, &default)?.unwrap_or(default);
        let flags = read_flags(ctx, &regexp)?;
        let copy = constructor.construct(ctx, &[this.clone(), Value::from(&flags)])?;
        (copy, has_flag(&flags, b'g'), is_unicode(&flags))
    };
    let key = ctx.names().last_index.clone();
    let last_index = regexp.get(ctx, &key)?.to_length(ctx)?;
    copy.set(ctx, &key, last_index as f64)?;
    let proto = ctx.current_realm().intrinsics().regexp_string_iterator_prototype.clone();
    let iterator = StringIterator { regexp: copy, text, global, unicode, is_done: Cell::new(false) };
    Ok(Value::Object(ctx.new_object_with(&proto, iterator)))
}

/// Lo que devuelve `matchAll`.
struct StringIterator {
    regexp: Object,
    text: JsString,
    global: bool,
    unicode: bool,
    is_done: Cell<bool>,
}

impl Trace for StringIterator {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.regexp.trace(tracer);
    }
}

impl NativeData for StringIterator {
    fn class_name(&self) -> &'static str {
        "RegExp String Iterator"
    }
}

impl StringIterator {
    fn step(&self, ctx: &mut Context) -> JsResult<Option<Value>> {
        if self.is_done.get() {
            return Ok(None);
        }
        let Some(result) = matcher::run(ctx, &self.regexp, &self.text)? else {
            self.is_done.set(true);
            return Ok(None);
        };
        if !self.global {
            self.is_done.set(true);
        } else if result.get(ctx, 0_u32)?.to_js_string(ctx)?.is_empty() {
            step_over(ctx, &self.regexp, &self.text, self.unicode)?;
        }
        Ok(Some(Value::Object(result)))
    }
}

/// Avanza un iterador de `matchAll` sin crear el objeto `{value, done}`. `None` si no lo es.
pub(crate) fn step_string_iterator(ctx: &mut Context, iterator: &Object) -> Option<JsResult<Option<Value>>> {
    iterator.data::<StringIterator>().map(|data| data.step(ctx))
}

/// `RegExp.prototype[Symbol.replace]`
pub(crate) fn replace(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let regexp = receiver(ctx, this, "RegExp.prototype.@@replace")?;
    let text = args.arg(0).to_js_string(ctx)?;
    let replacement = Replacement::new(ctx, args.arg(1))?;
    let mut out = StringBuilder::with_capacity(text.len());
    // Hasta dónde se ha copiado ya.
    let mut copied = 0;
    if let Some(data) = untouched(ctx, &regexp) {
        replace_directly(ctx, &regexp, &data, &text, &replacement, &mut out, &mut copied)?;
    } else {
        replace_asking(ctx, &regexp, &text, &replacement, &mut out, &mut copied)?;
    }
    if copied == 0 && out.is_empty() {
        return Ok(Value::String(text));
    }
    out.push_view(text.view().slice(copied, text.len()));
    ctx.finish_string(out).map(Value::String)
}

fn replace_directly(
    ctx: &mut Context,
    regexp: &Object,
    data: &RegExpData,
    text: &JsString,
    replacement: &Replacement,
    out: &mut StringBuilder,
    copied: &mut usize,
) -> JsResult<()> {
    let compiled = data.compiled();
    // Las funciones se llaman cuando ya se han encontrado todas: lo que hagan no cambia dónde se busca.
    let mut pending = List::default();
    let mut write = |ctx: &mut Context, found: &Match| -> JsResult<bool> {
        let range = found.range();
        out.push_view(text.view().slice(*copied, range.start));
        *copied = range.end;
        match replacement {
            Replacement::Template(template) if !pattern::has_dollar(template) => out.push_js(template),
            Replacement::Template(template) => {
                let captures = matcher::captures(text, found);
                let groups = matcher::named_captures(ctx, &compiled, text, found);
                let found = pattern::Match {
                    text,
                    matched: &text.substring(range.start, range.end),
                    start: range.start,
                    captures: &captures[1..],
                    groups: groups.as_object(),
                };
                expand_replacement(ctx, out, template, &found)?;
            }
            Replacement::Function(function) => {
                let mut args = matcher::captures(text, found);
                args.extend([Value::from(range.start), Value::from(text)]);
                match matcher::named_captures(ctx, &compiled, text, found) {
                    Value::Undefined => {}
                    groups => args.push(groups),
                }
                let result = function.call(ctx, &Value::Undefined, &args)?.to_js_string(ctx)?;
                out.push_js(&result);
            }
        }
        Ok(!out.is_full())
    };
    if !data.flags().global {
        if let Some(found) = matcher::find(ctx, regexp, data, text)? {
            write(ctx, &found)?;
        }
        return Ok(());
    }
    if let Replacement::Template(_) = replacement {
        return for_each_match(ctx, regexp, data, text, write);
    }
    for_each_match(ctx, regexp, data, text, |_, found| {
        let memory = Reservation::new(size_of_val(found.groups()));
        pending.push((found.clone(), memory));
        Ok(true)
    })?;
    for (found, _) in pending.iter() {
        ctx.tick()?;
        if !write(ctx, found)? {
            break;
        }
    }
    Ok(())
}

fn replace_asking(
    ctx: &mut Context,
    regexp: &Object,
    text: &JsString,
    replacement: &Replacement,
    out: &mut StringBuilder,
    copied: &mut usize,
) -> JsResult<()> {
    let names = ctx.names();
    let flags = read_flags(ctx, regexp)?;
    let is_global = has_flag(&flags, b'g');
    if is_global {
        regexp.set(ctx, &names.last_index, 0)?;
    }
    let mut results = List::default();
    while let Some(result) = matcher::run(ctx, regexp, text)? {
        ctx.tick()?;
        results.push(result.clone());
        if !is_global {
            break;
        }
        if result.get(ctx, 0_u32)?.to_js_string(ctx)?.is_empty() {
            step_over(ctx, regexp, text, is_unicode(&flags))?;
        }
    }
    // Donde acaba la última, que con un `exec` del programa puede ser más allá del final.
    let mut next = 0;
    for result in results.iter() {
        let length = ctx.length_of(result)?;
        let matched = result.get(ctx, 0_u32)?.to_js_string(ctx)?;
        let start = result.get(ctx, &names.index)?.to_integer(ctx)?.clamp(0.0, text.len() as f64) as usize;
        let mut captures = List::default();
        for number in 1..length {
            ctx.tick()?;
            captures.push(match result.get(ctx, number)? {
                Value::Undefined => Value::Undefined,
                capture => Value::String(capture.to_js_string(ctx)?),
            });
        }
        let groups = result.get(ctx, &names.groups)?;
        // Con un `exec` del programa las coincidencias pueden venir desordenadas: solo cuentan las que avanzan. Pero hay que pedir
        // todos los textos, que es algo que el programa puede ver.
        let mut new = StringBuilder::new();
        match replacement {
            Replacement::Function(function) => {
                let mut args = vec![Value::from(&matched)];
                args.append(&mut captures.take());
                args.extend([Value::from(start), Value::from(text)]);
                if !groups.is_undefined() {
                    args.push(groups);
                }
                new.push_js(&function.call(ctx, &Value::Undefined, &args)?.to_js_string(ctx)?);
            }
            Replacement::Template(template) => {
                let groups = if groups.is_undefined() { None } else { Some(groups.to_object(ctx)?) };
                let (matched, groups) = (&matched, groups.as_ref());
                let found = pattern::Match { text, matched, start, captures: &captures, groups };
                expand_replacement(ctx, &mut new, template, &found)?;
            }
        }
        if start >= next {
            out.push_view(text.view().slice(*copied, start));
            out.push_js(&ctx.finish_string(new)?);
            next = start + matched.len();
            *copied = next.min(text.len());
        }
    }
    Ok(())
}

/// `RegExp.prototype[Symbol.search]`
pub(crate) fn search(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let regexp = receiver(ctx, this, "RegExp.prototype.@@search")?;
    let text = args.arg(0).to_js_string(ctx)?;
    if let Some(data) = untouched(ctx, &regexp) {
        // Lo busca desde el principio y deja `lastIndex` como estaba.
        let compiled = data.compiled();
        let Some(found) = matcher::search(ctx, &compiled, &text, 0)? else { return Ok(Value::Int(-1)) };
        let start = found.range().start;
        matcher::remember(ctx, &text, found);
        return Ok(Value::from(start));
    }
    let names = ctx.names();
    let previous = regexp.get(ctx, &names.last_index)?;
    if !previous.same_value(&Value::Int(0)) {
        regexp.set(ctx, &names.last_index, 0)?;
    }
    let result = matcher::run(ctx, &regexp, &text)?;
    let current = regexp.get(ctx, &names.last_index)?;
    if !current.same_value(&previous) {
        regexp.set(ctx, &names.last_index, previous)?;
    }
    result.map_or(Ok(Value::Int(-1)), |result| result.get(ctx, &names.index))
}

/// `RegExp.prototype[Symbol.split]`
pub(crate) fn split(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let regexp = receiver(ctx, this, "RegExp.prototype.@@split")?;
    let text = args.arg(0).to_js_string(ctx)?;
    // Convertir el límite puede ejecutar código, y la norma lo hace después de preguntarle todo a la expresión.
    let limit = match args.arg(1) {
        Value::Undefined => Some(u32::MAX),
        limit @ (Value::Int(_) | Value::Number(_)) => Some(limit.to_uint32(ctx)?),
        _ => None,
    };
    let mut pieces = List::default();
    match (limit, untouched_with_species(ctx, &regexp)) {
        (Some(0), Some(_)) => {}
        (Some(limit), Some(data)) => split_directly(ctx, &data, &text, limit, &mut pieces)?,
        _ => split_asking(ctx, this, &regexp, &text, args.arg(1), &mut pieces)?,
    }
    Ok(Value::Object(ctx.new_array(pieces.take())))
}

/// Añade un trozo. Falso si con él se llega al límite.
fn add_piece(ctx: &mut Context, pieces: &mut List<Value>, piece: Value, limit: u32) -> JsResult<bool> {
    if pieces.len() >= pattern::MAX_PIECES as usize {
        return Err(ctx.range_error("Invalid array length"));
    }
    pieces.push(piece);
    Ok(pieces.len() < limit as usize)
}

fn split_directly(
    ctx: &mut Context,
    data: &RegExpData,
    text: &JsString,
    limit: u32,
    pieces: &mut List<Value>,
) -> JsResult<()> {
    let compiled = data.without_sticky(ctx)?;
    let flags = data.flags();
    if text.is_empty() {
        match matcher::search(ctx, &compiled, text, 0)? {
            Some(found) => matcher::remember(ctx, text, found),
            None => pieces.push(Value::from(text)),
        }
        return Ok(());
    }
    let (mut start, mut from) = (0, 0);
    let mut last = None;
    while from < text.len()
        && let Some(found) = matcher::search(ctx, &compiled, text, from)?
        && found.range().start < text.len()
    {
        ctx.tick()?;
        let range = found.range();
        if range.end == start {
            from = advance(text.view(), start, flags.unicode || flags.unicode_sets);
            continue;
        }
        let mut goes_on = add_piece(ctx, pieces, Value::String(text.substring(start, range.start)), limit)?;
        for capture in matcher::captures(text, &found).into_iter().skip(1) {
            goes_on = goes_on && add_piece(ctx, pieces, capture, limit)?;
        }
        if !goes_on {
            matcher::remember(ctx, text, found);
            return Ok(());
        }
        (start, from) = (range.end, range.end);
        last = Some(found);
    }
    if let Some(found) = last {
        matcher::remember(ctx, text, found);
    }
    add_piece(ctx, pieces, Value::String(text.substring(start, text.len())), limit)?;
    Ok(())
}

fn split_asking(
    ctx: &mut Context,
    this: &Value,
    regexp: &Object,
    text: &JsString,
    limit: &Value,
    pieces: &mut List<Value>,
) -> JsResult<()> {
    let default = ctx.current_realm().intrinsics().regexp.clone();
    let constructor = species_constructor(ctx, regexp, &default)?.unwrap_or(default);
    let flags = read_flags(ctx, regexp)?;
    let is_unicode = is_unicode(&flags);
    let sticky = JsString::from_latin1(b"y");
    let new_flags = if has_flag(&flags, b'y') { Some(flags) } else { flags.concat(&sticky) };
    let new_flags = new_flags.ok_or_else(|| ctx.string_too_long())?;
    let splitter = constructor.construct(ctx, &[this.clone(), Value::String(new_flags)])?;
    let limit = if limit.is_undefined() { u32::MAX } else { limit.to_uint32(ctx)? };
    if limit == 0 {
        return Ok(());
    }
    if text.is_empty() {
        if matcher::run(ctx, &splitter, text)?.is_none() {
            pieces.push(Value::from(text));
        }
        return Ok(());
    }
    let key = ctx.names().last_index.clone();
    let (mut start, mut at) = (0, 0);
    while at < text.len() {
        ctx.tick()?;
        splitter.set(ctx, &key, at)?;
        let Some(result) = matcher::run(ctx, &splitter, text)? else {
            at = advance(text.view(), at, is_unicode);
            continue;
        };
        let end = splitter.get(ctx, &key)?.to_length(ctx)?.min(text.len() as u64) as usize;
        if end == start {
            at = advance(text.view(), at, is_unicode);
            continue;
        }
        if !add_piece(ctx, pieces, Value::String(text.substring(start, at)), limit)? {
            return Ok(());
        }
        start = end;
        for number in 1..ctx.length_of(&result)?.max(1) {
            ctx.tick()?;
            let capture = result.get(ctx, number)?;
            if !add_piece(ctx, pieces, capture, limit)? {
                return Ok(());
            }
        }
        at = start;
    }
    add_piece(ctx, pieces, Value::String(text.substring(start, text.len())), limit)?;
    Ok(())
}
