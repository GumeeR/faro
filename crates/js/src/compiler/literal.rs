//! Arrays, objetos, plantillas y funciones escritos en el programa.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use faro_js_syntax::ast::*;

use super::assign::is_anonymous_function;
use super::blame::Blame;
use super::emit::Compiler;
use super::pattern::static_name;
use super::{CompileError, Result};
use crate::JsString;
use crate::code::{Literal, MethodKind, Op, Reg, Template as FunctionTemplate, Tree};
use crate::key::PropertyKey;

/// Cuántos valores se juntan en registros antes de pasarlos a un array o a un objeto.
const BATCH: usize = 32;

impl Compiler<'_> {
    pub(super) fn array(&mut self, items: &[Element], dst: Reg) -> Result {
        self.list(items, dst, None)
    }

    /// Los argumentos de una llamada, si alguno lleva `...`. `call` es el punto que señalan los errores de la llamada.
    pub(super) fn spread_args(&mut self, args: &[Element], dst: Reg, call: u32) -> Result {
        self.list(args, dst, Some(call))
    }

    fn list(&mut self, items: &[Element], dst: Reg, call: Option<u32>) -> Result {
        // Con un solo `...` al final, V8 llama a la función de otra manera, y se nota en los errores.
        let is_last_argument = call.is_some() && !spreads_early(items);
        // `dst` puede ser una variable que se menciona en los elementos.
        let array = self.alloc()?;
        // Un `...` al principio se evalúa antes de crear el array. Solo se nota en qué punto señala su error.
        let mut early = match items.first() {
            Some(Element::Spread(e)) if call.is_none() => {
                self.will_iterate(e, e.span);
                Some(self.operand(e)?)
            }
            _ => {
                self.skip_start();
                None
            }
        };
        let plain = |item: &Element| matches!(item, Element::Expr(_));
        let mut is_created = false;
        let mut rest = items;
        while !rest.is_empty() || !is_created {
            let mark = self.mark();
            let count = rest.iter().take(BATCH).take_while(|item| plain(item)).count();
            let first = self.alloc_many(count)?;
            for (dst, item) in (first..).zip(&rest[..count]) {
                if let Element::Expr(e) = item {
                    self.expr(e, dst)?;
                }
            }
            let count_reg = count as u16;
            if !is_created {
                self.emit(Op::NewArray { dst: array, first, count: count_reg });
                is_created = true;
            } else if count > 0 {
                self.emit(Op::Append { array, first, count: count_reg });
            }
            rest = &rest[count..];
            match rest.first() {
                Some(Element::Hole) => {
                    self.emit(Op::AppendHole { array });
                    rest = &rest[1..];
                }
                Some(Element::Spread(e)) => {
                    let src = match early.take() {
                        Some(src) => src,
                        None => {
                            if call.is_none() {
                                self.will_iterate(e, e.span);
                            }
                            self.operand(e)?
                        }
                    };
                    let blame = match call {
                        None => self.blame(e),
                        Some(at) if is_last_argument => Blame { at, span: e.span },
                        Some(_) => Blame::at(e.span.start),
                    };
                    self.emit_for(Op::AppendSpread { array, src, is_last_argument }, blame);
                    rest = &rest[1..];
                }
                _ => {}
            }
            self.release(mark);
        }
        self.copy(dst, array);
        self.release(array);
        Ok(())
    }

    pub(super) fn object(&mut self, props: &[Property], dst: Reg) -> Result {
        let object = self.alloc()?;
        if let Some((Property::Spread(e), rest)) = props.split_first() {
            // Como en los arrays, lo primero es evaluarlo.
            let src = self.operand(e)?;
            self.emit(Op::NewObject { dst: object });
            self.emit_for(Op::CopyProps { object, src }, e);
            self.release(object + 1);
            self.properties(object, rest)?;
            self.copy(dst, object);
            self.release(object);
            return Ok(());
        }
        self.skip_start();
        let mark = self.mark();
        // Las primeras propiedades, mientras sean corrientes, se crean todas a la vez con la forma ya hecha.
        let mut keys: Vec<PropertyKey> = Vec::new();
        for prop in props.iter().take(BATCH) {
            let Property::Value(name, value, _) = prop else { break };
            let Some(text) = static_name(name) else { break };
            let key = self.env.heap.key(&text);
            if matches!(key, PropertyKey::Index(_)) || is_proto(prop) || keys.contains(&key) {
                break;
            }
            let src = self.alloc()?;
            self.named_with(value, &text, src)?;
            keys.push(key);
        }
        let batched = keys.len();
        match u16::try_from(self.literals.len()) {
            Ok(literal) if batched > 0 => {
                self.literals.push(Literal::new(keys));
                self.emit(Op::NewLiteral { dst: object, first: mark, literal });
            }
            _ => {
                self.emit(Op::NewObject { dst: object });
                for (src, key) in (mark..).zip(keys) {
                    self.init_property(object, &key.text(), src)?;
                }
            }
        }
        self.release(mark);
        self.properties(object, &props[batched..])?;
        self.copy(dst, object);
        self.release(object);
        Ok(())
    }

    fn properties(&mut self, object: Reg, props: &[Property]) -> Result {
        let mark = self.mark();
        for prop in props {
            self.property(object, prop)?;
            self.release(mark);
        }
        Ok(())
    }

    fn property(&mut self, object: Reg, prop: &Property) -> Result {
        match prop {
            Property::Spread(e) => {
                self.positions.approach(self.blame(e).at);
                let src = self.operand(e)?;
                self.emit_unplaced(Op::CopyProps { object, src }, e.span);
            }
            Property::Value(_, value, _) if is_proto(prop) => {
                let src = self.operand(value)?;
                self.emit(Op::SetProto { object, src });
            }
            Property::Value(name, value, _) => match static_name(name) {
                Some(text) => {
                    let src = self.alloc()?;
                    self.named_with(value, &text, src)?;
                    self.init_property(object, &text, src)?;
                }
                None => {
                    let key = self.alloc()?;
                    self.property_key(name, key)?;
                    let src = self.alloc()?;
                    self.positions.approach(self.blame(value).at);
                    self.expr(value, src)?;
                    if is_anonymous_function(value) {
                        self.emit(Op::SetFunctionName { kind: MethodKind::ObjectMethod, func: src, key });
                    }
                    self.emit_unplaced(Op::InitElem { object, key, src }, value.span);
                }
            },
            Property::Method(name, f) => self.method(MethodKind::ObjectMethod, object, name, f)?,
            Property::Getter(name, f) => self.method(MethodKind::ObjectGetter, object, name, f)?,
            Property::Setter(name, f) => self.method(MethodKind::ObjectSetter, object, name, f)?,
        }
        Ok(())
    }

    /// Crea una propiedad corriente cuya clave se conoce.
    fn init_property(&mut self, object: Reg, name: &JsString, src: Reg) -> Result {
        match self.prop_cache(name) {
            Some(cache) => {
                self.emit(Op::InitProp { object, src, cache });
            }
            None => {
                let key = self.alloc()?;
                self.load_string(key, name.clone());
                self.emit(Op::InitElem { object, key, src });
                self.release(key);
            }
        }
        Ok(())
    }

    /// Define un método, un `get` o un `set` de un objeto o de una clase.
    pub(super) fn method(
        &mut self,
        kind: MethodKind,
        object: Reg,
        name: &PropertyName,
        function: &Rc<Function>,
    ) -> Result {
        let mark = self.mark();
        let key = self.alloc()?;
        self.property_key(name, key)?;
        let func = self.alloc()?;
        let text = static_name(name);
        let full_name = text.as_ref().map(|text| method_name(kind, text));
        self.make_function(function, full_name.unwrap_or_else(JsString::empty), func)?;
        if text.is_none() {
            self.emit(Op::SetFunctionName { kind, func, key });
        }
        if needs_home(function) {
            self.emit(Op::SetHome { func, home: object });
        }
        self.emit_for(Op::InitMethod { kind, object, key, func }, function.span);
        self.release(mark);
        Ok(())
    }

    fn named_with(&mut self, value: &Expr, name: &JsString, dst: Reg) -> Result {
        if is_anonymous_function(value) {
            self.named_value(value, Some(&name.to_std_string()), dst)
        } else {
            self.expr(value, dst)
        }
    }

    pub(super) fn template(&mut self, template: &Template, dst: Reg) -> Result {
        // Hay plantillas con miles de trozos: se van uniendo por tandas.
        let first = self.alloc()?;
        let mut count = 0u16;
        for (i, part) in template.parts.iter().enumerate() {
            if let Some(text) = part.cooked.as_deref()
                && !text.is_empty()
            {
                self.next_piece(first, &mut count)?;
                self.load_string(first + count - 1, JsString::from_utf16(text));
            }
            if let Some(e) = template.exprs.get(i) {
                self.next_piece(first, &mut count)?;
                let dst = first + count - 1;
                let mark = self.mark();
                let src = self.operand(e)?;
                self.release(mark);
                self.emit_unplaced(Op::ToText { dst, src }, e.span);
            }
        }
        match count {
            0 => self.load_string(dst, JsString::empty()),
            1 => self.copy(dst, first),
            _ => {
                self.emit_for(Op::Concat { dst, first, count }, template_span(template));
            }
        }
        self.release(first);
        Ok(())
    }

    /// Reserva el registro del siguiente trozo de una plantilla, uniendo antes los que haya si son muchos.
    fn next_piece(&mut self, first: Reg, count: &mut u16) -> Result {
        if usize::from(*count) == BATCH {
            self.emit(Op::Concat { dst: first, first, count: *count });
            self.release(first + 1);
            *count = 1;
        }
        *count += 1;
        if *count > 1 {
            self.alloc()?;
        }
        Ok(())
    }

    /// Crea una función escrita como expresión. `name` es el nombre que toma si no tiene.
    pub(super) fn function_value(&mut self, function: &Rc<Function>, name: Option<&str>, dst: Reg) -> Result {
        let name = function.name.as_deref().or(name).unwrap_or("");
        self.make_function(function, JsString::new(name), dst)
    }

    pub(super) fn make_function(&mut self, function: &Rc<Function>, name: JsString, dst: Reg) -> Result {
        let template = self.function_template(function, name)?;
        let index = self.add_function(template);
        self.emit(Op::MakeFunction { dst, index });
        Ok(())
    }

    pub(super) fn function_template(&self, function: &Rc<Function>, name: JsString) -> Result<FunctionTemplate> {
        Ok(FunctionTemplate {
            name,
            length: u32::try_from(function.length()).map_err(|_| CompileError::TooLarge)?,
            kind: function.kind,
            is_async: function.is_async,
            is_generator: function.is_generator,
            span: function.span,
            source: self.source.clone(),
            scope: self.scope.clone(),
            tree: RefCell::new(Some(Tree::of(function, &self.analysis))),
            code: OnceCell::new(),
            has_fields: false,
        })
    }
}

