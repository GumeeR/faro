//! Fallos concretos que ha tenido el traductor a código máquina. Lo general está en `diferencial.rs`.

use faro_js::{Context, Realm, Script, set_native_threshold};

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
