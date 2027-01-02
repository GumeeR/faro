//! Fallos concretos que ha tenido el traductor a código máquina. Lo general está en `diferencial.rs`.

use std::cell::Cell;
use std::rc::Rc;

use faro_js::{Context, Host, Realm, Script, set_native_threshold};

/// Usos a partir de los que se traduce. La primera pasada es solo el intérprete.
const MODES: [u32; 4] = [u32::MAX, 0, 3, 60];

/// Ejecuta un programa de todas las maneras y comprueba lo que da.
fn always_gives(source: &str, expected: &str) {
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        let value = match ctx.eval(source) {
            Ok(value) => value.to_std_string(&mut ctx).expect("es un texto"),
            Err(error) => ctx.describe(&error),
        };
        assert_eq!(value, expected, "con {uses} usos: {source}");
    }
}

#[test]
fn los_parametros_que_faltan_solo_se_rellenan_una_vez() {
    // El bucle empieza en la primera instrucción: al pasar a código máquina se vuelve a llegar a ella, con la función ya empezada.
    always_gives(
        "let resets = 0; function f(a, b) { for (;;) { if (b === undefined) { b = 0; resets++; } b++; if (b > 200) return b; } }
         f(1) + ' ' + resets",
        "201 1",
    );
}

#[test]
fn crear_una_propiedad_que_ya_existe_le_cambia_los_atributos() {
    always_gives(
        "let out; for (let i = 0; i < 100; i++) {
             class C { static x() {} static x = i; }
             const { value, enumerable } = Object.getOwnPropertyDescriptor(C, 'x');
             out = value + ' ' + enumerable;
         } out",
        "99 true",
    );
    always_gives(
        "class Echo { constructor(o) { return o; } } class Fields extends Echo { x = 7; } let out = '';
         for (let i = 0; i < 100; i++) {
             const o = Object.defineProperty({}, 'x', { value: 1, writable: true, enumerable: i % 2 === 0, configurable: true });
             new Fields(o); if (i > 97) out += JSON.stringify(o);
         } out",
        r#"{"x":7}{"x":7}"#,
    );
}

/// Ejecuta algo en un mundo y da su resultado como número.
fn number_in(ctx: &mut Context, realm: &Realm, script: &Script<'static>) -> f64 {
    ctx.in_realm(realm, |ctx| ctx.run_shared(script)).expect("no falla").as_number().expect("es un número")
}

#[test]
fn el_codigo_compartido_no_confunde_un_mundo_con_otro() {
    const READS: Script<'static> = Script {
        source: "(() => { let sum = 0; for (let i = 0; i < 100; i++) sum += shown; return sum; })()",
        name: "compartido",
        first_line: 1,
    };
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        // Cada uno muere antes de que nazca el siguiente, que puede ocupar su mismo sitio en la memoria.
        for turn in 0..20 {
            let realm = ctx.new_realm();
            ctx.in_realm(&realm, |ctx| ctx.eval(&format!("globalThis.shown = {turn}"))).expect("no falla");
            assert_eq!(number_in(&mut ctx, &realm, &READS), f64::from(turn) * 100.0, "con {uses} usos");
            drop(realm);
            ctx.collect_garbage();
        }
        // La misma variable no está en el mismo puesto en todos los mundos.
        let (first, second) = (ctx.new_realm(), ctx.new_realm());
        ctx.in_realm(&first, |ctx| ctx.eval("let shown = 1, other = 2")).expect("no falla");
        ctx.in_realm(&second, |ctx| ctx.eval("let other = 3, shown = 4")).expect("no falla");
        for _ in 0..3 {
            assert_eq!(number_in(&mut ctx, &first, &READS), 100.0, "con {uses} usos");
            assert_eq!(number_in(&mut ctx, &second, &READS), 400.0, "con {uses} usos");
        }
    }
}

