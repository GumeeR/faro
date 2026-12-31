//! Lo que promete la documentación y no se ve comparando con otros: la forma exacta del árbol donde no es ESTree, los datos
//! de cada función y la memoria compartida.

use std::rc::Rc;

use faro_js_syntax::ast::*;
use faro_js_syntax::{DynamicKind, ScriptOptions, SyntaxError, parse_function, parse_module, parse_script};

fn script(source: &str) -> Program {
    parse_script(source, &ScriptOptions::default()).unwrap_or_else(|error| panic!("{source:?}: {error}"))
}

fn error(source: &str) -> SyntaxError {
    parse_script(source, &ScriptOptions::default()).expect_err(source)
}

/// La expresión que forma un guion de una sola sentencia.
fn expression(source: &str) -> Expr {
    match script(source).body.pop().map(|statement| statement.kind) {
        Some(StmtKind::Expr(value)) => value,
        other => panic!("{source:?}: {other:?}"),
    }
}

fn function(source: &str) -> Rc<Function> {
    match expression(source).kind {
        ExprKind::Function(function) => function,
        other => panic!("{source:?}: {other:?}"),
    }
}

/// Las iniciales de los datos de una función: `t`his, `a`rguments, `s`uper, `n`ew.target, `e`val, eval `d`entro, `w`ith.
fn initials(facts: Facts) -> String {
    let flags = [
        (facts.uses_this, 't'),
        (facts.uses_arguments, 'a'),
        (facts.uses_super, 's'),
        (facts.uses_new_target, 'n'),
        (facts.has_direct_eval, 'e'),
        (facts.inner_direct_eval, 'd'),
        (facts.has_with, 'w'),
    ];
    flags.iter().filter(|(on, _)| *on).map(|(_, initial)| initial).collect()
}

#[test]
fn datos_de_una_funcion() {
    let cases = [
        ("function () {}", ""),
        ("function () { this }", "t"),
        ("function () { arguments; new.target }", "an"),
        ("function () { () => { () => this } }", "t"),
        ("function () { (a = this) => 1 }", "t"),
        ("function (a = arguments) {}", "a"),
        ("function (a = () => new.target) {}", "n"),
        ("function ({ [this.x]: a }) {}", "t"),
        ("function () { function f() { this; arguments; new.target } }", ""),
        ("function () { ({ m() { super.x } }) }", ""),
        ("function () { ({ [this]: 1, get a() { arguments } }) }", "t"),
        ("function () { class A { a = this; static { arguments_; this } } }", ""),
        ("function () { class A { [this.x] = 1 } }", "t"),
        ("function () { class A extends f(arguments) {} }", "a"),
        ("function () { class A { m(a = this) {} } }", ""),
        // Una propiedad o una etiqueta que se llame así no es la variable.
        ("function () { a.arguments; ({ arguments: 1 }); arguments: while (1) break arguments }", ""),
        ("function () { ({ arguments }) }", "a"),
        ("function () { var arguments }", "a"),
        ("function () { ({ arguments } = {}) }", "a"),
        ("function () { eval(a) }", "e"),
        ("function () { eval`a`; eval?.(a); a.eval(b); (0, eval)(a); new eval(a) }", ""),
        ("function () { (eval)(a) }", "e"),
        ("function (a = eval(b)) {}", "e"),
        ("function () { () => eval(a) }", "ed"),
        ("function () { function f() { eval(a) } }", "d"),
        ("function () { function f() { function g() { eval(a) } } }", "d"),
        ("function () { class A { a = eval(b) } }", "d"),
        ("function () { class A { static { eval(b) } } }", "d"),
        ("function () { class A { [eval(b)] } }", "e"),
        ("function () { with (a) b }", "w"),
        ("function () { () => { with (a) b } }", "w"),
        ("function () { function f() { with (a) b } }", ""),
        // Lo que hay entre los paréntesis de una llamada a `async` o de una lista no es de ninguna flecha.
        ("function () { async(this); (arguments, new.target) }", "tan"),
        ("function () { async (a = this) => 1 }", "t"),
    ];
    for (source, expected) in cases {
        assert_eq!(initials(function(&format!("({source})")).facts), expected, "{source}");
    }
    assert_eq!(initials(script("() => { this; arguments }").facts), "ta", "las flechas del guion también cuentan");
    assert_eq!(initials(script("function f() { this }").facts), "");
}

