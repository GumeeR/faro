//! Objetos del anfitrión con acceso por índice y por nombre, comparados con los de Chromium.
//!
//! `anfitrion/exoticos.js` hace lo mismo con un `NodeList`, un `dataset`, un `HTMLCollection` y un `sessionStorage` de verdad y
//! con los de aquí, que son iguales por fuera. Lo que da Chromium lo guarda `herramientas/js-exoticos.mjs`, y en lo que se
//! aparta de la norma manda `anfitrion/exoticos-norma.txt`.

use std::cell::RefCell;
use std::collections::HashMap;

use faro_js::{
    Args, Attrs, Context, IndexedAccess, JsResult, JsString, NamedAccess, NativeData, Object, Property, Value,
    WellKnownSymbol,
};

/// Los tres elementos de la página, que aquí son objetos corrientes con un `id`.
struct Elements(Vec<Object>);

fn length(ctx: &mut Context, _: &Object) -> JsResult<u32> {
    Ok(ctx.state::<Elements>().map_or(0, |elements| elements.0.len() as u32))
}

fn item(ctx: &mut Context, _: &Object, index: u32) -> JsResult {
    Ok(ctx.state::<Elements>().map_or(Value::Undefined, |elements| elements.0[index as usize].clone().into()))
}

static INDEXED: IndexedAccess = IndexedAccess { length, get: item, set: None };

struct NodeList;

impl NativeData for NodeList {
    fn class_name(&self) -> &'static str {
        "NodeList"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        Some(&INDEXED)
    }
}

struct HtmlCollection;

const IDS: [&str; 3] = ["first", "second", "item"];

impl NativeData for HtmlCollection {
    fn class_name(&self) -> &'static str {
        "HTMLCollection"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        Some(&INDEXED)
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static NAMED: NamedAccess = NamedAccess {
            names: |_, _| Ok(IDS.iter().map(|id| JsString::new(id)).collect()),
            get: |ctx, object, name| match IDS.iter().position(|id| *id == name.to_std_string()) {
                Some(at) => item(ctx, object, at as u32).map(Some),
                None => Ok(None),
            },
            set: None,
            delete: None,
            handles: |_| true,
            overrides: false,
            knows: None,
            enumerable: false,
        };
        Some(&NAMED)
    }
}

/// Textos con nombre, en el orden en que se han puesto: sirve de `dataset` y de `sessionStorage`.
struct Texts<const OVERRIDES: bool>(RefCell<Vec<(JsString, JsString)>>);

faro_js::no_trace!(NodeList, HtmlCollection, Texts<true>, Texts<false>);

impl NativeData for Texts<true> {
    fn class_name(&self) -> &'static str {
        "DOMStringMap"
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static NAMED: NamedAccess = Texts::<true>::access();
        Some(&NAMED)
    }
}

impl NativeData for Texts<false> {
    fn class_name(&self) -> &'static str {
        "Storage"
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static NAMED: NamedAccess = Texts::<false>::access();
        Some(&NAMED)
    }
}

impl<const OVERRIDES: bool> Texts<OVERRIDES>
where
    Texts<OVERRIDES>: NativeData,
{
    const fn access() -> NamedAccess {
        NamedAccess {
            names: |_, object| {
                let texts = object.data::<Self>().expect("solo se usa con estos objetos");
                Ok(texts.0.borrow().iter().map(|(name, _)| name.clone()).collect())
            },
            get: |_, object, name| {
                let texts = object.data::<Self>().expect("solo se usa con estos objetos");
                let texts = texts.0.borrow();
                Ok(texts.iter().find(|(other, _)| other == name).map(|(_, text)| text.clone().into()))
            },
            set: Some(|ctx, object, name, value| {
                let value = value.to_js_string(ctx)?;
                let texts = object.data::<Self>().expect("solo se usa con estos objetos");
                let mut texts = texts.0.borrow_mut();
                match texts.iter_mut().find(|(other, _)| other == name) {
                    Some((_, text)) => *text = value,
                    None => texts.push((name.clone(), value)),
                }
                Ok(())
            }),
            delete: Some(|_, object, name| {
                let texts = object.data::<Self>().expect("solo se usa con estos objetos");
                texts.0.borrow_mut().retain(|(other, _)| other != name);
                Ok(())
            }),
            handles: |_| true,
            overrides: OVERRIDES,
            knows: None,
            enumerable: true,
        }
    }
}