fn template_span(template: &Template) -> Span {
    match (template.exprs.first(), template.exprs.last()) {
        (Some(first), Some(last)) => Span { start: first.span.start, end: last.span.end },
        _ => Span::default(),
    }
}

/// `{__proto__: v}`, que cambia el prototipo en vez de crear una propiedad.
fn is_proto(prop: &Property) -> bool {
    match prop {
        Property::Value(PropertyName::Ident(name), _, false) => &**name == "__proto__",
        Property::Value(PropertyName::String(text), _, false) => text.iter().copied().eq("__proto__".encode_utf16()),
        _ => false,
    }
}

/// Verdadero si la función necesita saber en qué objeto está definida: usa `super`, o podría hacerlo un `eval`.
pub(super) fn needs_home(function: &Function) -> bool {
    let facts = &function.facts;
    facts.uses_super || facts.has_direct_eval || facts.inner_direct_eval
}

/// La propiedad `name` de un método: la de los accesos lleva delante `get` o `set`.
pub(super) fn method_name(kind: MethodKind, name: &JsString) -> JsString {
    let prefix = match kind {
        MethodKind::ObjectMethod | MethodKind::ClassMethod => return name.clone(),
        MethodKind::ObjectGetter | MethodKind::ClassGetter => "get ",
        MethodKind::ObjectSetter | MethodKind::ClassSetter => "set ",
    };
    JsString::new(prefix).concat(name).unwrap_or_else(|| name.clone())
}

/// Verdadero si hay algún `...` que no va al final.
pub(super) fn spreads_early(items: &[Element]) -> bool {
    items.iter().rev().skip(1).any(|item| matches!(item, Element::Spread(_)))
}
