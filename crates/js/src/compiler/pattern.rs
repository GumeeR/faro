//! Desestructuración: `{a, b: [c]} = valor`, en declaraciones, parámetros y asignaciones.

use faro_js_syntax::ast::*;

use super::assign::{Reference, is_anonymous_function};
use super::blame::{Blame, next_token};
use super::emit::{Compiler, Label};
use super::names::Target;
use super::{CompileError, Result};
use crate::JsString;
use crate::code::{CAUGHT_VALUE, LOOP_VALUE, Near, OPTIONAL_ARGUMENT, Op, PATTERN_PART, Reg};
use crate::describe::is_constant;
use crate::key::PropertyKey;

/// Registros que ocupa un iterador: véase `Op::GetIterator`.
pub(super) const ITERATOR_REGISTERS: usize = 3;

/// Con más elementos que estos no merece la pena repetir el código para los arrays corrientes.
const MAX_UNPACK: usize = 16;

/// De dónde sale el valor que se reparte. Solo importa para contar que no se puede, y para eso cada caso es distinto en V8.
#[derive(Clone, Copy)]
pub(super) enum Origin<'e> {
    /// `var {a} = x`
    Declared(&'e Expr),
    /// `({a} = x)`
    Assigned(&'e Expr),
    /// Cada vuelta de un bucle.
    Loop,
    /// Lo que ha capturado un `catch`.
    Caught,
    /// Un argumento, que puede tener un valor por defecto.
    Argument { has_default: bool },
    /// Una parte de otro patrón que tiene este valor por defecto.
    Default(&'e Expr),
    /// Una propiedad de un patrón que no es parte de otro. Si falta, se cita el objeto entero.
    Property { key: &'e PropertyName, whole: Span },
    /// Cualquier otra parte de otro patrón.
    Nested,
}

impl<'e> Origin<'e> {
    /// El trozo del programa que sale en el mensaje si el valor es `undefined` o `null`.
    fn of_object(self, pattern: &Pattern) -> Span {
        match self {
            Origin::Declared(e) | Origin::Assigned(e) | Origin::Default(e) => e.span,
            Origin::Loop => LOOP_VALUE,
            Origin::Caught => CAUGHT_VALUE,
            Origin::Argument { has_default: true } => OPTIONAL_ARGUMENT,
            Origin::Argument { has_default: false } => nothing(pattern.span),
            Origin::Property { .. } | Origin::Nested => PATTERN_PART,
        }
    }

    /// Lo mismo, si no se puede recorrer. Las expresiones menos corrientes no se citan.
    fn of_array(self, pattern: &Pattern, source: &str) -> Span {
        use ExprKind::*;
        match self {
            Origin::Declared(e) => {
                let is_quoted = match &e.kind {
                    Null | Bool(_) | Number(_) | BigInt(_) | String(_) | Regex(..) => true,
                    Ident(_) | This | Object(_) => true,
                    Function(_) | Class(_) | New(..) | Conditional(..) | Await(_) | Yield(_) => true,
                    Unary(op, operand) => *op != UnaryOp::Plus || !matches!(operand.kind, Number(_)),
                    Call(callee, _) => matches!(callee.kind, Ident(_)),
                    _ => false,
                };
                // V8 busca lo que empieza justo donde el valor, y un paréntesis no es ninguna expresión.
                if is_quoted && start_of_value(source, pattern) == e.span.start { e.span } else { nothing(e.span) }
            }
            Origin::Default(e) if !matches!(e.kind, Object(_)) && !is_constant(e) => e.span,
            Origin::Property { key, whole } if pattern_key(key).is_some() => whole,
            Origin::Loop => LOOP_VALUE,
            _ => nothing(pattern.span),
        }
    }

    /// De dónde sale una propiedad de un patrón con este origen.
    fn property(self, pattern: &Pattern, prop: &'e PatternProperty) -> Origin<'e> {
        match (&prop.item.default, self) {
            (Some(default), _) => Origin::Default(default),
            (None, Origin::Property { .. } | Origin::Nested) => Origin::Nested,
            (None, _) => Origin::Property { key: &prop.key, whole: self.of_object(pattern) },
        }
    }
}

/// Lo que recorre un patrón de array.
struct Iterated {
    src: Reg,
    /// A quién culpar si no se puede.
    blame: Blame,
    /// Verdadero si se culpa al objeto del que ha salido, y no al propio valor.
    is_part: bool,
}

/// Destino de un trozo de un patrón ya evaluado, y a quién culpar si no se puede escribir en él.
struct Destination<'e> {
    reference: Reference<'e>,
    blame: Blame,
}

/// Dónde empieza lo que va detrás de `patrón =`, con sus paréntesis.
pub(super) fn start_of_value(source: &str, pattern: &Pattern) -> u32 {
    let equals = next_token(source, pattern.span.end);
    next_token(source, equals + 1)
}

/// Un trozo vacío del programa: el mensaje describe el valor.
fn nothing(span: Span) -> Span {
    Span { start: span.start, end: span.start }
}

impl Compiler<'_> {
    /// Reparte el valor de `src` en un patrón. Si `declares`, sus nombres son variables que reciben su primer valor.
    pub(super) fn bind_pattern(&mut self, pattern: &Pattern, src: Reg, declares: bool, origin: Origin<'_>) -> Result {
        self.check_depth()?;
        let mark = self.mark();
        match &pattern.kind {
            PatternKind::Ident(name) if declares => self.init_name(name, src),
            PatternKind::Ident(_) | PatternKind::Expr(_) => {
                if let Some(Destination { reference, blame }) = self.evaluate_target(pattern, None, declares)? {
                    self.store(reference, src, blame)?;
                }
            }
            PatternKind::Object(props, rest) => {
                let origin = if self.hides_expressions { Origin::Nested } else { origin };
                self.check_object(pattern, src, origin);
                self.object_pattern(props, rest.as_deref(), src, declares, |prop| origin.property(pattern, prop))?;
            }
            PatternKind::Array(items, rest) => {
                let at = match origin {
                    Origin::Declared(_) => start_of_value(&self.source.text, pattern),
                    Origin::Assigned(_) => self.blame_assignment(pattern.span).at,
                    Origin::Loop => pattern.span.end - 1,
                    Origin::Argument { .. } => self.start,
                    _ => pattern.span.start,
                };
                let origin = if self.hides_expressions { Origin::Nested } else { origin };
                let blame = Blame { at, span: origin.of_array(pattern, &self.source.text) };
                let is_part = matches!(origin, Origin::Property { key, .. } if pattern_key(key).is_some());
                self.array_pattern(Iterated { src, blame, is_part }, items, rest.as_deref(), declares)?;
            }
        }
        self.release(mark);
        Ok(())
    }

    /// Avisa de que se va a evaluar el valor que se reparte en un patrón.
    pub(super) fn will_unpack(&mut self, pattern: &Pattern, value: &Expr) {
        if matches!(pattern.kind, PatternKind::Array(..)) {
            self.will_iterate(value, value.span);
        }
    }

    /// Evalúa lo que hay que evaluar de un destino antes de leer su valor. `None` si no hay nada. Está en `at`, o donde empieza.
    fn evaluate_target<'e>(
        &mut self,
        pattern: &'e Pattern,
        at: Option<u32>,
        declares: bool,
    ) -> Result<Option<Destination<'e>>> {
        let (mut blame, reference) = match &pattern.kind {
            PatternKind::Ident(name) if !declares => {
                let blame = self.blame(pattern.span);
                self.positions.approach(at.unwrap_or(blame.at));
                (blame, self.name_reference(name)?)
            }
            PatternKind::Expr(e) => {
                let blame = self.blame(&**e);
                self.positions.approach(at.unwrap_or(blame.at));
                (blame, self.reference(e, &[])?)
            }
            _ => return Ok(None),
        };
        // Escribir en él no tiene posición propia: señala a lo último que se ha leído.
        blame.at = self.positions.current();
        Ok(Some(Destination { reference, blame }))
    }

    /// Da a un elemento el valor que está en `value`, que se puede modificar. `destination` es su destino, si se ha evaluado.
    fn bind_item(
        &mut self,
        item: &PatternItem,
        destination: Option<Destination<'_>>,
        value: Reg,
        declares: bool,
        origin: Origin<'_>,
    ) -> Result {
        if let Some(default) = &item.default {
            let skip = self.label();
            self.jump(Op::JumpNotUndefined { src: value, to: 0 }, skip);
            let name = match &item.target.kind {
                PatternKind::Ident(name) => Some(&**name),
                _ => None,
            };
            self.will_unpack(&item.target, default);
            self.named_value(default, name, value)?;
            self.place(skip);
        }
        match destination {
            Some(Destination { reference, blame }) => self.store(reference, value, blame),
            None => self.bind_pattern(&item.target, value, declares, origin),
        }
    }

    /// `undefined` y `null` no se pueden repartir, ni siquiera entre ninguna propiedad.
    fn check_object(&mut self, pattern: &Pattern, src: Reg, origin: Origin<'_>) {
        let PatternKind::Object(props, rest) = &pattern.kind else { return };
        // Una clave entre corchetes no se nombra, aunque se conozca.
        let first = props.first().and_then(|first| Some((static_name(&first.key)?, &first.item)));
        let (name, at, span) = match first {
            // V8 nombra en el error la primera propiedad que se iba a leer.
            Some((name, PatternItem { target, default })) => {
                let span = match (&target.kind, default) {
                    (PatternKind::Object(..), Some(default)) if !self.hides_expressions => default.span,
                    (PatternKind::Expr(_), _) | (_, Some(_)) => PATTERN_PART,
                    _ => origin.of_object(pattern),
                };
                if span == PATTERN_PART && !matches!(target.kind, PatternKind::Expr(_)) {
                    // Leer esa propiedad ya da el error, y antes de eso no se ejecuta nada.
                    return;
                }
                (name, target.span.start, span)
            }
            None => match origin {
                Origin::Property { key, whole } if rest.is_none() || !props.is_empty() => {
                    // Un índice tampoco se nombra.
                    let name =
                        pattern_key(key).filter(|name| !matches!(self.env.heap.key(name), PropertyKey::Index(_)));
                    (name.unwrap_or_else(JsString::empty), pattern.span.start, whole)
                }
                _ => {
                    let at = rest.as_ref().filter(|_| props.is_empty()).map_or(pattern.span, |rest| rest.span).start;
                    (JsString::empty(), at, origin.of_object(pattern))
                }
            },
        };
        let name = self.string_constant(name);
        self.emit_for(Op::CheckDestructure { src, name }, Blame { at, span });
    }

    fn object_pattern<'e>(
        &mut self,
        props: &'e [PatternProperty],
        rest: Option<&Pattern>,
        src: Reg,
        declares: bool,
        origin_of: impl Fn(&'e PatternProperty) -> Origin<'e>,
    ) -> Result {
        // Con `...resto` hay que recordar todas las claves que se han leído.
        let base = match rest {
            Some(_) => {
                let base = self.alloc_many(props.len() + 1)?;
                self.copy(base, src);
                Some(base)
            }
            None => None,
        };
        for (i, prop) in props.iter().enumerate() {
            let mark = self.mark();
            let slot = base.map(|base| base + 1 + i as Reg);
            let value = self.alloc()?;
            match (pattern_key(&prop.key), slot) {
                (Some(name), None) => {
                    let destination = self.evaluate_target(&prop.item.target, None, declares)?;
                    self.get_member(value, src, &name, prop.item.target.span)?;
                    self.bind_item(&prop.item, destination, value, declares, origin_of(prop))?;
                }
                (_, slot) => {
                    let key = slot.map_or_else(|| self.alloc(), Ok)?;
                    self.property_key(&prop.key, key)?;
                    let destination = self.evaluate_target(&prop.item.target, None, declares)?;
                    self.emit_for(Op::GetElem { dst: value, object: src, key }, prop.item.target.span);
                    self.bind_item(&prop.item, destination, value, declares, origin_of(prop))?;
                }
            }
            self.release(mark);
        }
        if let (Some(rest), Some(base)) = (rest, base) {
            let destination = self.evaluate_target(rest, None, declares)?;
            let value = self.alloc()?;
            let count = u16::try_from(props.len()).map_err(|_| CompileError::TooLarge)?;
            self.emit_for(Op::RestProps { dst: value, base, count }, rest.span);
            match destination {
                Some(Destination { reference, blame }) => self.store(reference, value, blame)?,
                None => self.bind_pattern(rest, value, declares, Origin::Nested)?,
            }
        }
        Ok(())
    }

    /// Deja en `dst` la clave de una propiedad, ya convertida.
    pub(super) fn property_key(&mut self, name: &PropertyName, dst: Reg) -> Result {
        match name {
            PropertyName::Computed(e) => {
                // V8 no busca en las claves la expresión que ha fallado: los errores de dentro describen el valor.
                let is_outer = std::mem::replace(&mut self.hides_expressions, true);
                self.expr(e, dst)?;
                self.emit_for(Op::ToPropertyKey { dst, src: dst }, &**e);
                self.hides_expressions = is_outer;
            }
            _ => self.load_string(dst, static_name(name).unwrap_or_else(JsString::empty)),
        }
        Ok(())
    }

    fn array_pattern(
        &mut self,
        iterated: Iterated,
        items: &[Option<PatternItem>],
        rest: Option<&Pattern>,
        declares: bool,
    ) -> Result {
        let Iterated { src, blame, is_part } = iterated;
        let end = self.label();
        let is_quiet = |item: &PatternItem| self.is_quiet(item, declares);
        if rest.is_none() && (1..=MAX_UNPACK).contains(&items.len()) && items.iter().flatten().all(is_quiet) {
            // Si es un array corriente, nada de lo que se hace aquí puede cambiarlo: se leen los elementos de una vez.
            let mark = self.mark();
            let first = self.alloc_many(items.len())?;
            let slow = self.label();
            self.copy(first, src);
            let unpacked = self.label();
            let count = items.len() as u16;
            self.jump(Op::UnpackArray { first, count, to: Near::ZERO }, unpacked);
            self.go(slow);
            self.place(unpacked);
            for (value, item) in (first..).zip(items) {
                if let Some(item) = item {
                    self.bind_item(item, None, value, declares, Origin::Nested)?;
                }
            }
            self.go(end);
            self.place(slow);
            self.release(mark);
        }
        let iter = self.alloc_many(ITERATOR_REGISTERS)?;
        let done = self.alloc()?;
        self.emit_for(Op::GetIterator { dst: iter, src, is_loop: true, is_part }, blame);
        self.emit(Op::LoadBool { dst: done, value: false });
        self.open_iteration(iter, false, Some(done));
        for item in items {
            let mark = self.mark();
            if let Some(item) = item {
                let value = self.alloc()?;
                let destination = self.evaluate_target(&item.target, None, declares)?;
                let at = destination.as_ref().map_or(item.target.span.start, |destination| destination.blame.at);
                self.take_next(iter, done, Some(value), Blame { at, ..blame })?;
                let origin = item.default.as_ref().map_or(Origin::Nested, Origin::Default);
                self.bind_item(item, destination, value, declares, origin)?;
            } else {
                self.take_next(iter, done, None, blame)?;
            }
            self.release(mark);
        }
        if let Some(rest) = rest {
            let dots = self.source.text.get(..rest.span.start as usize).and_then(|before| before.rfind("..."));
            let destination = self.evaluate_target(rest, dots.map(|at| at as u32), declares)?;
            let array = self.alloc()?;
            let value = self.alloc()?;
            self.emit(Op::NewArray { dst: array, first: 0, count: 0 });
            let finished = self.label();
            let next = self.label_here();
            self.jump(Op::JumpIf { src: done, to: 0 }, finished);
            self.emit(Op::LoadBool { dst: done, value: true });
            self.step(iter, Some(value), finished, blame)?;
            self.emit(Op::LoadBool { dst: done, value: false });
            self.emit(Op::Append { array, first: value, count: 1 });
            self.go(next);
            self.place(finished);
            match destination {
                Some(Destination { reference, blame }) => self.store(reference, array, blame)?,
                None => self.bind_pattern(rest, array, declares, Origin::Nested)?,
            }
        }
        let finished = self.label();
        self.close_iteration(finished)?;
        self.place(finished);
        let closed = self.label();
        self.jump(Op::JumpIf { src: done, to: 0 }, closed);
        self.close_iterator(iter, false)?;
        self.place(closed);
        self.place(end);
        Ok(())
    }

    /// Deja en `value` el siguiente elemento, o `undefined` si ya no quedan; sin registro, se lo salta. Mientras se avanza,
    /// `done` es verdadero: si el iterador falla no hay que cerrarlo.
    fn take_next(&mut self, iter: Reg, done: Reg, value: Option<Reg>, blame: Blame) -> Result {
        let (exhausted, end) = (self.label(), self.label());
        self.jump(Op::JumpIf { src: done, to: 0 }, exhausted);
        self.emit(Op::LoadBool { dst: done, value: true });
        self.step(iter, value, exhausted, blame)?;
        self.emit(Op::LoadBool { dst: done, value: false });
        self.go(end);
        self.place(exhausted);
        if let Some(dst) = value {
            self.emit(Op::LoadUndefined { dst });
        }
        self.place(end);
        Ok(())
    }

    /// Avanza un iterador: deja el elemento en `value`, si interesa, o salta a `exhausted`.
    pub(super) fn step(&mut self, iter: Reg, value: Option<Reg>, exhausted: Label, blame: Blame) -> Result {
        let func = self.alloc_many(2)?;
        self.jump_for(Op::IterNext { dst: value.unwrap_or(func), iter, to: Near::ZERO }, exhausted, blame);
        self.emit_for(Op::Call { dst: func, func, argc: 0 }, Blame::at(blame.at));
        let look = match value {
            Some(dst) => Op::IterResult { dst, result: func, to: Near::ZERO },
            None => Op::IterSkip { result: func, to: Near::ZERO },
        };
        self.jump_for(look, exhausted, blame);
        self.release(func);
        Ok(())
    }

    /// Verdadero si darle valor a este elemento no ejecuta nada que se pueda observar.
    fn is_quiet(&self, item: &PatternItem, declares: bool) -> bool {
        let PatternKind::Ident(name) = &item.target.kind else { return false };
        let is_local = match self.lookup(name) {
            Target::Register { kind, .. } | Target::Slot { kind, .. } => declares || kind.is_assignable(),
            _ => false,
        };
        let is_constant = |e: &Expr| {
            matches!(
                e.kind,
                ExprKind::Null | ExprKind::Bool(_) | ExprKind::Number(_) | ExprKind::String(_) | ExprKind::Function(_)
            ) || matches!(&e.kind, ExprKind::Array(items) if items.is_empty())
                || matches!(&e.kind, ExprKind::Object(props) if props.is_empty())
        };
        is_local && item.default.as_ref().is_none_or(is_constant)
    }
}

