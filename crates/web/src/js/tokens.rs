//! `DOMTokenList`: `classList` y los que se le parecen.

use faro_dom::Name;
use faro_js::{
    Args, Attrs, Context, IndexedAccess, JsResult, NativeData, Object, Property, Trace, Tracer, Value, WellKnownSymbol,
};

use super::held::Held;
use super::mutation::settle;
use super::world::world;
use super::{exception, this_node};

/// Las palabras de un atributo.
struct Tokens {
    element: Held,
    attribute: Name,
    /// Las palabras que Faro atiende, separadas por espacios. Sin lista, las palabras son de la página y `supports` no tiene sentido.
    supported: Option<String>,
}

impl Trace for Tokens {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.element.trace(tracer);
    }
}

impl Tokens {
    /// El atributo tal como está escrito.
    fn text(&self, ctx: &mut Context) -> String {
        self.element.with(ctx, |ctx, node| world(ctx).read(|d| d.attr(node, &self.attribute).unwrap_or("").to_owned()))
    }

    fn read(&self, ctx: &mut Context) -> Vec<String> {
        self.element.with(ctx, |ctx, node| {
            world(ctx).read(|d| {
                let mut out: Vec<String> = Vec::new();
                for word in d.attr(node, &self.attribute).unwrap_or("").split_ascii_whitespace() {
                    if !out.iter().any(|known| known == word) {
                        out.push(word.to_owned());
                    }
                }
                out
            })
        })
    }

    fn write(&self, ctx: &mut Context, words: &[String]) {
        self.element.with(ctx, |ctx, node| {
            let world = world(ctx);
            // Quitar algo de un atributo que no existe no lo crea.
            if words.is_empty() && world.read(|d| d.attr(node, &self.attribute).is_none()) {
                return;
            }
            world.write(|d| d.set_attr(node, self.attribute.clone(), words.join(" ")));
            settle(ctx);
        });
    }
}

impl NativeData for Tokens {
    fn class_name(&self) -> &'static str {
        "DOMTokenList"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        static ACCESS: IndexedAccess = IndexedAccess {
            length: |ctx, list| Ok(words(ctx, list).len() as u32),
            get: |ctx, list, index| Ok(words(ctx, list).get(index as usize).map(String::as_str).into()),
            set: None,
        };
        Some(&ACCESS)
    }
}

fn words(ctx: &mut Context, list: &Object) -> Vec<String> {
    list.data::<Tokens>().map_or(Vec::new(), |t| t.read(ctx))
}

/// La lista de palabras de un atributo de `this`.
pub(super) fn tokens(ctx: &mut Context, this: &Value, attribute: Name, supported: Option<String>) -> JsResult {
    let node = this_node(ctx, this)?;
    let element = Held::new(ctx, node);
    Ok(ctx.new_instance(Tokens { element, attribute, supported }).into())
}

/// Un argumento que tiene que ser una sola palabra.
fn token(ctx: &mut Context, value: &Value, method: &str) -> JsResult<String> {
    let word = value.to_std_string(ctx)?;
    let what = format!("Failed to execute '{method}' on 'DOMTokenList'");
    if word.is_empty() {
        return Err(exception(ctx, "SyntaxError", &format!("{what}: The token provided must not be empty.")));
    }
    if word.contains(|c: char| c.is_ascii_whitespace()) {
        let message = format!(
            "{what}: The token provided ('{word}') contains HTML space characters, which are not valid in tokens."
        );
        return Err(exception(ctx, "InvalidCharacterError", &message));
    }
    Ok(word)
}