#[test]
fn super_cuenta_como_this() {
    let program = script("({ m() { () => super.x } })");
    let StmtKind::Expr(Expr { kind: ExprKind::Object(properties), .. }) = &program.body[0].kind else { panic!() };
    let Property::Method(_, method) = &properties[0] else { panic!() };
    assert_eq!(initials(method.facts), "ts");
    assert_eq!(initials(program.facts), "", "el método tiene los suyos");
}

fn ident(name: &str) -> ExprKind {
    ExprKind::Ident(name.into())
}

/// Quita las posiciones para comparar formas.
fn shape(value: &Expr) -> String {
    let text = format!("{:?}", value.kind);
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find(", span: Span {") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        rest = &rest[rest.find('}').map_or(rest.len(), |end| end + 1)..];
    }
    out + rest
}

#[test]
fn encadenado_opcional() {
    let at = |kind| Box::new(Expr { kind, span: Span::default() });
    let optional = |kind| at(ExprKind::Optional(at(kind)));
    let member = |object, name: &str| ExprKind::Member(object, name.into());
    let cases = [
        ("a?.b", ExprKind::Chain(at(member(optional(ident("a")), "b")))),
        ("a?.b.c", ExprKind::Chain(at(member(at(member(optional(ident("a")), "b")), "c")))),
        ("(a?.b).c", member(at(ExprKind::Chain(at(member(optional(ident("a")), "b")))), "c")),
        ("a.b?.()", ExprKind::Chain(at(ExprKind::Call(optional(member(at(ident("a")), "b")), vec![])))),
        // El paréntesis corta la cadena, pero `this` sigue siendo `a`: quien compile la llamada tiene que mirar dentro.
        ("(a?.b)()", ExprKind::Call(at(ExprKind::Chain(at(member(optional(ident("a")), "b")))), vec![])),
        ("a?.[b]", ExprKind::Chain(at(ExprKind::Index(optional(ident("a")), at(ident("b")))))),
        ("delete a?.b", ExprKind::Unary(UnaryOp::Delete, at(ExprKind::Chain(at(member(optional(ident("a")), "b")))))),
    ];
    for (source, expected) in cases {
        let expected = Expr { kind: expected, span: Span::default() };
        assert_eq!(shape(&expression(source)), shape(&expected), "{source}");
    }
}

/// `f() = 1` llama a la función y después falla, como en los navegadores.
#[test]
fn asignar_a_una_llamada_falla_al_ejecutarse() {
    let cases = [
        ("f() = 1", "Invalid left-hand side in assignment"),
        ("f() += 1", "Invalid left-hand side in assignment"),
        ("f()++", "Invalid left-hand side expression in postfix operation"),
        ("--f()", "Invalid left-hand side expression in prefix operation"),
        ("for (f() of []) ;", "Invalid left-hand side in for-loop"),
        ("for (f() in {}) ;", "Invalid left-hand side in for-loop"),
    ];
    for (source, message) in cases {
        let shape = format!("{:?}", script(source));
        let message = format!("String({:?})", message.encode_utf16().collect::<Vec<_>>());
        for part in ["Index(", "Throw(", "New(", "Ident(\"ReferenceError\")", &message] {
            assert!(shape.contains(part), "{source} debería contener {part}: {shape}");
        }
    }
}

#[test]
fn los_nombres_privados_van_sin_almohadilla() {
    let program = script("class A { #x; m() { this.#x; #x in this } }");
    let shape = format!("{program:?}");
    assert!(shape.contains("Private(\"x\")") && shape.contains("PrivateIn(\"x\""), "{shape}");
    assert!(!shape.contains('#'), "{shape}");
}

#[test]
fn los_nombres_repetidos_comparten_memoria() {
    let program = script("a; a; ({ a: a }).a; function f(a) { a: b.a }");
    let mut names = Vec::new();
    let mut visit = |value: &Expr| match &value.kind {
        ExprKind::Ident(name) => names.push(name.clone()),
        other => panic!("{other:?}"),
    };
    for statement in &program.body[..2] {
        if let StmtKind::Expr(value) = &statement.kind {
            visit(value);
        }
    }
    assert!(Rc::ptr_eq(&names[0], &names[1]));
    // Los dos de aquí más los ocho del programa, y ninguno en el analizador, que ya no existe.
    assert_eq!(Rc::strong_count(&names[0]), 10);
}

