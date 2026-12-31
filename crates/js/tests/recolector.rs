//! El recolector: qué desaparece, qué no, y que soltar estructuras enormes no agota la pila.
//!
//! La medida es siempre la misma: cuántos objetos y ámbitos hay en el contexto. Tras recolectar, un programa que no deja
//! nada en variables globales tiene que dejar los mismos que había.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use faro_js::{Args, Context, NativeData, Object, Trace, Tracer, Value};

/// Ejecuta un programa y da su valor como texto.
#[track_caller]
fn text(ctx: &mut Context, source: &str) -> String {
    match ctx.eval(source).and_then(|value| value.to_std_string(ctx)) {
        Ok(text) => text,
        Err(error) => panic!("{}", ctx.format_error(&error)),
    }
}

/// Objetos vivos después de recolectar. Se vacía antes la cola de microtareas, que también sujeta objetos.
fn settle(ctx: &mut Context) -> usize {
    ctx.run_jobs();
    ctx.collect_garbage();
    // Lo que se libera puede encolar avisos de `FinalizationRegistry`, y con ellos más basura.
    ctx.run_jobs();
    ctx.collect_garbage();
    ctx.live_objects()
}

/// Comprueba que un programa no deja nada en memoria. Se ejecuta varias veces: la primera puede crear cosas que se quedan
/// para siempre, como las funciones auxiliares de la biblioteca o las propiedades de las funciones predefinidas.
#[track_caller]
fn leaves_nothing(source: &str) {
    let mut ctx = Context::new();
    let run = |ctx: &mut Context| {
        // En una función, para que nada quede en el ámbito global.
        let result = ctx.eval(&format!("(() => {{ {source} }})(); undefined"));
        result.unwrap_or_else(|error| panic!("{}", ctx.format_error(&error)));
        settle(ctx)
    };
    let first = run(&mut ctx);
    for _ in 0..3 {
        assert_eq!(run(&mut ctx), first, "{source}");
    }
}

#[test]
fn los_ciclos_corrientes_desaparecen() {
    for source in [
        "const a = {}; a.a = a;",
        "const a = {}, b = { a }; a.b = b;",
        "const a = []; a.push(a, [a]);",
        "const a = Array(100).fill(null).map(() => ({})); a.forEach((x, i) => { x.next = a[(i + 1) % 100]; x.all = a; });",
        "const f = () => f; f.self = f;",
        "function F() { this.make = () => new F(); } F.prototype.last = new F();",
        "const a = Object.create(null); const b = Object.create(a); a.child = b;",
        "const a = {}; Object.defineProperty(a, 'x', { get() { return a; }, set() { a; }, configurable: true });",
        "const a = {}; a[Symbol('s')] = a; for (let i = 0; i < 100; i++) a['k' + i] = a;",
        "const e = new Error('x'); e.cause = e; e.list = new AggregateError([e], 'y', { cause: e });",
        "const b = Object(1), c = Object('x'), d = Object(Symbol()); b.o = c; c.o = d; d.o = b;",
    ] {
        leaves_nothing(source);
    }
}

#[test]
fn los_ciclos_que_pasan_por_funciones_desaparecen() {
    for source in [
        "let count = 0; const inc = () => ++count, both = { inc, reset: () => { count = 0; both.inc(); } }; both.inc();",
        "for (let i = 0; i < 10; i++) { const self = { i, get: () => self.i + i }; self.get(); }",
        "function outer() { const inner = function me() { return [me, outer, inner]; }; return inner; } outer()();",
        "const bound = function () { return this; }.bind({}, 1); bound.target = bound; const twice = bound.bind(null); bound.twice = twice;",
        "class A { static self = A; static #p = () => A; #me = this; f = () => this.#me; static { this.x = new A(); } } class B extends A { m() { return super.constructor; } } B.b = new B();",
        "function g() { return arguments; } const a = g(1, 2); a[0] = a; const s = (function () { 'use strict'; return arguments; })(a); a[1] = s;",
        "const o = { __proto__: { m() { return o; } }, m() { return super.m(); } }; o.m();",
        "const proxy = new Proxy({}, { get: () => proxy }); proxy.x; const r = Proxy.revocable({}, {}); r.proxy.r = r; r.revoke();",
        "const f = new Function('return 1'); f.f = f; eval('var x = () => x; x.x = x'); (0, eval)('(() => { let z = () => z; return z; })()');",
        "const tag = s => s; const t = tag`a${1}b`; const h = () => tag`x`; h.t = h() === h();",
        "try { throw { get x() { return this; } }; } catch (e) { e.e = e; const f = () => e; e.f = f; }",
    ] {
        leaves_nothing(source);
    }
}

