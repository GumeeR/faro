//! Un `console` mínimo. Qué se hace con cada mensaje lo decide el anfitrión.

use crate::{ConsoleLevel, Context, JsResult, Value};

pub(super) fn install(ctx: &mut Context) {
    let console = ctx.new_object();
    ctx.define(&console)
        .attrs(crate::Attrs::ALL)
        .method("log", 0, |ctx, _, args| write(ctx, ConsoleLevel::Log, args))
        .method("info", 0, |ctx, _, args| write(ctx, ConsoleLevel::Info, args))
        .method("debug", 0, |ctx, _, args| write(ctx, ConsoleLevel::Debug, args))
        .method("warn", 0, |ctx, _, args| write(ctx, ConsoleLevel::Warn, args))
        .method("error", 0, |ctx, _, args| write(ctx, ConsoleLevel::Error, args));
    ctx.publish("console", console);
}

fn write(ctx: &mut Context, level: ConsoleLevel, args: &[Value]) -> JsResult {
    ctx.host().console(ctx, level, args)?;
    Ok(Value::Undefined)
}
