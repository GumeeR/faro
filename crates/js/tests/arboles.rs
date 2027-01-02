//! Cuando se sueltan los árboles de un programa, sus hojas de memoria quedan vacías: nada de lo que se queda se ha reservado en ellas.

use std::rc::Rc;

use faro_js::{Context, HandlerSource, Host, JsResult, ModuleRequest, Value};

/// La misma memoria que usa el navegador.
#[global_allocator]
static MEMORY: faro_window::Memory = faro_window::Memory;

/// Hojas que pueden quedar sin nada dentro: la que se está usando de cada tamaño.
const IN_USE: usize = 32;

struct Alone;
impl Host for Alone {
    fn resolve_module(&self, _: &mut Context, specifier: &str, _: Option<&str>) -> JsResult<String> {
        Ok(specifier.to_owned())
    }

    fn load_module(&self, ctx: &mut Context, request: ModuleRequest) {
        let source =
            format!("export const nombreDeFuera = {:?}; export default class {{ campo = () => 1 }}", request.url());
        request.finish(ctx, Ok(source));
    }
}

/// Un programa largo con todo lo que puede quedarse con algo de su árbol. Cada función tiene sus nombres, así que ninguno se aprovecha de otra.
fn program(tag: &str) -> String {
    let piece = |i: usize| {
        format!(
            "
            function llamada{i}(parametro{i}, {{ desarmado{i} = 1, ...resto{i} }} = {{}}) {{
                let capturada{i} = parametro{i}, vista{i} = `texto ${{capturada{i}}} ${{desarmado{i}}}`;
                try {{ throw new Error('fallo {i}'); }} catch (error{i}) {{ vista{i} += error{i}.message; }}
                etiqueta{i}: for (const vuelta{i} of [1, 2]) {{ if (vuelta{i} > 1) break etiqueta{i}; }}
                return () => capturada{i} + vista{i} + resto{i} + /expresion{i}[a-z]+/gi.source;
            }}
            guardado.push(llamada{i}({i}), function suNombre{i}() {{ return suNombre{i}; }});
            function sinLlamar{i}(otro{i}) {{ const dentro{i} = () => otro{i} * {i}; return [dentro{i}, sinLlamar{i}]; }}
            class Clase{i} {{
                campo{i} = {{ valor{i}: {i}, flecha{i}: (x) => x + {i} }};
                #privado{i} = [function dePrivado{i}() {{ return {i}; }}];
                ['calculado' + {i}] = {i};
                static estatico{i} = () => Clase{i};
                static {{ this.bloque{i} = function () {{ return {i}; }}; }}
                get leido{i}() {{ return this.#privado{i}; }}
                #metodo{i}(a) {{ return a; }}
            }}
            class Derivada{i} extends Clase{i} {{ campoNuevo{i} = super.leido{i}; }}
            if ({i} % 2) guardado.push(new Derivada{i}(), Clase{i});
            guardado.push(new Function('a{i}', 'return () => a{i} + {i}')({i}), eval('(b) => b + guardado.length'));
            "
        )
    };
    format!("var guardado = []; var {tag} = 1; {}", (0..400).map(piece).collect::<String>())
}

/// Ejecuta `work` en una pestaña, suelta los árboles y dice cuántas hojas había con ellos y cuántas quedan.
fn sheets(work: impl FnOnce(&mut Context) + Send + 'static) -> (usize, usize) {
    faro_base::lifespan::connect(faro_window::mark_short_lived);
    let body = || {
        let mut ctx = Context::with_host(Rc::new(Alone));
        work(&mut ctx);
        ctx.run_jobs();
        let during = faro_window::short_lived_sheets();
        // La segunda vez, los árboles ya estaban en la anterior.
        ctx.collect_garbage();
        ctx.collect_garbage();
        (during, faro_window::short_lived_sheets())
    };
    let thread = std::thread::Builder::new().stack_size(64 << 20).spawn(|| faro_window::with_own_memory(body));
    thread.expect("hay memoria").join().expect("no falla")
}

#[track_caller]
fn check((during, after): (usize, usize)) {
    if cfg!(target_os = "macos") {
        assert!(during > 2 * IN_USE, "con los árboles solo había {during}");
    }
    assert!(after <= IN_USE, "quedan {after} de {during}");
}

fn run(ctx: &mut Context, source: &str) {
    if let Err(error) = ctx.eval(source) {
        panic!("{}", ctx.describe(&error));
    }
}

#[test]
fn de_un_guion_no_queda_nada() {
    check(sheets(|ctx| run(ctx, &program("guion"))));
}

#[test]
fn de_un_modulo_tampoco() {
    check(sheets(|ctx| {
        let imports = "import Otra, { nombreDeFuera as importado } from './otro.js'; import * as todo from './mas.js';";
        let end = "export { guardado as loGuardado }; globalThis.acabado = [Otra, importado, todo, guardado];";
        ctx.eval_module("https://ejemplo.org/a.js", &format!("{imports} {} {end}", program("modulo")));
        ctx.run_jobs();
        assert_eq!(ctx.eval("acabado[3].length").ok().and_then(|length| length.as_number()), Some(2000.0));
    }));
}

#[test]
fn ni_de_lo_que_se_analiza_dos_veces() {
    check(sheets(|ctx| {
        run(ctx, &program("primero"));
        ctx.collect_garbage();
        ctx.collect_garbage();
        // Ahora se llama a lo que ya no tenía árbol: sale del texto otra vez.
        let calls: String = (0..400).map(|i| format!("guardado.push(sinLlamar{i}({i}), new Derivada{i}());")).collect();
        run(ctx, &calls);
        run(ctx, &format!("{{ {} }}", program("segundo")));
    }));
}

#[test]
fn ni_de_los_atributos_ni_de_lo_que_no_se_puede_leer() {
    check(sheets(|ctx| {
        run(ctx, &program("algo"));
        run(ctx, "globalThis.fallos = []");
        for i in 0..300 {
            let (params, body) = (format!("suceso{i}"), format!("const local{i} = suceso{i}; return () => local{i}"));
            let source = HandlerSource { name: "onclick", params: &params, body: &body, file: "a.html", line: 3 };
            let handler = ctx.compile_handler(&source, &[]).expect("vale");
            let list = ctx.eval("guardado").expect("existe");
            let list = list.as_object().expect("es una lista").clone();
            list.set(ctx, &*format!("atributo{i}"), Value::from(handler)).expect("cabe");
            run(ctx, &format!("try {{ eval('let roto{i} = ; /(/') }} catch (e) {{ fallos.push(e) }}"));
            run(ctx, &format!("try {{ new Function('a', '/(roto{i}/') }} catch (e) {{ fallos.push(e) }}"));
        }
    }));
}
