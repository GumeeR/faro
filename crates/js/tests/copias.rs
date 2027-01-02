//! Copiar un mundo ya preparado: que la copia sea igual, que no comparta nada que cambie y que se pueda soltar.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use faro_js::{Context, Forker, NativeData, Object, Realm, Script, Sweep, Trace, Tracer, Value, set_native_threshold};

const MODES: [u32; 3] = [u32::MAX, 0, 2];
const MIRROR: &str = include_str!("comun/espejo.js");

/// Un poco de todo lo que puede haber en un mundo que nadie ha estrenado.
const SETUP: Script<'static> = Script {
    source: r"
        let counter = 0; const fixed = { list: [1, , 3], deep: { big: 1n, text: 'hola' } }; class Hidden {}
        class Base { #secret = 7; static made = new Set(); field = [this]; constructor() { Base.made.add(this); } get secret() { return this.#secret; } set secret(v) { this.#secret = v; } static has(o) { return #secret in o; } }
        class Child extends Base { toString() { return `hijo de ${super.toString()}`; } own = () => this; }
        const links = new WeakMap(), chosen = new WeakSet(), key = Symbol('clave'), table = { one: {}, two: {} };
        links.set(table.one, table.two); links.set(table.two, { end: table.one }); chosen.add(table.two);
        const waiting = Promise.withResolvers(), done = Promise.resolve(table), failed = Promise.reject(3); failed.catch(() => {});
        const tag = (parts) => parts, template = () => tag`uno ${1} dos`; template();
        const sealed = Object.seal({ a: 1, get b() { return counter; } }), frozen = Object.freeze({ a: 1, f() { return super.toString; } }), closed = Object.preventExtensions({ a: 1 });
        const sparse = []; sparse[5000000] = 'lejos'; Object.defineProperty(sparse, 0, { value: 'cerca', enumerable: false });
        const shrunk = { a: 1, b: 2, c: 3 }; delete shrunk.b; function numbered() {} numbered[3] = 'tres';
        Object.assign(globalThis, {
            next: () => ++counter, peek: () => counter, fixed, Base, Child, table, links, chosen, key, [key]: 'por símbolo', waiting, done, failed, template, sealed, frozen, closed, sparse, shrunk, numbered,
            map: new Map([[table.one, 1], ['x', table.two], [NaN, new Set([table])]]), child: new Child(), pattern: /a(b+)/gi, bound: ((...all) => all.length).bind(null, 1, table), wrapped: [Object(1), Object('s'), Object(false)],
            proxy: new Proxy(table, { get: (target, name) => (name === 'seen' ? counter : target[name]) }), gen: function* () { yield counter; }, later: async (x) => x, bare: Object.create(null),
            odd: new (class { ['computed' + 1]() {} static { this.x = new.target; } })(), nobody: (function () { return this; })(), loop: (() => { const fs = []; for (let i = 0; i < 3; i++) fs.push(() => i++); return fs; })(),
        });
        globalThis.self = globalThis; void 0",
    name: "preparación",
    first_line: 1,
};

fn prepared(ctx: &mut Context) -> Realm {
    let realm = ctx.new_realm();
    ctx.in_realm(&realm, |ctx| ctx.run_shared(&SETUP)).unwrap();
    ctx.run_jobs();
    realm
}

fn fork(ctx: &mut Context, model: &Realm) -> Realm {
    ctx.fork_realm(model, &[]).expect("todo se puede copiar").0
}

fn text(ctx: &mut Context, realm: &Realm, source: &str) -> String {
    let result = ctx
        .in_realm(realm, |ctx| ctx.eval(source))
        .unwrap_or_else(|error| panic!("{source}: {}", ctx.format_error(&error)));
    result.to_std_string(ctx).unwrap()
}

/// Falla si dos mundos no son iguales.
fn compare(ctx: &mut Context, left: &Realm, right: &Realm) {
    let judge = ctx.new_realm();
    ctx.in_realm(&judge, |ctx| {
        let mirror = ctx.eval(MIRROR).unwrap();
        let worlds = [left.global().into(), right.global().into()];
        let found = mirror.as_object().unwrap().call(ctx, &Value::Undefined, &worlds).unwrap();
        let [count, wrong] =
            [0_usize, 1].map(|at| found.as_object().unwrap().get(ctx, at).unwrap().to_std_string(ctx).unwrap());
        assert_eq!(wrong, "");
        assert!(count.parse::<usize>().unwrap() > 600, "{count}");
    });
}

