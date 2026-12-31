//! Asignaciones: `=`, `+=`, `||=`, `++` y los destinos a los que se puede asignar.
//!
//! La norma evalúa el destino antes que el valor: en `a().b = c()` se llama primero a `a`. Por eso un destino se compila en
//! dos partes, [`reference`](Compiler::reference) y [`store`](Compiler::store), con el valor en medio.

use faro_js_syntax::ast::*;

use super::Result;
use super::blame::Blame;
use super::emit::Compiler;
use super::names::Target;
use super::pattern::Origin;
use crate::JsString;
use crate::code::{Op, Reg};

/// Destino ya evaluado.
#[derive(Clone, Copy)]
pub(super) enum Reference<'e> {
    /// Una variable que está siempre en el mismo sitio.
    Name(&'e Name),
    /// Una variable que ha habido que buscar: `base` es lo que dio `ResolveName`, y `base + 1` es para su valor.
    Dynamic {
        base: Reg,
        name: u32,
    },
    Member {
        object: Reg,
        name: &'e Name,
    },
    Index {
        object: Reg,
        key: Reg,
    },
    Private {
        object: Reg,
        name: Reg,
    },
    /// Tres registros, como los quiere `GetSuper`.
    Super {
        base: Reg,
    },
}

impl Compiler<'_> {
    /// Evalúa todo lo que hay que evaluar de un destino antes de tener el valor. `later` es lo que se evaluará después.
    pub(super) fn reference<'e>(&mut self, target: &'e Expr, later: &[&Expr]) -> Result<Reference<'e>> {
        Ok(match &target.kind {
            ExprKind::Ident(name) => self.name_reference(name)?,
            ExprKind::Member(object, name) => Reference::Member { object: self.operand_before(object, later)?, name },
            ExprKind::Index(object, key) => {
                let mut after = vec![&**key];
                after.extend(later);
                let object = self.operand_before(object, &after)?;
                Reference::Index { object, key: self.operand_before(key, later)? }
            }
            ExprKind::PrivateMember(object, name) => {
                let object = self.operand_before(object, later)?;
                Reference::Private { object, name: self.private_operand(name, target.span)? }
            }
            _ => Reference::Super { base: self.super_reference(target)? },
        })
    }

    pub(super) fn name_reference<'e>(&mut self, name: &'e Name) -> Result<Reference<'e>> {
        if !matches!(self.lookup(name), Target::Dynamic) {
            return Ok(Reference::Name(name));
        }
        let base = self.alloc_many(2)?;
        let name = self.name_constant(name);
        self.emit(Op::ResolveName { dst: base, name });
        Ok(Reference::Dynamic { base, name })
    }

    /// Lee el valor actual de un destino. V8 no apunta la posición de estas lecturas.
    fn load(&mut self, reference: Reference<'_>, dst: Reg, target: &Expr) -> Result {
        let blame = Blame { at: self.positions.current(), ..self.blame(target) };
        match reference {
            Reference::Name(name) => self.load_target(dst, name),
            Reference::Dynamic { base, name } => {
                self.emit_load(Op::LoadName { base, name }, None);
                self.copy(dst, base + 1);
            }
            Reference::Member { object, name } => self.get_member(dst, object, &JsString::new(name), blame)?,
            Reference::Index { object, key } => {
                self.emit_for(Op::GetElem { dst, object, key }, blame);
            }
            Reference::Private { object, name } => {
                self.emit_for(Op::GetPrivate { dst, object, name }, blame);
            }
            Reference::Super { base } => {
                self.emit_for(Op::GetSuper { dst, base }, blame);
            }
        }
        Ok(())
    }

    /// Asigna el valor de `src`.
    pub(super) fn store(&mut self, reference: Reference<'_>, src: Reg, blame: Blame) -> Result {
        match reference {
            Reference::Name(name) => self.store_name(name, src, blame),
            Reference::Dynamic { base, name } => {
                self.copy(base + 1, src);
                self.emit_for(Op::SetName { base, name }, blame);
            }
            Reference::Member { object, name } => self.set_member(object, &JsString::new(name), src, blame)?,
            Reference::Index { object, key } => {
                self.emit_for(Op::SetElem { object, key, src }, blame);
            }
            Reference::Private { object, name } => {
                self.emit_for(Op::SetPrivate { object, name, src }, blame);
            }
            Reference::Super { base } => {
                self.emit_for(Op::SetSuper { base, src }, blame);
            }
        }
        Ok(())
    }

    /// Como [`reference`](Compiler::reference), para un destino que se va a leer y escribir: la clave de `a[b] += 1` se
    /// convierte una sola vez.
    fn reference_for_update<'e>(&mut self, target: &'e Expr, later: &[&Expr]) -> Result<Reference<'e>> {
        let reference = self.reference(target, later)?;
        let Reference::Index { object, key: src } = reference else { return Ok(reference) };
        if let ExprKind::Index(_, key) = &target.kind
            && matches!(key.kind, ExprKind::Number(_) | ExprKind::String(_))
        {
            return Ok(reference);
        }
        let key = self.alloc()?;
        let blame = Blame { at: self.positions.current(), ..self.blame(target) };
        self.emit_for(Op::CheckObject { src: object, key: src }, blame);
        self.emit(Op::ToPropertyKey { dst: key, src });
        Ok(Reference::Index { object, key })
    }

    /// `target = value`. Devuelve el registro donde está el valor; si es el de una variable, no hay que escribir en él.
    pub(super) fn assign(&mut self, target: &Pattern, value: &Expr, span: Span) -> Result<Reg> {
        match &target.kind {
            PatternKind::Ident(name) => {
                // Con paréntesis, `(f) = function () {}`, la función se queda sin nombre.
                let inferred = (span.start == target.span.start).then_some(&**name);
                if let Some(reg) = self.updatable_register(name)
                    && writes_last(value)
                {
                    self.named_value(value, inferred, reg)?;
                    return Ok(reg);
                }
                let reference = self.name_reference(name)?;
                let src = if is_anonymous_function(value) {
                    let src = self.alloc()?;
                    self.named_value(value, inferred, src)?;
                    src
                } else {
                    self.operand(value)?
                };
                self.store(reference, src, self.blame_assignment(target.span))?;
                Ok(src)
            }
            PatternKind::Expr(e) => {
                let reference = self.reference(e, &[value])?;
                let src = self.operand(value)?;
                self.store(reference, src, self.blame_assignment(e.span))?;
                Ok(src)
            }
            PatternKind::Object(..) | PatternKind::Array(..) => {
                // Si el patrón cambia la variable que se está repartiendo, el resultado sigue siendo el valor de antes.
                let src = self.alloc()?;
                self.will_unpack(target, value);
                self.expr(value, src)?;
                self.bind_pattern(target, src, false, Origin::Assigned(value))?;
                Ok(src)
            }
        }
    }

    /// `target op= value`. Devuelve el registro donde está el resultado.
    pub(super) fn assign_op(&mut self, op: BinaryOp, target: &Expr, value: &Expr) -> Result<Reg> {
        if let ExprKind::Ident(name) = &target.kind
            && let Some(reg) = self.updatable_register(name)
        {
            let left = if writes(value, name) {
                let old = self.alloc()?;
                self.copy(old, reg);
                old
            } else {
                self.positions.pass_unmarked();
                reg
            };
            self.binary_op(op, reg, left, value, None)?;
            return Ok(reg);
        }
        let reference = self.reference_for_update(target, &[value])?;
        let dst = self.alloc()?;
        self.load(reference, dst, target)?;
        self.binary_op(op, dst, dst, value, None)?;
        self.store(reference, dst, self.blame_assignment(target.span))?;
        Ok(dst)
    }

    /// `target op= value` con un operador que puede no llegar a asignar.
    pub(super) fn assign_logical(&mut self, op: LogicalOp, target: &Expr, value: &Expr, e: &Expr, dst: Reg) -> Result {
        let reference = self.reference_for_update(target, &[value])?;
        let end = self.label();
        self.load(reference, dst, target)?;
        self.short_circuit(op, dst, end);
        let inferred = match &target.kind {
            ExprKind::Ident(name) if target.span.start == e.span.start => Some(&**name),
            _ => None,
        };
        self.named_value(value, inferred, dst)?;
        self.store(reference, dst, self.blame_assignment(target.span))?;
        self.place(end);
        Ok(())
    }

    /// `++target`, `target--`… Si a nadie le importa el resultado, `dst` es `None`.
    pub(super) fn update(
        &mut self,
        increment: bool,
        prefix: bool,
        target: &Expr,
        e: &Expr,
        dst: Option<Reg>,
    ) -> Result {
        let step = |dst: Reg, src: Reg| if increment { Op::Inc { dst, src } } else { Op::Dec { dst, src } };
        if let ExprKind::Ident(name) = &target.kind
            && let Some(reg) = self.updatable_register(name)
        {
            match dst {
                Some(dst) if !prefix => {
                    self.emit_unplaced(Op::ToNumeric { dst, src: reg }, e.span);
                    self.emit(step(reg, dst));
                }
                _ => {
                    self.emit_unplaced(Op::Bump { reg, by: if increment { 1 } else { -1 } }, e.span);
                    dst.into_iter().for_each(|dst| self.copy(dst, reg));
                }
            }
            return Ok(());
        }
        let reference = self.reference_for_update(target, &[])?;
        let old = self.alloc()?;
        self.load(reference, old, target)?;
        let blame = match prefix {
            // V8 señala lo último que ha leído al llegar aquí: en `++a[0]`, el corchete que cierra.
            true if matches!(target.kind, ExprKind::Index(..)) => Blame { at: target.span.end - 1, span: target.span },
            true => self.blame(target),
            false => self.blame_assignment(target.span),
        };
        let new = self.alloc()?;
        match dst {
            Some(dst) if !prefix => {
                self.emit_unplaced(Op::ToNumeric { dst: old, src: old }, e.span);
                self.emit(step(new, old));
                self.store(reference, new, blame)?;
                self.copy(dst, old);
            }
            _ => {
                self.emit_unplaced(step(new, old), e.span);
                self.store(reference, new, blame)?;
                dst.into_iter().for_each(|dst| self.copy(dst, new));
            }
        }
        Ok(())
    }

    /// Registro de una variable que se puede modificar en el sitio.
    fn updatable_register(&self, name: &str) -> Option<Reg> {
        match self.lookup(name) {
            Target::Register { reg, check: false, kind } if kind.is_assignable() => Some(reg),
            _ => None,
        }
    }

    /// Evalúa un valor. Si es una función o una clase sin nombre, le pone este.
    pub(super) fn named_value(&mut self, e: &Expr, name: Option<&str>, dst: Reg) -> Result {
        match &e.kind {
            ExprKind::Function(function) if function.name.is_none() => self.function_value(function, name, dst),
            ExprKind::Class(class) if class.name.is_none() => {
                let mark = self.mark();
                self.class(class, name, dst)?;
                self.release(mark);
                Ok(())
            }
            _ => self.expr(e, dst),
        }
    }
}

