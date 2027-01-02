//! La API para quien aloja el motor, usada como la usaría un navegador.

#[allow(dead_code)]
#[path = "../examples/anfitrion.rs"]
mod ejemplo;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use faro_js::{
    Args, Attrs, BigInt, ConsoleLevel, Context, HandlerSource, Host, InspectOptions, InternalMethods, JsResult,
    JsString, Module, ModuleRequest, NamedAccess, NativeData, Object, PromiseState, Property, PropertyKey, Script,
    Symbol, Trace, Tracer, Value, WellKnownSymbol,
};

/// Apunta todo lo que le pide el motor. Los módulos no los contesta: los guarda.
#[derive(Default)]
struct Watcher {
    log: RefCell<Vec<String>>,
    requests: RefCell<Vec<ModuleRequest>>,
    /// Consultas que faltan para pedir que se pare. Con 0 nunca lo pide.
    patience: Cell<u32>,
}

impl Watcher {
    fn say(&self, line: impl Into<String>) {
        self.log.borrow_mut().push(line.into());
    }

    fn take(&self) -> String {
        self.log.take().join("|")
    }
}

impl Host for Watcher {
    fn console(&self, ctx: &mut Context, level: ConsoleLevel, args: &[Value]) -> JsResult<()> {
        let text = ctx.format_log(args)?;
        self.say(format!("{level:?} {text}"));
        Ok(())
    }

    fn uncaught_error(&self, ctx: &mut Context, error: &Value) {
        let text = error.to_std_string(ctx).unwrap_or_default();
        self.say(format!("error {text}"));
    }

    fn unhandled_rejection(&self, ctx: &mut Context, _: &Object, reason: &Value) {
        let text = reason.to_std_string(ctx).unwrap_or_default();
        self.say(format!("rechazo {text}"));
    }

    fn rejection_handled(&self, _: &mut Context, _: &Object) {
        self.say("atendida");
    }

    fn should_stop(&self, _: &mut Context) -> bool {
        match self.patience.get() {
            0 => false,
            1 => true,
            left => {
                self.patience.set(left - 1);
                false
            }
        }
    }

    fn resolve_module(&self, _: &mut Context, specifier: &str, referrer: Option<&str>) -> JsResult<String> {
        self.say(format!("resolver {specifier} desde {}", referrer.unwrap_or("nadie")));
        Ok(format!("web:{specifier}"))
    }

    fn load_module(&self, _: &mut Context, request: ModuleRequest) {
        self.say(format!("cargar {}{}", request.url(), if request.is_json() { " (json)" } else { "" }));
        self.requests.borrow_mut().push(request);
    }
}

fn watched() -> (Rc<Watcher>, Context) {
    let watcher = Rc::new(Watcher::default());
    let ctx = Context::with_host(watcher.clone());
    (watcher, ctx)
}

/// Ejecuta un programa y da su valor como texto; si falla, el error.
fn text(ctx: &mut Context, source: &str) -> String {
    match ctx.eval(source).and_then(|value| value.to_std_string(ctx)) {
        Ok(text) => text,
        Err(error) => format!("! {}", error.to_std_string(ctx).unwrap_or_default()),
    }
}

fn define(ctx: &mut Context, name: &str, value: impl Into<Value>) {
    ctx.global().set(ctx, name, value).expect("el objeto global es corriente");
}

#[test]
fn el_ejemplo_hace_lo_que_dice() {
    let expected = "\
UL 2 unodos dos
true undefined [ 1, 1 ]
{ size: '3' } true [ 'size' ]
BUTTON true click
sube hasta ul
BUTTON true click
sube hasta ul
2 click true [object Element]
TypeError: Illegal constructor
Failed to execute 'appendChild' on 'Node': parameter 1 is not of type 'Node'.
Illegal invocation
primero lo que no espera
[sin capturar] ReferenceError: noExiste is not defined en https://faro.test/:61:1
[detenido] el programa tardaba demasiado
la página sigue viva 1
red: tres tristes tigres
[promesa sin atender] TypeError: Failed to fetch https://faro.test/no-existe
módulo 6 Faro https://faro.test/principal.mjs
cargado con import()
antes 3
microtarea
después
false true [ 2, 4, 6 ]
nodos con objeto: 4 antes, 1 después";
    assert_eq!(ejemplo::run_page().join("\n"), expected);
}

// ---------------------------------------------------------------------- funciones

#[test]
fn las_funciones_nativas_reciben_this_y_argumentos() {
    let mut ctx = Context::new();
    let show = ctx.new_function("show", 2, |ctx, this, args| {
        let mut parts = vec![format!("{}:{}", this.type_of(), args.len())];
        for arg in args {
            parts.push(ctx.inspect(arg)?);
        }
        Ok(parts.join(" ").into())
    });
    define(&mut ctx, "show", show);
    assert_eq!(text(&mut ctx, "show(1, 'a', [2])"), "undefined:3 1 'a' [ 2 ]");
    assert_eq!(text(&mut ctx, "show.call(5)"), "number:0", "una función nativa recibe `this` tal cual");
    assert_eq!(text(&mut ctx, "({ show }).show(...[1, 2], ...'ab')"), "object:4 1 2 'a' 'b'");
    assert_eq!(text(&mut ctx, "[show.name, show.length, 'prototype' in show].join()"), "show,2,false");
    assert_eq!(text(&mut ctx, "new show()"), "! TypeError: show is not a constructor");
    assert_eq!(text(&mut ctx, "String(show)"), "function show() { [native code] }");
    assert_eq!(text(&mut ctx, "[3, 4].map(show).length"), "2");
}