pub(super) fn define(ctx: &mut Context) {
    let [values, keys, entries, for_each] = ["values", "keys", "entries", "forEach"]
        .map(|name| ctx.eval(&format!("Array.prototype.{name}")).expect("es una función predefinida"));
    let class = ctx
        .abstract_class::<Tokens>("DOMTokenList")
        .getter("length", |ctx, this, _| Ok(ctx.receiver::<Tokens>(this)?.read(ctx).len().into()))
        .accessor(
            "value",
            |ctx, this, _| Ok(ctx.receiver::<Tokens>(this)?.text(ctx).into()),
            |ctx, this, args| {
                let list = ctx.receiver::<Tokens>(this)?;
                let text = args.arg(0).to_std_string(ctx)?;
                list.element.with(ctx, |ctx, node| {
                    world(ctx).write(|d| d.set_attr(node, list.attribute.clone(), text));
                    settle(ctx);
                });
                Ok(Value::Undefined)
            },
        )
        .method("item", 1, |ctx, this, args| {
            let index = args.arg(0).to_uint32(ctx)?;
            let words = ctx.receiver::<Tokens>(this)?.read(ctx);
            Ok(super::text_or_null(words.get(index as usize)))
        })
        .method("contains", 1, |ctx, this, args| {
            let word = args.arg(0).to_std_string(ctx)?;
            Ok(ctx.receiver::<Tokens>(this)?.read(ctx).contains(&word).into())
        })
        .method("add", 0, |ctx, this, args| {
            let list = ctx.receiver::<Tokens>(this)?;
            let new = args.iter().map(|a| token(ctx, a, "add")).collect::<JsResult<Vec<_>>>()?;
            let mut words = list.read(ctx);
            for word in new {
                if !words.contains(&word) {
                    words.push(word);
                }
            }
            list.write(ctx, &words);
            Ok(Value::Undefined)
        })
        .method("remove", 0, |ctx, this, args| {
            let list = ctx.receiver::<Tokens>(this)?;
            let gone = args.iter().map(|a| token(ctx, a, "remove")).collect::<JsResult<Vec<_>>>()?;
            let mut words = list.read(ctx);
            words.retain(|w| !gone.contains(w));
            list.write(ctx, &words);
            Ok(Value::Undefined)
        })
        .method("toggle", 1, |ctx, this, args| {
            let list = ctx.receiver::<Tokens>(this)?;
            let word = token(ctx, args.arg(0), "toggle")?;
            let force = (!args.arg(1).is_undefined()).then(|| args.arg(1).to_boolean());
            let mut words = list.read(ctx);
            let has = words.contains(&word);
            let wanted = force.unwrap_or(!has);
            if wanted != has {
                if wanted {
                    words.push(word);
                } else {
                    words.retain(|w| *w != word);
                }
                list.write(ctx, &words);
            }
            Ok(wanted.into())
        })
        .method("replace", 2, |ctx, this, args| {
            let list = ctx.receiver::<Tokens>(this)?;
            let (old, new) = (token(ctx, args.arg(0), "replace")?, token(ctx, args.arg(1), "replace")?);
            let mut words = list.read(ctx);
            let Some(at) = words.iter().position(|w| *w == old) else { return Ok(false.into()) };
            // Si la nueva ya estaba, se queda en el primero de los dos sitios.
            let first = words.iter().position(|w| *w == new).map_or(at, |other| other.min(at));
            words[first].clone_from(&new);
            let mut index = 0;
            words.retain(|w| {
                index += 1;
                index - 1 == first || (*w != old && *w != new)
            });
            list.write(ctx, &words);
            Ok(true.into())
        })
        .method("supports", 1, |ctx, this, args| {
            let word = args.arg(0).to_std_string(ctx)?.to_ascii_lowercase();
            let list = ctx.receiver::<Tokens>(this)?;
            let Some(known) = &list.supported else {
                let message = "Failed to execute 'supports' on 'DOMTokenList': DOMTokenList has no supported tokens.";
                return Err(ctx.type_error(message));
            };
            Ok(known.split(' ').any(|k| k == word).into())
        })
        .method("toString", 0, |ctx, this, _| Ok(ctx.receiver::<Tokens>(this)?.text(ctx).into()))
        .property("forEach", Property::data(for_each, Attrs::ALL))
        .property("keys", Property::data(keys, Attrs::ALL))
        .property("entries", Property::data(entries, Attrs::ALL))
        .property("values", Property::data(&values, Attrs::ALL))
        .property(WellKnownSymbol::Iterator, Property::data(&values, Attrs::HIDDEN))
        .finish();
    let global = ctx.global();
    drop(ctx.define(&global).value("DOMTokenList", class));
}