#[test]
fn los_ciclos_que_pasan_por_colecciones_desaparecen() {
    for source in [
        "const m = new Map(); m.set(m, m); m.set('x', new Map([[1, m]]));",
        "const s = new Set(); s.add(s).add([s]).add(() => s); const it = s.values(); it.next(); s.add(it);",
        "const m = new Map([[1, 2]]), it = m.entries(); it.next(); m.set('it', it); const helper = it.map(x => m); m.set('h', helper);",
        "const w = new WeakMap(), k = {}; w.set(k, k); k.w = w;",
        "const w = new WeakMap(), k = {}; w.set(k, { k, w }); const w2 = new WeakMap(); w.set(w2, w); w2.set(w, w2);",
        "const w = new WeakSet(), k = {}; w.add(k); k.w = w; const r = new WeakRef(k); k.r = r;",
        "const f = new FinalizationRegistry(() => f); const t = {}; f.register(t, 'aviso'); f.register(t, { f }, f); f.f = f;",
        "const list = [3, 1, 2]; list.sort((a, b) => a - b); list.it = list[Symbol.iterator](); list.it.list = list;",
        "const o = JSON.parse('{\"a\":[1,{\"b\":2}]}', (k, v) => v); o.a.push(o); try { JSON.stringify(o); } catch (e) { o.e = e; }",
        "const g = Object.groupBy([1, 2, 3], x => x % 2); g[0].push(g); const m = Map.groupBy([g], x => x); m.get(g).push(m);",
    ] {
        leaves_nothing(source);
    }
}

#[test]
fn lo_que_esta_a_medias_desaparece() {
    for source in [
        // Un generador suspendido guarda sus registros, y en ellos puede estar él mismo.
        "function* g() { const me = yield; yield me; } const it = g(); it.next(); it.next(it);",
        "const it = (function* () { try { yield it; } finally { it; } })(); it.next(); it.me = it;",
        "const it = (function* () { for (const x of (function* () { yield 1; yield 2; })()) yield () => it; })(); it.next(); it.next();",
        // Una función que espera a una promesa que nadie resolverá.
        "const p = new Promise(() => {}); p.wait = (async () => { const keep = { p }; await p; return keep; })();",
        "let done; const p = new Promise(r => { done = r; }); p.done = done; done.p = p; p.then(() => p);",
        "const p = Promise.withResolvers(); p.promise.p = p; p.promise.then(() => p, () => p).finally(() => p);",
        "(async () => { for await (const x of { [Symbol.asyncIterator]() { return this; }, next() { return new Promise(() => {}); } }) x; })();",
        "async function* g() { const me = yield 1; await new Promise(() => {}); } const it = g(); it.next(); it.next(it); it.next();",
        "const p = Promise.all([new Promise(() => {}), 1]); p.p = p; const r = Promise.race([p, new Promise(() => {})]); p.r = r;",
        "const p = Promise.resolve(1); p.p = p; p.then(v => { p.v = [p, v]; throw p.v; }).catch(e => { p.e = e; });",
        "const thenable = { then(ok) { thenable.ok = ok; } }; (async () => { await thenable; })();",
    ] {
        leaves_nothing(source);
    }
}

#[test]
fn lo_vivo_se_queda_entero() {
    let mut ctx = Context::new();
    ctx.eval(
        "globalThis.keep = [];
        for (let i = 0; i < 200; i++) {
            const node = { i, list: [i, [i]], map: new Map([[{}, i]]), f: () => node, date: Object(i) };
            node.self = node;
            node.it = (function* () { yield node.i; yield node.i + 1; })();
            node.it.next();
            node.late = new Promise(done => { node.done = done; }).then(v => { node.got = v + node.i; });
            if (i % 10 === 0) keep.push(node);
        }",
    )
    .unwrap();
    for _ in 0..3 {
        settle(&mut ctx);
    }
    ctx.eval("keep.forEach(node => node.done(1000))").unwrap();
    ctx.run_jobs();
    let check = "keep.length === 20 && keep.every((n, at) => n.i === at * 10 && n.self === n && n.f() === n && n.list[1][0] === n.i
        && [...n.map.values()][0] === n.i && n.it.next().value === n.i + 1 && n.got === n.i + 1000 && n.date + 0 === n.i)";
    assert_eq!(text(&mut ctx, check), "true");
}

