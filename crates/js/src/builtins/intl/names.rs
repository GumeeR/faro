//! `Intl.DisplayNames`.

use faro_intl::{DisplayNameType, DisplayNames, LanguageDisplay, Width};

use super::{create, install_service, optional, prototype_of, receiver, record};
use crate::builtins::locale::options::Options;
use crate::builtins::locale::{check, locales_from};
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

const NAME: &str = "Intl.DisplayNames";

pub(super) struct Names {
    names: DisplayNames,
    /// Qué se da por un código sin nombre: `code` o `none`.
    fallback: &'static str,
}

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<Names>(ctx, intl, 2, construct);
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_display_names_prototype)
        .method("resolvedOptions", 0, |ctx, this, _| {
            let Names { names, fallback } = &receiver::<Names>(ctx, this, "resolvedOptions")?.kind;
            let is_language = names.kind() == DisplayNameType::Language;
            Ok(record(
                ctx,
                [
                    ("locale", Value::from(names.locale())),
                    ("style", Value::from(names.style().as_str())),
                    ("type", Value::from(names.kind().as_str())),
                    ("fallback", Value::from(*fallback)),
                    ("languageDisplay", optional(is_language.then_some(names.language_display().as_str()))),
                ],
            ))
        })
        .method("of", 1, |ctx, this, args| {
            let Names { names, fallback } = &receiver::<Names>(ctx, this, "of")?.kind;
            let code = args.arg(0).to_std_string(ctx)?;
            if *fallback == "code" {
                return check(ctx, names.of_or_code(&code)).map(Value::from);
            }
            Ok(check(ctx, names.of(&code))?.map_or(Value::Undefined, Value::from))
        })
        .tag(NAME);
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new(NAME)?;
    let prototype = prototype_of::<Names>(ctx)?;
    let locales = locales_from(ctx, args.arg(0))?;
    // Aquí las opciones son obligatorias, porque lo es el tipo.
    if args.arg(1).is_undefined() {
        return Err(ctx.type_error("invalid_argument"));
    }
    let options = Options::strict(ctx, args.arg(1), NAME)?;
    options.check_locale_matcher(ctx)?;
    let style = options.choice(ctx, "style", Width::parse)?.unwrap_or(Width::Long);
    let Some(kind) = options.choice(ctx, "type", DisplayNameType::parse)? else {
        return Err(ctx.type_error("invalid_argument"));
    };
    let fallback = options.choice(ctx, "fallback", |text| ["code", "none"].into_iter().find(|f| *f == text))?;
    let display = options.choice(ctx, "languageDisplay", LanguageDisplay::parse)?;
    let names = DisplayNames::new(&locales, kind, style, display.unwrap_or(LanguageDisplay::Dialect));
    Ok(Value::Object(create(ctx, &prototype, Names { names, fallback: fallback.unwrap_or("code") })))
}