/// Lo que vive cuando se ha soltado todo lo que se puede.
fn settle(ctx: &mut Context) -> usize {
    while ctx.collect_garbage() > 0 {}
    ctx.live_objects()
}

#[test]
fn la_copia_es_igual() {
    let mut ctx = Context::new();
    let (model, other) = (prepared(&mut ctx), prepared(&mut ctx));
    compare(&mut ctx, &model, &other);
    let first = fork(&mut ctx, &model);
    compare(&mut ctx, &first, &other);
    // Y la copia de una copia, y otra del mismo modelo.
    let (second, third) = (fork(&mut ctx, &first), fork(&mut ctx, &model));
    compare(&mut ctx, &second, &third);
    compare(&mut ctx, &model, &third);
    // Un mundo sin nada más que los predefinidos, también.
    let plain = ctx.new_realm();
    let copy = fork(&mut ctx, &plain);
    compare(&mut ctx, &plain, &copy);
}

const CHECKS: &[(&str, &str)] = &[
    ("[next(), next(), peek(), proxy.seen, sealed.b, [...gen()][0]].join()", "1,2,2,2,2,2"),
    (
        "[fixed.list instanceof Array, fixed instanceof Object, fixed.list.length, 1 in fixed.list].join()",
        "true,true,3,false",
    ),
    ("[counter, typeof Hidden, fixed.deep.big === 1n].join()", "2,function,true"),
    (
        "[child.secret, child.own() === child, child.field[0] === child, Base.made.has(child), Base.has(child), Base.has({}), String(child)].join()",
        "7,true,true,true,true,false,hijo de [object Object]",
    ),
    ("child.secret = 9; [child.secret, new Child().secret, Base.made.size].join()", "9,7,2"),
    (
        "[links.get(table.one) === table.two, links.get(table.two).end === table.one, chosen.has(table.two), chosen.has(table.one), links.has(key)].join()",
        "true,true,true,false,false",
    ),
    ("[map.get(table.one), map.get('x') === table.two, map.get(NaN).has(table), map.size].join()", "1,true,true,3"),
    ("[template() === template(), template()[1], template().raw.length].join()", "true, dos,2"),
    ("[bound(5), wrapped.map(Number).join('|'), wrapped[1].length].join()", "3,1|NaN|0,1"),
    (
        "[pattern.exec('xABBb')[1], pattern.lastIndex, 'ab abb'.replace(pattern, '$1'), /x/.test('axa')].join()",
        "BBb,5,b bb,true",
    ),
    (
        "sealed.c = 1; frozen.a = 2; closed.z = 1; delete sealed.a; [sealed.c, frozen.a, closed.z, sealed.a].join()",
        ",1,,1",
    ),
    ("({ a: 1 }).z === undefined && (() => { const o = { a: 1 }; o.z = 2; return o.z; })()", "2"),
    (
        "[sparse.length, sparse[0], sparse[5000000], Object.keys(sparse).join('|'), Object.keys(shrunk).join('|'), numbered[3]].join()",
        "5000001,cerca,lejos,5000000,a|c,tres",
    ),
    ("shrunk.b = 5; [Object.keys(shrunk).join('|'), shrunk.b].join()", "a|c|b,5"),
    ("[loop[0](), loop[0](), loop[1](), loop[0]()].join()", "0,1,1,2"),
    (
        "[globalThis[key], key.description, self === globalThis, nobody === globalThis, odd.computed1()].join()",
        "por símbolo,clave,true,true,",
    ),
    (
        "[later() instanceof Promise, [].concat(1).constructor === Array, new (class extends Array {})(3).length, [3, 1].sort().join('|'), [...[1, 2].entries()].length].join()",
        "true,true,3,1|3,2",
    ),
    ("try { null.x } catch (e) { [e instanceof TypeError, e.constructor === TypeError].join() }", "true,true"),
];