#[test]
fn las_referencias_debiles_no_sujetan() {
    let mut ctx = Context::new();
    ctx.eval(
        "globalThis.strong = { name: 'viva' };
        globalThis.refs = [new WeakRef(strong), new WeakRef({ name: 'suelta' }), (() => { const a = {}; a.a = a; return new WeakRef(a); })()];
        globalThis.log = [];
        globalThis.registry = new FinalizationRegistry(note => log.push(note));
        registry.register(strong, 'viva'); registry.register({}, 'suelta');
        registry.register((() => { const a = {}; a.a = a; return a; })(), 'ciclo');
        (() => { const token = {}; registry.register({}, 'anulada', token); registry.unregister(token); })();",
    )
    .unwrap();
    // Hasta que acaba la tarea en marcha, lo que se acaba de poner en un `WeakRef` no puede desaparecer.
    ctx.collect_garbage();
    assert_eq!(text(&mut ctx, "refs.map(r => typeof r.deref()).join()"), "object,object,object");
    settle(&mut ctx);
    assert_eq!(text(&mut ctx, "refs.map(r => r.deref()?.name).join()"), "viva,,");
    assert_eq!(text(&mut ctx, "log.sort().join()"), "ciclo,suelta");
    ctx.eval("strong = null").unwrap();
    settle(&mut ctx);
    assert_eq!(text(&mut ctx, "[refs[0].deref(), log.sort()].join()"), ",ciclo,suelta,viva");
}

#[test]
fn un_weakmap_guarda_un_valor_mientras_vivan_la_clave_y_el_mapa() {
    let mut ctx = Context::new();
    ctx.eval(
        "globalThis.map = new WeakMap(); globalThis.key = {}; globalThis.dead = [];
        const watch = (o, name) => { registry.register(o, name); return o; };
        globalThis.registry = new FinalizationRegistry(name => dead.push(name));
        // Una cadena: cada valor es la clave del siguiente.
        let last = key;
        for (let i = 0; i < 5; i++) { const next = watch({ i }, i); map.set(last, next); last = next; }
        // El valor sujeta a su propia clave: no cuenta como uso de fuera.
        { const k = watch({}, 'k'); map.set(k, { k }); }",
    )
    .unwrap();
    // `last` es una variable global: sin soltarla, el último eslabón sigue vivo por otro camino.
    ctx.eval("last = null").unwrap();
    settle(&mut ctx);
    let walk =
        "(() => { let n = 0; for (let k = key; map.has(k); k = map.get(k)) n++; return [n, dead.sort()].join(); })()";
    assert_eq!(text(&mut ctx, walk), "5,k");
    ctx.eval("key = null").unwrap();
    settle(&mut ctx);
    assert_eq!(text(&mut ctx, "dead.sort().join()"), "0,1,2,3,4,k");
}

#[test]
fn lo_nuevo_se_recolecta_sin_mirar_lo_viejo() {
    let mut ctx = Context::new();
    ctx.eval(
        "globalThis.old = { list: [], map: new Map(), weak: new WeakMap(), keys: [{}, {}], cell: (() => { let v; return x => v = x ?? v; })() };
        globalThis.ring = name => { const o = { name }; o.me = o; return o; };",
    )
    .unwrap();
    ctx.collect_garbage();
    // A estos anillos solo llega algo que no se va a examinar.
    ctx.eval(
        "old.prop = ring('propiedad'); old.list.push(ring('elemento')); old.map.set(1, ring('de un mapa')); old.cell(ring('capturado'));
        old.weak.set(old.keys[0], ring('clave vieja')); old.keys.push(ring('clave')); old.weak.set(old.keys[2], ring('clave nueva'));
        old.young = new WeakMap([[old.keys[1], ring('mapa nuevo')]]);
        ring('basura'); undefined",
    )
    .unwrap();
    assert_eq!(ctx.collect_recent_garbage(), 1, "solo sobra uno");
    let names = "[old.prop, old.list[0], old.map.get(1), old.cell(), ...old.keys.slice(0, 1).map(k => old.weak.get(k)), old.keys[2],
        old.weak.get(old.keys[2]), old.young.get(old.keys[1])].map(o => o.me === o && o.name).join()";
    let expected = "propiedad,elemento,de un mapa,capturado,clave vieja,clave,clave nueva,mapa nuevo";
    assert_eq!(text(&mut ctx, names), expected);
    // Ya son viejos: que dejen de usarse no lo ve más que una recolección completa.
    ctx.eval("old = null").unwrap();
    assert_eq!(ctx.collect_recent_garbage(), 0);
    assert_eq!(ctx.collect_garbage(), 8);
}

