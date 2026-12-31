//! Los métodos que buscan un patrón. Si es un objeto, el trabajo es suyo: así funcionan las expresiones regulares, que
//! definen `Symbol.match` y compañía. Aquí queda lo que se hace cuando el patrón es un texto.

use super::receiver;
use crate::builtins::regexp::{self, is_regexp};
use crate::key::PropertyKey;
use crate::memory::List;
use crate::object::Object;
use crate::string::{StrView, StringBuilder};
use crate::{Args, Context, JsResult, JsString, Value};

/// Piezas que se admiten al partir un texto.
pub(crate) const MAX_PIECES: u32 = 1 << 25;

/// Verdadero si se busca una expresión regular corriente en un texto. Entonces no hace falta pedirle el método, y se va directamente: la
/// traza de lo que falle tampoco lo nombra, igual que en V8.
pub(super) fn is_direct(ctx: &Context, this: &Value, args: &[Value]) -> bool {
    this.as_string().is_some() && regexp::is_untouched(ctx, args.arg(0))
}

/// Llama al método `key` del patrón, si es un objeto que lo tiene. `extra` va detrás del texto.
fn ask_pattern(
    ctx: &mut Context,
    this: &Value,
    pattern: &Value,
    key: &PropertyKey,
    extra: &[Value],
) -> JsResult<Option<Value>> {
    if !pattern.is_object() {
        return Ok(None);
    }
    let Some(method) = pattern.get_method(ctx, key)? else { return Ok(None) };
    let args: Vec<Value> = std::iter::once(this).chain(extra).cloned().collect();
    method.call(ctx, pattern, &args).map(Some)
}

fn check_receiver(ctx: &mut Context, this: &Value, method: &str) -> JsResult<()> {
    if this.is_nullish() {
        return Err(ctx.type_error(format!("String.prototype.{method} called on null or undefined")));
    }
    Ok(())
}

/// `match`, `matchAll` y `search`: lo que no sea un objeto con el método se convierte en una expresión regular.
pub(super) fn delegate(
    ctx: &mut Context,
    this: &Value,
    args: &[Value],
    method: &str,
    key: &PropertyKey,
    flags: &str,
) -> JsResult {
    check_receiver(ctx, this, method)?;
    if let Some(result) = ask_pattern(ctx, this, args.arg(0), key, &[])? {
        return Ok(result);
    }
    let text = this.to_js_string(ctx)?;
    let pattern = if args.arg(0).is_undefined() { Value::from("") } else { args.arg(0).clone() };
    let regexp = Value::Object(regexp::create(ctx, &pattern, &Value::from(flags))?);
    match ctx.get_value(&regexp, key)? {
        Value::Object(method) if method.is_callable() => method.call(ctx, &regexp, &[Value::String(text)]),
        other => Err(ctx.not_a_function(&other)),
    }
}

/// Falla si el patrón es una expresión regular sin la marca `g`: con ella solo se vería la primera coincidencia.
fn check_global(ctx: &mut Context, pattern: &Value, method: &str) -> JsResult<()> {
    let Value::Object(object) = pattern else { return Ok(()) };
    if !is_regexp(ctx, pattern)? {
        return Ok(());
    }
    let flags = object.get(ctx, "flags")?;
    if flags.is_nullish() {
        // V8 tiene un mensaje para cada uno.
        return Err(ctx.type_error(match method {
            "matchAll" => {
                "The .flags property of the argument to String.prototype.matchAll cannot be null or undefined"
                    .to_owned()
            }
            _ => format!("String.prototype.{method} called on null or undefined"),
        }));
    }
    if flags.to_js_string(ctx)?.index_of(&JsString::from_latin1(b"g"), 0).is_none() {
        return Err(ctx.type_error(format!("String.prototype.{method} called with a non-global RegExp argument")));
    }
    Ok(())
}

pub(super) fn match_all(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    check_receiver(ctx, this, "matchAll")?;
    let is_direct = is_direct(ctx, this, args);
    check_global(ctx, args.arg(0), "matchAll")?;
    if is_direct {
        return regexp::matches_all(ctx, args.arg(0), std::slice::from_ref(this));
    }
    let key = ctx.names().symbol_match_all.clone();
    delegate(ctx, this, args, "matchAll", &key, "g")
}

/// Con qué se sustituye una coincidencia.
pub(crate) enum Replacement {
    Function(Object),
    Template(JsString),
}

