//! Leer y escribir los registros.
//!
//! Son las operaciones que más se repiten de todo el motor, y por eso hay varias maneras de escribir: con la clase del valor por
//! delante, el procesador se ahorra averiguarla.

use super::Frame;
use crate::Value;
use crate::code::Reg;

/// Cambia un registro por un valor de una clase conocida.
#[inline(always)]
pub(super) fn store(slot: &mut Value, value: Value) {
    let old = std::mem::replace(slot, value);
    // Casi siempre hay un número: soltar lo demás queda fuera del bucle.
    if old.is_heap() {
        drop_value(old);
    } else {
        std::mem::forget(old);
    }
}

#[inline(never)]
fn drop_value(value: Value) {
    drop(value);
}

/// Escribe un entero en un registro. Casi siempre había otro, y entonces basta con cambiar el número.
#[inline(always)]
pub(super) fn set_int(slot: &mut Value, n: i32) {
    match slot {
        Value::Int(place) => *place = n,
        _ => store(slot, Value::Int(n)),
    }
}

/// Escribe un número en un registro.
#[inline(always)]
pub(super) fn set_number(slot: &mut Value, n: f64) {
    match slot {
        Value::Number(place) => *place = n,
        _ => store(slot, Value::Number(n)),
    }
}

/// Escribe en un registro un valor que puede ser de cualquier clase.
///
/// Mirar antes qué clase es parece trabajo de más, pero evita copiar de una vez los 16 bytes de un valor que se acaba de
/// escribir por partes, la etiqueta por un lado y el contenido por otro. El procesador no puede juntar esas escrituras hasta
/// que llegan a la memoria, y esperar cuesta más que todo el resto de la instrucción.
#[inline(always)]
pub(super) fn set(slot: &mut Value, value: Value) {
    match value {
        Value::Int(n) => set_int(slot, n),
        Value::Number(n) => set_number(slot, n),
        Value::Object(object) => store(slot, Value::Object(object)),
        Value::Bool(b) => store(slot, Value::Bool(b)),
        Value::Undefined => store(slot, Value::Undefined),
        value => store(slot, value),
    }
}

/// Se lleva el valor de un registro que ya no hace falta. Un número se queda también donde estaba. Va por clases por lo mismo que [`set`].
#[inline(always)]
pub(super) fn take(slot: &mut Value) -> Value {
    match slot {
        Value::Int(n) => Value::Int(*n),
        Value::Number(n) => Value::Number(*n),
        other => std::mem::take(other),
    }
}

/// Copia un registro en otro.
#[inline(always)]
pub(super) fn copy(regs: &mut [Value], dst: Reg, src: Reg) {
    match &regs[usize::from(src)] {
        &Value::Int(n) => set_int(&mut regs[usize::from(dst)], n),
        &Value::Number(n) => set_number(&mut regs[usize::from(dst)], n),
        other => {
            let value = other.clone();
            set(&mut regs[usize::from(dst)], value);
        }
    }
}

#[inline(always)]
pub(super) fn is_true(value: &Value) -> bool {
    if let Value::Bool(b) = value { *b } else { value.to_boolean() }
}

/// Suelta los valores de unos registros que ya no se van a usar. Los números se dejan: no retienen nada.
#[inline(always)]
pub(super) fn clear(registers: &mut [Value]) {
    for value in registers {
        if value.is_heap() {
            *value = Value::Undefined;
        }
    }
}

/// Saca de la pila los registros de un marco que se detiene, hasta `live`, y limpia los demás.
pub(super) fn take_registers(stack: &mut Vec<Value>, frame: &Frame, live: Reg) -> Vec<Value> {
    let (base, live) = (frame.base as usize, usize::from(live));
    // Al continuar una función detenida se le da una pila para ella sola: se la vuelve a llevar entera, sin copiar nada.
    if base == 0 && frame.is_entry {
        let mut registers = std::mem::take(stack);
        registers.truncate(live);
        return registers;
    }
    let size = frame.code.as_ref().map_or(live, |code| usize::from(code.registers));
    let (kept, unused) = stack[base..base + size].split_at_mut(live);
    let mut registers = Vec::with_capacity(size);
    registers.extend(kept.iter_mut().map(std::mem::take));
    clear(unused);
    registers
}