/// Datos del anfitrión que cuentan cuántos quedan.
struct Counted {
    alive: Rc<Cell<i32>>,
    links: RefCell<Vec<Value>>,
    is_traced: bool,
}

impl Counted {
    fn new(alive: &Rc<Cell<i32>>, is_traced: bool) -> Counted {
        alive.set(alive.get() + 1);
        Counted { alive: alive.clone(), links: RefCell::default(), is_traced }
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.alive.set(self.alive.get() - 1);
    }
}

impl Trace for Counted {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if self.is_traced {
            self.links.trace(tracer);
        }
    }
}

impl NativeData for Counted {
    fn class_name(&self) -> &'static str {
        "Counted"
    }
}

#[test]
fn los_datos_del_anfitrion_entran_en_los_ciclos() {
    let alive = Rc::new(Cell::new(0));
    let mut ctx = Context::new();
    for is_traced in [true, false] {
        for _ in 0..10 {
            let (a, b) =
                (ctx.new_instance(Counted::new(&alive, is_traced)), ctx.new_instance(Counted::new(&alive, is_traced)));
            a.data::<Counted>().unwrap().links.borrow_mut().push(b.clone().into());
            b.data::<Counted>().unwrap().links.borrow_mut().push(a.clone().into());
            b.set(&mut ctx, "a", a).unwrap();
        }
    }
    assert_eq!(alive.get(), 40);
    ctx.collect_garbage();
    // Los que no dicen lo que tienen se quedan: el recolector ve usos que no sabe de dónde vienen.
    assert_eq!(alive.get(), 20);
    drop(ctx);
    assert_eq!(alive.get(), 0, "al cerrar el contexto desaparece todo");
}

#[test]
fn las_funciones_con_datos_se_recorren() {
    let alive = Rc::new(Cell::new(0));
    let mut ctx = Context::new();
    let holder = ctx.new_object();
    let watched = ctx.new_instance(Counted::new(&alive, true));
    let function = ctx.new_function_with("f", 0, (holder.clone(), watched), |_, data, _, _| Ok(data.1.clone().into()));
    holder.set(&mut ctx, "f", &function).unwrap();
    drop(function);
    ctx.collect_garbage();
    assert_eq!(alive.get(), 1, "`holder` sigue en uso desde Rust");
    let again = holder.invoke(&mut ctx, "f", &[]).unwrap();
    assert!(again.as_object().is_some_and(Object::is::<Counted>));
    drop((again, holder));
    assert_eq!(alive.get(), 1);
    ctx.collect_garbage();
    assert_eq!(alive.get(), 0);
}

#[test]
fn los_valores_guardados_en_rust_son_raices() {
    let mut ctx = Context::new();
    let kept: Vec<Object> = (0..50)
        .map(|i| {
            let value = ctx.eval(&format!("(() => {{ const o = {{ i: {i}, f: () => o }}; o.o = o; return o; }})()"));
            value.unwrap().as_object().unwrap().clone()
        })
        .collect();
    let mut inside = Vec::new();
    // Mientras se ejecuta una función nativa, los argumentos están en su pila.
    let function = ctx.new_function("f", 1, |ctx, _, args| {
        ctx.collect_garbage();
        args.arg(0).as_object().expect("es un objeto").get(ctx, "x")
    });
    ctx.global().set(&mut ctx, "f", function).unwrap();
    inside.push(ctx.eval("f({ x: { y: [1, 2, 3] } }).y.length").unwrap());
    settle(&mut ctx);
    for (i, object) in kept.iter().enumerate() {
        let same = object.invoke(&mut ctx, "f", &[]).unwrap();
        assert_eq!(same.as_object(), Some(object));
        assert_eq!(object.get(&mut ctx, "i").unwrap().as_number(), Some(i as f64));
    }
    assert_eq!(inside[0].as_number(), Some(3.0));
}