#[test]
fn cada_copia_va_por_su_lado() {
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        let model = prepared(&mut ctx);
        let (first, second) = (fork(&mut ctx, &model), fork(&mut ctx, &model));
        for realm in [&first, &second, &model] {
            for (source, expected) in CHECKS {
                assert_eq!(text(&mut ctx, realm, source), *expected, "{source} con {uses}");
            }
        }
        // Lo que se cambia en uno no aparece en los demás, tampoco en los que se copien después del modelo.
        text(
            &mut ctx,
            &first,
            "Array.prototype.extra = 1; Object.prototype.all = 2; delete Map.prototype.get; Base.prototype.secret2 = 3; globalThis.nuevo = 4; fixed.deep.text = 'adiós'; Object.freeze(Base); Object.defineProperty(globalThis, 'peek', { get: () => 'otro' }); 0",
        );
        for turn in 0..2 {
            let fresh = if turn == 0 { second.clone() } else { fork(&mut ctx, &model) };
            let seen = text(
                &mut ctx,
                &fresh,
                "[[].extra, ({}).all, typeof Map.prototype.get, Base.prototype.secret2, globalThis.nuevo, fixed.deep.text, Object.isFrozen(Base), typeof peek].join()",
            );
            assert_eq!(seen, ",,function,,,hola,false,function", "con {uses}");
        }
        assert_eq!(
            text(&mut ctx, &first, "[[].extra, ({}).all, typeof Map.prototype.get, nuevo, peek].join()"),
            "1,2,undefined,4,otro"
        );
    }
}

#[test]
fn las_clases_de_cada_mundo_son_distintas() {
    let mut ctx = Context::new();
    let model = prepared(&mut ctx);
    let (first, second) = (fork(&mut ctx, &model), fork(&mut ctx, &model));
    let other: Value = second.global().into();
    ctx.in_realm(&first, |ctx| ctx.global().set(ctx, "other", other)).unwrap();
    for (source, expected) in [
        ("[other.Array === Array, other.Base === Base, other.table === table].join()", "false,false,false"),
        (
            "[other.fixed.list instanceof Array, other.fixed.list instanceof other.Array, Array.isArray(other.fixed.list)].join()",
            "false,true,true",
        ),
        (
            "[other.child instanceof Base, other.child instanceof other.Base, other.child.constructor === other.Child].join()",
            "false,true,true",
        ),
        (
            "try { other.eval('null.x') } catch (e) { [e instanceof TypeError, e instanceof other.TypeError].join() }",
            "false,true",
        ),
        (
            "[other.eval('[]').constructor === other.Array, other.Function('return this')() === other, other.template().constructor === other.Array].join()",
            "true,true,true",
        ),
        // Los símbolos sí son los mismos: no se pueden cambiar.
        ("[other.key === key, other.Symbol.iterator === Symbol.iterator].join()", "true,true"),
    ] {
        assert_eq!(text(&mut ctx, &first, source), expected, "{source}");
    }
}

#[test]
fn las_promesas_siguen_donde_estaban() {
    let mut ctx = Context::new();
    let model = prepared(&mut ctx);
    let (first, second) = (fork(&mut ctx, &model), fork(&mut ctx, &model));
    for realm in [&first, &second] {
        text(
            &mut ctx,
            realm,
            "globalThis.log = []; waiting.promise.then((x) => log.push(x)); done.then((x) => log.push(x === table)); failed.catch((x) => log.push(x)); 0",
        );
    }
    text(&mut ctx, &first, "waiting.resolve('ya'); waiting.reject('tarde'); 0");
    ctx.run_jobs();
    assert_eq!(text(&mut ctx, &first, "log.join()"), "true,3,ya");
    assert_eq!(text(&mut ctx, &second, "log.join()"), "true,3");
    text(&mut ctx, &second, "waiting.reject('mal'); waiting.promise.catch((x) => log.push(x)); 0");
    ctx.run_jobs();
    assert_eq!(text(&mut ctx, &second, "log.join()"), "true,3,mal");
}

