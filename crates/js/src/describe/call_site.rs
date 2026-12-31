//! El texto de una expresión en un mensaje: `a.b(...).c is not a function`.
//!
//! El compilador guarda qué trozo del programa corresponde a cada instrucción que puede fallar. Aquí se vuelve a analizar ese
//! trozo y se escribe como lo hace V8, que calla lo que no ayuda: los argumentos, el cuerpo de las funciones…

use crate::vm::arith::power;
use faro_js_syntax::ast::{
    BinaryOp, ClassMember, ClassMemberKind, Element, Expr, ExprKind, Function, FunctionBody, LogicalOp, Pattern,
    PatternKind, PropertyName, StmtKind, Text, UnaryOp,
};
use faro_js_syntax::{DynamicKind, ScriptOptions, parse_function, parse_script};

use crate::number;

/// Anidamiento a partir del cual ya no se entra en los detalles.
const MAX_DEPTH: usize = 200;

/// Lo que ha fallado, tal como está en el programa.
pub(super) enum CallSite {
    /// Algo que no está escrito pero que V8 llama de alguna manera.
    Unnamed(String),
    Expression(Box<Expr>),
}

/// Para qué hacía falta una expresión que no vale.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Wanted {
    Iterable,
    AsyncIterable,
}

impl CallSite {
    /// La expresión que hay en un trozo del programa. `None` si está vacío o no se puede analizar.
    pub(super) fn new(source: &str) -> Option<CallSite> {
        if source.is_empty() {
            return None;
        }
        let mut program = parse(source)?;
        let StmtKind::Expr(expr) = program.pop()?.kind else { return None };
        // Si lo que falla es un eslabón de `a?.b.c()`, la cadena es la que se cuenta. Si es parte de otra expresión, se calla.
        Some(CallSite::Expression(match expr.kind {
            ExprKind::Chain(inner) => inner,
            _ => Box::new(expr),
        }))
    }

    pub(super) fn text(&self) -> String {
        self.written(true)
    }

    /// Si es una llamada, la función.
    pub(super) fn callee(&self) -> Option<&Expr> {
        match self {
            CallSite::Expression(expr) => match &expr.kind {
                ExprKind::Call(callee, _) | ExprKind::New(callee, _) | ExprKind::TaggedTemplate(callee, _) => {
                    Some(callee)
                }
                _ => None,
            },
            CallSite::Unnamed(_) => None,
        }
    }

    fn written(&self, marks_calls: bool) -> String {
        match self {
            CallSite::Unnamed(text) => text.clone(),
            CallSite::Expression(expr) => show(expr, marks_calls),
        }
    }

    /// Que la expresión no vale para lo que hacía falta. Si es una llamada, no se sabe quién tiene la culpa.
    pub(super) fn is_not(&self, wanted: Wanted) -> String {
        const DOUBT: &str = "is not a function or its return value";
        match (wanted, self.callee()) {
            // Los argumentos solo se insinúan, con `(...)`, y al recorrer ni eso.
            (Wanted::Iterable, Some(callee)) => format!("{} {DOUBT} is not iterable", show(callee, false)),
            (Wanted::Iterable, None) => format!("{} is not iterable", self.written(false)),
            (Wanted::AsyncIterable, Some(_)) => format!("{} {DOUBT} is not async iterable", self.text()),
            (Wanted::AsyncIterable, None) => format!("{} is not async iterable", self.text()),
        }
    }
}

fn parse(source: &str) -> Option<Vec<faro_js_syntax::ast::Stmt>> {
    let options = ScriptOptions {
        allow_new_target: true,
        allow_super_property: true,
        allow_super_call: true,
        private_names: private_names(source),
        ..ScriptOptions::default()
    };
    if let Ok(program) = parse_script(&format!("({source}\n)"), &options) {
        return Some(program.body);
    }
    // Puede estar dentro de una función asíncrona o de un generador, donde `await` y `yield` son otra cosa.
    let function = parse_function(DynamicKind::AsyncGenerator, "f", "", &format!("({source}\n)")).ok()?;
    let StmtKind::Expr(Expr { kind: ExprKind::Function(function), .. }) = &function.program.body.first()?.kind else {
        return None;
    };
    match &function.body {
        faro_js_syntax::ast::FunctionBody::Block(body) => Some(body.clone()),
        faro_js_syntax::ast::FunctionBody::Expr(_) => None,
    }
}

