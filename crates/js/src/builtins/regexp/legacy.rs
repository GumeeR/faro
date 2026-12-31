//! `RegExp.$1`, `RegExp.lastMatch` y las demás propiedades de antes de que hubiera norma: cuentan la última coincidencia, la haya pedido
//! quien la haya pedido.

use faro_regex::Match;

use crate::object::Object;
use crate::{Args, Context, JsResult, JsString, Value};

/// La última coincidencia de un mundo.
#[derive(Default)]
pub(crate) struct LastMatch {
    found: Option<(JsString, Match)>,
    /// `RegExp.input`: el texto en el que se buscó, o lo que el programa haya puesto después.
    input: Option<JsString>,
}

impl LastMatch {
    pub(super) fn new(text: &JsString, found: Match) -> LastMatch {
        LastMatch { found: Some((text.clone(), found)), input: Some(text.clone()) }
    }

    /// Un trozo del texto, que se decide a partir de la coincidencia.
    fn slice(&self, choose: impl FnOnce(&Match, usize) -> Option<(usize, usize)>) -> JsString {
        let Some((text, found)) = &self.found else { return JsString::empty() };
        choose(found, text.len()).map_or_else(JsString::empty, |(start, end)| text.substring(start, end))
    }

    fn group(&self, number: usize) -> JsString {
        self.slice(|found, _| found.group(number).map(|range| (range.start, range.end)))
    }
}

fn read(ctx: &Context, choose: impl FnOnce(&LastMatch) -> JsString) -> JsResult {
    let text = ctx.current_realm().inner().regex.get().map(|state| choose(&state.last_match.borrow()));
    Ok(Value::String(text.unwrap_or_else(JsString::empty)))
}

fn input(ctx: &mut Context, _: &Value, _: &[Value]) -> JsResult {
    read(ctx, |last| last.input.clone().unwrap_or_else(JsString::empty))
}

fn set_input(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let text = args.arg(0).to_js_string(ctx)?;
    if let Some(state) = ctx.current_realm().inner().regex.get() {
        state.last_match.borrow_mut().input = Some(text);
    }
    Ok(Value::Undefined)
}

fn last_match(ctx: &mut Context, _: &Value, _: &[Value]) -> JsResult {
    read(ctx, |last| last.group(0))
}

fn last_paren(ctx: &mut Context, _: &Value, _: &[Value]) -> JsResult {
    read(ctx, |last| {
        last.slice(|found, _| {
            let number = found.groups().len() - 1;
            found.group(number).filter(|_| number > 0).map(|range| (range.start, range.end))
        })
    })
}

fn left_context(ctx: &mut Context, _: &Value, _: &[Value]) -> JsResult {
    read(ctx, |last| last.slice(|found, _| Some((0, found.range().start))))
}

fn right_context(ctx: &mut Context, _: &Value, _: &[Value]) -> JsResult {
    read(ctx, |last| last.slice(|found, length| Some((found.range().end, length))))
}

/// Escribir en las demás no hace nada, pero tampoco es un error.
fn ignore(_: &mut Context, _: &Value, _: &[Value]) -> JsResult {
    Ok(Value::Undefined)
}

pub(super) fn install(ctx: &mut Context, constructor: &Object) {
    ctx.define(constructor)
        .accessor("input", input, set_input)
        .accessor("$_", input, set_input)
        .accessor("lastMatch", last_match, ignore)
        .accessor("$&", last_match, ignore)
        .accessor("lastParen", last_paren, ignore)
        .accessor("$+", last_paren, ignore)
        .accessor("leftContext", left_context, ignore)
        .accessor("$`", left_context, ignore)
        .accessor("rightContext", right_context, ignore)
        .accessor("$'", right_context, ignore)
        .accessor("$1", |ctx, _, _| read(ctx, |last| last.group(1)), ignore)
        .accessor("$2", |ctx, _, _| read(ctx, |last| last.group(2)), ignore)
        .accessor("$3", |ctx, _, _| read(ctx, |last| last.group(3)), ignore)
        .accessor("$4", |ctx, _, _| read(ctx, |last| last.group(4)), ignore)
        .accessor("$5", |ctx, _, _| read(ctx, |last| last.group(5)), ignore)
        .accessor("$6", |ctx, _, _| read(ctx, |last| last.group(6)), ignore)
        .accessor("$7", |ctx, _, _| read(ctx, |last| last.group(7)), ignore)
        .accessor("$8", |ctx, _, _| read(ctx, |last| last.group(8)), ignore)
        .accessor("$9", |ctx, _, _| read(ctx, |last| last.group(9)), ignore);
}
