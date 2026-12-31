//! `Intl.ListFormat`.

use faro_intl::{ListFormat, ListType, PartKind, Width};

use super::{create, install_service, prototype_of, receiver, record};
use crate::builtins::locale::locales_from;
use crate::builtins::locale::options::Options;
use crate::memory::List;
use crate::object::Object;
use crate::string::StringBuilder;
use crate::{Args, Context, JsResult, JsString, Value};

const NAME: &str = "Intl.ListFormat";

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<ListFormat>(ctx, intl, 0, construct);
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_list_format_prototype)
        .method("resolvedOptions", 0, |ctx, this, _| {
            let format = &receiver::<ListFormat>(ctx, this, "resolvedOptions")?.kind;
            Ok(record(
                ctx,
                [
                    ("locale", Value::from(format.locale())),
                    ("type", Value::from(format.kind().as_str())),
                    ("style", Value::from(format.style().as_str())),
                ],
            ))
        })
        .method("format", 1, |ctx, this, args| {
            let format = receiver::<ListFormat>(ctx, this, "format")?;
            let mut out = StringBuilder::new();
            visit(ctx, &format.kind, args.arg(0), |_, separator, item| {
                out.push_str(separator);
                out.push_js(item);
                !out.is_full()
            })?;
            ctx.finish_string(out).map(Value::String)
        })
        .method("formatToParts", 1, |ctx, this, args| {
            let format = receiver::<ListFormat>(ctx, this, "formatToParts")?;
            // Lo que separa dos elementos vacíos es, junto, un solo trozo.
            let mut literal = String::new();
            let mut parts = Vec::new();
            visit(ctx, &format.kind, args.arg(0), |ctx, separator, item| {
                literal.push_str(separator);
                if !item.is_empty() {
                    if !literal.is_empty() {
                        parts.push(piece(ctx, PartKind::Literal, Value::from(std::mem::take(&mut literal))));
                    }
                    parts.push(piece(ctx, PartKind::Element, Value::String(item.clone())));
                }
                true
            })?;
            if !literal.is_empty() {
                parts.push(piece(ctx, PartKind::Literal, Value::from(literal)));
            }
            Ok(Value::Object(ctx.new_array(parts)))
        })
        .tag(NAME);
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new(NAME)?;
    let prototype = prototype_of::<ListFormat>(ctx)?;
    let locales = locales_from(ctx, args.arg(0))?;
    let options = Options::strict(ctx, args.arg(1), NAME)?;
    options.check_locale_matcher(ctx)?;
    let kind = options.choice(ctx, "type", ListType::parse)?.unwrap_or(ListType::Conjunction);
    let style = options.choice(ctx, "style", Width::parse)?.unwrap_or(Width::Long);
    Ok(Value::Object(create(ctx, &prototype, ListFormat::new(&locales, kind, style))))
}

fn piece(ctx: &mut Context, kind: PartKind, value: Value) -> Value {
    record(ctx, [("type", Value::from(kind.as_str())), ("value", value)])
}

/// Da a `write` cada elemento con lo que va delante, hasta que diga que no quiere más. Los textos no se copian: pueden ser enormes, y puede
/// haber muchas veces el mismo.
fn visit(
    ctx: &mut Context,
    format: &ListFormat,
    list: &Value,
    mut write: impl FnMut(&mut Context, &str, &JsString) -> bool,
) -> JsResult<()> {
    if list.is_undefined() {
        return Ok(());
    }
    let mut items: List<JsString> = List::default();
    ctx.iterate(list, |ctx, item| match item {
        Value::String(text) => {
            items.push(text);
            Ok(())
        }
        other => {
            let what = ctx.describe(&other);
            Err(ctx.type_error(format!("Iterable yielded {what} which is not a string")))
        }
    })?;
    let Some(last) = items.last() else { return Ok(()) };
    // Lo que se escribe entre dos elementos solo depende del que va detrás si es el último, y basta con ver cómo empieza.
    let beginning = last.view().slice(0, last.len().min(8)).to_std_string();
    let mut beginnings = vec![""; items.len()];
    beginnings[items.len() - 1] = &beginning;
    for (separator, item) in format.separators(&beginnings).zip(items.iter()) {
        ctx.tick()?;
        if !write(ctx, separator, item) {
            break;
        }
    }
    Ok(())
}
