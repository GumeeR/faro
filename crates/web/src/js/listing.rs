//! Las listas que la página solo puede leer y que no son de nodos: `FileList`, `CSSRuleList`, `DOMRectList`…
//!
//! Lo que enseñan está en un array que la página no ve. Quien lo tiene lo cambia, y la lista lo nota porque no se queda con nada.

use std::cell::RefCell;
use std::rc::Rc;

use faro_js::{
    Args, Attrs, Context, Forker, IndexedAccess, JsResult, JsString, NativeData, NativeFn, Object, Property, Trace,
    Tracer, Value, WellKnownSymbol,
};

use super::secret::Secret;

pub(super) struct Listing {
    /// De qué clase es, para no hacer caso a los métodos de otra.
    brand: JsString,
    values: Object,
    /// Una función que pone el array al día, para las que cambian sin que nadie avise.
    refresh: Option<Object>,
    /// Lo que guarda de más.
    pub secret: RefCell<Option<Secret>>,
}

impl Trace for Listing {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.values.trace(tracer);
        self.refresh.trace(tracer);
        self.secret.borrow().iter().for_each(|secret| secret.trace(tracer));
    }
}

static INDEXED: IndexedAccess = IndexedAccess {
    length: |ctx, list| fresh(ctx, list).and_then(|values| values.map_or(Ok(0), |values| length_of(ctx, &values))),
    get: |ctx, list, index| fresh(ctx, list).and_then(|values| item_of(ctx, values, index)),
    set: None,
};

impl NativeData for Listing {
    fn class_name(&self) -> &'static str {
        "Object"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        Some(&INDEXED)
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        let refresh = self.refresh.as_ref().map(|refresh| forker.object(refresh));
        let secret = RefCell::new(self.secret.borrow().as_ref().map(|secret| secret.fork(forker)));
        Some(Rc::new(Listing { brand: self.brand.clone(), values: forker.object(&self.values), refresh, secret }))
    }
}

/// Lo que enseña ahora.
fn fresh(ctx: &mut Context, list: &Object) -> JsResult<Option<Object>> {
    let Some(listing) = list.data::<Listing>() else { return Ok(None) };
    if let Some(refresh) = &listing.refresh {
        refresh.clone().call(ctx, &Value::Undefined, &[])?;
    }
    Ok(Some(listing.values.clone()))
}

fn length_of(ctx: &mut Context, values: &Object) -> JsResult<u32> {
    values.get(ctx, "length")?.to_uint32(ctx)
}

fn item_of(ctx: &mut Context, values: Option<Object>, index: u32) -> JsResult {
    match values {
        // Más allá del final puede haber algo puesto por la página en `Array.prototype`.
        Some(values) if index < length_of(ctx, &values)? => values.get(ctx, index),
        _ => Ok(Value::Undefined),
    }
}

/// La lista sobre la que se llama a un método, si es de las suyas.
fn own<'a>(ctx: &mut Context, this: &'a Value, brand: &JsString) -> JsResult<&'a Object> {
    let list = this.as_object().filter(|list| list.data::<Listing>().is_some_and(|listing| listing.brand == *brand));
    list.ok_or_else(|| ctx.type_error("Illegal invocation"))
}

pub(super) const LISTINGS: &[(&str, NativeFn)] = &[
    ("listMembers", |ctx, _, args| {
        // `listMembers(prototipo, clase, si tiene item)`: lo que tienen todas.
        let Some(prototype) = args.arg(0).as_object() else { return Ok(Value::Undefined) };
        let name = args.arg(1).to_js_string(ctx)?;
        let brand = name.clone();
        let length = ctx.new_closure("get length", 0, move |ctx, this, _| {
            let list = own(ctx, this, &brand)?;
            (INDEXED.length)(ctx, list).map(Value::from)
        });
        let attrs = Attrs::ENUMERABLE.with(Attrs::CONFIGURABLE);
        prototype.define_property(ctx, "length", Property::Accessor { get: Some(length), set: None, attrs })?;
        if args.arg(2).to_boolean() {
            let item = ctx.new_closure("item", 1, move |ctx, this, args| {
                let list = own(ctx, this, &name)?;
                if args.is_empty() {
                    let what =
                        format!("Failed to execute 'item' on '{name}': 1 argument required, but only 0 present.");
                    return Err(ctx.type_error(&what));
                }
                let index = args.arg(0).to_uint32(ctx)?;
                let value = (INDEXED.get)(ctx, list, index)?;
                Ok(if value.is_undefined() { Value::Null } else { value })
            });
            prototype.define_property(ctx, "item", Property::data(item, Attrs::ALL))?;
        }
        let values = args.arg(3).clone();
        prototype.define_property(ctx, WellKnownSymbol::Iterator, Property::data(values, Attrs::HIDDEN))?;
        Ok(Value::Undefined)
    }),
    ("listOf", |ctx, _, args| {
        // `listOf(prototipo, clase, array, función que lo pone al día)`
        let brand = args.arg(1).to_js_string(ctx)?;
        let (Some(prototype), Some(values)) = (args.arg(0).as_object(), args.arg(2).as_object()) else {
            return Ok(Value::Undefined);
        };
        let listing = Listing {
            brand,
            values: values.clone(),
            refresh: args.arg(3).as_object().cloned(),
            secret: RefCell::default(),
        };
        Ok(ctx.new_object_with(prototype, listing).into())
    }),
    ("isListing", |_, _, args| {
        // `isListing(objeto, clase)`: si es de esa, o de cualquiera si no se dice.
        let brand = args.arg(1).as_string();
        let is_own = |list: &Object| {
            list.data::<Listing>().is_some_and(|listing| brand.is_none_or(|brand| listing.brand == *brand))
        };
        Ok(args.arg(0).as_object().is_some_and(is_own).into())
    }),
];