/// Lo que se recuerda por mundo o por forma, con el mismo programa caliente en el modelo y en sus copias.
#[test]
fn el_codigo_caliente_no_confunde_la_copia_con_el_modelo() {
    const HOT: Script<'static> = Script {
        source: "(() => { let sum = 0; for (let i = 0; i < 300; i++) { const o = { a: i, b: mark }; sum += o.b + peek() * 0 + read(o) + /x/.exec('x').index + [1, 2].length; next(); } return sum + ' ' + peek() + ' ' + ({ a: 1 }).ghost; })()",
        name: "caliente",
        first_line: 1,
    };
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        let model = prepared(&mut ctx);
        text(&mut ctx, &model, "let first = 0, mark = 1; globalThis.read = (o) => o.ghost ?? 0; 0");
        let run = |ctx: &mut Context, realm: &Realm| {
            ctx.in_realm(realm, |ctx| ctx.run_shared(&HOT)).unwrap().to_std_string(ctx).unwrap()
        };
        assert_eq!(run(&mut ctx, &model), "900 300 undefined", "con {uses}");
        let copies: Vec<_> = (0..3).map(|_| fork(&mut ctx, &model)).collect();
        for (at, realm) in copies.iter().enumerate() {
            text(&mut ctx, realm, &format!("mark = {at} + 2; Object.prototype.ghost = {at} + 10; 0"));
        }
        for turn in 2..4 {
            for (at, realm) in copies.iter().enumerate() {
                let expected = format!("{} {} {}", 300 * (at + 2 + at + 10 + 2), 300 * turn, at + 10);
                assert_eq!(run(&mut ctx, realm), expected, "con {uses}");
            }
            assert_eq!(run(&mut ctx, &model), format!("900 {} undefined", 300 * turn), "con {uses}");
        }
    }
}

#[test]
fn el_recolector_la_ve_como_a_cualquiera() {
    let mut ctx = Context::new();
    settle(&mut ctx);
    let before = ctx.live_objects();
    let model = prepared(&mut ctx);
    // Recorrerlo crea lo que se deja para cuando alguien lo mire.
    let other = prepared(&mut ctx);
    compare(&mut ctx, &model, &other);
    drop(other);
    let with_model = settle(&mut ctx);
    for sweep in 0..4 {
        // Entre medias hay basura, huecos y objetos que aprovechan los huecos.
        ctx.eval("{ const a = []; for (let i = 0; i < 2000; i++) { const o = {}; o.me = o; a.push(o); } }").unwrap();
        let copy = fork(&mut ctx, &model);
        match sweep {
            0 => drop(ctx.collect_new_garbage()),
            1 => drop(ctx.collect_deeply(Sweep::Recent)),
            2 => drop(ctx.collect_deeply(Sweep::All)),
            _ => ctx.accept_survivors(),
        }
        compare(&mut ctx, &model, &copy);
        for (source, expected) in CHECKS {
            assert_eq!(text(&mut ctx, &copy, source), *expected, "{source}");
        }
        drop(copy);
        assert_eq!(settle(&mut ctx), with_model, "no queda nada de la copia");
    }
    // Una copia no necesita a su modelo.
    let copy = fork(&mut ctx, &model);
    drop(model);
    assert_eq!(settle(&mut ctx), with_model);
    assert_eq!(text(&mut ctx, &copy, CHECKS[0].0), CHECKS[0].1);
    drop(copy);
    assert_eq!(settle(&mut ctx), before);
}

#[test]
fn preparar_una_copia_la_da_por_vista() {
    let mut ctx = Context::new();
    let model = prepared(&mut ctx);
    let before = settle(&mut ctx);
    let copy = ctx.prepare(|ctx| fork(ctx, &model));
    assert_eq!(ctx.collect_new_garbage(), 0);
    drop(copy);
    // Lo que queda en círculo ya no es nuevo, pero sí reciente.
    assert_eq!(ctx.collect_new_garbage(), 0);
    assert!(ctx.collect_deeply(Sweep::Recent) > 500);
    assert_eq!(settle(&mut ctx), before);
}

struct Sealed;
faro_js::no_trace!(Sealed);
impl NativeData for Sealed {
    fn class_name(&self) -> &'static str {
        "Sealed"
    }
}

