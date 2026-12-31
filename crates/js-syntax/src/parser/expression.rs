//! Expresiones con operadores: de la asignación hacia abajo, hasta los accesos y las llamadas.

use std::mem::{replace, take};

use super::context::{Cover, Note};
use super::primary::Operand;
use super::{Parse, Parser, expr};
use crate::ast::{BinaryOp, Element, Expr, ExprKind, LogicalOp, Pattern, PatternKind, UnaryOp};
use crate::token::{Tok, Token};

/// Prioridad más baja de un operador que no sea `||`, `&&` ni `??`.
const BIT_OR: u8 = 6;
/// Prioridad de `||`.
const OR: u8 = 4;

pub(super) const INVALID_TARGET: &str = "Invalid destructuring assignment target";
pub(super) const STRICT_EVAL_ARGUMENTS: &str = "Unexpected eval or arguments in strict mode";
const EXPONENT_OF_UNARY: &str = "Unary operator used immediately before exponentiation expression. Parenthesis must be used to disambiguate operator precedence";

impl Parser<'_> {
    /// `Expression`: una o más asignaciones separadas por comas.
    pub(super) fn expression(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        let first = self.assign()?;
        self.sequence(first, start)
    }

    /// Lo que sigue a la primera expresión de una lista con comas, que empieza en `start`.
    pub(super) fn sequence(&mut self, first: Expr, start: u32) -> Parse<Expr> {
        if self.tok.kind != Tok::Comma {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.eat(Tok::Comma) {
            items.push(self.assign()?);
        }
        Ok(expr(ExprKind::Sequence(items), self.since(start)))
    }

    /// `AssignmentExpression` en un sitio donde no puede ser un patrón.
    #[inline]
    pub(super) fn assign(&mut self) -> Parse<Expr> {
        let value = self.assign_cover()?;
        self.settle()?;
        Ok(value)
    }

    /// Lo que se acaba de analizar es una expresión y no un patrón: si no puede serlo, es un error.
    #[inline]
    pub(super) fn settle(&mut self) -> Parse<()> {
        if self.cover.is_empty() { Ok(()) } else { self.settle_cover() }
    }

    #[cold]
    fn settle_cover(&mut self) -> Parse<()> {
        match take(&mut self.cover).expression {
            Some(note) => self.fail(note.span, note.message),
            None => Ok(()),
        }
    }

    /// `AssignmentExpression` que quizá sea un patrón o un parámetro de una flecha. Lo que tenga de irregular queda en
    /// `self.cover`, y quien llama decide.
    pub(super) fn assign_cover(&mut self) -> Parse<Expr> {
        self.enter()?;
        let outer_links = replace(&mut self.links, 0);
        let value = self.assign_or_arrow()?;
        self.links = self.links.max(outer_links);
        self.leave();
        Ok(value)
    }

    fn assign_or_arrow(&mut self) -> Parse<Expr> {
        let start = self.tok.start;
        // Una flecha solo puede empezar aquí, donde empieza una asignación: `1 + a => a` no vale. Por eso los dos símbolos
        // que pueden abrirla, un nombre y un paréntesis, se miran antes que los operadores.
        let operand = match self.tok.kind {
            Tok::Yield if self.context.is_generator => return self.yield_expression(),
            Tok::Await if self.context.is_async => None,
            Tok::Async => Some(self.async_or_arrow()?),
            Tok::LeftParen => Some(self.parenthesized_or_arrow(start)?),
            kind if kind.is_identifier() => {
                let token = self.tok;
                self.next();
                if self.tok.kind == Tok::Arrow {
                    return self.single_param_arrow(start, &token, false);
                }
                Some(Operand::Value(self.reference(&token)?))
            }
            _ => None,
        };
        let left = match operand {
            Some(Operand::Arrow(arrow)) => return Ok(arrow),
            Some(Operand::Value(operand)) => {
                let operand = self.member_tail(operand, start, true)?;
                let operand = self.postfix(operand, start)?;
                self.short_circuit(operand, start)?
            }
            None => {
                let operand = self.operand(BIT_OR)?;
                self.short_circuit(operand, start)?
            }
        };
        let left = if self.tok.kind == Tok::Question { self.conditional(left, start)? } else { left };
        if self.tok.kind.is_assignment() {
            return self.assignment(left, start);
        }
        if self.tok.kind == Tok::Arrow {
            return self.misplaced_arrow(start);
        }
        Ok(left)
    }

    /// Hay un `=>` detrás de algo que no son unos parámetros.
    #[cold]
    pub(super) fn misplaced_arrow<T>(&mut self, start: u32) -> Parse<T> {
        if self.tok.newline_before {
            return self.unexpected();
        }
        self.fail(self.since(start), "Malformed arrow function parameter list")
    }

    // ------------------------------------------------------------------------------------------- asignación

    fn assignment(&mut self, left: Expr, start: u32) -> Parse<Expr> {
        const INVALID: &str = "Invalid left-hand side in assignment";
        let op = self.tok.kind;
        let target_span = self.since(start);
        let is_parenthesized = self.is_parenthesized(start);
        let is_call = matches!(left.kind, ExprKind::Call(..));
        let mut cover = take(&mut self.cover);
        let kind = if op == Tok::Assign {
            let target = if matches!(left.kind, ExprKind::Array(_) | ExprKind::Object(_)) {
                if is_parenthesized {
                    return self.fail(target_span, INVALID);
                }
                self.literal_to_pattern(left, cover)?
            } else {
                let target = self.simple_target(left, start, INVALID, true)?;
                simple_pattern(target)
            };
            self.next();
            ExprKind::Assign(Box::new(target), Box::new(self.assign()?))
        } else {
            // Los operadores que pueden no asignar son modernos y no arrastran el apaño de `f() = 1`.
            let logical = logical_op(op);
            let target = Box::new(self.simple_target(left, start, INVALID, logical.is_none())?);
            self.next();
            let value = Box::new(self.assign()?);
            match logical {
                Some(op) => ExprKind::AssignLogical(op, target, value),
                None => ExprKind::AssignOp(compound_op(op), target, value),
            }
        };
        // Dentro de un patrón, esto sería un destino con su valor por defecto, y no todos los que valen aquí valen allí:
        // `f() = 1` no puede estar en ninguno, y `(a) = 1` no puede ser un parámetro. Lo mismo pasa con lo que tuviera
        // dentro el literal que se ha convertido.
        if is_call {
            cover.not_a_pattern(target_span, INVALID_TARGET);
        }
        if is_parenthesized {
            cover.not_a_binding(target_span, INVALID_TARGET);
        }
        self.cover = Cover { expression: None, ..cover };
        Ok(expr(kind, self.since(start)))
    }

    /// Comprueba que a lo analizado desde `start` se le puede asignar un valor.
    ///
    /// Con `allows_call` se admite `f() = 1`, que la norma prohíbe y los navegadores aceptan porque hay páginas antiguas
    /// que lo tienen en código que nunca se ejecuta. El fallo salta al llegar a él.
    pub(super) fn simple_target(
        &mut self,
        target: Expr,
        start: u32,
        message: &'static str,
        allows_call: bool,
    ) -> Parse<Expr> {
        match &target.kind {
            ExprKind::Ident(name) if self.strict && matches!(&**name, "eval" | "arguments") => {
                self.fail(self.since(start), STRICT_EVAL_ARGUMENTS)
            }
            ExprKind::Ident(_) => Ok(target),
            kind if is_property(kind) => Ok(target),
            ExprKind::Call(..) if allows_call => Ok(self.throwing_target(target, message)),
            _ => self.fail(self.since(start), message),
        }
    }

    // -------------------------------------------------------------------------------- operadores de dos operandos

    /// `a ? b : c`, con `a` ya analizada.
    fn conditional(&mut self, test: Expr, start: u32) -> Parse<Expr> {
        self.settle()?;
        self.next();
        let outer_in = replace(&mut self.allow_in, true);
        let consequent = self.assign()?;
        self.allow_in = outer_in;
        self.expect(Tok::Colon)?;
        let alternate = self.assign()?;
        let kind = ExprKind::Conditional(Box::new(test), Box::new(consequent), Box::new(alternate));
        Ok(expr(kind, self.since(start)))
    }

    /// `ShortCircuitExpression`, con el primer operando ya analizado. `??` no se puede mezclar con `||` ni con `&&` sin
    /// paréntesis: por eso se escoge un camino y no se vuelve a mirar el otro.
    #[inline]
    fn short_circuit(&mut self, left: Expr, start: u32) -> Parse<Expr> {
        if self.precedence() == 0 {
            return Ok(left);
        }
        self.settle()?;
        let mut left = self.binary(left, start, BIT_OR)?;
        match self.tok.kind {
            Tok::Or | Tok::And => self.binary(left, start, OR),
            Tok::Nullish => {
                while self.eat(Tok::Nullish) {
                    let right = self.binary_operand(BIT_OR)?;
                    left = self.combine(Tok::Nullish, left, right, start)?;
                }
                Ok(left)
            }
            _ => Ok(left),
        }
    }

    /// Prioridad del símbolo en curso como operador. En la primera parte de un `for`, `in` no lo es.
    #[inline]
    fn precedence(&self) -> u8 {
        if self.tok.kind == Tok::In && !self.allow_in { 0 } else { self.tok.kind.precedence() }
    }

    /// Continúa `left` con los operadores de prioridad `min` o mayor.
    ///
    /// Los de la misma prioridad se encadenan en el bucle y no con recursión: `a + b + c…` puede tener miles de términos.
    fn binary(&mut self, mut left: Expr, start: u32, min: u8) -> Parse<Expr> {
        loop {
            let (op, precedence) = (self.tok.kind, self.precedence());
            if precedence < min {
                return Ok(left);
            }
            self.next();
            // `**` es el único que asocia por la derecha: `a ** b ** c` es `a ** (b ** c)`.
            let right = self.binary_operand(if op == Tok::Exp { precedence } else { precedence + 1 })?;
            left = self.combine(op, left, right, start)?;
        }
    }

    /// Operando derecho, con todo lo que se le una más fuerte que `min`.
    fn binary_operand(&mut self, min: u8) -> Parse<Expr> {
        let left_links = replace(&mut self.links, 0);
        let start = self.tok.start;
        let mut operand = self.operand(min)?;
        self.settle()?;
        if self.precedence() >= min {
            self.enter()?;
            operand = self.binary(operand, start, min)?;
            self.leave();
        }
        self.links = self.links.max(left_links);
        Ok(operand)
    }

    /// Un operando sin operadores de dos operandos, salvo `#x in objeto`, que solo puede ir donde quepa un `in`.
    fn operand(&mut self, min: u8) -> Parse<Expr> {
        if self.tok.kind != Tok::PrivateName {
            return self.unary();
        }
        let token = self.tok;
        let name = self.private_reference(&token)?;
        let precedence = self.precedence();
        if self.tok.kind != Tok::In || precedence < min {
            return self.unexpected_token(&token);
        }
        self.next();
        let object = self.binary_operand(precedence + 1)?;
        Ok(expr(ExprKind::PrivateIn(name, Box::new(object)), self.since(token.start)))
    }

    fn combine(&mut self, op: Tok, left: Expr, right: Expr, start: u32) -> Parse<Expr> {
        self.add_link()?;
        let (left, right) = (Box::new(left), Box::new(right));
        let kind = match op {
            Tok::Or => ExprKind::Logical(LogicalOp::Or, left, right),
            Tok::And => ExprKind::Logical(LogicalOp::And, left, right),
            Tok::Nullish => ExprKind::Logical(LogicalOp::Nullish, left, right),
            op => ExprKind::Binary(binary_op(op), left, right),
        };
        Ok(expr(kind, self.since(start)))
    }

    // --------------------------------------------------------------------------------- operadores de un operando

    /// `UnaryExpression`
    pub(super) fn unary(&mut self) -> Parse<Expr> {
        let op = match self.tok.kind {
            Tok::Not => UnaryOp::Not,
            Tok::BitNot => UnaryOp::BitNot,
            Tok::Add => UnaryOp::Plus,
            Tok::Sub => UnaryOp::Neg,
            Tok::Typeof => UnaryOp::Typeof,
            Tok::Void => UnaryOp::Void,
            Tok::Delete => UnaryOp::Delete,
            Tok::Increment | Tok::Decrement => return self.prefix_update(),
            Tok::Await if self.context.is_async => return self.await_expression(),
            _ => {
                let start = self.tok.start;
                let operand = self.primary()?;
                let operand = self.member_tail(operand, start, true)?;
                return self.postfix(operand, start);
            }
        };
        self.unary_operator(op)
    }

    /// Operando de un operador de un operando, que puede llevar otro delante.
    fn nested_unary(&mut self) -> Parse<Expr> {
        self.enter()?;
        let operand = self.unary()?;
        self.settle()?;
        self.leave();
        Ok(operand)
    }

    fn unary_operator(&mut self, op: UnaryOp) -> Parse<Expr> {
        let start = self.tok.start;
        self.next();
        let operand = self.nested_unary()?;
        if op == UnaryOp::Delete {
            self.check_delete(&operand)?;
        }
        self.check_exponent(start)?;
        Ok(expr(ExprKind::Unary(op, Box::new(operand)), self.since(start)))
    }

    fn check_delete(&mut self, operand: &Expr) -> Parse<()> {
        let property = if let ExprKind::Chain(inner) = &operand.kind { inner } else { operand };
        match property.kind {
            ExprKind::Ident(_) if self.strict => {
                self.fail(self.prev, "Delete of an unqualified identifier in strict mode.")
            }
            ExprKind::PrivateMember(..) => self.fail(self.prev, "Private fields can not be deleted"),
            _ => Ok(()),
        }
    }

    /// `-a ** b` no se admite, porque no está claro qué va primero.
    fn check_exponent(&mut self, start: u32) -> Parse<()> {
        if self.tok.kind == Tok::Exp { self.fail(self.since(start), EXPONENT_OF_UNARY) } else { Ok(()) }
    }

    /// `++a` y `--a`
    fn prefix_update(&mut self) -> Parse<Expr> {
        let (start, increment) = (self.tok.start, self.tok.kind == Tok::Increment);
        self.next();
        let target_start = self.tok.start;
        let target = self.nested_unary()?;
        let message = "Invalid left-hand side expression in prefix operation";
        let target = Box::new(self.simple_target(target, target_start, message, true)?);
        Ok(expr(ExprKind::Update { increment, prefix: true, target }, self.since(start)))
    }

    /// `a++` y `a--`. El operador tiene que ir en la misma línea que el operando.
    #[inline]
    fn postfix(&mut self, operand: Expr, start: u32) -> Parse<Expr> {
        if !matches!(self.tok.kind, Tok::Increment | Tok::Decrement) || self.tok.newline_before {
            return Ok(operand);
        }
        let message = "Invalid left-hand side expression in postfix operation";
        let target = Box::new(self.simple_target(operand, start, message, true)?);
        let increment = self.tok.kind == Tok::Increment;
        self.next();
        Ok(expr(ExprKind::Update { increment, prefix: false, target }, self.since(start)))
    }

    fn await_expression(&mut self) -> Parse<Expr> {
        let token = self.tok;
        self.suspend(&token, "Illegal await-expression in formal parameters of async function")?;
        self.next();
        let operand = self.nested_unary()?;
        self.check_exponent(token.start)?;
        Ok(expr(ExprKind::Await(Box::new(operand)), self.since(token.start)))
    }

    /// `yield`, `yield a` y `yield* a`
    fn yield_expression(&mut self) -> Parse<Expr> {
        let token = self.tok;
        self.suspend(&token, "Yield expression not allowed in formal parameter")?;
        self.next();
        let is_star = !self.tok.newline_before && self.eat(Tok::Mul);
        let has_value = is_star
            || !self.tok.newline_before
                && !matches!(
                    self.tok.kind,
                    Tok::Eof
                        | Tok::Semicolon
                        | Tok::RightBrace
                        | Tok::RightBracket
                        | Tok::RightParen
                        | Tok::Colon
                        | Tok::Comma
                        | Tok::In
                );
        let value = if has_value { Some(Box::new(self.assign()?)) } else { None };
        let kind = match value {
            Some(value) if is_star => ExprKind::YieldStar(value),
            value => ExprKind::Yield(value),
        };
        Ok(expr(kind, self.since(token.start)))
    }

    /// Anota un `await` o un `yield` que actúa como operador. En los parámetros de una función no puede haberlos, pero en
    /// los de una flecha aún no se sabe que lo son.
    fn suspend(&mut self, token: &Token, message: &'static str) -> Parse<()> {
        if token.has_escape {
            return self.fail(token.span(), "Keyword must not contain escaped characters");
        }
        if self.context.in_params {
            return self.fail(token.span(), message);
        }
        self.context.suspension.get_or_insert(Note { span: token.span(), message });
        self.has_top_level_await |= self.context.is_module_top;
        Ok(())
    }

    // --------------------------------------------------------------------------------------- accesos y llamadas

    /// Accesos, llamadas y plantillas etiquetadas que siguen a un operando. Sin `calls` se detiene ante una llamada o un
    /// `?.`: es lo que necesita `new a.b(c)`, donde el paréntesis es del `new`.
    pub(super) fn member_tail(&mut self, mut object: Expr, start: u32, calls: bool) -> Parse<Expr> {
        if !self.tok.kind.continues_member() {
            return Ok(object);
        }
        self.settle()?;
        let mut in_chain = false;
        loop {
            let kind = match self.tok.kind {
                Tok::Dot => {
                    self.next();
                    self.property_access(object)?
                }
                Tok::LeftBracket => self.computed_access(object)?,
                Tok::LeftParen if calls => self.call(object)?,
                Tok::QuestionDot if calls => {
                    in_chain = true;
                    self.next();
                    let span = object.span;
                    let object = expr(ExprKind::Optional(Box::new(object)), span);
                    match self.tok.kind {
                        Tok::LeftParen => ExprKind::Call(Box::new(object), self.arguments()?),
                        Tok::LeftBracket => self.computed_access(object)?,
                        Tok::Template => return self.template_in_chain(),
                        _ => self.property_access(object)?,
                    }
                }
                Tok::Template if in_chain => return self.template_in_chain(),
                Tok::Template => {
                    let template = self.template(true)?;
                    ExprKind::TaggedTemplate(Box::new(object), template)
                }
                _ => break,
            };
            self.add_link()?;
            object = expr(kind, self.since(start));
        }
        if in_chain {
            let span = object.span;
            object = expr(ExprKind::Chain(Box::new(object)), span);
        }
        Ok(object)
    }

    #[cold]
    fn template_in_chain<T>(&mut self) -> Parse<T> {
        self.fail(self.tok.span(), "Invalid tagged template on optional chain")
    }

    /// `.nombre` o `.#nombre`, con el punto ya consumido.
    fn property_access(&mut self, object: Expr) -> Parse<ExprKind> {
        let token = self.tok;
        if token.kind == Tok::PrivateName {
            let name = self.private_reference(&token)?;
            return Ok(ExprKind::PrivateMember(Box::new(object), name));
        }
        if !token.kind.is_word() {
            return self.unexpected();
        }
        let name = self.word();
        self.next();
        Ok(ExprKind::Member(Box::new(object), self.name(name)))
    }

    /// `[clave]`
    fn computed_access(&mut self, object: Expr) -> Parse<ExprKind> {
        Ok(ExprKind::Index(Box::new(object), Box::new(self.bracketed()?)))
    }

    /// Una expresión entre corchetes.
    pub(super) fn bracketed(&mut self) -> Parse<Expr> {
        self.next();
        let outer_in = replace(&mut self.allow_in, true);
        let index = self.expression()?;
        self.allow_in = outer_in;
        self.expect(Tok::RightBracket)?;
        Ok(index)
    }

    fn call(&mut self, callee: Expr) -> Parse<ExprKind> {
        if matches!(&callee.kind, ExprKind::Ident(name) if &**name == "eval") {
            self.context.facts.has_direct_eval = true;
        }
        Ok(ExprKind::Call(Box::new(callee), self.arguments()?))
    }

    /// `(a, ...b)`
    pub(super) fn arguments(&mut self) -> Parse<Vec<Element>> {
        self.next();
        let outer_in = replace(&mut self.allow_in, true);
        let mut arguments = Vec::new();
        while self.tok.kind != Tok::RightParen {
            let is_spread = self.eat(Tok::Ellipsis);
            let value = self.assign()?;
            arguments.push(if is_spread { Element::Spread(value) } else { Element::Expr(value) });
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        self.allow_in = outer_in;
        self.close_arguments()?;
        Ok(arguments)
    }

    /// El paréntesis que cierra una lista de argumentos. Olvidarlo es tan corriente que tiene su propio mensaje, que
    /// señala el último argumento y no lo que venga detrás.
    pub(super) fn close_arguments(&mut self) -> Parse<()> {
        if self.eat(Tok::RightParen) { Ok(()) } else { self.fail(self.prev, "missing ) after argument list") }
    }
}

/// Es un acceso a propiedad, y por tanto un destino de asignación.
pub(super) fn is_property(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Member(..)
            | ExprKind::Index(..)
            | ExprKind::PrivateMember(..)
            | ExprKind::SuperMember(_)
            | ExprKind::SuperIndex(_)
    )
}