#[test]
fn los_errores_pasan_entre_los_dos_lados() {
    let mut ctx = Context::new();
    let fail = ctx.new_function("fail", 1, |ctx, _, args| match args.arg(0).as_callable() {
        // Lo que lance JavaScript lo recibe Rust, y `?` lo devuelve intacto.
        Some(callback) => callback.call(ctx, &Value::Undefined, &[]),
        None => Err(ctx.range_error("fuera de sitio")),
    });
    define(&mut ctx, "fail", fail);
    assert_eq!(
        text(&mut ctx, "try { fail() } catch (e) { [e instanceof RangeError, e.message].join() }"),
        "true,fuera de sitio"
    );
    assert_eq!(text(&mut ctx, "try { fail(() => { throw 7 }) } catch (e) { e + 1 }"), "8");
    assert_eq!(text(&mut ctx, "try { fail(() => { throw undefined }) } catch (e) { typeof e }"), "undefined");
    assert_eq!(text(&mut ctx, "try { fail() } finally { 1 }"), "! RangeError: fuera de sitio");
    let error = ctx.run_script(&Script { source: "\n\n  fail()", name: "a.js", first_line: 1 }).unwrap_err();
    let place = ctx.error_location(&error).unwrap();
    assert_eq!((place.name.as_str(), place.line, place.column), ("a.js", 3, 3));
    assert!(
        ctx.format_error(&error).starts_with("RangeError: fuera de sitio\n    at a.js:3:3"),
        "{}",
        ctx.format_error(&error)
    );
}

#[test]
fn una_funcion_puede_llevar_estado() {
    let mut ctx = Context::new();
    let count = Rc::new(Cell::new(0));
    let inside = count.clone();
    let tick = ctx.new_closure("tick", 0, move |_, _, _| {
        inside.set(inside.get() + 1);
        Ok(Value::from(inside.get()))
    });
    define(&mut ctx, "tick", tick);
    assert_eq!(text(&mut ctx, "tick(); tick(); tick()"), "3");
    assert_eq!(count.get(), 3);
}

#[test]
fn se_puede_volver_a_entrar_en_el_motor() {
    let mut ctx = Context::new();
    let run = ctx.new_function("run", 1, |ctx, _, args| {
        let source = args.arg(0).to_std_string(ctx)?;
        ctx.eval(&source)
    });
    define(&mut ctx, "run", run);
    assert_eq!(text(&mut ctx, "let a = 1; run('a += 1; run(\"a *= 10\"); a + 5')"), "25");
    // Cada vuelta gasta pila de Rust: tiene que acabar en un error de JavaScript y no en un aborto.
    assert_eq!(
        text(&mut ctx, "function deep() { run('deep()') } deep()"),
        "! RangeError: Maximum call stack size exceeded"
    );
    assert_eq!(
        text(&mut ctx, "let n = 0; function f() { n++; [1].forEach(f) } try { f() } catch (e) { n > 100 && e.name }"),
        "RangeError"
    );
    assert_eq!(text(&mut ctx, "1 + 1"), "2");
}

// ---------------------------------------------------------------------- clases

struct Shape {
    sides: Cell<u32>,
}

struct Circle;

faro_js::no_trace!(Shape, Circle);

impl NativeData for Shape {
    fn class_name(&self) -> &'static str {
        "Shape"
    }
}

impl NativeData for Circle {
    fn class_name(&self) -> &'static str {
        "Circle"
    }
}

fn with_shapes() -> Context {
    let mut ctx = Context::new();
    let shape = ctx
        .class::<Shape>("Shape", 1, |ctx, _, args| {
            let sides = Cell::new(args.arg(0).to_uint32(ctx)?);
            ctx.construct_instance(Shape { sides }).map(Value::from)
        })
        .accessor(
            "sides",
            |ctx, this, _| Ok(Value::from(ctx.receiver::<Shape>(this)?.sides.get())),
            |ctx, this, args| {
                let sides = args.arg(0).to_uint32(ctx)?;
                ctx.receiver::<Shape>(this)?.sides.set(sides);
                Ok(Value::Undefined)
            },
        )
        .method("double", 0, |ctx, this, _| Ok(Value::from(ctx.receiver::<Shape>(this)?.sides.get() * 2)))
        .static_method("make", 1, |ctx, _, args| {
            let sides = Cell::new(args.arg(0).to_uint32(ctx)?);
            Ok(ctx.new_instance(Shape { sides }).into())
        })
        .static_getter("count", |_, _, _| Ok(Value::from(2)))
        .constant("MAX", 100)
        .finish();
    let circle = ctx.abstract_class::<Circle>("Circle").extends(&shape).finish();
    define(&mut ctx, "Shape", shape);
    define(&mut ctx, "Circle", circle);
    let round = ctx.new_instance(Circle);
    define(&mut ctx, "round", round);
    ctx
}

