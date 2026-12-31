//! `Proxy`. Lo que hace cada trampa está en `object/proxy.rs`.

use crate::object::{Flags, Object, ProxyData, new_proxy};
use crate::{Args, Context, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let constructor = &realm.intrinsics().proxy;
    // `Proxy` no tiene `prototype`: sus instancias no heredan de nada.
    ctx.install_function_constructor(constructor, "Proxy", 2, |ctx, _, args| {
        ctx.require_new("Proxy")?;
        new_proxy(ctx, args.arg(0), args.arg(1)).map(Value::Object)
    });
    constructor.set_flag(Flags::UNTRACED);
    ctx.define(constructor).method("revocable", 2, |ctx, _, args| {
        let proxy = new_proxy(ctx, args.arg(0), args.arg(1))?;
        let revoke = ctx.new_function_with("", 0, proxy.clone(), |_, proxy: &Object, _, _| {
            if let Some(data) = proxy.data::<ProxyData>() {
                data.revoke();
            }
            Ok(Value::Undefined)
        });
        let result = ctx.new_object();
        result.set(ctx, "proxy", proxy)?;
        result.set(ctx, "revoke", revoke)?;
        Ok(Value::Object(result))
    });
}
