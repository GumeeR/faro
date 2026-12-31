//! Programas que anidan mucho o que encadenan mucho: ni desbordan la pila ni tardan más que en proporción a su tamaño.

use faro_js_syntax::ast::{ExprKind, StmtKind};
use faro_js_syntax::{ScriptOptions, parse_script};

/// Toda construcción que puede contenerse a sí misma: lo que se repite delante, lo que va en medio y lo que se repite
/// detrás.
const NESTED: &[(&str, &str, &str)] = &[
    ("(", "a", ")"),
    ("[", "", "]"),
    ("x={a:", "1", "}"),
    ("({a:", "1", "})"),
    ("({[", "a", "]:1})"),
    ("({a(){", "", "}})"),
    ("({get a(){", "", "}})"),
    ("{", "", "}"),
    ("function f(){", "", "}"),
    ("x=function(){", "", "}"),
    ("!function(){", "", "}()"),
    ("function f(a=function(){", "", "}){}"),
    ("class A{a=", "1", "}"),
    ("x=class{a=", "1", "}"),
    ("x=class{[", "a", "]=1}"),
    ("x=class{static{", "", "}}"),
    ("x=class{m(){", "", "}}"),
    ("x=class{constructor(){", "", "}}"),
    ("(class extends ", "a", "{})"),
    ("a=>", "1", ""),
    ("(a)=>", "1", ""),
    ("(a)=>{", "", "}"),
    ("({a})=>[", "", "]"),
    ("(a=", "1", ")=>1"),
    ("async(a=", "1", ")=>1"),
    ("async a=>", "1", ""),
    ("async(", "1", ")"),
    ("a=", "1", ""),
    ("a+=", "1", ""),
    ("a??=", "1", ""),
    ("a?", "1", ":1"),
    ("a?1:", "1", ""),
    ("!", "a", ""),
    ("- ", "a", ""),
    ("typeof ", "a", ""),
    ("void ", "a", ""),
    ("delete ", "a.b", ""),
    ("++a[", "1", "]"),
    ("new ", "a", ""),
    ("new a(", "1", ")"),
    ("f(", "1", ")"),
    ("f(...", "a", ")"),
    ("a[", "1", "]"),
    ("a?.[", "1", "]"),
    ("a**", "1", ""),
    ("1+(", "a", ")"),
    ("a+(a*(a||(", "a", ")))"),
    ("a??(b=>", "1", ")"),
    ("(a,", "a", ")"),
    ("`${", "a", "}`"),
    ("a`${", "a", "}`"),
    ("import(", "a", ")"),
    ("if(a)", ";", ""),
    ("if(a){", "", "}else{}"),
    ("while(a)", ";", ""),
    ("do ", ";", " while(a)"),
    ("for(;;)", ";", ""),
    ("for(a of b)", ";", ""),
    ("for(var a in b){", "", "}"),
    ("with(a)", ";", ""),
    ("switch(a){case 1:", "", "}"),
    ("try{", "", "}finally{}"),
    ("try{}catch(a){", "", "}"),
];

/// Patrones, que además necesitan algo delante y detrás.
const NESTED_PATTERNS: &[(&str, &str, &str)] = &[
    ("let [", "a", "]=1"),
    ("let {a:", "a", "}=1"),
    ("var [...", "a", "]=1"),
    ("[", "a", "]=1"),
    ("({a:", "a", "}=1)"),
    ("([", "a", "])=>1"),
    ("({a:", "a", "})=>1"),
    ("function f([", "a", "]){}"),
    ("for([", "a", "] of 1);"),
];

/// El hilo que analiza las páginas tiene 256 MB de pila.
fn in_page_thread(test: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(256 << 20).spawn(test).expect("se puede crear un hilo");
    if let Err(panic) = thread.join() {
        std::panic::resume_unwind(panic);
    }
}

fn nest(&(open, core, close): &(&str, &str, &str), levels: usize) -> String {
    [&open.repeat(levels), core, &close.repeat(levels)].concat()
}

/// De lo que rodea a un patrón solo se repiten sus propios signos.
fn nest_pattern((before, core, after): &(&str, &str, &str), levels: usize) -> String {
    let at = before.find(['[', '{']).unwrap_or(0);
    let end = after.find([']', '}']).map_or(0, |at| at + 1);
    let inner = nest(&(&before[at..], core, &after[..end]), levels);
    [&before[..at], &inner, &after[end..]].concat()
}