#[test]
fn las_clases_son_como_las_de_web_idl() {
    let mut ctx = with_shapes();
    for (source, expected) in [
        (
            "const s = new Shape(3); [s.sides, s.double(), s.sides = 5, s.double(), s.MAX, Shape.MAX].join()",
            "3,6,5,10,100,100",
        ),
        (
            "Shape()",
            "! TypeError: Failed to construct 'Shape': Please use the 'new' operator, this DOM object constructor cannot be called as a function.",
        ),
        (
            "[Shape.name, Shape.length, typeof Shape, String(Shape)].join()",
            "Shape,1,function,function Shape() { [native code] }",
        ),
        ("Object.keys(Shape.prototype).join()", "sides,double,MAX"),
        ("Object.keys(Shape).join()", "make,count,MAX"),
        (
            "const p = Object.getOwnPropertyDescriptor(Shape, 'prototype'); [p.value === Shape.prototype, p.writable, p.enumerable, p.configurable].join()",
            "true,false,false,false",
        ),
        (
            "const d = Object.getOwnPropertyDescriptor(Shape.prototype, 'sides'); [d.get.name, d.set.name, d.set.length, d.enumerable].join()",
            "get sides,set sides,1,true",
        ),
        ("Object.prototype.toString.call(s) + Object.keys(s).length", "[object Shape]0"),
        ("Shape.prototype.double.call({})", "! TypeError: Illegal invocation"),
        ("Shape.prototype.sides", "! TypeError: Illegal invocation"),
        (
            "'use strict'; Shape.MAX = 1",
            "! TypeError: Cannot assign to read only property 'MAX' of function 'function Shape() { [native code] }'",
        ),
        ("[Shape.make(7).double(), Shape.make(1) instanceof Shape, Shape.count].join()", "14,true,2"),
        (
            "[round instanceof Circle, round instanceof Shape, Object.getPrototypeOf(Circle) === Shape, Circle.count].join()",
            "true,true,true,2",
        ),
        ("new Circle()", "! TypeError: Illegal constructor"),
        ("round.double()", "! TypeError: Illegal invocation"),
        (
            "class Square extends Shape { #tag = 'q'; constructor() { super(4); } get tag() { return this.#tag + this.double(); } } const q = new Square(); [q.tag, q instanceof Shape, q.constructor.name].join()",
            "q8,true,Square",
        ),
        (
            "[Reflect.construct(Shape, [6], Square).double(), Reflect.construct(Shape, [6], Square) instanceof Square].join()",
            "12,true",
        ),
        (
            "class Lost extends Shape { constructor() { } } new Lost()",
            "! ReferenceError: Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
        ),
        ("const other = Object.setPrototypeOf(new Shape(2), null); Shape.prototype.double.call(other)", "4"),
    ] {
        assert_eq!(text(&mut ctx, source), expected, "{source}");
    }
}

#[test]
fn definir_miembros_en_un_objeto_corriente() {
    let mut ctx = Context::new();
    let object = ctx.new_object();
    ctx.define(&object)
        .method("hidden", 0, |_, _, _| Ok(Value::from("h")))
        .attrs(Attrs::ALL)
        .method("shown", 3, |_, _, _| Ok(Value::from("s")))
        .method(WellKnownSymbol::ToPrimitive, 1, |_, _, args| Ok(args.arg(0).clone()))
        .value("plain", 1.5)
        .constant("FIXED", "f")
        .alias("also", "shown")
        .property("raw", Property::data(true, Attrs::NONE))
        .tag("Thing");
    define(&mut ctx, "o", &object);
    for (source, expected) in [
        ("Object.keys(o).join()", "shown,FIXED,also"),
        (
            "[o.hidden(), o.shown(), o.also === o.shown, o.shown.length, o.plain, `${o}`].join()",
            "h,s,true,3,1.5,string",
        ),
        ("'use strict'; o.FIXED = 1", "! TypeError: Cannot assign to read only property 'FIXED' of object '#<Object>'"),
        (
            "[delete o.FIXED, delete o.raw, delete o.plain, o[Symbol.toPrimitive].name].join()",
            "false,false,true,[Symbol.toPrimitive]",
        ),
    ] {
        assert_eq!(text(&mut ctx, source), expected, "{source}");
    }
}

// ---------------------------------------------------------------------- valores y propiedades

#[test]
fn leer_y_escribir_propiedades_desde_rust() {
    let mut ctx = Context::new();
    let object = ctx.eval("({ a: 1, get b() { return this.a + 1; }, set c(v) { this.a = v; }, 7: 'siete', __proto__: { inherited: true } })");
    let object = object.unwrap().as_object().unwrap().clone();
    assert_eq!(object.get(&mut ctx, "b").unwrap().as_number(), Some(2.0));
    object.set(&mut ctx, "c", 10).unwrap();
    assert_eq!(object.get(&mut ctx, "b").unwrap().as_number(), Some(11.0));
    assert_eq!(object.get(&mut ctx, 7_u32).unwrap().to_std_string(&mut ctx).unwrap(), "siete");
    assert!(
        object.has_property(&mut ctx, "inherited").unwrap() && !object.has_own_property(&mut ctx, "inherited").unwrap()
    );
    assert!(object.delete_property(&mut ctx, "a").unwrap() && object.get(&mut ctx, "a").unwrap().is_undefined());
    let symbol = Symbol::new(Some(JsString::new("s")));
    object.set(&mut ctx, &symbol, Value::Null).unwrap();
    let keys: Vec<String> = object.own_keys(&mut ctx).unwrap().iter().map(PropertyKey::to_string).collect();
    assert_eq!(keys, ["7", "b", "c", "Symbol(s)"]);
    let result = object.create_data_property(&mut ctx, "b", 5).unwrap();
    assert!(result && object.own_property(&mut ctx, "b").unwrap().is_some_and(|p| p.attrs().is_writable()));
    object.prevent_extensions(&mut ctx).unwrap();
    let error = object.set(&mut ctx, "nueva", 1).unwrap_err();
    assert_eq!(
        error.to_std_string(&mut ctx).unwrap(),
        "TypeError: Cannot add property nueva, object is not extensible"
    );
}

