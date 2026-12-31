//! `crypto.subtle`: lleva las cuentas de la página a [`crate::crypto`] y trae lo que sale.

use std::sync::Arc;

use super::*;
use crate::crypto::{Answer, Arg, Job, elsewhere};
use crate::js::World;
use crate::workers::Mail;

/// Los octetos de un texto en el que cada unidad es uno.
fn job(ctx: &mut Context, args: &[Value]) -> JsResult<Job> {
    let name = text(ctx, args, 0)?;
    let mut list = Vec::with_capacity(args.len());
    for (index, value) in args.iter().enumerate().skip(1) {
        list.push(if value.as_string().is_some() {
            Arg::Bytes(bytes_arg(ctx, args, index)?)
        } else {
            Arg::Number(value.to_uint32(ctx)?)
        });
    }
    Ok(Job { name, args: list })
}

fn answer(ctx: &mut Context, answer: Answer) -> Value {
    let Some(parts) = answer else { return Value::Null };
    let parts = parts.iter().map(|part| JsString::from_latin1(part).into()).collect();
    ctx.new_array(parts).into()
}

/// Ha terminado una cuenta que se hacía aparte.
pub(crate) fn finished(ctx: &mut Context, world: &World, id: u32, result: Answer) -> JsResult<()> {
    if world.sums.borrow_mut().remove(&id).is_some() {
        let result = answer(ctx, result);
        world.hook(ctx, "computed", &[id.into(), result])?;
    }
    Ok(())
}

pub(super) const CRYPTO: &[(&str, NativeFn)] = &[
    ("isSecure", |ctx, _, _| {
        let world = world(ctx);
        let url = world.core.borrow().url.clone();
        Ok(world.place.is_secure(&url).into())
    }),
    ("compute", |ctx, _, args| {
        // (qué, datos…): lo que sale, o `null` si no se puede
        let result = job(ctx, args)?.run(&|| false);
        Ok(answer(ctx, result))
    }),
    ("computeLater", |ctx, _, args| {
        // (número, qué, datos…): falso si es corta y es mejor hacerla ya. Lo que salga llega con `computed`.
        let id = args.arg(0).to_uint32(ctx)?;
        let job = job(ctx, args.get(1..).unwrap_or_default())?;
        if !job.is_slow() {
            return Ok(false.into());
        }
        let world = world(ctx);
        // Los datos están fuera del montón, pero siguen siendo de la página. Cuando se cierre se soltará la marca, y se dejará a medias.
        let Some(hold) = ctx.reserve_memory(job.size()) else { return Err(ctx.range_error("Out of memory")) };
        let mark = Arc::new(());
        let is_wanted = Arc::downgrade(&mark);
        world.sums.borrow_mut().insert(id, (mark, hold));
        let (inbox, frame) = (world.place.tree.inbox.clone(), world.place.frame.id);
        elsewhere(move || {
            let is_over = || is_wanted.strong_count() == 0;
            if !is_over() {
                let result = job.run(&is_over);
                inbox.post(Mail::Sum { frame, id, result });
            }
        });
        Ok(true.into())
    }),
];
