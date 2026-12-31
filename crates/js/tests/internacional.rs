//! `Intl` con lo que nadie haría de buena fe: textos y listas enormes, etiquetas sin sentido y objetos que cambian mientras se leen.
//!
//! Lo que tiene que contestar está en `casos/idiomas`, sacado de Node. Aquí solo importa que acabe pronto y sin gastar de más.

use faro_js::Context;

/// Memoria que se deja a cada programa.
const LIMIT: usize = 16 << 20;

/// Cómo acaba un programa: «parado» si ha pedido demasiado, y si no, lo que devuelve o el error que lanza.
fn outcome(source: &str) -> String {
    let mut ctx = Context::new();
    ctx.set_memory_limit(LIMIT);
    let text = match ctx.eval(source) {
        Ok(value) => value.to_std_string(&mut ctx).unwrap(),
        Err(_) if ctx.was_stopped() => "parado".to_owned(),
        Err(error) => ctx.describe(&error),
    };
    assert!(ctx.memory_used() < LIMIT * 5 / 2, "{} MB: {source}", ctx.memory_used() >> 20);
    text
}

#[test]
fn acumular_objetos_de_intl_se_nota_en_la_memoria() {
    for source in [
        "const a = []; for (;;) a.push(new Intl.NumberFormat('es'))",
        "const a = []; for (;;) a.push(new Intl.DateTimeFormat('es'))",
        "const a = []; for (;;) a.push(new Intl.Collator('es').compare)",
        "const a = [], l = new Intl.Locale('es'); for (;;) a.push(l.maximize())",
        "const a = [], s = new Intl.Segmenter('es'), t = 'a'.repeat(1e4); for (;;) a.push(s.segment(t))",
        "const a = [], s = new Intl.Segmenter('es').segment('hola'); for (;;) a.push(...s)",
        "const a = [], s = new Intl.Segmenter('es').segment('a'.repeat(1e5)); for (;;) { a.push([...s]) }",
        "new Intl.ListFormat('es').format((function* () { for (;;) yield 'a'; })())",
        "new Intl.ListFormat('es').formatToParts(new Array(2e5).fill('a'))",
        "Intl.getCanonicalLocales(new Proxy({}, { has: () => true, get: (_, k) => k === 'length' ? 2 ** 53 : 'es-x-a' + k }))",
    ] {
        assert_eq!(outcome(source), "parado", "{source}");
    }
}

#[test]
fn lo_enorme_da_un_error_o_se_escribe() {
    for (source, expected) in [
        ("new Intl.NumberFormat('es').format(1n << 300000n).length", "120411"),
        ("try { new Intl.NumberFormat('es').formatToParts(1n << 1000000n).length } catch (e) { e.name }", "RangeError"),
        (
            "try { new Intl.NumberFormat('es').formatRangeToParts(1, 1n << 1000000n).length } catch (e) { e.name }",
            "RangeError",
        ),
        (
            "try { new Intl.ListFormat('es').format(new Array(100).fill('a'.repeat(2 ** 28))) } catch (e) { e.name }",
            "RangeError",
        ),
        ("try { new Intl.Segmenter('es').segment('a'.repeat(2 ** 28)) } catch (e) { e.name }", "RangeError"),
        ("try { new Intl.NumberFormat('es').format('1e999999999') } catch (e) { e.name }", "∞"),
        ("new Intl.NumberFormat('es').format('0.' + '0'.repeat(1e6) + '1')", "0"),
        ("try { new Intl.Locale('es-x' + '-a'.repeat(1e6)).toString().length } catch (e) { e.name }", "2000004"),
        ("try { new Intl.Locale('es-' + 'abcde-'.repeat(1e5)) } catch (e) { e.name }", "RangeError"),
        (
            "try { new Intl.DurationFormat('es').format('P' + '9'.repeat(1e6) + 'D') } catch (e) { e.name }",
            "RangeError",
        ),
        ("try { new Intl.NumberFormat('x'.repeat(1e6)) } catch (e) { e.name }", "RangeError"),
        ("Intl.getCanonicalLocales(new Array(1e5).fill('es')).length", "1"),
        ("Intl.getCanonicalLocales(Array.from({ length: 2e4 }, (_, i) => 'es-x-a' + i)).length", "20000"),
    ] {
        assert_eq!(outcome(source), expected, "{source}");
    }
}

