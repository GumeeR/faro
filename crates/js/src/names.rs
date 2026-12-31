//! Las claves que usa el propio motor, ya preparadas.

use crate::gc::Heap;
use crate::key::{PropertyKey, ToKey};
use crate::symbol::SymbolKind;
use crate::{Context, JsString, Symbol};

macro_rules! names {
    (texts { $($field:ident = $text:literal,)+ } symbols { $($symbol:ident $variant:ident = $name:literal,)+ }) => {
        /// Claves que usa el motor.
        #[allow(missing_docs)]
        pub struct Names {
            $(pub $field: PropertyKey,)+
            $(pub $symbol: PropertyKey,)+
            /// Donde guarda su traza un objeto que no es un error, si se la da `Error.captureStackTrace`.
            pub(crate) private_stack: PropertyKey,
            /// Donde guarda el suyo un objeto que hereda de `Intl.NumberFormat` a la antigua, sin `class`.
            pub(crate) intl_fallback: PropertyKey,
        }

        impl Names {
            pub(crate) fn new(heap: &Heap) -> Names {
                Names {
                    $($field: heap.key_from_str($text),)+
                    $($symbol: PropertyKey::Symbol(Symbol::new(Some(JsString::new(concat!("Symbol.", $name))))),)+
                    private_stack: PropertyKey::Symbol(Symbol::with_kind(None, SymbolKind::Private)),
                    intl_fallback: PropertyKey::Symbol(Symbol::new(Some(JsString::new("IntlLegacyConstructedSymbol")))),
                }
            }

            /// Los símbolos conocidos, con el nombre que tienen en `Symbol`.
            pub(crate) fn well_known(&self) -> [(&'static str, &PropertyKey); [$($name),+].len()] {
                [$(($name, &self.$symbol)),+]
            }
        }

        /// Los símbolos conocidos del lenguaje, para usarlos como clave desde Rust.
        ///
        /// ```
        /// use faro_js::{Args, Context, Value, WellKnownSymbol};
        ///
        /// let mut ctx = Context::new();
        /// let dice = ctx.new_object();
        /// ctx.define(&dice).method(WellKnownSymbol::ToPrimitive, 1, |_, _, _| Ok(Value::from(4)));
        /// ctx.global().set(&mut ctx, "dice", dice).unwrap();
        /// assert_eq!(ctx.eval("dice + 2").unwrap().as_number(), Some(6.0));
        /// ```
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[allow(missing_docs)]
        pub enum WellKnownSymbol {
            $($variant,)+
        }

        impl ToKey for WellKnownSymbol {
            fn to_key(self, ctx: &Context) -> PropertyKey {
                let names = ctx.names_ref();
                match self {
                    $(WellKnownSymbol::$variant => names.$symbol.clone(),)+
                }
            }
        }
    };
}

names! {
    texts {
        length = "length",
        name = "name",
        prototype = "prototype",
        constructor = "constructor",
        to_string = "toString",
        value_of = "valueOf",
        to_json = "toJSON",
        value = "value",
        done = "done",
        next = "next",
        return_ = "return",
        throw = "throw",
        then = "then",
        set = "set",
        add = "add",
        has = "has",
        keys = "keys",
        size = "size",
        join = "join",
        callee = "callee",
        message = "message",
        cause = "cause",
        stack = "stack",
        errors = "errors",
        proto = "__proto__",
        raw = "raw",
        resolve = "resolve",
        last_index = "lastIndex",
        exec = "exec",
        flags = "flags",
        index = "index",
        input = "input",
        groups = "groups",
        indices = "indices",
        type_undefined = "undefined",
        type_object = "object",
        type_boolean = "boolean",
        type_number = "number",
        type_string = "string",
        type_symbol = "symbol",
        type_bigint = "bigint",
        type_function = "function",
    }
    symbols {
        symbol_async_dispose AsyncDispose = "asyncDispose",
        symbol_async_iterator AsyncIterator = "asyncIterator",
        symbol_dispose Dispose = "dispose",
        symbol_has_instance HasInstance = "hasInstance",
        symbol_is_concat_spreadable IsConcatSpreadable = "isConcatSpreadable",
        symbol_iterator Iterator = "iterator",
        symbol_match Match = "match",
        symbol_match_all MatchAll = "matchAll",
        symbol_replace Replace = "replace",
        symbol_search Search = "search",
        symbol_species Species = "species",
        symbol_split Split = "split",
        symbol_to_primitive ToPrimitive = "toPrimitive",
        symbol_to_string_tag ToStringTag = "toStringTag",
        symbol_unscopables Unscopables = "unscopables",
    }
}
