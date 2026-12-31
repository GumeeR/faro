//! Lo que se sabe de cada registro de JavaScript en un punto del programa: de qué clase es su valor y dónde está.

use super::layout::tag;
use crate::Value;

/// Clase de un valor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ty {
    /// No se sabe.
    Any,
    Undefined,
    Null,
    Bool,
    Int,
    /// Un `Number`: aunque sea un entero, está guardado como decimal.
    Number,
    Text,
    Object,
}

impl Ty {
    /// El primer octeto de los valores de esta clase.
    pub fn tag(self) -> u32 {
        match self {
            Ty::Any => unreachable!("no se sabe cuál es"),
            Ty::Undefined => tag::UNDEFINED,
            Ty::Null => tag::NULL,
            Ty::Bool => tag::BOOL,
            Ty::Int => tag::INT,
            Ty::Number => tag::NUMBER,
            Ty::Text => tag::STRING,
            Ty::Object => tag::OBJECT,
        }
    }

    /// La de un valor. Las que no se tratan aparte dan `Any`.
    pub fn of(value: &Value) -> Ty {
        match value {
            Value::Undefined => Ty::Undefined,
            Value::Null => Ty::Null,
            Value::Bool(_) => Ty::Bool,
            Value::Int(_) => Ty::Int,
            Value::Number(_) => Ty::Number,
            Value::String(_) => Ty::Text,
            Value::Object(_) => Ty::Object,
            Value::Symbol(_) | Value::BigInt(_) | Value::Empty => Ty::Any,
        }
    }

    /// Verdadero si cambiar un valor así por otro puede exigir soltarlo.
    pub fn may_own(self) -> bool {
        matches!(self, Ty::Any | Ty::Text | Ty::Object)
    }

    /// Verdadero si el valor cabe en un registro del procesador.
    pub fn is_plain(self) -> bool {
        matches!(self, Ty::Bool | Ty::Int | Ty::Number)
    }
}

/// Dónde está el contenido de un valor. Su clase está siempre en la memoria, y al día.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Memory,
    /// En un registro de enteros: solo `Int` y `Bool`.
    X(u8),
    /// En uno de decimales: solo `Number`.
    D(u8),
    /// Es un entero que se conoce.
    Const(i32),
}

/// Lo que se sabe de un registro de JavaScript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Var {
    pub ty: Ty,
    pub place: Place,
    /// El contenido que hay en la memoria es viejo.
    pub dirty: bool,
}

impl Var {
    pub const UNKNOWN: Var = Var { ty: Ty::Any, place: Place::Memory, dirty: false };

    pub fn stored(ty: Ty) -> Var {
        Var { ty, place: Place::Memory, dirty: false }
    }
}

/// Registros de enteros en los que se guardan valores. Los conserva cualquier función a la que se llame.
pub(super) const INTS: std::ops::RangeInclusive<u8> = 23..=28;
/// Y los de decimales.
pub(super) const FLOATS: std::ops::RangeInclusive<u8> = 8..=15;

/// Un estado con solo los registros de los que se sabe algo, que son pocos. Cada función traducida tiene decenas de salidas, y casi ninguna llega a usarse.
#[derive(Debug)]
pub(super) struct Packed(Box<[(u8, Var)]>);

const _: () = assert!(super::MAX_REGISTERS <= 256);

impl Packed {
    /// El estado entero, de `size` registros.
    pub fn unpack(&self, size: usize) -> State {
        let mut state = State::unknown(size);
        self.0.iter().for_each(|(reg, var)| state.0[usize::from(*reg)] = *var);
        state
    }
}

/// Lo que se sabe de todos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct State(pub Box<[Var]>);

impl State {
    /// Verdadero si lo que se sabía antes sigue siendo cierto, aunque ahora se sepa más.
    pub fn still_describes(&self, now: &State) -> bool {
        self.0.iter().zip(&now.0).all(|(old, new)| {
            let is_type_right = old.ty == new.ty || (old.ty == Ty::Any && old.place == Place::Memory);
            // Guardar otra vez lo que ya está guardado no hace daño; lo contrario, sí.
            is_type_right && old.place == new.place && (old.dirty || !new.dirty)
        })
    }

    /// No se sabe nada: todo está en la memoria.
    pub fn unknown(size: usize) -> State {
        State(vec![Var::UNKNOWN; size].into())
    }

    /// Lo mismo en menos sitio, para guardarlo.
    pub fn pack(&self) -> Packed {
        let known = self.0.iter().enumerate().filter(|(_, var)| **var != Var::UNKNOWN);
        Packed(known.map(|(reg, var)| (reg as u8, *var)).collect())
    }

    /// Quién ocupa un registro del procesador.
    pub fn owner(&self, place: Place) -> Option<u16> {
        self.0.iter().position(|var| var.place == place).map(|at| at as u16)
    }

    /// Cuánto cuesta pasar de este estado a `other`, si se puede: cero si no hay que mirar ninguna clase ni perder lo que se sabe.
    pub fn distance(&self, other: &State, is_live: impl Fn(u16) -> bool) -> Option<u32> {
        let mut cost = 0;
        for (reg, (from, to)) in self.0.iter().zip(&other.0).enumerate() {
            if !is_live(reg as u16) {
                // Da igual qué haya, mientras se sepa si hay que soltarlo.
                if to.ty != Ty::Any && from.ty != to.ty && (from.ty.may_own() || to.ty.may_own()) {
                    return None;
                }
                continue;
            }
            if let Place::Const(n) = to.place
                && from.place != Place::Const(n)
            {
                return None;
            }
            cost += match (from.ty, to.ty) {
                (a, b) if a == b => 0,
                (_, Ty::Any) => 1,
                (Ty::Int, Ty::Number) => 1,
                _ => return None,
            };
        }
        Some(cost)
    }
}