#[test]
fn llamar_a_javascript_desde_rust() {
    let mut ctx = Context::new();
    let point = ctx.eval("class Point { constructor(x, y) { this.x = x; this.y = y; } plus(o) { return new Point(this.x + o.x, this.y + o.y); } } Point");
    let point = ctx.callable(&point.unwrap()).unwrap();
    let a = point.construct(&mut ctx, &[1.into(), 2.into()]).unwrap();
    let b = point.construct(&mut ctx, &[Value::from(0.5), Value::from("!")]).unwrap();
    let sum = a.invoke(&mut ctx, "plus", &[b.into()]).unwrap();
    assert_eq!(ctx.inspect(&sum).unwrap(), "Point { x: 1.5, y: '2!' }");
    assert!(point.call(&mut ctx, &Value::Undefined, &[]).is_err());
    let array = ctx.new_array(vec![3.into(), 1.into(), 2.into()]);
    array.invoke(&mut ctx, "sort", &[]).unwrap();
    assert_eq!(ctx.inspect(&array.clone().into()).unwrap(), "[ 1, 2, 3 ]");
    assert_eq!(ctx.list_from_iterable(&array.into()).unwrap().len(), 3);
    let nothing = ctx.callable(&Value::from(1)).unwrap_err();
    assert_eq!(nothing.to_std_string(&mut ctx).unwrap(), "TypeError: number 1 is not a function");
}

#[test]
fn los_valores_de_rust_se_convierten() {
    let mut ctx = Context::new();
    let list = ctx.new_array(vec![
        true.into(),
        1.into(),
        1.5.into(),
        u32::MAX.into(),
        (-0.0).into(),
        "ñ😀".into(),
        String::from("s").into(),
        BigInt::parse("12345678901234567890", 10).into(),
        Value::Null,
        Value::Undefined,
        Symbol::new(None).into(),
    ]);
    define(&mut ctx, "list", list);
    let result = text(&mut ctx, "list.map(v => typeof v + ' ' + (Object.is(v, -0) ? '-0' : String(v))).join()");
    assert_eq!(
        result,
        "boolean true,number 1,number 1.5,number 4294967295,number -0,string ñ😀,string s,bigint 12345678901234567890,\
         object null,undefined undefined,symbol Symbol()"
    );
    let value = ctx.eval("list[5].length").unwrap();
    assert_eq!(value.as_number(), Some(3.0), "un emoji son dos unidades");
}

