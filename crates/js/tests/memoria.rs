//! Ningún programa puede acabar con la memoria del equipo, pida lo que pida.

use std::rc::Rc;

use faro_js::{Context, Host, JsResult, ModuleRequest};

/// Memoria que se deja a cada programa. Es poca para que las pruebas sean rápidas y para que un fallo no haga daño.
const LIMIT: usize = 16 << 20;

/// Ejecuta un programa que lo pide todo y dice cómo ha acabado: el texto del error, o lo que ha devuelto.
fn outcome(source: &str) -> String {
    let mut ctx = Context::new();
    ctx.set_memory_limit(LIMIT);
    let text = match ctx.eval(source) {
        Ok(value) => value.to_std_string(&mut ctx).unwrap(),
        Err(error) if ctx.was_stopped() => {
            assert_eq!(error.to_std_string(&mut ctx).unwrap(), "Out of memory", "{source}");
            "parado".to_owned()
        }
        Err(error) => ctx.describe(&error),
    };
    assert!(ctx.memory_used() < LIMIT * 5 / 2, "{} MB: {source}", ctx.memory_used() >> 20);
    text
}

#[test]
fn los_programas_que_acumulan_se_paran() {
    for source in [
        "const a = []; for (;;) a.push(a.slice())",
        "const a = []; for (;;) a.push({ x: 1 })",
        "const a = []; for (;;) a.push('x'.repeat(1e5))",
        "const a = []; for (;;) a.push('texto número ' + a.length + ' de muchos')",
        "const a = []; for (let i = 0n;; i++) a.push(1n << 1000000n + i)",
        "const a = []; for (;;) a.push(Symbol())",
        "const a = []; for (;;) { const b = new Array(1e5); b[99999] = 1; a.push(b); }",
        "const a = []; for (let i = 0;; i++) a[i * 7] = i",
        "const a = []; for (let i = 0;; i++) a[i * 12] = i",
        "const o = {}; for (let i = 0;; i++) o[i * 2000] = i",
        "const f = () => {}; for (let i = 0;; i++) f[i] = i",
        "const m = new Map(); for (let i = 0;; i++) m.set(i, i)",
        "const s = new Set(); for (let i = 0;; i++) s.add('k' + i)",
        "const o = {}; for (let i = 0;; i++) o['k' + i] = i",
        "const w = new WeakMap(), a = []; for (;;) { const k = {}; a.push(k); w.set(k, new Array(100).fill(0)); }",
        "let f = null; for (;;) { const g = f; f = () => g; }",
        "const a = []; function* g() { yield 1; } for (;;) { const i = g(); i.next(); a.push(i); }",
        "const a = []; for (;;) a.push(new Promise(() => {}).then(() => 1))",
        "for (;;) queueMicrotask(() => {})",
        "const f = () => {}; for (;;) queueMicrotask(f)",
        "const a = [], big = new Array(1e4).fill(0); for (;;) a.push((() => {}).bind(null, ...big))",
        "const a = []; for (let i = 0;; i++) a.push(new Function('return [' + '1,'.repeat(1e4) + i + ']'))",
        "const r = new FinalizationRegistry(() => {}), o = {}; for (;;) r.register(o, 1)",
        "const a = []; for (let i = 0;; i++) a.push({ ['k' + i]: 1, ['j' + i % 1000]: 2 })",
        "const a = []; for (;;) a.push(new Error('x'))",
        // Que nadie lo capture: si no, seguiría pidiendo.
        "const a = []; for (;;) try { for (;;) a.push([]); } catch {}",
        "const a = []; const f = () => { try { for (;;) a.push([]); } finally { f(); } }; f()",
    ] {
        assert_eq!(outcome(source), "parado", "{source}");
    }
}

#[test]
fn las_operaciones_que_piden_mucho_de_una_vez_tambien() {
    for source in [
        "let a = [1]; for (;;) a = [...a, ...a]",
        "let a = [1]; for (;;) a = a.concat(a, a, a)",
        "let o = {}; for (let i = 0; i < 1e4; i++) o['p' + i] = i; const all = []; for (;;) all.push({ ...o })",
        "const a = new Array(1e4).fill(1); new Array(1e4).fill(a).flat()",
        "new Array(2 ** 32 - 1).fill(0)",
        "const a = new Array(1e5).fill(0), r = []; for (;;) r.push(Object.entries(a))",
        "const s = 'ab,'.repeat(1e5), a = []; for (;;) a.push(s.split(','))",
        "const s = 'ab'.repeat(2e6); s.split('')",
        "JSON.parse('[' + '[],'.repeat(1e6) + '[]]')",
        "JSON.parse('[' + '0,'.repeat(4e6) + '0]')",
        "Array.from({ length: 1e9 }, (_, i) => i)",
        "const a = new Array(1e5).fill(0).map((_, i) => i), f = () => { a.toSorted(f); return 0; }; f()",
        "const p = new Proxy(() => {}, { apply: (t, u, args) => Reflect.apply(p, null, args) }); p(...new Array(1e4).fill(1))",
        // Cuerdas que no ocupan nada hasta que se leen, todas en fila: no hay ni un salto entre una y otra.
        &format!(
            "const s = 'x'.repeat(8e6), t = []; {} {} 'terminado'",
            (0..40).map(|i| format!("const r{i} = s + {i};")).collect::<String>(),
            (0..40).map(|i| format!("r{i}[5];")).collect::<String>(),
        ),
    ] {
        assert_eq!(outcome(source), "parado", "{}", &source[..source.len().min(100)]);
    }
}