impl Replacement {
    pub(crate) fn new(ctx: &mut Context, value: &Value) -> JsResult<Replacement> {
        match value {
            Value::Object(function) if function.is_callable() => Ok(Replacement::Function(function.clone())),
            other => other.to_js_string(ctx).map(Replacement::Template),
        }
    }

    fn write(
        &self,
        ctx: &mut Context,
        out: &mut StringBuilder,
        text: &JsString,
        wanted: &JsString,
        at: usize,
    ) -> JsResult<()> {
        match self {
            Replacement::Function(function) => {
                let args = [Value::from(wanted), Value::from(at), Value::from(text)];
                out.push_js(&function.call(ctx, &Value::Undefined, &args)?.to_js_string(ctx)?);
                Ok(())
            }
            Replacement::Template(template) => {
                let found = Match { text, matched: wanted, start: at, captures: &[], groups: None };
                expand_replacement(ctx, out, template, &found)
            }
        }
    }
}

pub(super) fn replace(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    check_receiver(ctx, this, "replace")?;
    if is_direct(ctx, this, args) {
        return regexp::replace(ctx, args.arg(0), &[this.clone(), args.arg(1).clone()]);
    }
    let key = ctx.names().symbol_replace.clone();
    if let Some(result) = ask_pattern(ctx, this, args.arg(0), &key, &[args.arg(1).clone()])? {
        return Ok(result);
    }
    let text = this.to_js_string(ctx)?;
    let wanted = args.arg(0).to_js_string(ctx)?;
    let replacement = Replacement::new(ctx, args.arg(1))?;
    let Some(at) = text.index_of(&wanted, 0) else { return Ok(Value::String(text)) };
    let mut out = StringBuilder::with_capacity(text.len());
    out.push_view(text.view().slice(0, at));
    replacement.write(ctx, &mut out, &text, &wanted, at)?;
    out.push_view(text.view().slice(at + wanted.len(), text.len()));
    ctx.finish_string(out).map(Value::String)
}

pub(super) fn replace_all(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    check_receiver(ctx, this, "replaceAll")?;
    check_global(ctx, args.arg(0), "replaceAll")?;
    let key = ctx.names().symbol_replace.clone();
    if let Some(result) = ask_pattern(ctx, this, args.arg(0), &key, &[args.arg(1).clone()])? {
        return Ok(result);
    }
    let text = this.to_js_string(ctx)?;
    let wanted = args.arg(0).to_js_string(ctx)?;
    let replacement = Replacement::new(ctx, args.arg(1))?;
    let mut out = StringBuilder::with_capacity(text.len());
    let (mut copied, mut from) = (0, 0);
    while let Some(at) = text.index_of(&wanted, from) {
        ctx.tick()?;
        out.push_view(text.view().slice(copied, at));
        replacement.write(ctx, &mut out, &text, &wanted, at)?;
        copied = at + wanted.len();
        // El texto vacío se encuentra delante de cada unidad y al final.
        from = at + wanted.len().max(1);
        if from > text.len() || out.is_full() {
            break;
        }
    }
    if from == 0 {
        return Ok(Value::String(text));
    }
    out.push_view(text.view().slice(copied, text.len()));
    ctx.finish_string(out).map(Value::String)
}

pub(super) fn split(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    check_receiver(ctx, this, "split")?;
    if is_direct(ctx, this, args) {
        return regexp::split(ctx, args.arg(0), &[this.clone(), args.arg(1).clone()]);
    }
    let key = ctx.names().symbol_split.clone();
    if let Some(result) = ask_pattern(ctx, this, args.arg(0), &key, &[args.arg(1).clone()])? {
        return Ok(result);
    }
    let text = receiver(ctx, this, "split")?;
    let limit = if args.arg(1).is_undefined() { u32::MAX } else { args.arg(1).to_uint32(ctx)? };
    let separator = args.arg(0).to_js_string(ctx)?;
    if limit == 0 {
        return Ok(Value::Object(ctx.new_array(Vec::new())));
    }
    if args.arg(0).is_undefined() {
        return Ok(Value::Object(ctx.new_array(vec![Value::String(text)])));
    }
    let pieces = pieces(ctx, &text, &separator, limit.min(MAX_PIECES) as usize)?;
    if pieces.len() == MAX_PIECES as usize {
        return Err(ctx.range_error("Invalid array length"));
    }
    Ok(Value::Object(ctx.new_array(pieces)))
}