#[test]
fn recorrer_un_iterable_desde_rust() {
    let mut ctx = Context::new();
    ctx.eval("var closed = 0; var it = { *[Symbol.iterator]() { try { yield 1; yield 2; yield 3; } finally { closed++; } } };").unwrap();
    let iterable = ctx.eval("it").unwrap();
    let mut seen = Vec::new();
    ctx.iterate(&iterable, |_, value| {
        seen.push(value.as_number());
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, [Some(1.0), Some(2.0), Some(3.0)]);
    let result = ctx.iterate(&iterable, |ctx, _| Err(ctx.error("basta")));
    assert_eq!(result.unwrap_err().to_std_string(&mut ctx).unwrap(), "Error: basta");
    assert_eq!(text(&mut ctx, "closed"), "2", "salir antes de tiempo cierra el iterador");
    let mut record = ctx.get_iterator(&iterable).unwrap();
    assert_eq!(record.next(&mut ctx).unwrap().and_then(|v| v.as_number()), Some(1.0));
    record.close(&mut ctx, Ok(())).unwrap();
    assert_eq!(text(&mut ctx, "closed"), "3");
    assert_eq!(text(&mut ctx, "typeof it"), "object");
    let error = ctx.iterate(&Value::from(5), |_, _| Ok(())).unwrap_err();
    assert!(error.to_std_string(&mut ctx).unwrap().contains("is not iterable"));
}

// ---------------------------------------------------------------------- la consola

#[test]
fn la_consola_dice_de_que_clase_es_cada_mensaje() {
    let (watcher, mut ctx) = watched();
    ctx.eval(
        "console.assert(0, 'a'); console.count(); console.trace(); console.table(1); console.dir(2); console.debug(3)",
    )
    .unwrap();
    assert_eq!(
        watcher.take(),
        "Error Assertion failed: a|Log default: 1|Log Trace\n    at <anonymous>:1:50|Log 1|Log 2|Debug 3"
    );
    ctx.eval(
        "console.countReset('x'); console.time('t'); console.time('t'); console.timeEnd('z'); console.timeLog('%d')",
    )
    .unwrap();
    let warned = "Warn Count for 'x' does not exist|Warn Timer 't' already exists|Warn Timer 'z' does not exist|Warn Timer '%d' does not exist";
    assert_eq!(watcher.take(), warned);
    ctx.eval("console.timeLog('t', 'más', {a: 1}); console.timeEnd('t'); console.timeEnd('t')").unwrap();
    let said = watcher.take();
    let lines: Vec<_> = said.split('|').collect();
    assert!(lines[0].starts_with("Log t: ") && lines[0].ends_with("ms más { a: 1 }"), "{said}");
    assert!(lines[1].starts_with("Log t: ") && lines[1].ends_with("ms"), "{said}");
    assert_eq!(lines[2], "Warn Timer 't' does not exist");
    // Cada mundo lleva la suya.
    let other = ctx.new_realm();
    ctx.eval("console.group(); console.count('m')").unwrap();
    ctx.in_realm(&other, |ctx| ctx.eval("console.count('m')")).unwrap();
    assert_eq!(watcher.take(), "Log   m: 1|Log m: 1");
}

#[test]
fn una_pagina_no_puede_llenar_la_memoria_con_la_consola() {
    let (watcher, mut ctx) = watched();
    ctx.eval("for (let i = 0; i < 1000; i++) { console.count('c' + i); console.time('t' + i); console.group(); }")
        .unwrap();
    watcher.take();
    ctx.eval("console.count('c0'); console.count('de más'); console.count('de más'); console.time('de más'); console.timeEnd('de más')").unwrap();
    let margin = " ".repeat(40);
    let said = ["Log c0: 2", "Log de más: 1", "Log de más: 1", "Warn Timer 'de más' does not exist"];
    assert_eq!(watcher.take(), said.map(|line| line.replacen(' ', &format!(" {margin}"), 1)).join("|"));
    ctx.eval("console.clear(); console.log('sin margen')").unwrap();
    assert_eq!(watcher.take(), "Log sin margen");
}

// ---------------------------------------------------------------------- microtareas y promesas

#[test]
fn las_microtareas_van_cuando_dice_el_anfitrion() {
    let (watcher, mut ctx) = watched();
    ctx.eval("queueMicrotask(() => console.log('a')); Promise.resolve().then(() => { console.log('b'); queueMicrotask(() => console.log('d')); })").unwrap();
    ctx.queue_job(|ctx| ctx.eval("console.log('c')").map(drop));
    assert_eq!(watcher.take(), "", "nada se ejecuta hasta que se pide");
    assert!(ctx.has_jobs());
    ctx.run_jobs();
    assert!(!ctx.has_jobs());
    assert_eq!(watcher.take(), "Log a|Log b|Log c|Log d");
    // Lo que falla en una no afecta a las demás.
    ctx.eval("queueMicrotask(() => { throw new Error('uno') }); queueMicrotask(() => console.warn('dos'))").unwrap();
    ctx.queue_job(|ctx| Err(ctx.type_error("tres")));
    ctx.run_jobs();
    assert_eq!(watcher.take(), "error Error: uno|Warn dos|error TypeError: tres");
}

#[test]
fn vaciar_la_cola_desde_dentro_no_hace_nada() {
    let (watcher, mut ctx) = watched();
    let flush = ctx.new_function("flush", 0, |ctx, _, _| {
        ctx.run_jobs();
        Ok(Value::Undefined)
    });
    define(&mut ctx, "flush", flush);
    ctx.eval("Promise.resolve().then(() => { queueMicrotask(() => console.log('dentro')); flush(); console.log('fuera'); }); flush(); console.log('guion')").unwrap();
    ctx.run_jobs();
    assert_eq!(watcher.take(), "Log guion|Log fuera|Log dentro");
}

#[test]
fn las_promesas_se_resuelven_desde_rust() {
    let (watcher, mut ctx) = watched();
    let (promise, resolver) = ctx.new_promise();
    define(&mut ctx, "p", &promise);
    ctx.eval("p.then(v => console.log('vale', v)); (async () => console.log('espera', await p))()").unwrap();
    ctx.run_jobs();
    assert!(matches!(ctx.promise_state(&promise), Some(PromiseState::Pending)));
    resolver.resolve(&mut ctx, "listo");
    assert!(matches!(ctx.promise_state(&promise), Some(PromiseState::Fulfilled(_))));
    assert_eq!(watcher.take(), "");
    ctx.run_jobs();
    assert_eq!(watcher.take(), "Log vale listo|Log espera listo");

    // Resolver con otra promesa es quedar como quede ella.
    let (outer, resolver) = ctx.new_promise();
    let inner = ctx.eval("Promise.reject(new Error('de dentro'))").unwrap();
    resolver.resolve(&mut ctx, inner);
    let place = Rc::new(RefCell::new(String::new()));
    let result = place.clone();
    ctx.when_settled(&outer.into(), move |ctx, outcome| {
        *result.borrow_mut() = outcome.unwrap_err().to_std_string(ctx)?;
        Ok(())
    });
    ctx.run_jobs();
    assert_eq!((place.borrow().as_str(), watcher.take().as_str()), ("Error: de dentro", ""));
    let plain = ctx.new_object();
    assert!(ctx.promise_state(&plain).is_none());
}

#[test]
fn se_avisa_de_las_promesas_que_nadie_atiende() {
    let (watcher, mut ctx) = watched();
    ctx.eval("var late = Promise.reject(1); Promise.reject(2).catch(() => {}); var soon = Promise.reject(3); soon.catch(() => {}); (async () => { throw 4 })()").unwrap();
    ctx.run_jobs();
    assert_eq!(watcher.take(), "rechazo 1|rechazo 4");
    ctx.eval("late.catch(() => {})").unwrap();
    ctx.run_jobs();
    assert_eq!(watcher.take(), "atendida");
    // Una vez avisada no se vuelve a avisar.
    ctx.run_jobs();
    ctx.eval("late.then(() => {})").unwrap();
    ctx.run_jobs();
    assert_eq!(watcher.take(), "rechazo 1", "la que devuelve `then` es otra");
}

// ---------------------------------------------------------------------- parar

#[test]
fn se_puede_cortar_lo_que_no_acaba() {
    let (watcher, mut ctx) = watched();
    for source in [
        "for (;;) ;",
        "while (true) { try { throw 1 } catch { } finally { continue } }",
        "for (;;) { try { for (;;) ; } catch (e) { console.log('capturado', e) } finally { console.log('finally') } }",
        "(function f() { try { f() } catch { f() } })()",
        "for (const x of { [Symbol.iterator]() { return this }, next: () => ({ done: false }), return() { console.log('return') } }) ;",
        "Array.from({ [Symbol.iterator]() { return this }, next: () => ({ value: 1 }) }).length",
        "[...(function* () { for (;;) yield 1 })()].length",
        "Array.from({ length: 1e9 }, () => 1)",
        "Array.prototype.forEach.call(new Proxy({}, { get: () => 2 ** 40, has: () => false }), () => {})",
        "const a = [1, 2]; for (const x of a) a.push(x)",
        "const m = new Map([[1, 1]]); for (const [k] of m) { m.delete(k); m.set(k + 1, 1) }",
        "const s = new Set([1]); s.forEach(v => { s.delete(v); s.add(v) })",
        "new Array(3e8).join('')",
        "[3, 1, 2].sort(() => { for (;;) ; })",
        "Array(1e9).fill(0).length",
        "JSON.stringify({ toJSON() { for (;;) ; } })",
        "({ get x() { for (;;) ; } }).x",
        "`${{ toString() { for (;;) ; } }}`",
        "eval('for (;;) ;')",
        "new Proxy({}, { get() { for (;;) ; } }).x",
        "let s = 'x'; for (;;) s = s.slice(0, 5) + 'y'",
        "(function* () { try { for (;;) ; } finally { yield 1 } })().next()",
        "new (class { static { for (;;) ; } })()",
        "2n ** 100n; for (let i = 1n; ; i++) ;",
        "Iterator.from({ next: () => ({ value: 1 }) }).filter(() => false).next()",
        "Object.fromEntries({ [Symbol.iterator]() { return this }, next: () => ({ value: ['a', 1] }) })",
    ] {
        watcher.patience.set(3);
        let result = ctx.eval(&format!("{{ {source} }}"));
        assert!(result.is_err() && ctx.was_stopped(), "{source}");
        assert_eq!(watcher.take(), "", "nadie puede enterarse: {source}");
        // Después se puede seguir usando.
        watcher.patience.set(0);
        assert_eq!(text(&mut ctx, "1 + 1"), "2");
        assert!(!ctx.was_stopped());
    }
}

#[test]
fn se_puede_cortar_una_cadena_de_microtareas() {
    let (watcher, mut ctx) = watched();
    for source in [
        "(function again() { Promise.resolve().then(again) })()",
        "(async () => { for (;;) await 1 })()",
        "(async () => { try { for (;;) await null } catch (e) { console.log(e) } finally { console.log('no') } })()",
        "(function again() { queueMicrotask(again) })()",
        "(async () => { for await (const x of (async function* () { for (;;) yield 1 })()) ; })()",
        "const t = { then(ok) { ok(t) } }; Promise.resolve(t)",
    ] {
        watcher.patience.set(3);
        ctx.eval(&format!("{{ {source} }}")).unwrap();
        ctx.run_jobs();
        assert!(ctx.was_stopped(), "{source}");
        assert_eq!(watcher.take(), "", "{source}");
    }
}

// ---------------------------------------------------------------------- módulos

/// Contesta a la petición más antigua.
fn deliver(watcher: &Watcher, ctx: &mut Context, source: Result<&str, &str>) {
    let request = watcher.requests.borrow_mut().remove(0);
    let source = source.map(str::to_owned).map_err(|message| ctx.type_error(message));
    request.finish(ctx, source);
}

#[test]
fn los_modulos_llegan_cuando_llegan() {
    let (watcher, mut ctx) = watched();
    let promise = ctx.import_module("web:a");
    assert_eq!(watcher.take(), "cargar web:a");
    deliver(
        &watcher,
        &mut ctx,
        Ok(
            "import { b } from 'b'; import c from 'c' with { type: 'json' }; console.log('a', b, c.x, import.meta.url); export {}",
        ),
    );
    assert_eq!(watcher.take(), "resolver b desde web:a|cargar web:b|resolver c desde web:a|cargar web:c (json)");
    // En el orden que sea.
    let json = watcher.requests.borrow_mut().remove(1);
    json.finish(&mut ctx, Ok("{\"x\": [1]}".to_owned()));
    ctx.run_jobs();
    assert_eq!(watcher.take(), "");
    deliver(&watcher, &mut ctx, Ok("console.log('b'); export let b = 'be'"));
    ctx.run_jobs();
    assert_eq!(watcher.take(), "Log b|Log a be [ 1 ] web:a");
    assert!(matches!(ctx.promise_state(&promise), Some(PromiseState::Fulfilled(Value::Undefined))));
    // Lo que ya se tiene no se vuelve a pedir.
    ctx.eval("import('b').then(m => console.log(m.b))").unwrap();
    ctx.run_jobs();
    assert_eq!(watcher.take(), "resolver b desde <anonymous>|Log be");
}

#[test]
fn los_modulos_que_fallan_lo_dicen() {
    let (watcher, mut ctx) = watched();
    let failures: [(Result<&str, &str>, &str); 4] = [
        (Err("no hay red"), "TypeError: no hay red"),
        (Ok("let let = 1"), "SyntaxError: Unexpected strict mode reserved word"),
        (Ok("throw new Error('al ejecutar')"), "Error: al ejecutar"),
        (Ok("await Promise.reject(new RangeError('esperando'))"), "RangeError: esperando"),
    ];
    for (index, (source, expected)) in failures.into_iter().enumerate() {
        let url = format!("web:{index}");
        for _ in 0..2 {
            let promise = ctx.import_module(&url);
            if !watcher.requests.borrow().is_empty() {
                deliver(&watcher, &mut ctx, source);
            }
            // `import_module` avisa como cualquier promesa: aquí la atiende Rust.
            let seen = Rc::new(RefCell::new(None));
            let place = seen.clone();
            ctx.when_settled(&promise.into(), move |ctx, outcome| {
                *place.borrow_mut() = Some(outcome.unwrap_err().to_std_string(ctx)?);
                Ok(())
            });
            ctx.run_jobs();
            assert_eq!(seen.take().as_deref(), Some(expected));
        }
    }
    assert!(!watcher.take().contains("rechazo"));
}

#[test]
fn un_modulo_se_puede_cargar_ahora_y_ejecutar_despues() {
    let (watcher, mut ctx) = watched();
    let slot: Rc<RefCell<Option<Module>>> = Rc::default();
    let place = slot.clone();
    ctx.load_module("web:x", move |_, module| *place.borrow_mut() = module.ok());
    deliver(&watcher, &mut ctx, Ok("console.log('ejecutado'); export const x = 1; export default class { }"));
    ctx.run_jobs();
    assert_eq!(watcher.take(), "cargar web:x");
    let module = slot.take().expect("ha llegado");
    assert_eq!(module.url(), "web:x");
    let promise = module.evaluate(&mut ctx);
    ctx.run_jobs();
    assert_eq!(watcher.take(), "Log ejecutado");
    assert!(matches!(ctx.promise_state(&promise), Some(PromiseState::Fulfilled(_))));
    let namespace = module.namespace(&mut ctx).unwrap();
    assert_eq!(ctx.inspect(&namespace.into()).unwrap(), "[Module: null prototype] { default: [class default], x: 1 }");
}

// ---------------------------------------------------------------------- mundos

/// Un objeto de un mundo: sus métodos y sus nombres hablan del estado del suyo, los llame quien los llame.
struct Resident;
faro_js::no_trace!(Resident);

impl NativeData for Resident {
    fn class_name(&self) -> &'static str {
        "Resident"
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static ACCESS: NamedAccess = NamedAccess {
            names: |_, _| Ok(vec![JsString::new("town")]),
            get: |ctx, _, name| Ok((name.to_std_string() == "town").then(|| town(ctx))),
            set: None,
            handles: |_| true,
            delete: None,
            overrides: false,
            knows: None,
            enumerable: true,
        };
        Some(&ACCESS)
    }
}