#[test]
fn los_literales_de_un_guion_compartido_son_del_mundo_que_los_crea() {
    // El primero lee de `Object.prototype` por medio de un objeto literal; el segundo da uno a quien lo llame.
    const READS: Script<'static> = Script {
        source: "globalThis.make = () => ({ a: 1 }); globalThis.read = (o) => o.mark; let last; for (let i = 0; i < 100; i++) last = read(make()); last",
        name: "compartido",
        first_line: 1,
    };
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        let (first, second) = (ctx.new_realm(), ctx.new_realm());
        for (realm, mark) in [(&first, 10), (&second, 20)] {
            ctx.in_realm(realm, |ctx| ctx.eval(&format!("Object.prototype.mark = {mark}"))).expect("no falla");
        }
        assert_eq!(number_in(&mut ctx, &first, &READS), 10.0, "con {uses} usos");
        assert_eq!(number_in(&mut ctx, &second, &READS), 20.0, "con {uses} usos");
        // Un objeto que viene de otro mundo sigue heredando del suyo.
        let foreign = ctx.in_realm(&second, |ctx| ctx.eval("make()")).expect("no falla");
        let seen = ctx.in_realm(&first, |ctx| {
            ctx.global().set(ctx, "foreign", foreign).expect("se puede");
            ctx.eval("let out = ''; for (let i = 0; i < 100; i++) out = read(make()) + ' ' + read(foreign); out")
        });
        assert_eq!(seen.expect("no falla").to_std_string(&mut ctx).expect("es un texto"), "10 20", "con {uses} usos");
    }
}

#[test]
fn las_llamadas_entre_mundos_vuelven_al_suyo() {
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        let other = ctx.new_realm();
        let theirs = ctx.in_realm(&other, |ctx| {
            ctx.eval(
                "globalThis.mark = 'otro'; class Point { constructor(x) { this.x = x; } }
                 function twice(x, back) { if (x % 10 === 9) throw new TypeError(mark); return back ? back(x) + [].concat(mark)[0].length : x * 2; }
                 ({ Point, twice, Array })",
            )
        });
        let theirs = theirs.expect("no falla");
        ctx.global().set(&mut ctx, "theirs", theirs).expect("se puede");
        let result = ctx.eval(
            "globalThis.mark = 'este'; const { twice, Point } = theirs; const mine = (x) => (mark === 'este' ? x : NaN) + 0.5;
             function run(n) {
                 let sum = 0, errors = 0;
                 for (let i = 0; i < n; i++) {
                     try { sum += twice(i) + twice(i, mine) + new Point(i).x; if (mark !== 'este' || !([] instanceof Array)) return 'perdido'; }
                     catch (e) { if (e instanceof TypeError || e.message !== 'otro') return 'mal'; errors++; }
                 }
                 return sum + ' ' + errors;
             }
             run(300)",
        );
        assert_eq!(
            result.expect("no falla").to_std_string(&mut ctx).expect("es un texto"),
            "162135 30",
            "con {uses} usos"
        );
    }
}

#[test]
fn el_mismo_sitio_lee_objetos_de_todas_las_clases() {
    // Lo que se mira para ir directo a una lista es la clase del objeto: después de traducirlo para un array, llegan los demás.
    always_gives(
        "const read = (o, i) => o[i], write = (o, i, v) => { o[i] = v; }, size = (o) => o.length;
         const list = [1, 2, 3], far = [1, 2, 3]; far[4000000] = 9;
         for (let i = 0; i < 200; i++) { write(list, i % 3, i % 3); read(list, i % 3); size(list); }
         const f = () => 1, m = new Map(), frozen = Object.freeze([7, 8, 9]);
         const args = (function () { return arguments; })('a', 'b', 'c'), mapped = (function (p) { return arguments; })('a', 'b', 'c');
         const all = [list, far, { 0: 5, 1: 6, length: 'l' }, f, m, frozen, args, mapped, new Uint8Array([4, 5, 6]), 'xyz', new String('uvw')];
         let out = '';
         for (let turn = 0; turn < 90; turn++) for (const o of all) { write(o, 1, turn); const s = [read(o, 0), read(o, 1), read(o, 2), size(o)]; if (turn > 88) out += s + ' '; }
         out",
        "0,89,2,3 1,89,3,4000001 5,89,,l ,89,,0 ,89,, 7,8,9,3 a,89,c,3 a,89,c,3 4,89,6,3 x,y,z,3 u,v,w,3 ",
    );
}