/// El texto de una clave que no hay que calcular.
pub(super) fn static_name(name: &PropertyName) -> Option<JsString> {
    match name {
        PropertyName::Ident(name) | PropertyName::BigInt(name) => Some(JsString::new(name)),
        PropertyName::String(text) => Some(JsString::from_utf16(text)),
        PropertyName::Number(n) => Some(crate::number::to_js_string(*n)),
        PropertyName::Computed(_) | PropertyName::Private(_) => None,
    }
}

/// La clave de una propiedad de un patrón, si se conoce. Que un texto vaya entre corchetes no cambia nada.
fn pattern_key(name: &PropertyName) -> Option<JsString> {
    match name {
        PropertyName::Computed(e) => match &e.kind {
            ExprKind::String(text) => Some(JsString::from_utf16(text)),
            ExprKind::Number(n) => Some(crate::number::to_js_string(*n)),
            _ => None,
        },
        _ => static_name(name),
    }
}

/// Verdadero si el patrón es un nombre y su valor inicial una función que toma ese nombre.
pub(super) fn inferred_name<'e>(pattern: &'e Pattern, value: &Expr) -> Option<&'e str> {
    match &pattern.kind {
        PatternKind::Ident(name) if is_anonymous_function(value) => Some(name),
        _ => None,
    }
}