#[test]
fn caben_cinco_mil_niveles_de_cualquier_cosa() {
    in_page_thread(|| {
        let sources = NESTED.iter().map(|c| nest(c, 5000));
        for source in sources.chain(NESTED_PATTERNS.iter().map(|c| nest_pattern(c, 5000))) {
            if let Err(error) = parse_script(&source, &ScriptOptions::default()) {
                panic!("{}…: {error}", &source[..40]);
            }
        }
    });
}

#[test]
fn demasiados_niveles_son_un_error_y_no_un_desbordamiento() {
    in_page_thread(|| {
        // Con tantos niveles, un camino que no contara los suyos gastaría más de 256 MB.
        let sources = NESTED.iter().map(|c| nest(c, 400_000));
        for source in sources.chain(NESTED_PATTERNS.iter().map(|c| nest_pattern(c, 400_000))) {
            let error = parse_script(&source, &ScriptOptions::default()).expect_err("anida demasiado");
            assert!(error.is_range_error(), "{}…: {error}", &source[..40]);
            assert_eq!(error.message, "Maximum call stack size exceeded");
        }
    });
}

#[test]
fn las_cadenas_largas_no_gastan_pila() {
    const LINKS: usize = 90_000;
    // Lo que crece hacia la izquierda se lee en un bucle. Al liberar el árbol sí hay recursión, pero cabe en 256 MB.
    let chains =
        ["+a", "-a*b", "||a", "&&a", "??a", "==a", ".b", "[0]", "()", "?.b", "`c`", ",a", ";a", "\nif(a);else if(b);"];
    in_page_thread(move || {
        for link in chains {
            let source = format!("a{}", link.repeat(LINKS));
            if let Err(error) = parse_script(&source, &ScriptOptions::default()) {
                panic!("{link:?}: {error}");
            }
        }
        let source = format!("{};", "if(a);else ".repeat(LINKS));
        assert!(parse_script(&source, &ScriptOptions::default()).is_ok());
    });
}

#[test]
fn una_cadena_desmesurada_es_un_error() {
    in_page_thread(|| {
        for link in ["+a", ".b", "()"] {
            let source = format!("a{}", link.repeat(500_000));
            let error = parse_script(&source, &ScriptOptions::default()).expect_err("es demasiado larga");
            assert!(error.is_range_error(), "{error}");
        }
        // Repartida entre paréntesis sigue siendo igual de alta.
        let half = "+a".repeat(60_000);
        let error =
            parse_script(&format!("(a{half}){half}"), &ScriptOptions::default()).expect_err("es demasiado larga");
        assert!(error.is_range_error(), "{error}");
        // Pero una al lado de otra no.
        assert!(parse_script(&format!("[a{half},a{half}]"), &ScriptOptions::default()).is_ok());
    });
}

/// Las listas no tienen límite: no hacen el árbol más alto.
#[test]
fn las_listas_pueden_ser_enormes() {
    let count = 300_000;
    let program = parse_script(&format!("[{}]", "1,".repeat(count)), &ScriptOptions::default()).expect("es correcto");
    let StmtKind::Expr(value) = &program.body[0].kind else { panic!("{:?}", program.body[0].span) };
    let ExprKind::Array(items) = &value.kind else { panic!("{:?}", value.span) };
    assert_eq!(items.len(), count);
}

/// Entradas de un megabyte con las que una búsqueda en una lista, donde hace falta una tabla, daría miles de millones de
/// pasos. No se mide el tiempo, que depende del equipo: si el coste deja de ser lineal, esta prueba tarda minutos.
#[test]
fn nada_cuesta_mas_que_en_proporcion_al_tamano() {
    const LEVELS: usize = 12_000;
    let numbered = |before: &str, count: usize, after: &str| -> String {
        (0..count).map(|i| format!("{before}{i}{after}")).collect()
    };
    let nested = |open: &str, core: String, close: &str| [open.repeat(LEVELS), core, close.repeat(LEVELS)].concat();
    let sources = [
        nested("try{}catch(a){", "var a;".repeat(100_000), "}"),
        nested("function g(){", numbered("var v", 100_000, ";"), "}"),
        format!("{}{{{}}}", numbered("l", LEVELS, ":"), "break l0;".repeat(100_000)),
        format!("class A{{{}m(){{{}}}}}", numbered("#p", 50_000, ";"), numbered("this.#p", 50_000, ";")),
        format!("function f({}){{}}", numbered("a", 100_000, ",")),
        format!("let {};", numbered("a", 100_000, ",") + "b"),
        "async\n".repeat(150_000),
    ];
    in_page_thread(move || {
        for source in sources {
            if let Err(error) = parse_script(&source, &ScriptOptions::default()) {
                panic!("{}…: {error}", &source[..40]);
            }
        }
    });
}