/// Verdadero si es una función o una clase sin nombre, que toma el de la variable o la propiedad a la que se asigna.
pub(super) fn is_anonymous_function(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Function(function) => function.name.is_none(),
        ExprKind::Class(class) => class.name.is_none(),
        _ => false,
    }
}

/// Verdadero si al compilar la expresión solo se escribe en el destino con la última instrucción, cuando ya no queda nada
/// por leer ni nada que pueda fallar. Solo así puede ser el destino una variable: en `x = f() && g()`, si `g` falla, `x`
/// tiene que conservar su valor.
pub(super) fn writes_last(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Null
        | ExprKind::Bool(_)
        | ExprKind::Number(_)
        | ExprKind::BigInt(_)
        | ExprKind::String(_)
        | ExprKind::Regex(..)
        | ExprKind::Ident(_)
        | ExprKind::This
        | ExprKind::Function(_)
        | ExprKind::Binary(..)
        | ExprKind::PrivateIn(..)
        | ExprKind::Call(..)
        | ExprKind::New(..)
        | ExprKind::TaggedTemplate(..)
        | ExprKind::Member(..)
        | ExprKind::Index(..)
        | ExprKind::PrivateMember(..)
        | ExprKind::SuperMember(_)
        | ExprKind::SuperIndex(_)
        | ExprKind::Await(_)
        | ExprKind::ImportMeta
        | ExprKind::ImportCall(..) => true,
        ExprKind::Unary(op, _) => *op != UnaryOp::Delete,
        ExprKind::Conditional(_, yes, no) => writes_last(yes) && writes_last(no),
        ExprKind::Sequence(items) => items.last().is_some_and(writes_last),
        _ => false,
    }
}