/// Los nombres privados que aparecen: fuera de su clase, el analizador no los conoce.
fn private_names(source: &str) -> Vec<faro_js_syntax::ast::Name> {
    let mut names: Vec<faro_js_syntax::ast::Name> = Vec::new();
    for piece in source.split('#').skip(1) {
        let end = piece.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).unwrap_or(piece.len());
        if end > 0 && names.iter().all(|name| **name != piece[..end]) {
            names.push(piece[..end].into());
        }
    }
    names
}

fn show(expr: &Expr, marks_calls: bool) -> String {
    let mut printer = Printer { out: String::new(), depth: 0, marks_calls };
    printer.show(expr);
    printer.out
}

/// Un valor del que no se dice nada más.
pub(super) const UNKNOWN: &str = "(intermediate value)";

struct Printer {
    out: String,
    depth: usize,
    /// Verdadero si las llamadas llevan un `(...)`.
    marks_calls: bool,
}

impl Printer {
    /// Escribe una expresión o, si no hay nada que decir de ella, que es un valor intermedio.
    fn show(&mut self, expr: &Expr) {
        let before = self.out.len();
        if self.depth < MAX_DEPTH {
            self.depth += 1;
            self.visit(expr);
            self.depth -= 1;
        }
        if self.out.len() == before {
            self.push(UNKNOWN);
        }
    }

