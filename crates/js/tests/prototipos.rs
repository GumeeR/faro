//! Lo que se recuerda de los prototipos deja de valer cuando cambian los suyos, y solo entonces. Lo que se compara con Node está en `casos/traductor`.

use std::cell::RefCell;

use faro_js::{Args, Context, JsString, NamedAccess, NativeData, Object, Value, set_native_threshold};

/// Usos a partir de los que se traduce: solo el intérprete, desde el principio, y a medias.
const MODES: [u32; 4] = [u32::MAX, 0, 3, 60];

fn text(ctx: &mut Context, source: &str) -> String {
    match ctx.eval(source) {
        Ok(value) => value.to_std_string(ctx).expect("es un texto"),
        Err(error) => ctx.describe(&error),
    }
}

fn install_gc(ctx: &mut Context) {
    let global = ctx.global();
    ctx.define(&global).method("gc", 0, |ctx, _, _| {
        ctx.collect_garbage();
        Ok(Value::Undefined)
    });
}

#[test]
fn los_cambios_al_azar_se_notan() {
    for uses in MODES {
        for seed in 1..=25_u32 {
            set_native_threshold(uses);
            let mut ctx = Context::new();
            install_gc(&mut ctx);
            ctx.eval(&format!("globalThis.settings = {{ seed: {}, turns: 400 }}", seed.wrapping_mul(0x9E37_79B9)))
                .expect("no falla");
            let result = text(&mut ctx, include_str!("prototipos/azar.js"));
            assert_eq!(result, "400 vueltas", "con {uses} usos y la semilla {seed}");
        }
    }
}

#[test]
fn los_cambios_que_se_hacen_desde_otro_mundo_tambien() {
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        install_gc(&mut ctx);
        let family = ctx
            .eval(
                "class A { f() { return 'A'; } get g() { return 'g'; } } class B extends A {} class C extends B {}
                 globalThis.o = new C();
                 globalThis.read = (x) => { let last; for (let i = 0; i < 300; i++) last = x.f?.() + ' ' + x.g; return last; };
                 read(o); ({ A, B, C, o, read })",
            )
            .expect("no falla");
        let other = ctx.new_realm();
        let steps = [
            ("family.B.prototype.f = () => 'B'", "B g"),
            ("class D extends family.C {} globalThis.d = new D(); family.read(d); D.prototype.f = () => 'D'", "B g"),
            ("Object.defineProperty(family.A.prototype, 'g', { value: 'valor' })", "B valor"),
            ("Object.setPrototypeOf(family.C.prototype, { f: () => 'ajeno' })", "ajeno undefined"),
            ("Object.prototype.g = 'del otro mundo'", "ajeno del otro mundo"),
            ("Object.setPrototypeOf(family.C.prototype, family.A.prototype)", "A valor"),
            ("delete family.A.prototype.f", "undefined valor"),
        ];
        for (step, expected) in steps {
            ctx.in_realm(&other, |ctx| {
                ctx.global().set(ctx, "family", family.clone()).expect("se puede");
                ctx.eval(step)
            })
            .expect("no falla");
            assert_eq!(text(&mut ctx, "read(o)"), expected, "con {uses} usos, después de {step}");
            // Y visto desde allí.
            let seen = ctx.in_realm(&other, |ctx| ctx.eval("(() => { let s; for (let i = 0; i < 90; i++) s = family.o.f?.() + ' ' + family.o.g; return s; })()"));
            assert_eq!(
                seen.expect("no falla").to_std_string(&mut ctx).expect("es un texto"),
                expected,
                "con {uses} usos"
            );
        }
        // El mundo se va, y lo que era suyo sigue sirviendo a quien lo usa.
        drop(other);
        ctx.collect_garbage();
        assert_eq!(text(&mut ctx, "read(o)"), "undefined valor", "con {uses} usos");
    }
}

