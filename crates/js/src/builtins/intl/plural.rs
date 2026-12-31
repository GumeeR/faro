//! `Intl.PluralRules`.

use faro_intl::{CompactDisplay, Decimal, Notation, PluralRules, PluralRulesOptions, PluralType, ResolvedDigits};

use super::number::{put_digits, put_rounding};
use super::{array, create, install_service, optional, prototype_of, put, receiver};
use crate::builtins::locale::options::Options;
use crate::builtins::locale::{check, locales_from};
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

const NAME: &str = "Intl.PluralRules";

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<PluralRules>(ctx, intl, 0, construct);
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_plural_rules_prototype)
        .method("resolvedOptions", 0, resolved_options)
        .method("select", 1, |ctx, this, args| {
            let rules = receiver::<PluralRules>(ctx, this, "select")?;
            let value = Decimal::from(args.arg(0).to_number(ctx)?);
            Ok(Value::from(rules.kind.select(&value).as_str()))
        })
        .method("selectRange", 2, |ctx, this, args| {
            let rules = receiver::<PluralRules>(ctx, this, "selectRange")?;
            for (at, name) in ["startRange", "endRange"].into_iter().enumerate() {
                if args.arg(at).is_undefined() {
                    return Err(ctx.type_error(format!("Invalid {name} : undefined")));
                }
            }
            let start = Decimal::from(args.arg(0).to_number(ctx)?);
            let end = Decimal::from(args.arg(1).to_number(ctx)?);
            check(ctx, rules.kind.select_range(&start, &end)).map(|category| Value::from(category.as_str()))
        })
        .tag(NAME);
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new(NAME)?;
    let prototype = prototype_of::<PluralRules>(ctx)?;
    let locales = locales_from(ctx, args.arg(0))?;
    let options = Options::new(ctx, args.arg(1), NAME)?;
    options.check_locale_matcher(ctx)?;
    let chosen = PluralRulesOptions {
        kind: options.choice(ctx, "type", PluralType::parse)?,
        notation: options.choice(ctx, "notation", Notation::parse)?,
        compact_display: options.choice(ctx, "compactDisplay", CompactDisplay::parse)?,
        digits: options.digits(ctx)?,
    };
    let rules = check(ctx, PluralRules::new(&locales, chosen))?;
    Ok(Value::Object(create(ctx, &prototype, rules)))
}

fn resolved_options(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let rules = &receiver::<PluralRules>(ctx, this, "resolvedOptions")?.kind;
    let numbers = rules.numbers();
    let object = ctx.new_object();
    let compact = (numbers.notation == Notation::Compact).then_some(numbers.compact_display.as_str());
    let fields = [
        ("locale", Value::from(rules.locale())),
        ("type", Value::from(rules.kind().as_str())),
        ("notation", Value::from(numbers.notation.as_str())),
        ("compactDisplay", optional(compact)),
    ];
    fields.into_iter().for_each(|(name, value)| put(ctx, &object, name, value));
    // Al revés que `NumberFormat`, si cuentan las cifras significativas no dice nada de los decimales.
    let fraction = numbers.digits.fraction.filter(|_| numbers.digits.significant.is_none());
    put_digits(ctx, &object, &ResolvedDigits { fraction, ..numbers.digits });
    let categories = array(ctx, rules.categories().into_iter().map(|category| Value::from(category.as_str())));
    put(ctx, &object, "pluralCategories", categories);
    put_rounding(ctx, &object, &numbers.digits);
    Ok(Value::Object(object))
}