fn pieces(ctx: &mut Context, text: &JsString, separator: &JsString, limit: usize) -> JsResult<Vec<Value>> {
    let mut pieces = List::default();
    if separator.is_empty() {
        for unit in text.view().units().take(limit) {
            ctx.tick()?;
            pieces.push(Value::String(JsString::from_unit(unit)));
        }
        return Ok(pieces.take());
    }
    let mut start = 0;
    while pieces.len() < limit {
        ctx.tick()?;
        let end = text.index_of(separator, start);
        pieces.push(Value::String(text.substring(start, end.unwrap_or(text.len()))));
        match end {
            Some(end) => start = end + separator.len(),
            None => break,
        }
    }
    Ok(pieces.take())
}

/// Coincidencia de un patrón.
pub(crate) struct Match<'a> {
    pub(crate) text: &'a JsString,
    /// Lo encontrado. Un `exec` del programa puede dar algo que no está en el texto.
    pub(crate) matched: &'a JsString,
    pub(crate) start: usize,
    /// Lo que ha capturado cada grupo, desde el 1.
    pub(crate) captures: &'a [Value],
    /// Los grupos con nombre.
    pub(crate) groups: Option<&'a Object>,
}

/// Verdadero si hay algo que resolver en un texto de sustitución.
pub(crate) fn has_dollar(template: &JsString) -> bool {
    template.view().find(StrView::Latin1(b"$"), 0).is_some()
}

/// `GetSubstitution`: añade el texto de sustitución con sus `$&`, `$1`, `$<nombre>`… resueltos.
///
/// # Errors
///
/// Lo que lance leer un grupo con nombre.
pub(crate) fn expand_replacement(
    ctx: &mut Context,
    out: &mut StringBuilder,
    template: &JsString,
    found: &Match<'_>,
) -> JsResult<()> {
    let view = template.view();
    let after = (found.start + found.matched.len()).min(found.text.len());
    let unit_is = |at: usize, c: u8| view.get(at) == Some(u16::from(c));
    let mut at = 0;
    while let Some(dollar) = view.find(StrView::Latin1(b"$"), at) {
        out.push_view(view.slice(at, dollar));
        let next = view.get(dollar + 1).and_then(|unit| u8::try_from(unit).ok());
        at = dollar + 2;
        match next {
            Some(b'$') => out.push_str("$"),
            Some(b'&') => out.push_js(found.matched),
            Some(b'`') => out.push_view(found.text.view().slice(0, found.start)),
            Some(b'\'') => out.push_view(found.text.view().slice(after, found.text.len())),
            Some(b'0'..=b'9') => match group_number(view, dollar + 1, found.captures.len()) {
                Some((number, digits)) => {
                    if let Some(Value::String(text)) = found.captures.get(number - 1) {
                        out.push_js(text);
                    }
                    at = dollar + 1 + digits;
                }
                None => {
                    out.push_str("$");
                    at = dollar + 1;
                }
            },
            Some(b'<') if let Some(groups) = found.groups => {
                let mut end = at;
                while end < view.len() && !unit_is(end, b'>') {
                    end += 1;
                }
                if end == view.len() {
                    out.push_str("$<");
                    continue;
                }
                let value = groups.get(ctx, &JsString::from_view(view.slice(at, end)))?;
                if !value.is_undefined() {
                    out.push_js(&value.to_js_string(ctx)?);
                }
                at = end + 1;
            }
            _ => {
                out.push_str("$");
                at = dollar + 1;
            }
        }
    }
    out.push_view(view.slice(at.min(view.len()), view.len()));
    Ok(())
}

/// El grupo de `$n` o `$nn` y cuántas cifras ocupa. Se prefieren dos si ese grupo existe.
fn group_number(view: StrView<'_>, at: usize, count: usize) -> Option<(usize, usize)> {
    let digit =
        |at: usize| view.get(at).filter(|unit| (0x30..=0x39).contains(unit)).map(|unit| usize::from(unit - 0x30));
    let first = digit(at)?;
    if let Some(second) = digit(at + 1)
        && (1..=count).contains(&(first * 10 + second))
    {
        return Some((first * 10 + second, 2));
    }
    (1..=count).contains(&first).then_some((first, 1))
}