struct Town(&'static str);
faro_js::no_trace!(Town);

fn town(ctx: &Context) -> Value {
    ctx.realm().state::<Town>().map_or(Value::Null, |town| town.0.into())
}

#[test]
fn cada_objeto_se_atiende_en_su_mundo() {
    let mut ctx = Context::new();
    let prepare = |ctx: &mut Context, name: &'static str| {
        ctx.realm().set_state(Town(name));
        let class = ctx.abstract_class::<Resident>("Resident").method("where", 0, |ctx, _, _| Ok(town(ctx))).finish();
        let global = ctx.global();
        global.set(ctx, "Resident", class).unwrap();
        ctx.new_instance(Resident)
    };
    let own = prepare(&mut ctx, "página");
    let frame = ctx.new_realm();
    let other = ctx.in_realm(&frame, |ctx| prepare(ctx, "marco"));
    define(&mut ctx, "own", own);
    define(&mut ctx, "other", other);
    for (source, expected) in [
        ("[own.where(), other.where()].join()", "página,marco"),
        (
            "[Resident.prototype.where.call(other), other.where.call(own), other.where.call(1)].join()",
            "marco,página,marco",
        ),
        ("[own.town, other.town, Object.keys(other)].join()", "página,marco,town"),
    ] {
        assert_eq!(text(&mut ctx, source), expected, "{source}");
    }
    // Una microtarea se hace en el mundo que la pidió.
    let seen = Rc::new(RefCell::new(Vec::new()));
    for realm in [ctx.realm(), frame.clone()] {
        let seen = seen.clone();
        ctx.in_realm(&realm, |ctx| {
            ctx.queue_job(move |ctx| {
                let name = town(ctx).to_std_string(ctx)?;
                seen.borrow_mut().push(name);
                Ok(())
            });
        });
    }
    ctx.run_jobs();
    assert_eq!(*seen.borrow(), ["página", "marco"]);
}