/// Textos pensados para que una regla que mire hacia delante o hacia atrás lo haga desde cada letra.
#[test]
fn partir_un_texto_tarda_lo_que_mide() {
    for piece in [
        "a",
        "\\u0301",
        ". ",
        ".",
        " ",
        "a.",
        "1 ",
        ".)",
        "🇪🇸",
        "👩‍",
        "a\\'",
        "\\r\\n",
        "\\ud800",
        "$",
        ". 1",
        "? \\u00ad",
    ] {
        for granularity in ["grapheme", "word", "sentence"] {
            let source = format!(
                "const t = '{piece}'.repeat(3e4), s = new Intl.Segmenter('es', {{ granularity: '{granularity}' }}).segment(t);
                 let end = 0, count = 0;
                 for (const x of s) {{ if (x.index !== end) throw new Error('hueco'); end += x.segment.length; count++; }}
                 for (let i = t.length - 1; i > 0; i -= 997) {{
                     const x = s.containing(i);
                     if (x.index > i || x.index + x.segment.length <= i) throw new Error('fuera');
                     if (count === 1) break;
                 }}
                 end === t.length"
            );
            assert_eq!(outcome(&source), "true", "{granularity} {piece}");
        }
    }
}

#[test]
fn los_objetos_que_cambian_mientras_se_leen_no_rompen_nada() {
    for (source, expected) in [
        // Un prototipo que nunca se acaba.
        (
            "let n = 0; const p = new Proxy({}, { getPrototypeOf: () => { if (++n > 1000) throw 'basta'; return p; } });
             try { Intl.NumberFormat.call(p, 'es') } catch (e) { e }",
            "basta",
        ),
        ("const l = ['es']; Object.defineProperty(l, 0, { get() { l.length = 0; return 'fr'; } }); Intl.getCanonicalLocales(l)", "fr"),
        (
            "const f = new Intl.NumberFormat('es'); f.format({ valueOf() { return Number(f.format(3)); } })",
            "3",
        ),
        (
            "const c = new Intl.Collator('es'); c.compare({ toString: () => c.compare('a', 'b') + '' }, '-1')",
            "0",
        ),
        (
            "const v = Object.create(Intl.NumberFormat.prototype); Intl.NumberFormat.call(v, 'es');
             const w = Object.create(v); w.format(1.5)",
            "1,5",
        ),
        (
            "const s = Object.getOwnPropertySymbols(Intl.NumberFormat.call(Object.create(Intl.NumberFormat.prototype)))[0];
             const v = Object.create(Intl.NumberFormat.prototype, { [s]: { get() { return v; } } });
             try { v.format } catch (e) { e.name }",
            "TypeError",
        ),
        (
            "const u = new Proxy({}, { get: (_, k) => ({ valueOf: () => { throw k; } }) });
             try { new Intl.DurationFormat('es').format(u) } catch (e) { e }",
            "days",
        ),
        ("function f() { return new Intl.ListFormat('es').format({ [Symbol.iterator]: f }); } try { f() } catch (e) { e.name }", "RangeError"),
    ] {
        assert_eq!(outcome(source), expected, "{source}");
    }
}

/// Cualquier valor en cualquier sitio: puede dar un error, pero de los del lenguaje.
#[test]
fn cualquier_argumento_se_acepta_o_se_rechaza() {
    let source = "
        const values = [undefined, null, true, -0, NaN, 1e300, -1e300, 5n, '', 'es', 'day', 'x'.repeat(50), '\\ud800', Symbol.iterator, {}, [], ['es', 5], () => 1,
            new Date(NaN), /x/, new Proxy({}, {}), Intl, new Intl.Locale('fr-u-nu-arab-kn'), { type: 'region' }, { style: 'digital' }, { length: 3 }, new Uint8Array(3)];
        const errors = new Set();
        let calls = 0;
        const attempt = (f) => { calls++; try { return f(); } catch (e) { errors.add(e.constructor.name); } };
        for (const name of Object.getOwnPropertyNames(Intl)) {
            for (const a of values) for (const b of values) {
                const made = attempt(() => new Intl[name](a, b));
                if (!made || typeof made !== 'object' || calls % 7) continue;
                for (const key of Reflect.ownKeys(Object.getPrototypeOf(made))) {
                    const member = attempt(() => made[key]);
                    if (typeof member === 'function' && key !== 'constructor')
                        for (const c of values) attempt(() => member.call(made, c, b));
                }
            }
        }
        [...errors].sort().join() + ' ' + (calls > 10000)";
    assert_eq!(outcome(source), "RangeError,TypeError true");
}