#[test]
fn un_texto_o_un_programa_que_no_cabe_es_solo_un_error() {
    for source in [
        "'x'.repeat(2 ** 28).toUpperCase()",
        "'a'.repeat(1e6).replaceAll('a', 'b'.repeat(1e4))",
        "new Array(1e6).join('x'.repeat(1e4))",
        "new Array(2 ** 32 - 1).join('ab')",
        "String.raw({ raw: { length: 1e9 } }, 'abc')",
        "JSON.stringify(new Array(1000).fill('x'.repeat(1e6)))",
        "encodeURIComponent('ñ'.repeat(5e6))",
        "let s = 'x'.repeat(1e6); for (;;) s += s;",
    ] {
        assert_eq!(outcome(source), "RangeError: Invalid string length", "{source}");
    }
    for source in ["(0, eval)(';'.repeat(5e6))", "new Function('['.repeat(1e6))"] {
        assert_eq!(outcome(source), "RangeError: Source code is too large", "{source}");
    }
    let registers = (0..10_000).map(|i| format!("v{i}")).collect::<Vec<_>>().join(",");
    let deep = format!("const f = new Function('f', 'var {registers}; [1].map(() => f(f)); return v1'); f(f)");
    assert_eq!(outcome(&deep), "RangeError: Maximum call stack size exceeded");
}

#[test]
fn lo_que_no_se_guarda_no_cuenta() {
    for source in [
        "for (let i = 0; i < 2e4; i++) { const a = { big: new Array(1000).fill(i) }; a.self = a; } 'bien'",
        "for (let i = 0; i < 5e4; i++) { const o = { ['p' + i]: i }; o['q' + i] = 1; } 'bien'",
        "for (let i = 0; i < 2000; i++) { const s = 'x'.repeat(1e5) + i; s.charCodeAt(0); } 'bien'",
        "for (let i = 0; i < 300; i++) new Function('return [' + '1,'.repeat(5000) + i + ']')(); 'bien'",
        "let a = []; for (let i = 0; i < 1e6; i++) { a.push(i); if (a.length > 1000) a.shift(); } 'bien'",
        "const m = new Map(); for (let i = 0; i < 3e5; i++) { m.set(i, i); m.delete(i - 100); } 'bien'",
    ] {
        assert_eq!(outcome(source), "bien", "{source}");
    }
}

/// Los nombres de una enumeración de TypeScript van doblando: los huecos no pueden ocupar.
#[test]
fn los_huecos_no_ocupan() {
    let bits = "const all = []; for (let k = 0; k < 1000; k++) { const e = MAKE; for (let i = 0; i < 31; i++) e[e['N' + i] = 1 << i] = i; all.push(e); } 'bien'";
    for make in ["{}", "[]", "(function () { return arguments; })()", "() => {}"] {
        assert_eq!(outcome(&bits.replace("MAKE", make)), "bien", "{make}");
    }
    for source in [
        "const a = []; for (let i = 0; i < 2e4; i++) a[i * 1000] = i; 'bien'",
        "const o = {}; for (let i = 1; i < 2 ** 31; i *= 1.5) o[i | 0] = i; 'bien'",
        "const a = []; for (let i = 0; i < 1e6; i++) { a[5000] = i; a[i % 900] = i; a.length = 0; } 'bien'",
    ] {
        assert_eq!(outcome(source), "bien", "{source}");
    }
}

#[test]
fn despues_de_pararse_se_puede_seguir() {
    let mut ctx = Context::new();
    ctx.set_memory_limit(LIMIT);
    let before = ctx.memory_used();
    assert!(ctx.eval("globalThis.all = []; for (;;) all.push({})").is_err());
    assert!(ctx.was_stopped());
    assert_eq!(ctx.eval("all.length > 1000").unwrap().to_std_string(&mut ctx).unwrap(), "true");
    ctx.eval("all = null").unwrap();
    assert!(ctx.memory_used() < before + (1 << 20), "{} y {before}", ctx.memory_used());
    assert_eq!(ctx.eval("Array.from({ length: 1000 }, (_, i) => i).length").unwrap().as_number(), Some(1000.0));
    assert!(!ctx.was_stopped());
}

/// Dos módulos que se necesitan entre sí, y otro que se pide después.
struct Files;

impl Host for Files {
    fn resolve_module(&self, _: &mut Context, specifier: &str, _: Option<&str>) -> JsResult<String> {
        Ok(specifier.to_owned())
    }

    fn load_module(&self, ctx: &mut Context, request: ModuleRequest) {
        let source = match request.url() {
            "a" => "import { b } from 'b'; export let a = () => b; await null; export default await import('c');",
            "b" => "import { a } from 'a'; import * as all from 'b'; export let b = () => [a, all];",
            _ => "import * as a from 'a'; export { a }; export const { url } = import.meta;",
        };
        request.finish(ctx, Ok(source.to_owned()));
    }
}

#[test]
fn al_cerrar_un_contexto_no_queda_nada() {
    let mut first = Context::new();
    let mut base = first.memory_used();
    for turn in 0..4 {
        if turn == 1 {
            // Las cadenas de un solo carácter se guardan para siempre: las que salen aquí ya están todas.
            first.collect_garbage();
            base = first.memory_used();
        }
        let mut ctx = Context::with_host(Rc::new(Files));
        ctx.eval(
            "globalThis.o = { self: null, m: new Map(), f() { return super.x; } }; o.self = o; o.m.set(o, o);
             globalThis.p = new Promise(() => {}).then(() => o); class A { #a = this; } globalThis.a = new A();
             function* g() { yield g; } globalThis.i = g(); i.next(); eval('var local = () => local'); Symbol.for('x' + 'y');",
        )
        .unwrap();
        ctx.import_module("a");
        ctx.eval_module("raiz", "import * as a from 'a'; import('b').then(b => { globalThis.b = b; });");
        ctx.run_jobs();
    }
    first.collect_garbage();
    assert!(first.memory_used() <= base, "{} y {base}", first.memory_used());
}