/// Lo que no se sabe copiar no deja nada a medias.
#[test]
fn si_no_se_puede_no_pasa_nada() {
    for (source, is_pending) in [
        ("globalThis.half = (function* () { yield 1; yield 2; })(); half.next(); 0", false),
        ("waiting.promise.then(() => {}); 0", false),
        ("Promise.resolve().then(() => {}); 0", true),
        ("globalThis.view = new Uint8Array(4); 0", false),
        ("globalThis.args = (function () { return arguments; })(1); 0", false),
        ("globalThis.stranger = outer; 0", false),
        ("globalThis.stranger = { f: outer.f }; 0", false),
        ("globalThis.native = sealedOne; 0", false),
        ("const weak = new WeakMap([[key, 1]]); globalThis.weak = weak; 0", false),
        ("new FinalizationRegistry(() => {}).register(table, 1); 0", false),
        ("globalThis.date = [[[new Date(0)]]]; 0", false),
    ] {
        let mut ctx = Context::new();
        let outer = ctx.eval("({ f() {}, list: [] })").unwrap();
        let model = prepared(&mut ctx);
        ctx.in_realm(&model, |ctx| {
            let sealed = ctx.new_instance(Sealed);
            let global = ctx.global();
            // Solo para el que lo nombra: una vez puesto, ya no se podría copiar ninguno.
            let value = if source.contains("sealedOne") { sealed.into() } else { Value::Null };
            global.set(ctx, "sealedOne", value).unwrap();
            global.set(ctx, "outer", if source.contains("outer") { outer.clone() } else { Value::Null }).unwrap();
        });
        text(&mut ctx, &model, source);
        if !is_pending {
            settle(&mut ctx);
        }
        let before = ctx.live_objects();
        let copy = ctx.fork_realm(&model, &[]);
        assert!(copy.is_none(), "{source}");
        assert_eq!(ctx.live_objects(), before, "{source}");
        assert_eq!(text(&mut ctx, &model, CHECKS[0].0), CHECKS[0].1, "el modelo sigue entero");
    }
}

#[test]
fn si_se_acaba_la_memoria_a_mitad() {
    let mut ctx = Context::new();
    let model = prepared(&mut ctx);
    let before = settle(&mut ctx);
    // Cada vez cabe un poco más, hasta que cabe entera.
    let (mut failed, mut limit) = (0, 200_000);
    let copy = loop {
        ctx.set_memory_limit(limit);
        if let Some((copy, _)) = ctx.fork_realm(&model, &[]) {
            break copy;
        }
        assert_eq!(ctx.live_objects(), before);
        failed += 1;
        limit += 20_000;
    };
    assert!(failed > 5, "{failed}");
    ctx.set_memory_limit(1 << 30);
    compare(&mut ctx, &model, &copy);
}

/// Un dato del anfitrión con una lista de objetos.
struct Holder(RefCell<Vec<Object>>, Rc<Cell<u32>>);

impl Trace for Holder {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for Holder {
    fn class_name(&self) -> &'static str {
        "Holder"
    }

    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        self.1.set(self.1.get() + 1);
        Some(Rc::new(Holder(RefCell::new(self.0.borrow().iter().map(|o| forker.object(o)).collect()), self.1.clone())))
    }
}