    fn push(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn quoted(&mut self, text: &[u16]) {
        self.push("\"");
        self.push(&String::from_utf16_lossy(text));
        self.push("\"");
    }

    fn constant(&mut self, value: &Constant) {
        match value {
            Constant::Null => self.push("null"),
            Constant::Bool(value) => self.push(if *value { "true" } else { "false" }),
            Constant::Number(n) => self.push(&number::to_text(*n)),
            Constant::Text(text) => self.quoted(text),
        }
    }

    fn visit(&mut self, expr: &Expr) {
        if let Some(value) = Constant::of(expr, 0) {
            return self.constant(&value);
        }
        match &expr.kind {
            ExprKind::Regex(pattern, flags) => {
                let pattern = String::from_utf16_lossy(pattern);
                self.push(&format!("/{pattern}/{flags}"));
            }
            ExprKind::Template(template) => template.exprs.iter().for_each(|expr| self.show(expr)),
            // Es casi seguro que está en un generador: fuera de él, `yield` se analiza como un nombre.
            ExprKind::Ident(name) if &**name == "yield" => {}
            ExprKind::Ident(name) => self.push(name),
            ExprKind::This => self.push("this"),
            ExprKind::Array(items) => self.array(items),
            ExprKind::Object(properties) => {
                self.push("{");
                properties.iter().for_each(|_| self.push(UNKNOWN));
                self.push("}");
            }
            ExprKind::Unary(op, operand) => {
                self.push(match op {
                    UnaryOp::Neg => "(-",
                    UnaryOp::Plus => "(+",
                    UnaryOp::Not => "(!",
                    UnaryOp::BitNot => "(~",
                    UnaryOp::Typeof => "(typeof ",
                    UnaryOp::Void => "(void ",
                    UnaryOp::Delete => "(delete ",
                });
                self.show(operand);
                self.push(")");
            }
            ExprKind::Update { increment, prefix, target } => {
                let op = if *increment { "++" } else { "--" };
                self.push("(");
                if *prefix {
                    self.push(op);
                }
                self.show(target);
                if !*prefix {
                    self.push(op);
                }
                self.push(")");
            }
            // Para V8, `a != b` es `!(a == b)`.
            ExprKind::Binary(op @ (BinaryOp::Ne | BinaryOp::StrictNe), left, right) => {
                self.push("(!(");
                self.operands(if *op == BinaryOp::Ne { BinaryOp::Eq } else { BinaryOp::StrictEq }, left, right);
                self.push("))");
            }
            ExprKind::Binary(op, left, right) => {
                self.push("(");
                self.operands(*op, left, right);
                self.push(")");
            }
            ExprKind::Logical(op, left, right) => {
                let mut chain = vec![&**right];
                let mut first = &**left;
                while let ExprKind::Logical(inner, left, right) = &first.kind
                    && inner == op
                {
                    chain.push(right);
                    first = left;
                }
                self.push("(");
                self.show(first);
                for operand in chain.into_iter().rev() {
                    self.push(match op {
                        LogicalOp::And => " && ",
                        LogicalOp::Or => " || ",
                        LogicalOp::Nullish => " ?? ",
                    });
                    self.show(operand);
                }
                self.push(")");
            }
            ExprKind::PrivateIn(name, object) => {
                self.push(&format!("(#{name} in "));
                self.show(object);
                self.push(")");
            }
            ExprKind::Assign(pattern, _) => self.pattern(pattern),
            ExprKind::AssignOp(_, target, _) | ExprKind::AssignLogical(_, target, _) => self.show(target),
            ExprKind::Conditional(..) => (0..3).for_each(|_| self.push(UNKNOWN)),
            ExprKind::Function(function) => (0..count_statements(function)).for_each(|_| self.push(UNKNOWN)),
            ExprKind::Class(class) => {
                let is_public_field = |kind: &ClassMemberKind| matches!(kind, ClassMemberKind::Field(name, _) if !matches!(name, PropertyName::Private(_)));
                let is_counted = |member: &&ClassMember| {
                    !is_public_field(&member.kind) && !matches!(member.kind, ClassMemberKind::StaticBlock(_))
                };
                let count = class.members.iter().filter(is_counted).count() + usize::from(class.superclass.is_some());
                (0..count).for_each(|_| self.push(UNKNOWN));
            }
            ExprKind::Call(callee, _) | ExprKind::TaggedTemplate(callee, _) => {
                self.show(callee);
                self.push(if self.marks_calls { "(...)" } else { "" });
            }
            ExprKind::Member(object, name) => {
                self.object(object, "?.", ".");
                self.push(name);
            }
            ExprKind::PrivateMember(object, name) => {
                self.object(object, "?.[", "[");
                self.push(&format!("#{name}]"));
            }
            ExprKind::Index(object, key) => match (&key.kind, template_text(key)) {
                (ExprKind::String(text), _) | (_, Some(text)) => {
                    self.object(object, "?.", ".");
                    self.push(&String::from_utf16_lossy(text));
                }
                _ => {
                    self.object(object, "?.[", "[");
                    self.show(key);
                    self.push("]");
                }
            },
            ExprKind::SuperMember(name) => self.push(&format!("{UNKNOWN}.{name}")),
            ExprKind::SuperIndex(key) => {
                self.push(&format!("{UNKNOWN}["));
                self.show(key);
                self.push("]");
            }
            ExprKind::Optional(inner) => self.show(inner),
            ExprKind::Sequence(items) => {
                self.push("(");
                for (at, item) in items.iter().enumerate() {
                    self.push(if at == 0 { "" } else { " , " });
                    self.show(item);
                }
                self.push(")");
            }
            _ => {}
        }
    }

    /// El objeto de un acceso y lo que lo separa de la propiedad, que cambia si es `a?.b`.
    fn object(&mut self, object: &Expr, optional: &str, plain: &str) {
        let is_optional = matches!(object.kind, ExprKind::Optional(_));
        self.show(object);
        self.push(if is_optional { optional } else { plain });
    }

    fn pattern(&mut self, pattern: &Pattern) {
        match &pattern.kind {
            PatternKind::Ident(name) => self.push(name),
            PatternKind::Expr(target) => self.show(target),
            PatternKind::Object(props, rest) => {
                self.push("{");
                (0..props.len() + usize::from(rest.is_some())).for_each(|_| self.push(UNKNOWN));
                self.push("}");
            }
            PatternKind::Array(..) if self.depth >= MAX_DEPTH => {}
            PatternKind::Array(items, rest) => {
                self.depth += 1;
                self.push("[");
                for (at, item) in items.iter().enumerate() {
                    self.push(if at == 0 { "" } else { "," });
                    item.iter().for_each(|item| self.pattern(&item.target));
                }
                if let Some(rest) = rest {
                    self.push(if items.is_empty() { "(..." } else { ",(..." });
                    self.pattern(rest);
                    self.push(")");
                }
                self.push("]");
                self.depth -= 1;
            }
        }
    }

    fn array(&mut self, items: &[Element]) {
        self.push("[");
        for (at, item) in items.iter().enumerate() {
            self.push(if at == 0 { "" } else { "," });
            match item {
                Element::Expr(expr) => self.show(expr),
                Element::Spread(expr) => {
                    self.push("(...");
                    self.show(expr);
                    self.push(")");
                }
                Element::Hole => {}
            }
        }
        self.push("]");
    }

    /// Los dos lados de un operador. `a + b + c` se escribe sin paréntesis de más, y los textos seguidos se juntan.
    fn operands(&mut self, op: BinaryOp, left: &Expr, right: &Expr) {
        let mut chain = vec![right];
        let mut first = left;
        while let ExprKind::Binary(inner, left, right) = &first.kind
            && *inner == op
            && !is_comparison(op)
            && op != BinaryOp::Exp
            && Constant::of(first, 0).is_none()
        {
            chain.push(right);
            first = left;
        }
        self.show(first);
        let mut operands = chain.into_iter().rev().peekable();
        while let Some(operand) = operands.next() {
            self.push(&format!(" {} ", operator(op)));
            let Some(Constant::Text(mut text)) = Constant::of(operand, 0).filter(|_| op == BinaryOp::Add) else {
                self.show(operand);
                continue;
            };
            while let Some(Constant::Text(more)) = operands.peek().and_then(|next| Constant::of(next, 0)) {
                text.extend(more);
                operands.next();
            }
            self.quoted(&text);
        }
    }
}

/// Verdadero si V8 calcula la expresión al analizar el programa.
pub(crate) fn is_constant(expr: &Expr) -> bool {
    Constant::of(expr, 0).is_some()
}

/// Lo que V8 calcula al analizar el programa: `2 * 3`, `-1`, `!0`, `'a' + 'b'`. En los mensajes aparece el resultado.
enum Constant {
    Null,
    Bool(bool),
    Number(f64),
    Text(Vec<u16>),
}

impl Constant {
    /// Operaciones anidadas a partir de las que ya no se mira.
    const MAX_DEPTH: usize = 16;