fn setup(ctx: &mut Context) {
    let elements = IDS.map(|id| {
        let element = ctx.new_object();
        element.set(ctx, "id", id).expect("es un objeto corriente");
        element
    });
    ctx.set_state(Elements(elements.to_vec()));
    let values = ctx.eval("Array.prototype.values").expect("existe");
    let iterator = Property::data(values, Attrs::HIDDEN);
    let count = |ctx: &mut Context, this: &Value, _: &[Value]| match this.as_object() {
        Some(object) if object.is::<NodeList>() || object.is::<HtmlCollection>() => {
            length(ctx, object).map(Value::from)
        }
        _ => Err(ctx.type_error("Illegal invocation")),
    };
    let nothing = |_: &mut Context, _: &Value, _: &[Value]| Ok(Value::Undefined);
    ctx.abstract_class::<NodeList>("NodeList")
        .getter("length", count)
        .method("item", 1, |ctx, this, args| {
            let list = this.to_object(ctx)?;
            let index = args.arg(0).to_uint32(ctx)?;
            item(ctx, &list, index)
        })
        .property(WellKnownSymbol::Iterator, iterator.clone())
        .finish();
    ctx.abstract_class::<HtmlCollection>("HTMLCollection")
        .getter("length", count)
        .method("item", 1, nothing)
        .property(WellKnownSymbol::Iterator, iterator)
        .finish();
    ctx.abstract_class::<Texts<true>>("DOMStringMap").finish();
    ctx.abstract_class::<Texts<false>>("Storage")
        .getter("length", |ctx, this, _| {
            let store = ctx.receiver::<Texts<false>>(this)?;
            Ok(Value::from(store.0.borrow().len() as f64))
        })
        .method("getItem", 1, nothing)
        .method("setItem", 2, nothing)
        .finish();
    let data = [("a", "1"), ("bC", "2"), ("toString", "x")].map(|(k, v)| (JsString::new(k), JsString::new(v)));
    let (list, coll) = (ctx.new_instance(NodeList), ctx.new_instance(HtmlCollection));
    let map = ctx.new_instance(Texts::<true>(RefCell::new(data.to_vec())));
    let store = ctx.new_instance(Texts::<false>(RefCell::default()));
    let global = ctx.global();
    ctx.define(&global).value("list", list).value("map", map).value("coll", coll).value("store", store);
}

#[test]
fn se_comportan_como_los_de_un_navegador() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/anfitrion");
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).expect("está en el repositorio");
    let mut ctx = Context::new();
    setup(&mut ctx);
    let result = ctx.eval(&read("exoticos.js")).and_then(|value| value.to_std_string(&mut ctx));
    let actual = result.unwrap_or_else(|error| panic!("{}", ctx.format_error(&error)));
    let (chromium, standard) = (read("exoticos.txt"), read("exoticos-norma.txt"));
    assert_eq!(actual.lines().count(), chromium.lines().count());
    let mut standard: HashMap<&str, &str> = standard
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.rsplit_once(" = ").map(|(what, _)| (what, line)))
        .collect();
    let mut different = Vec::new();
    for (chromium, actual) in chromium.lines().zip(actual.lines()) {
        let what = chromium.rsplit_once(" = ").map_or(chromium, |(what, _)| what);
        let expected = standard.remove(what).unwrap_or(chromium);
        if expected != actual {
            different.push(format!("esperado  {expected}\nobtenido  {actual}"));
        }
    }
    assert!(standard.is_empty(), "sobran en exoticos-norma.txt: {standard:?}");
    assert!(different.is_empty(), "{}\n{} diferencias", different.join("\n"), different.len());
}

/// `instanceof` con una función atada pregunta a la que ata, y esa a la suya: la cadena puede ser tan larga como quiera la página.
#[test]
fn una_cadena_de_funciones_atadas_no_desborda_la_pila() {
    let mut ctx = Context::new();
    let source = "let f = function () {}; for (let i = 0; i < 1500000; i++) f = Function.prototype.bind.call(f);
        try { String({} instanceof f) } catch (e) { e.name }";
    let result = ctx.eval(source).expect("se captura");
    let text = result.to_std_string(&mut ctx).expect("es un texto");
    assert!(text == "RangeError" || text == "false", "{text}");
    assert_eq!(ctx.eval("1 + 1").expect("sigue funcionando").to_number(&mut ctx).expect("es un número"), 2.0);
}
