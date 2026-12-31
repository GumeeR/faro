//! `Symbol`.

use faro_base::hash::HashMap;

use super::unwrap_primitive;
use crate::object::Property;
use crate::shape::Attrs;
use crate::symbol::SymbolKind;
use crate::{Args, Context, JsResult, JsString, Symbol, Value};

/// Los símbolos de `Symbol.for`, que comparten todos los mundos del contexto.
#[derive(Default)]
struct Registry(std::cell::RefCell<HashMap<Vec<u16>, Symbol>>);

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.install_constructor(&intrinsics.symbol, &intrinsics.symbol_prototype, "Symbol", 0, |ctx, _, args| {
        if ctx.new_target().is_some() {
            return Err(ctx.type_error("Symbol is not a constructor"));
        }
        let description = match args.arg(0) {
            Value::Undefined => None,
            text => Some(text.to_js_string(ctx)?),
        };
        Ok(Value::Symbol(Symbol::new(description)))
    });
    if ctx.state::<Registry>().is_none() {
        ctx.set_state(Registry::default());
    }
    ctx.define(&intrinsics.symbol)
        .method("for", 1, |ctx, _, args| {
            let text = args.arg(0).to_js_string(ctx)?;
            Ok(Value::Symbol(ctx.symbol_for(&text)))
        })
        .method("keyFor", 1, |ctx, _, args| match args.arg(0) {
            Value::Symbol(symbol) if symbol.kind() == SymbolKind::Registered => Ok(Value::from(symbol.description())),
            Value::Symbol(_) => Ok(Value::Undefined),
            other => {
                let what = ctx.describe(other);
                Err(ctx.type_error(format!("{what} is not a symbol")))
            }
        });
    for (name, symbol) in ctx.names().well_known() {
        ctx.define(&intrinsics.symbol).property(name, Property::data(symbol.to_value(), Attrs::NONE));
    }
    let to_primitive = ctx.names().symbol_to_primitive.clone();
    ctx.define(&intrinsics.symbol_prototype)
        .method("toString", 0, |ctx, this, _| {
            let symbol = this_symbol(ctx, this, "Symbol.prototype.toString")?;
            Ok(Value::from(symbol.to_string()))
        })
        .method("valueOf", 0, |ctx, this, _| this_symbol(ctx, this, "Symbol.prototype.valueOf").map(Value::Symbol))
        .getter("description", |ctx, this, _| {
            let symbol = this_symbol(ctx, this, "Symbol.prototype.description")?;
            Ok(Value::from(symbol.description()))
        })
        .tag("Symbol")
        .attrs(Attrs::READONLY)
        .method(&to_primitive, 1, |ctx, this, _| {
            this_symbol(ctx, this, "Symbol.prototype [ @@toPrimitive ]").map(Value::Symbol)
        });
}

fn this_symbol(ctx: &mut Context, this: &Value, method: &str) -> JsResult<Symbol> {
    match unwrap_primitive(this) {
        Value::Symbol(symbol) => Ok(symbol),
        _ => Err(ctx.type_error(format!("{method} requires that 'this' be a Symbol"))),
    }
}

impl Context {
    /// `Symbol.for(texto)`: siempre el mismo símbolo para el mismo texto.
    pub fn symbol_for(&mut self, text: &JsString) -> Symbol {
        let Some(registry) = self.state::<Registry>() else {
            return Symbol::with_kind(Some(text.clone()), SymbolKind::Registered);
        };
        let mut symbols = registry.0.borrow_mut();
        let make = || Symbol::with_kind(Some(text.clone()), SymbolKind::Registered);
        symbols.entry(text.to_vec()).or_insert_with(make).clone()
    }
}