/// Una ventana: todo lo que se le pide lo contesta otro objeto.
struct Window(Object);

impl Trace for Window {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for Window {
    fn class_name(&self) -> &'static str {
        "Window"
    }

    fn methods(&self) -> Option<&'static InternalMethods> {
        fn target(object: &Object) -> Object {
            object.data::<Window>().expect("solo se usa con las ventanas").0.clone()
        }
        static METHODS: InternalMethods = InternalMethods {
            get: |ctx, object, key, _| target(object).get(ctx, key),
            has_property: |ctx, object, key| target(object).has_property(ctx, key),
            ..InternalMethods::ORDINARY
        };
        Some(&METHODS)
    }
}

#[test]
fn metodos_internos_del_anfitrion() {
    let mut ctx = Context::new();
    let target = ctx.eval("({ a: 1 })").unwrap().to_object(&mut ctx).unwrap();
    let window = ctx.new_instance(Window(target));
    define(&mut ctx, "w", window);
    // Varias veces, para que ninguna caché se quede con la primera respuesta.
    let source = "let out = []; for (let i = 0; i < 4; i++) { out.push(w.a, 'a' in w, w.b); } out.join()";
    assert_eq!(text(&mut ctx, source), ["1,true,"; 4].join(","));
}

#[test]
fn cada_mundo_tiene_sus_predefinidos() {
    let mut ctx = Context::new();
    let frame = ctx.new_realm();
    let inside = ctx.in_realm(&frame, |ctx| {
        ctx.eval("var here = 'marco'; ({ list: [], fail() { null.x }, make: () => ({}), where: () => here, Class: class extends Array { } })")
    });
    define(&mut ctx, "f", inside.unwrap());
    ctx.eval("var here = 'página'").unwrap();
    for (source, expected) in [
        ("[f.list instanceof Array, Array.isArray(f.list), f.list.constructor === Array].join()", "false,true,false"),
        ("f.where()", "marco"),
        ("try { f.fail() } catch (e) { [e instanceof TypeError, e.name].join() }", "false,TypeError"),
        ("Object.getPrototypeOf(f.make()) === Object.prototype", "false"),
        ("new f.Class(1, 2, 3).concat([4]).length", "4"),
        ("[].concat.call(f.list, 1) instanceof Array", "true"),
        ("f.list[Symbol.iterator]().next().done", "true"),
        ("Symbol.for('x') === f.make.constructor('return Symbol.for(\"x\")')()", "true"),
        ("f.make.constructor('return here')()", "marco"),
        ("Reflect.construct(Object, [], f.make.constructor('')) instanceof Object", "false"),
    ] {
        assert_eq!(text(&mut ctx, source), expected, "{source}");
    }
    assert_eq!(ctx.in_realm(&frame, |ctx| text(ctx, "typeof f")), "undefined");
    assert_eq!(frame.global().get(&mut ctx, "here").unwrap().to_std_string(&mut ctx).unwrap(), "marco");
}