#[test]
fn una_cadena_larguisima_se_recorre_sin_recordarla() {
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        let result = text(
            &mut ctx,
            "const root = { f: () => 1 }; const at = (n) => { let o = root; for (let i = 0; i < n; i++) o = Object.create(o); return o; };
             const read = (o) => { let s = 0; for (let i = 0; i < 100; i++) s += o.f() + (o.nothing === undefined ? 0 : 1000); return s; };
             const all = [0, 1, 254, 255, 256, 257, 3000].map(at), out = all.map(read);
             root.f = () => 2; root.nothing = 1; out.push(...all.map(read));
             delete root.nothing; out.push(...all.map(read)); out.join(' ')",
        );
        let expected = [100; 7].into_iter().chain([100_200; 7]).chain([200; 7]).map(|n| n.to_string());
        assert_eq!(result, expected.collect::<Vec<_>>().join(" "), "con {uses} usos");
    }
}

/// Los campos de un formulario: tapan todo lo demás, y quien los cambia avisa.
struct Fields(RefCell<Vec<String>>);

faro_js::no_trace!(Fields);

impl NativeData for Fields {
    fn class_name(&self) -> &'static str {
        "Fields"
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        fn has(object: &Object, name: &JsString) -> bool {
            object.data::<Fields>().is_some_and(|fields| fields.0.borrow().contains(&name.to_std_string()))
        }
        static NAMED: NamedAccess = NamedAccess {
            names: |_, _| Ok(Vec::new()),
            get: |_, object, name| Ok(has(object, name).then(|| format!("campo {name}").into())),
            set: None,
            handles: |_| true,
            delete: None,
            overrides: true,
            knows: Some(has),
            enumerable: false,
        };
        Some(&NAMED)
    }
}

#[test]
fn los_nombres_que_avisan_de_que_cambian_se_notan() {
    for uses in MODES {
        set_native_threshold(uses);
        let mut ctx = Context::new();
        let proto = ctx.eval("globalThis.proto = { a() {}, b: 'proto b' }").expect("no falla");
        let proto = proto.as_object().expect("es un objeto").clone();
        let form = ctx.new_object_with(&proto, Fields(RefCell::default()));
        let global = ctx.global();
        ctx.define(&global).value("form", form).method("toggle", 1, |ctx, _, args| {
            let form = ctx.eval("form")?.to_object(ctx)?;
            let (fields, name) = (form.data::<Fields>().expect("lo es"), args.arg(0).to_std_string(ctx)?);
            let mut fields = fields.0.borrow_mut();
            match fields.iter().position(|own| *own == name) {
                Some(at) => drop(fields.remove(at)),
                None => fields.push(name),
            }
            form.names_changed();
            Ok(Value::Undefined)
        });
        let result = text(
            &mut ctx,
            "const child = Object.create(form), names = ['a', 'b', 'c', 'd'], on = new Set(), own = {};
             let seed = 7, bad = '';
             const random = (n) => (seed = (seed * 48271) % 2147483647) % n;
             // Cada sitio, con su nombre escrito: es lo que se recuerda.
             const read = (o) => [o.a, o.b, o.c, o.d], has = (o) => ['a' in o, 'b' in o, 'c' in o, 'd' in o];
             const write = [(o, v) => { o.a = v; }, (o, v) => { o.b = v; }, (o, v) => { o.c = v; }, (o, v) => { o.d = v; }];
             const want = (n) => (on.has(n) ? 'campo ' + n : n in own ? own[n] : proto[n]);
             for (let turn = 0; turn < 1500; turn++) {
               const at = random(4), n = names[at], what = random(5);
               if (what === 0) { toggle(n); on.has(n) ? on.delete(n) : on.add(n); }
               else if (what === 1) { write[at](form, turn); if (!on.has(n)) own[n] = turn; }
               else if (what === 2 && !on.has(n)) { delete form[n]; delete own[n]; }
               else if (what === 3) { proto[n] = 'proto ' + turn; }
               for (let i = 0; i < 1 + random(6); i++) {
                 const wanted = names.map(want);
                 for (const o of [form, child]) {
                   if (read(o).join() !== wanted.join() || has(o).join() !== wanted.map((x) => x !== undefined).join()) bad ||= `${turn}: ${read(o)} y no ${wanted}`;
                 }
               }
             }
             bad || 'igual'",
        );
        assert_eq!(result, "igual", "con {uses} usos");
    }
}
