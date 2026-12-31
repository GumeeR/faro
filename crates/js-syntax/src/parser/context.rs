//! Lo que el analizador recuerda mientras está dentro de una función, de una clase o de un posible patrón.

use std::collections::HashMap;

use crate::ScriptOptions;
use crate::ast::{Facts, FunctionKind, Span};
use crate::names::NameId;

/// Lo que cambia al entrar en una función.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct FunctionContext {
    /// Lo visto hasta ahora.
    pub(super) facts: Facts,
    /// `await` es un operador.
    pub(super) is_async: bool,
    /// `yield` es un operador.
    pub(super) is_generator: bool,
    /// Bloque `static`: `await` ni es un operador ni puede ser un nombre.
    pub(super) reserves_await: bool,
    /// Código de nivel superior de un módulo.
    pub(super) is_module_top: bool,
    /// Se están leyendo los parámetros, donde ni `await` ni `yield` pueden ser operadores.
    pub(super) in_params: bool,
    pub(super) allows_return: bool,
    pub(super) allows_new_target: bool,
    pub(super) allows_super_property: bool,
    pub(super) allows_super_call: bool,
    pub(super) forbids_arguments: bool,
    /// Bucles que rodean a la sentencia en curso.
    pub(super) loops: u32,
    /// Bucles y `switch`: adonde puede ir un `break` sin etiqueta.
    pub(super) breakables: u32,
    /// Primera de sus etiquetas en `Parser::labels`.
    pub(super) first_label: u32,
    /// Error que supone su nombre si es estricta.
    pub(super) strict_name: Option<Note>,
    /// Primer parámetro repetido.
    pub(super) duplicate_param: Option<Span>,
    /// Primer parámetro cuyo nombre no valdría en modo estricto.
    pub(super) strict_param: Option<Note>,
    /// Primer `await` o `yield` usado como operador desde que se abrió el último paréntesis que puede ser la lista de
    /// parámetros de una flecha.
    pub(super) suspension: Option<Note>,
    /// Primer `await` usado como nombre desde entonces: no puede salir en los parámetros de una flecha asíncrona.
    pub(super) await_name: Option<Span>,
}

impl FunctionContext {
    pub(super) fn script(options: &ScriptOptions) -> FunctionContext {
        FunctionContext {
            allows_new_target: options.allow_new_target,
            allows_super_property: options.allow_super_property,
            allows_super_call: options.allow_super_call,
            forbids_arguments: options.forbid_arguments,
            ..FunctionContext::default()
        }
    }

    pub(super) fn module() -> FunctionContext {
        FunctionContext { is_async: true, is_module_top: true, ..FunctionContext::default() }
    }

    /// Para cualquier función que no sea una flecha.
    pub(super) fn function(kind: FunctionKind, is_async: bool, is_generator: bool, labels: usize) -> FunctionContext {
        use FunctionKind::{Constructor, DerivedConstructor, FieldInit, Getter, Method, Setter, StaticBlock};
        FunctionContext {
            is_async,
            is_generator,
            reserves_await: kind == StaticBlock,
            allows_return: !matches!(kind, FieldInit | StaticBlock),
            allows_new_target: true,
            allows_super_property: matches!(
                kind,
                Method | Getter | Setter | Constructor | DerivedConstructor | FieldInit | StaticBlock
            ),
            allows_super_call: kind == DerivedConstructor,
            forbids_arguments: matches!(kind, FieldInit | StaticBlock),
            first_label: labels as u32,
            ..FunctionContext::default()
        }
    }

    /// Para el cuerpo de una flecha escrita en este contexto. `facts` es lo visto en sus parámetros.
    pub(super) fn arrow(&self, is_async: bool, facts: Facts, labels: usize) -> FunctionContext {
        FunctionContext {
            facts,
            is_async,
            allows_return: true,
            allows_new_target: self.allows_new_target,
            allows_super_property: self.allows_super_property,
            allows_super_call: self.allows_super_call,
            forbids_arguments: self.forbids_arguments,
            first_label: labels as u32,
            ..FunctionContext::default()
        }
    }
}

/// Error que se comunicará si al final resulta serlo.
#[derive(Debug, Clone, Copy)]
pub(super) struct Note {
    pub(super) span: Span,
    pub(super) message: &'static str,
}

/// Lo que tiene de irregular una expresión que puede acabar siendo un patrón, y que el árbol no puede contar.
///
/// Está vacío casi siempre. Solo tiene algo entre el final de un literal y el momento en que se sabe qué era.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Cover {
    /// Le impide ser una expresión: `{a = 1}`, o dos veces `__proto__: v`.
    pub(super) expression: Option<Note>,
    /// Le impide ser un patrón: `[(a = 1)]`, `[...a,]`.
    pub(super) pattern: Option<Note>,
    /// Le impide ser un parámetro, aunque pueda ser un destino de asignación: `[(a)]`.
    pub(super) binding: Option<Note>,
}

impl Cover {
    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.expression.is_none() && self.pattern.is_none() && self.binding.is_none()
    }

    /// Añade lo que tenía de irregular una parte. De cada clase se conserva el primer error.
    pub(super) fn absorb(&mut self, part: Cover) {
        self.expression = self.expression.or(part.expression);
        self.pattern = self.pattern.or(part.pattern);
        self.binding = self.binding.or(part.binding);
    }

    pub(super) fn not_an_expression(&mut self, span: Span, message: &'static str) {
        self.expression.get_or_insert(Note { span, message });
    }

    pub(super) fn not_a_pattern(&mut self, span: Span, message: &'static str) {
        self.pattern.get_or_insert(Note { span, message });
    }

    pub(super) fn not_a_binding(&mut self, span: Span, message: &'static str) {
        self.binding.get_or_insert(Note { span, message });
    }
}

/// Etiqueta de una sentencia que está abierta.
pub(super) struct Label {
    /// Lo que etiqueta es un bucle, y por tanto admite `continue`.
    pub(super) is_loop: bool,
}

/// Nombres privados de una clase abierta.
#[derive(Default)]
pub(super) struct ClassNames {
    pub(super) declared: HashMap<NameId, PrivateMember>,
    /// Los que se han usado, con el sitio de la primera vez: pueden declararse más abajo.
    pub(super) used: HashMap<NameId, Span>,
}

/// Con qué se ha declarado un nombre privado. Solo un `get` y un `set` pueden compartirlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrivateMember {
    Getter { is_static: bool },
    Setter { is_static: bool },
    Complete,
}