#[test]
fn el_objeto_global_puede_ir_detras_de_otro() {
    let mut ctx = Context::new();
    let window = ctx.eval("new Proxy(globalThis, {})").unwrap().as_object().unwrap().clone();
    ctx.set_global_this(window.clone());
    define(&mut ctx, "window", &window);
    assert_eq!(
        text(
            &mut ctx,
            "[this === window, globalThis === window, (function () { return this })() === window, (() => this)() === window].join()"
        ),
        "true,true,true,true"
    );
    assert_eq!(
        text(&mut ctx, "var a = 1; window.b = 2; [window.a, b, 'a' in window, delete window.b, typeof b].join()"),
        "1,2,true,true,undefined"
    );
}

// ---------------------------------------------------------------------- textos que son código

#[test]
fn los_atributos_de_sucesos_ven_lo_que_tienen_alrededor() {
    let mut ctx = Context::new();
    ctx.eval("var form = { method: 'get', name: 'formulario' }, button = { name: 'botón', onclick: null }, name = 'global'; var other = 'fuera';").unwrap();
    let scope = |ctx: &mut Context, name: &str| ctx.eval(name).unwrap().as_object().unwrap().clone();
    let scopes = [scope(&mut ctx, "form"), scope(&mut ctx, "button")];
    let source = HandlerSource {
        name: "onclick",
        params: "event",
        body: "name = event; return [this.name, method, other, typeof button].join()",
        file: "p.html",
        line: 7,
    };
    let handler = ctx.compile_handler(&source, &scopes).unwrap();
    let result = handler.call(&mut ctx, &scopes[1].clone().into(), &["nuevo".into()]).unwrap();
    assert_eq!(result.to_std_string(&mut ctx).unwrap(), "nuevo,get,fuera,object");
    assert_eq!(text(&mut ctx, "[button.name, form.name, name].join()"), "nuevo,formulario,global");
    define(&mut ctx, "handler", handler);
    assert_eq!(
        text(&mut ctx, "String(handler)"),
        "function onclick(event) {\nname = event; return [this.name, method, other, typeof button].join()\n}"
    );
    let broken = HandlerSource { body: "return }", ..source };
    let error = ctx.compile_handler(&broken, &scopes).unwrap_err();
    assert!(error.to_std_string(&mut ctx).unwrap().starts_with("SyntaxError"));
    let late = HandlerSource { body: "\n  boom()", ..source };
    let handler = ctx.compile_handler(&late, &[]).unwrap();
    let error = handler.call(&mut ctx, &Value::Undefined, &[]).unwrap_err();
    let place = ctx.error_location(&error).unwrap();
    assert_eq!((place.name.as_str(), place.line, place.column), ("p.html", 8, 3));
}

#[test]
fn los_errores_de_sintaxis_dicen_donde() {
    let mut ctx = Context::new();
    let error = ctx.run_script(&Script { source: "let a = 1;\nlet b = ;", name: "mal.js", first_line: 5 }).unwrap_err();
    let place = ctx.error_location(&error).unwrap();
    assert_eq!((place.name.as_str(), place.line, place.column), ("mal.js", 6, 9));
    assert_eq!(text(&mut ctx, "typeof a"), "undefined", "no se ejecuta nada");
    let thrown = ctx.eval("\n throw { x: 1 }").unwrap_err();
    assert_eq!(
        ctx.error_location(&thrown).map(|at| (at.line, at.column)),
        Some((2, 2)),
        "también de lo que no es un error"
    );
}

// ---------------------------------------------------------------------- lo demás

#[test]
fn el_estado_del_anfitrion_va_por_tipos() {
    struct Name(&'static str);
    let mut ctx = Context::new();
    assert!(ctx.state::<Name>().is_none());
    ctx.set_state(Name("uno"));
    ctx.set_state(Cell::new(5));
    let held = ctx.state::<Name>().unwrap();
    ctx.set_state(Name("dos"));
    assert_eq!((held.0, ctx.state::<Name>().unwrap().0, ctx.state::<Cell<i32>>().unwrap().get()), ("uno", "dos", 5));
}

#[test]
fn dos_contextos_no_se_estorban() {
    let (mut a, mut b) = (Context::new(), Context::new());
    a.eval("var x = 'a'; Array.prototype.extra = 1").unwrap();
    b.eval("var x = 'b'").unwrap();
    assert_eq!(
        (text(&mut a, "x + [].extra"), text(&mut b, "x + [].extra")),
        ("a1".to_owned(), "bundefined".to_owned())
    );
    // Pasar un objeto de uno a otro no es útil, pero no puede romper nada.
    let foreign = a.eval("({ y: [1, 2], f: () => x })").unwrap();
    define(&mut b, "foreign", foreign);
    assert_eq!(text(&mut b, "foreign.y.length + typeof foreign.f"), "2function");
    b.collect_garbage();
    a.collect_garbage();
    drop(a);
    assert_eq!(text(&mut b, "typeof foreign.y"), "undefined");
}

#[test]
fn inspeccionar_con_opciones() {
    let mut ctx = Context::new();
    let value = ctx.eval("({ a: { b: { c: { d: 1 } } }, [Symbol('s')]: 1 })").unwrap();
    assert_eq!(ctx.inspect(&value).unwrap(), "{ a: { b: { c: [Object] } }, Symbol(s): 1 }");
    let deep = InspectOptions { depth: i32::MAX, ..InspectOptions::default() };
    let shown = ctx.inspect_with(&value, deep).unwrap();
    assert_eq!(shown, "{\n  a: { b: { c: { d: 1 } } },\n  Symbol(s): 1\n}");
}