#[test]
fn un_mundo_que_ya_no_se_usa_desaparece() {
    let mut ctx = Context::new();
    let make = |ctx: &mut Context| {
        let realm = ctx.new_realm();
        ctx.in_realm(&realm, |ctx| {
            ctx.eval(
                "class A { static a = new A(); } var cycle = { A, f: () => cycle, m: new Map([[A, globalThis]]) };",
            )
            .unwrap();
            ctx.eval_module("m.mjs", "export let x = () => x; import * as me from 'm.mjs'; me;");
        });
    };
    make(&mut ctx);
    let base = settle(&mut ctx);
    for _ in 0..3 {
        make(&mut ctx);
        assert_eq!(settle(&mut ctx), base);
    }
}

#[test]
fn soltar_estructuras_enormes_no_agota_la_pila() {
    let mut ctx = Context::new();
    // Las pruebas tienen 2 MB de pila: con una llamada anidada por eslabón no llegarían ni a veinte mil.
    for source in [
        "let a = null; for (let i = 0; i < 1e5; i++) a = { a }; a = null;",
        "let a = []; for (let i = 0; i < 1e5; i++) a = [a]; a = null;",
        "let a = () => 0; for (let i = 0; i < 1e5; i++) { const b = a; a = () => b; } a = null;",
        "let a = new Map(); for (let i = 0; i < 5e4; i++) a = new Map([[a, a]]); a = null;",
        "let a = null; for (let i = 0; i < 5e4; i++) a = Object.create(a); a = null;",
        "let a = {}; for (let i = 0; i < 5e4; i++) a = a.valueOf.bind(a); a = null;",
        "let a = {}; for (let i = 0; i < 5e4; i++) a = new Proxy(a, a); a = null;",
        "let a = ''; for (let i = 0; i < 1e5; i++) a = i + a; a = null;",
        "let a = Promise.resolve(); for (let i = 0; i < 5e4; i++) a = a.then(() => 0); a = null;",
        "let a = null; for (let i = 0; i < 5e4; i++) { const b = a; a = (function* () { yield b; })(); a.next(); } a = null;",
        "let a = new Error('x'); for (let i = 0; i < 5e4; i++) a = new Error('y', { cause: a }); a = null;",
        "let a = {}; for (let i = 0; i < 5e4; i++) { const b = a; a = {}; Object.defineProperty(a, 'x', { get: () => b, configurable: true }); } a = null;",
        // Lo mismo formando un anillo: esta vez lo suelta el recolector.
        "let first = {}, a = first; for (let i = 0; i < 1e5; i++) a = { a }; first.a = a; first = a = null;",
        "const w = new WeakMap(); let k = {}; globalThis.w = w; globalThis.k = k; for (let i = 0; i < 5e4; i++) { const v = {}; w.set(k, v); k = v; } delete globalThis.k; k = null;",
    ] {
        let result = ctx.eval(&format!("(() => {{ {source} }})()"));
        assert!(result.is_ok(), "{source}");
        settle(&mut ctx);
    }
}

#[test]
fn cerrar_el_contexto_con_valores_en_uso_es_seguro() {
    let mut ctx = Context::new();
    let made = ctx.eval("const o = { x: [1, 2], f() { return this.x; } }; o.o = o; o");
    let object = made.unwrap().as_object().unwrap().clone();
    let weak = object.downgrade();
    drop(ctx);
    // Queda vacío, pero se puede tocar y usar desde otro contexto.
    let mut other = Context::new();
    assert!(object.get(&mut other, "x").unwrap().is_undefined());
    other.global().set(&mut other, "ghost", &object).unwrap();
    assert_eq!(text(&mut other, "ghost.y = 1; Object.keys(ghost).join() + typeof ghost.f"), "yundefined");
    other.collect_garbage();
    drop((object, other));
    assert!(weak.upgrade().is_none());
}