    fn of(expr: &Expr, depth: usize) -> Option<Constant> {
        if depth > Constant::MAX_DEPTH {
            return None;
        }
        let of = |expr| Constant::of(expr, depth + 1);
        Some(match &expr.kind {
            ExprKind::Null => Constant::Null,
            ExprKind::Bool(value) => Constant::Bool(*value),
            ExprKind::Number(n) => Constant::Number(*n),
            ExprKind::String(text) => Constant::Text(text.to_vec()),
            ExprKind::Template(_) => Constant::Text(template_text(expr)?.to_vec()),
            ExprKind::Unary(op, operand) => match (op, of(operand)?) {
                (UnaryOp::Not, value) => Constant::Bool(!value.is_truthy()),
                (UnaryOp::Neg, Constant::Number(n)) => Constant::Number(-n),
                (UnaryOp::Plus, Constant::Number(n)) => Constant::Number(n),
                (UnaryOp::BitNot, Constant::Number(n)) => Constant::Number(f64::from(!number::to_int32(n))),
                _ => return None,
            },
            // El de la derecha primero: en `a + b + c…` basta con mirar uno.
            ExprKind::Binary(op, left, right) => match (of(right)?, of(left)?) {
                (Constant::Number(b), Constant::Number(a)) => Constant::Number(calculate(*op, a, b)?),
                (Constant::Text(b), Constant::Text(mut a)) if *op == BinaryOp::Add => {
                    a.extend(b);
                    Constant::Text(a)
                }
                _ => return None,
            },
            _ => return None,
        })
    }