/// Patrón de un destino que no se desestructura.
pub(super) fn simple_pattern(target: Expr) -> Pattern {
    let span = target.span;
    let kind = match target.kind {
        ExprKind::Ident(name) => PatternKind::Ident(name),
        kind => PatternKind::Expr(Box::new(expr(kind, span))),
    };
    Pattern { kind, span }
}

fn logical_op(op: Tok) -> Option<LogicalOp> {
    match op {
        Tok::OrAssign => Some(LogicalOp::Or),
        Tok::AndAssign => Some(LogicalOp::And),
        Tok::NullishAssign => Some(LogicalOp::Nullish),
        _ => None,
    }
}

/// Operación de `+=` y compañía.
fn compound_op(op: Tok) -> BinaryOp {
    binary_op(match op {
        Tok::BitOrAssign => Tok::BitOr,
        Tok::BitXorAssign => Tok::BitXor,
        Tok::BitAndAssign => Tok::BitAnd,
        Tok::ShlAssign => Tok::Shl,
        Tok::ShrAssign => Tok::Shr,
        Tok::UShrAssign => Tok::UShr,
        Tok::SubAssign => Tok::Sub,
        Tok::MulAssign => Tok::Mul,
        Tok::DivAssign => Tok::Div,
        Tok::RemAssign => Tok::Rem,
        Tok::ExpAssign => Tok::Exp,
        _ => Tok::Add,
    })
}

fn binary_op(op: Tok) -> BinaryOp {
    match op {
        Tok::BitOr => BinaryOp::BitOr,
        Tok::BitXor => BinaryOp::BitXor,
        Tok::BitAnd => BinaryOp::BitAnd,
        Tok::Eq => BinaryOp::Eq,
        Tok::Ne => BinaryOp::Ne,
        Tok::StrictEq => BinaryOp::StrictEq,
        Tok::StrictNe => BinaryOp::StrictNe,
        Tok::Lt => BinaryOp::Lt,
        Tok::Gt => BinaryOp::Gt,
        Tok::Le => BinaryOp::Le,
        Tok::Ge => BinaryOp::Ge,
        Tok::In => BinaryOp::In,
        Tok::InstanceOf => BinaryOp::InstanceOf,
        Tok::Shl => BinaryOp::Shl,
        Tok::Shr => BinaryOp::Shr,
        Tok::UShr => BinaryOp::UShr,
        Tok::Sub => BinaryOp::Sub,
        Tok::Mul => BinaryOp::Mul,
        Tok::Div => BinaryOp::Div,
        Tok::Rem => BinaryOp::Rem,
        Tok::Exp => BinaryOp::Exp,
        _ => BinaryOp::Add,
    }
}