/// Verdadero si evaluar la expresión puede cambiar la variable `name`, que vive en un registro: solo lo puede hacer esta
/// misma función, así que no hay que mirar dentro de las que contiene.
pub(super) fn writes(e: &Expr, name: &str) -> bool {
    let any = |list: &[Expr]| list.iter().any(|e| writes(e, name));
    let elements = |list: &[Element]| {
        list.iter().any(|item| match item {
            Element::Expr(e) | Element::Spread(e) => writes(e, name),
            Element::Hole => false,
        })
    };
    let is_target = |e: &Expr| matches!(&e.kind, ExprKind::Ident(n) if &**n == name) || writes(e, name);
    match &e.kind {
        ExprKind::Null
        | ExprKind::Bool(_)
        | ExprKind::Number(_)
        | ExprKind::BigInt(_)
        | ExprKind::String(_)
        | ExprKind::Regex(..)
        | ExprKind::Ident(_)
        | ExprKind::This
        | ExprKind::Function(_)
        | ExprKind::SuperMember(_)
        | ExprKind::NewTarget
        | ExprKind::ImportMeta
        | ExprKind::Yield(None) => false,
        ExprKind::Template(template) => any(&template.exprs),
        ExprKind::TaggedTemplate(tag, template) => writes(tag, name) || any(&template.exprs),
        ExprKind::Array(items) => elements(items),
        ExprKind::Object(props) => props.iter().any(|prop| {
            let key = match prop {
                Property::Value(key, ..)
                | Property::Method(key, _)
                | Property::Getter(key, _)
                | Property::Setter(key, _) => key,
                Property::Spread(e) => return writes(e, name),
            };
            let in_key = matches!(key, PropertyName::Computed(e) if writes(e, name));
            in_key || matches!(prop, Property::Value(_, value, _) if writes(value, name))
        }),
        // Sus claves calculadas se evalúan aquí. No merece la pena mirarlas.
        ExprKind::Class(_) => true,
        ExprKind::Unary(_, a)
        | ExprKind::PrivateIn(_, a)
        | ExprKind::Member(a, _)
        | ExprKind::PrivateMember(a, _)
        | ExprKind::SuperIndex(a)
        | ExprKind::Chain(a)
        | ExprKind::Optional(a)
        | ExprKind::YieldStar(a)
        | ExprKind::Await(a)
        | ExprKind::Yield(Some(a)) => writes(a, name),
        ExprKind::Update { target, .. } => is_target(target),
        ExprKind::Binary(_, a, b) | ExprKind::Logical(_, a, b) | ExprKind::Index(a, b) => {
            writes(a, name) || writes(b, name)
        }
        ExprKind::Assign(target, value) => pattern_writes(target, name) || writes(value, name),
        ExprKind::AssignOp(_, target, value) | ExprKind::AssignLogical(_, target, value) => {
            is_target(target) || writes(value, name)
        }
        ExprKind::Conditional(a, b, c) => writes(a, name) || writes(b, name) || writes(c, name),
        ExprKind::Call(callee, args) | ExprKind::New(callee, args) => writes(callee, name) || elements(args),
        ExprKind::SuperCall(args) => elements(args),
        ExprKind::Sequence(items) => any(items),
        ExprKind::ImportCall(source, options) => {
            writes(source, name) || options.as_ref().is_some_and(|e| writes(e, name))
        }
    }
}

pub(super) fn pattern_writes(pattern: &Pattern, name: &str) -> bool {
    let item_writes = |item: &PatternItem| {
        pattern_writes(&item.target, name) || item.default.as_ref().is_some_and(|e| writes(e, name))
    };
    match &pattern.kind {
        PatternKind::Ident(n) => &**n == name,
        PatternKind::Expr(e) => writes(e, name),
        PatternKind::Object(props, rest) => {
            props.iter().any(|p| matches!(&p.key, PropertyName::Computed(e) if writes(e, name)) || item_writes(&p.item))
                || rest.as_ref().is_some_and(|p| pattern_writes(p, name))
        }
        PatternKind::Array(items, rest) => {
            items.iter().flatten().any(item_writes) || rest.as_ref().is_some_and(|p| pattern_writes(p, name))
        }
    }
}