#[test]
fn una_vista_que_sigue_a_su_bufer_no_se_confunde_con_una_fija() {
    always_gives(
        "const sum = (a) => { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; return s; };
         const put = (a, i, v) => { a[i] = v; return a[i]; };
         const fixed = new Uint8Array([1, 2, 3, 4]), b = new ArrayBuffer(4, { maxByteLength: 64 });
         const tracking = new Uint8Array(b), tail = new Uint8Array(b, 2), part = new Uint8Array(b, 1, 3);
         let out = '';
         for (let i = 0; i < 300; i++) { sum(fixed); put(fixed, i % 4, i % 4); }
         for (const size of [4, 64, 2, 0, 9]) {
             b.resize(size); for (let i = 0; i < size; i++) put(tracking, i, 1);
             for (let i = 0; i < 90; i++) { sum(tracking); sum(tail); sum(part); sum(fixed); }
             out += [sum(tracking), sum(tail), sum(part), sum(fixed), put(part, 2, 7), put(tail, 60, 5), put(tail, 62, 5)] + ' | ';
         } out",
        "4,2,3,6,7,, | 64,62,3,6,7,5, | 2,0,0,6,,, | 0,0,0,6,,, | 9,7,3,6,7,, | ",
    );
}

#[test]
fn los_accesores_y_las_que_llaman_a_otra_van_y_vuelven_de_otro_mundo() {
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        let other = ctx.new_realm();
        let theirs = ctx.in_realm(&other, |ctx| {
            ctx.eval(
                "globalThis.mark = 'otro'; function who(...list) { return mark + (this === globalThis ? '!' : this?.id ?? this) + list; }
                 function strict() { 'use strict'; return mark + String(this); }
                 const { get, set } = Object.getOwnPropertyDescriptor({ get x() { return who.apply(this, arguments); }, set x(v) { this.w = mark + v; } }, 'x');
                 ({ who, strict, get, set, bound: who.bind({ id: 'b' }, 1), call: who.call, apply: who.apply, Reflect, fail() { return null.x; }, slice: [].slice })",
            )
        });
        let theirs = theirs.expect("no falla");
        ctx.global().set(&mut ctx, "theirs", theirs).expect("se puede");
        let result = ctx.eval(
            "globalThis.mark = 'este'; const { who, strict, get, set, bound, call, apply, slice } = theirs, id = { id: 'i' };
             const o = Object.defineProperty({ id: 'o' }, 'x', { get, set }), mine = function (...r) { return mark + this.id + r; };
             const pass = function () { return who.apply(id, arguments); }, rest = (...r) => who.call(id, ...r), here = mine.bind(id, 2);
             Object.defineProperty(o, 'bad', { get: theirs.fail });
             function once(i) {
                 const out = [o.x, (o.x = i, o.w), who.call(), who.call(id, 1), who.apply(id, [1, 2]), strict.call(3), bound(2), pass(4, 5), rest(6), here(7)];
                 out.push(call.call(mine, id, 8), apply.call(mine, id, [9]), theirs.Reflect.apply(mine, id, [1]), Reflect.apply(who, id, [2]));
                 for (const f of [() => o.bad, () => call.call(1), () => apply.call(mine, id, 1), () => call.call(theirs.fail)]) {
                     try { f(); } catch (e) { out.push(e instanceof TypeError); }
                 }
                 out.push(slice.call([1, 2]) instanceof Array, mark);
                 return out.join(' ');
             }
             let last; for (let i = 0; i < 200; i++) last = once(1); last",
        );
        assert_eq!(
            result.expect("no falla").to_std_string(&mut ctx).expect("es un texto"),
            "otroo otro1 otro! otroi1 otroi1,2 otro3 otrob1,2 otroi4,5 otroi6 estei2,7 estei8 estei9 estei1 otroi2 false false false false false este",
            "con {uses} usos"
        );
    }
}