/// `toString()` devuelve el texto de una función: el de un método incluye su nombre, pero no `static`.
#[test]
fn texto_de_las_funciones() {
    let source = "class A { static async *m(a) { } get x() { return 1 } y = () => 2; static { 3 } constructor() {} }";
    let program = script(source);
    let StmtKind::Class(class) = &program.body[0].kind else { panic!() };
    let text = |function: &Function| &source[function.span.start as usize..function.span.end as usize];
    let texts: Vec<&str> = class
        .members
        .iter()
        .map(|member| match &member.kind {
            ClassMemberKind::Method(_, f) | ClassMemberKind::Getter(_, f) | ClassMemberKind::StaticBlock(f) => text(f),
            ClassMemberKind::Field(_, Some(f)) => text(f),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(texts, ["async *m(a) { }", "get x() { return 1 }", "() => 2", "static { 3 }"]);
    assert_eq!(class.constructor.as_deref().map(text), Some("constructor() {}"));
    assert_eq!(&source[class.span.start as usize..class.span.end as usize], source);
}

#[test]
fn new_function() {
    let built = parse_function(DynamicKind::Async, "anonymous", "a, b = 1 // c", "return a").expect("es correcta");
    assert_eq!(built.source, "async function anonymous(a, b = 1 // c\n) {\nreturn a\n}");
    let StmtKind::Expr(Expr { kind: ExprKind::Function(function), .. }) = &built.program.body[0].kind else { panic!() };
    assert_eq!(function.name.as_deref(), Some("anonymous"));
    assert!(function.is_async && !function.is_generator && !function.strict);
    assert_eq!((function.params.len(), function.length()), (2, 1));
    assert_eq!(function.span, Span { start: 0, end: built.source.len() as u32 });

    let strict = parse_function(DynamicKind::Normal, "onclick", "event", "'use strict'").expect("es correcta");
    assert!(!strict.program.strict && strict.source.starts_with("function onclick(event\n"));

    // Los dos textos tienen que valer cada uno por su lado.
    let failure = parse_function(DynamicKind::Normal, "anonymous", "/*", "*/){").expect_err("se sale de su sitio");
    assert_eq!(failure.message, "Unexpected end of arg string");
}

#[test]
fn mensajes_y_posiciones() {
    let cases = [
        ("a b", "Unexpected identifier 'b'", (1, 3)),
        ("{", "Unexpected end of input", (1, 2)),
        ("a = }", "Unexpected token '}'", (1, 5)),
        ("a\n  = @", "Invalid or unexpected token", (2, 5)),
        ("f(a\n b)", "missing ) after argument list", (1, 3)),
        ("let a;\r\nlet a", "Identifier 'a' has already been declared", (2, 5)),
        // La columna cuenta unidades UTF-16: el emoji ocupa dos.
        ("'😀' b", "Unexpected identifier 'b'", (1, 6)),
        ("await a", "await is only valid in async functions and the top level bodies of modules", (1, 1)),
        ("import 'a'", "Cannot use import statement outside a module", (1, 1)),
    ];
    for (source, message, place) in cases {
        let error = error(source);
        assert_eq!((error.message.as_str(), (error.line, error.column)), (message, place), "{source:?}");
        assert!(!error.is_range_error());
    }
    assert_eq!(error("a b").to_string(), "Unexpected identifier 'b' (1:3)");
}

#[test]
fn modulos() {
    let program =
        parse_module("import a, { b as c, 'd e' as f } from 'm' with { type: 'json' }; export { c as 'x y' }; await a")
            .expect("es correcto");
    assert!(program.is_module && program.strict && program.has_top_level_await);
    let StmtKind::Import(import) = &program.body[0].kind else { panic!() };
    let text = |text: &Text| String::from_utf16_lossy(text);
    assert_eq!(text(&import.source), "m");
    assert_eq!(
        import.attributes.iter().map(|(k, v)| (text(k), text(v))).collect::<Vec<_>>(),
        [("type".into(), "json".into())]
    );
    let imported: Vec<String> = import
        .items
        .iter()
        .map(|item| match &item.imported {
            ImportName::Default => format!("default {}", item.local),
            ImportName::Namespace => format!("* {}", item.local),
            ImportName::Named(name) => format!("{} {}", text(name), item.local),
        })
        .collect();
    assert_eq!(imported, ["default a", "b c", "d e f"]);
    let StmtKind::Export(export) = &program.body[1].kind else { panic!() };
    let Export::Names(names) = &**export else { panic!() };
    assert_eq!((&*names[0].0, text(&names[0].1)), ("c", "x y".into()));
    assert!(!parse_module("async () => await 1").expect("es correcto").has_top_level_await);
}