    fn is_truthy(&self) -> bool {
        match self {
            Constant::Null => false,
            Constant::Bool(value) => *value,
            Constant::Number(n) => *n != 0.0 && !n.is_nan(),
            Constant::Text(text) => !text.is_empty(),
        }
    }
}

fn calculate(op: BinaryOp, a: f64, b: f64) -> Option<f64> {
    let bits = |f: fn(i32, u32) -> i32| f64::from(f(number::to_int32(a), number::to_int32(b) as u32));
    Some(match op {
        BinaryOp::Add => a + b,
        BinaryOp::Sub => a - b,
        BinaryOp::Mul => a * b,
        BinaryOp::Div => a / b,
        BinaryOp::Rem => a % b,
        BinaryOp::Exp => power(a, b),
        BinaryOp::BitAnd => bits(|a, b| a & b as i32),
        BinaryOp::BitOr => bits(|a, b| a | b as i32),
        BinaryOp::BitXor => bits(|a, b| a ^ b as i32),
        BinaryOp::Shl => bits(|a, b| a << (b & 31)),
        BinaryOp::Shr => bits(|a, b| a >> (b & 31)),
        BinaryOp::UShr => f64::from((number::to_int32(a) as u32) >> (number::to_int32(b) & 31)),
        _ => return None,
    })
}

/// El texto de una plantilla sin expresiones.
fn template_text(expr: &Expr) -> Option<&Text> {
    match &expr.kind {
        ExprKind::Template(template) if template.exprs.is_empty() => template.parts.first()?.cooked.as_ref(),
        _ => None,
    }
}

/// Cuántas sentencias tiene para V8 el cuerpo de una función: por cada una pone un «valor intermedio».
fn count_statements(function: &Function) -> usize {
    fn is_counted(kind: &StmtKind) -> bool {
        match kind {
            StmtKind::Empty | StmtKind::Function(_) => false,
            StmtKind::Labeled(_, body) => is_counted(&body.kind),
            _ => true,
        }
    }
    let written = match &function.body {
        FunctionBody::Block(body) => body.iter().filter(|stmt| is_counted(&stmt.kind)).count(),
        FunctionBody::Expr(_) => 1,
    };
    // Repartir los argumentos y parar al principio de un generador también lo son.
    written + usize::from(!function.has_simple_params()) + usize::from(function.is_generator)
}

fn is_comparison(op: BinaryOp) -> bool {
    use BinaryOp::*;
    matches!(op, Eq | Ne | StrictEq | StrictNe | Lt | Le | Gt | Ge | In | InstanceOf)
}

fn operator(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Rem => "%",
        BinaryOp::Exp => "**",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::UShr => ">>>",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
        BinaryOp::Eq | BinaryOp::Ne => "==",
        BinaryOp::StrictEq | BinaryOp::StrictNe => "===",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::In => "in",
        BinaryOp::InstanceOf => "instanceof",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_expresiones_se_escriben_como_en_v8() {
        for (source, expected) in [
            ("a.b.c", "a.b.c"),
            ("a[\"x y\"]", "a.x y"),
            ("a[k + 1]", "a[(k + 1)]"),
            ("f(1, 2).g", "f(...).g"),
            ("new f().g", "(intermediate value).g"),
            ("(function(){})()", "(intermediate value)(...)"),
            ("(a, b)", "(a , b)"),
            ("a ? b : 1", "(intermediate value)(intermediate value)(intermediate value)"),
            ("{a: 1, b: 2}", "{(intermediate value)(intermediate value)}"),
            ("a + b + c", "(a + b + c)"),
            ("a * b + c", "((a * b) + c)"),
            ("a?.b.c", "a?.b.c"),
            ("a?.[k]", "a?.[k]"),
            ("(a?.b).c", "(intermediate value).c"),
            ("[a, , b = 1, [c.d], {e}, ...f] = 1", "[a,,b,[c.d],{(intermediate value)},(...f)]"),
            ("a.x = 1", "a.x"),
            ("[1, [2], x]", "[1,[2],x]"),
            ("a || b || c && d", "(a || b || (c && d))"),
            ("5n", "(intermediate value)"),
            // Lo que se puede calcular antes de ejecutar nada.
            ("a[1 + 2 * 3]", "a[7]"),
            ("a[-1] + 1 + 2", "(a[-1] + 1 + 2)"),
            ("1 + 2 + a", "(3 + a)"),
            ("a + 'b' + 'c' + d + 'e'", "(a + \"bc\" + d + \"e\")"),
            ("!0 && ~1 >>> 28", "(true && 15)"),
            ("a[`b`]", "a.b"),
            ("`a${x}b`", "x"),
            ("this.#x.y", "this[#x].y"),
            ("super.f", "(intermediate value).f"),
            ("(await f()).g", "(intermediate value).g"),
        ] {
            assert_eq!(CallSite::new(source).map(|site| site.text()).as_deref(), Some(expected), "{source}");
        }
        let iterated = |source| CallSite::new(source).map(|site| site.is_not(Wanted::Iterable));
        assert_eq!(iterated("a.f().b").as_deref(), Some("a.f.b is not iterable"));
        assert_eq!(iterated("a.f()").as_deref(), Some("a.f is not a function or its return value is not iterable"));
        assert!(CallSite::new("").is_none() && CallSite::new("a b").is_none());
    }
}