/// Para el guion a la enésima vez que se le pregunta.
struct Patience {
    left: Cell<u32>,
}

impl Host for Patience {
    fn should_stop(&self, _: &mut Context) -> bool {
        self.left.set(self.left.get().saturating_sub(1));
        self.left.get() == 0
    }
}

#[test]
fn se_puede_parar_en_mitad_de_cualquier_llamada() {
    let endless = [
        "const o = { get x() { return 1; } }; for (;;) { try { o.x; } catch { } }",
        "const o = { set x(v) { for (;;) { } } }; for (;;) { try { o.x = 1; } catch { } }",
        "const f = function () { }, b = f.bind(); for (;;) { try { f.call(); f.apply(1, [2]); b(); } catch { } }",
        // Una lista que se contiene a sí misma: cada `apply` llama al siguiente.
        "const { apply } = Function.prototype, list = [apply]; list.push(list); try { apply.apply(apply, list); } catch { }",
        "const f = function () { try { return f.apply(this, arguments); } catch { return f.call(1, ...arguments); } }; f(1)",
    ];
    // Y uno que acaba, parado en cada punto.
    let everything = "const o = { v: 1, get x() { return this.v; }, set x(v) { this.v = v; } }, f = function (...r) { return r.length + this.v; }, b = f.bind(o, {});
        const all = function () { return f.apply(o, arguments) + f.call(o, ...arguments) + b(...arguments) + Reflect.apply(f, o, [[]]); };
        let sum = 0; for (let i = 0; i < 40; i++) { try { o.x += i; sum += all({}, 'x' + i) + o.x; } catch { sum = -1; } finally { sum++; } } sum";
    for uses in MODES {
        set_native_threshold(uses);
        for (source, patience) in endless.iter().map(|source| (*source, 50)).chain((1..120).map(|n| (everything, n))) {
            let host = Rc::new(Patience { left: Cell::new(patience) });
            let mut ctx = Context::with_host(host.clone());
            ctx.set_checkpoint_interval(if source == everything { 3 } else { 200 });
            assert!(ctx.eval(source).is_err() && ctx.was_stopped(), "con {uses} usos, a la {patience}: {source}");
            host.left.set(u32::MAX);
            let after = ctx
                .eval(&format!("(() => {{ {} return sum; }})()", everything.trim_end_matches("sum")))
                .expect("sigue sirviendo");
            assert_eq!(after.as_number(), Some(53_860.0), "con {uses} usos, a la {patience}");
        }
    }
}

#[test]
fn la_memoria_se_acaba_dentro_de_un_accesor_y_de_lo_que_llama_a_otra() {
    for uses in MODES {
        set_native_threshold(uses);
        for source in [
            "const kept = [], o = { get x() { kept.push(new Array(1000).fill(0)); return 1; } }; for (;;) { try { o.x; } catch { } }",
            "const kept = [], f = function () { kept.push(arguments, new Array(1000).fill(0)); }; for (;;) { try { f.apply(1, [2]); } catch { } }",
            "const kept = [], f = (...r) => { kept.push(r); }, long = new Array(5000).fill(1), b = f.bind(1, 2); for (;;) { try { b(...long); } catch { } }",
        ] {
            let mut ctx = Context::new();
            ctx.set_memory_limit(24 << 20);
            assert!(ctx.eval(source).is_err() && ctx.was_stopped(), "con {uses} usos: {source}");
        }
    }
}
