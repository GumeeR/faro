//! `Intl.Collator`.

use faro_unicode::Sensitivity;

use super::{bound, create, install_service, prototype_of, receiver, record};
use crate::builtins::locale::{ChosenCollator, collator, compare_with};
use crate::object::Object;
use crate::{Args, Context, JsResult, Value};

const NAME: &str = "Intl.Collator";

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<ChosenCollator>(ctx, intl, 0, |ctx, _, args| {
        let prototype = prototype_of::<ChosenCollator>(ctx)?;
        let chosen = collator(ctx, args.arg(0), args.arg(1), NAME)?;
        Ok(Value::Object(create(ctx, &prototype, chosen)))
    });
    let realm = ctx.realm();
    ctx.define(&realm.intrinsics().intl_collator_prototype)
        .method("resolvedOptions", 0, resolved_options)
        .getter("compare", |ctx, this, _| {
            let data = receiver::<ChosenCollator>(ctx, this, "get compare")?;
            let Value::Object(object) = this else { return Ok(Value::Undefined) };
            Ok(bound(ctx, object, &data.bound, 2, |ctx, object, _, args| {
                let chosen = receiver::<ChosenCollator>(ctx, &Value::Object(object.clone()), "compare")?;
                let (a, b) = (args.arg(0).to_js_string(ctx)?, args.arg(1).to_js_string(ctx)?);
                Ok(compare_with(&chosen.kind.collator, &a, &b))
            }))
        })
        .tag(NAME);
}

fn resolved_options(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let chosen = &receiver::<ChosenCollator>(ctx, this, "resolvedOptions")?.kind;
    let sensitivity = match chosen.collator.sensitivity {
        Sensitivity::Base => "base",
        Sensitivity::Accent => "accent",
        Sensitivity::Case => "case",
        Sensitivity::Variant => "variant",
    };
    Ok(record(
        ctx,
        [
            ("locale", Value::from(chosen.collation.locale.as_str())),
            ("usage", Value::from(chosen.usage)),
            ("sensitivity", Value::from(sensitivity)),
            ("ignorePunctuation", Value::Bool(chosen.collator.ignore_punctuation)),
            ("collation", Value::from("default")),
            ("numeric", Value::Bool(chosen.collation.numeric)),
            ("caseFirst", Value::from(chosen.collation.case_first.as_str())),
        ],
    ))
}
