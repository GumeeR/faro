//! Preguntas sobre el árbol que se hacen tanto el análisis previo como el compilador: qué nombres declara un trozo de programa y cómo se
//! llaman las variables ocultas de las clases.

use faro_js_syntax::ast::*;

/// Recorre los `let`, `const` y `class` de una lista de sentencias. El segundo dato dice si es `const`.
pub(super) fn lexical_names(body: &[Stmt], visit: &mut impl FnMut(&Name, bool)) {
    for stmt in body {
        match &stmt.kind {
            StmtKind::Var(decl) if decl.kind != VarKind::Var => {
                for (pattern, _) in &decl.items {
                    pattern_names(pattern, &mut |name| visit(name, decl.kind == VarKind::Const));
                }
            }
            StmtKind::Class(class) => class.name.iter().for_each(|name| visit(name, false)),
            _ => {}
        }
    }
}

/// Recorre los nombres que declara un patrón.
pub(super) fn pattern_names(pattern: &Pattern, visit: &mut impl FnMut(&Name)) {
    match &pattern.kind {
        PatternKind::Ident(name) => visit(name),
        PatternKind::Expr(_) => {}
        PatternKind::Object(props, rest) => {
            props.iter().for_each(|p| pattern_names(&p.item.target, visit));
            rest.iter().for_each(|p| pattern_names(p, visit));
        }
        PatternKind::Array(items, rest) => {
            items.iter().flatten().for_each(|p| pattern_names(&p.target, visit));
            rest.iter().for_each(|p| pattern_names(p, visit));
        }
    }
}

/// Verdadero si los parámetros de una función contienen expresiones. Entonces las variables del cuerpo tienen un ámbito
/// aparte: una función creada en un parámetro no debe verlas.
pub(super) fn params_have_expressions(function: &Function) -> bool {
    fn in_pattern(pattern: &Pattern) -> bool {
        match &pattern.kind {
            PatternKind::Ident(_) => false,
            PatternKind::Expr(_) => true,
            PatternKind::Object(props, rest) => {
                props.iter().any(|p| matches!(p.key, PropertyName::Computed(_)) || in_item(&p.item))
                    || rest.as_deref().is_some_and(in_pattern)
            }
            PatternKind::Array(items, rest) => {
                items.iter().flatten().any(in_item) || rest.as_deref().is_some_and(in_pattern)
            }
        }
    }
    fn in_item(item: &PatternItem) -> bool {
        item.default.is_some() || in_pattern(&item.target)
    }
    function.params.iter().any(in_item) || function.rest.as_ref().is_some_and(in_pattern)
}

/// Una llamada directa a `eval`.
pub(super) fn is_direct_eval(callee: &Expr) -> bool {
    matches!(&callee.kind, ExprKind::Ident(name) if &**name == "eval")
}

/// Variable que guarda un nombre privado: el mismo con la almohadilla, que ningún identificador puede tener.
pub(super) fn private_name(name: &str) -> Name {
    Name::from(format!("#{name}"))
}

/// Variable oculta con la clave calculada del campo que ocupa ese puesto en su clase.
pub(super) fn field_key(index: usize) -> Name {
    Name::from(format!("%key{index}"))
}

/// Variable oculta con la función de un método privado.
pub(super) fn private_method(index: usize) -> Name {
    Name::from(format!("%method{index}"))
}
