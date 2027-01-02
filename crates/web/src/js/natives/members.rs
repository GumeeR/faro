//! Poner miembros en las clases, que al preparar un mundo se hace miles de veces.

use faro_js::{Args, Attrs, NativeFn, Property, Value, WellKnownSymbol};

const VISIBLE: Attrs = Attrs::ENUMERABLE.with(Attrs::CONFIGURABLE);

pub(super) const MEMBERS: &[(&str, NativeFn)] = &[
    ("expose", |ctx, _, args| {
        // `expose(...clases)`: las publica como las del navegador, con su nombre y sin que salgan al recorrer `window`.
        let global = ctx.global();
        for class in args {
            let Some(object) = class.as_object() else { continue };
            let name = object.get(ctx, "name")?.to_js_string(ctx)?;
            let hidden = Attrs::WRITABLE.with(Attrs::CONFIGURABLE);
            global.define_property(ctx, &name, Property::data(class.clone(), hidden))?;
            // Escritos dentro de `class` no salen al recorrerla.
            object.show_members(&["length", "name", "prototype"]);
            let prototype = object.get(ctx, "prototype")?;
            let Some(prototype) = prototype.as_object() else { continue };
            prototype.show_members(&["constructor"]);
            if !prototype.has_own_property(ctx, WellKnownSymbol::ToStringTag)? {
                prototype.define_property(
                    ctx,
                    WellKnownSymbol::ToStringTag,
                    Property::data(name, Attrs::CONFIGURABLE),
                )?;
            }
        }
        Ok(Value::Undefined)
    }),
    ("mixin", |ctx, _, args| {
        // `mixin(prototipo, miembros)`: le añade los miembros de un objeto, tal como estén escritos.
        let (Some(target), Some(members)) = (args.arg(0).as_object(), args.arg(1).as_object()) else {
            return Ok(Value::Undefined);
        };
        for key in members.own_keys(ctx)? {
            if let Some(property) = members.own_property(ctx, &key)? {
                target.define_property_or_throw(ctx, &key, property)?;
            }
        }
        Ok(Value::Undefined)
    }),
    ("properties", |ctx, _, args| {
        // `properties(prototipo, { nombre: { get, set } })`.
        let (Some(target), Some(members)) = (args.arg(0).as_object(), args.arg(1).as_object()) else {
            return Ok(Value::Undefined);
        };
        for key in members.own_keys(ctx)? {
            let member = members.get(ctx, &key)?.to_object(ctx)?;
            let (get, set) = (member.get(ctx, "get")?, member.get(ctx, "set")?);
            let (get, set) = (get.as_object().cloned(), set.as_object().cloned());
            target.define_property_or_throw(ctx, &key, Property::Accessor { get, set, attrs: VISIBLE })?;
        }
        Ok(Value::Undefined)
    }),
    ("constants", |ctx, _, args| {
        // `constants(clase, { NOMBRE: valor })`: están en la clase y en sus objetos.
        let (Some(class), Some(values)) = (args.arg(0).as_object(), args.arg(1).as_object()) else {
            return Ok(Value::Undefined);
        };
        let prototype = class.get(ctx, "prototype")?.to_object(ctx)?;
        for key in values.own_keys(ctx)? {
            let value = Property::data(values.get(ctx, &key)?, Attrs::ENUMERABLE);
            class.define_property_or_throw(ctx, &key, value.clone())?;
            prototype.define_property_or_throw(ctx, &key, value)?;
        }
        Ok(Value::Undefined)
    }),
];