#[test]
fn los_objetos_del_anfitrion() {
    let mut ctx = Context::new();
    let (model, count) = (prepared(&mut ctx), Rc::new(Cell::new(0)));
    let (holder, loose) = ctx.in_realm(&model, |ctx| {
        ctx.class::<Holder>("Holder", 0, |_, _, _| Ok(Value::Undefined)).method("size", 0, |ctx, this, _| {
            let size = ctx.receiver::<Holder>(this)?.0.borrow().len();
            Ok(Value::from(size as u32 + ctx.realm().id() * 100))
        });
        let table = ctx.eval("table").unwrap().as_object().cloned().unwrap();
        let holder = ctx.new_instance(Holder(RefCell::new(vec![table.clone(), table]), count.clone()));
        ctx.global().set(ctx, "holder", &holder).unwrap();
        (holder, ctx.new_object())
    });
    let (copy, others) = ctx.fork_realm(&model, &[holder.clone(), loose.clone(), holder.clone()]).unwrap();
    assert_eq!(count.get(), 1, "una vez por objeto");
    assert!(others[0] == others[2] && others[0] != holder && others[1] != loose);
    assert_eq!((holder.home(), others[0].home(), others[1].home()), (Some(model.id()), Some(copy.id()), None));
    let table = ctx.in_realm(&copy, |ctx| ctx.eval("table")).unwrap();
    assert!(others[0].data::<Holder>().unwrap().0.borrow().iter().all(|held| Some(held) == table.as_object()));
    // La clase también es la suya, y sus funciones la atienden allí.
    ctx.in_realm(&copy, |ctx| {
        let fresh = ctx.new_instance(Holder(RefCell::default(), count.clone()));
        assert_eq!(fresh.prototype(ctx).unwrap(), others[0].prototype(ctx).unwrap());
    });
    assert_ne!(holder.prototype(&mut ctx).unwrap(), others[0].prototype(&mut ctx).unwrap());
    assert_eq!(text(&mut ctx, &copy, "holder.size()"), (copy.id() * 100 + 2).to_string());
}

/// Una clase con lo suyo escondido, y cosas que recorren arrays.
const HIDDEN: Script<'static> = Script {
    source: "globalThis.Caja = class { #v; constructor(v) { this.#v = v; } static ver(o) { return #v in o ? o.#v : 'ajeno'; } get v() { return this.#v; } };
        globalThis.suma = (list) => { const [a, ...b] = list; let n = a; for (const x of b) n += x; return Math.max(n, ...list); };",
    name: "ocultos",
    first_line: 1,
};

#[test]
fn lo_escondido_de_sus_clases_se_ve_desde_otro_mundo() {
    let mut ctx = Context::new();
    let worlds = [0; 2].map(|_| {
        let realm = ctx.new_realm();
        ctx.in_realm(&realm, |ctx| ctx.run_shared(&HIDDEN)).unwrap();
        realm
    });
    let guest = ctx.in_realm(&worlds[1], |ctx| ctx.eval("new Caja(7)")).unwrap();
    worlds[0].global().set(&mut ctx, "guest", guest).unwrap();
    let own = "Object.getOwnPropertyDescriptor(Caja.prototype, 'v').get.call(guest)";
    for (source, expected) in
        [("Caja.ver(guest)", "7"), (own, "7"), ("guest instanceof Caja", "false"), ("Caja.ver({})", "ajeno")]
    {
        assert_eq!(text(&mut ctx, &worlds[0], source), expected, "{source}");
    }
    // Lo que escribe la página es de cada mundo.
    for realm in &worlds {
        text(&mut ctx, realm, "globalThis.Suya = class { #v = 1; static es(o) { return #v in o; } }; 0");
    }
    let guest = ctx.in_realm(&worlds[1], |ctx| ctx.eval("new Suya()")).unwrap();
    worlds[0].global().set(&mut ctx, "guest", guest).unwrap();
    assert_eq!(text(&mut ctx, &worlds[0], "Suya.es(guest) + ' ' + Suya.es(new Suya())"), "false true");
}

#[test]
fn recorre_los_arrays_aunque_la_pagina_cambie_su_iterador() {
    let mut ctx = Context::new();
    let realm = ctx.new_realm();
    ctx.in_realm(&realm, |ctx| ctx.run_shared(&HIDDEN)).unwrap();
    for broken in [
        "Object.getPrototypeOf([][Symbol.iterator]()).next = () => { throw 1; }",
        "Array.prototype[Symbol.iterator] = function* () { yield 100; }",
        "delete Array.prototype[Symbol.iterator]",
    ] {
        assert_eq!(text(&mut ctx, &realm, &format!("{broken}; suma([1, 2, 3])")), "6", "{broken}");
    }
    let own = "const l = [1, 2, 3]; l[Symbol.iterator] = function* () { yield 100; yield 1; }; suma(l)";
    assert_eq!(text(&mut ctx, &realm, own), "101", "el que tiene uno propio lo usa");
}
