//! La tabla de `Map` y de `Set`: búsqueda por resumen y recorrido en orden de inserción.
//!
//! Los elementos están en una lista, en orden, y una tabla aparte dice en qué puesto está cada clave. Borrar deja un hueco en la
//! lista. Se puede modificar mientras se recorre: cada elemento tiene un número que solo crece, y con él un recorrido encuentra
//! por dónde iba aunque la lista se haya compactado.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::key::spread;
use crate::memory::List;
use crate::{Forker, Trace, Tracer, Value};

const VACANT: u32 = u32::MAX;

struct Entry {
    number: u64,
    /// `Value::Empty` si se ha borrado.
    key: Value,
    value: Value,
}

/// Tabla con las claves en el orden en que se añadieron.
#[derive(Default)]
pub(crate) struct Table {
    entries: List<Entry>,
    /// Puestos de `entries`, con sondeo lineal. Su tamaño es una potencia de dos.
    buckets: List<u32>,
    live: usize,
    next_number: u64,
    /// Cambia cada vez que los elementos cambian de puesto.
    generation: u32,
}

/// Por dónde va un recorrido.
#[derive(Clone, Copy, Default)]
pub(crate) struct Cursor {
    generation: u32,
    position: usize,
    /// Número del último elemento visto, más uno.
    after: u64,
}

/// Dos claves iguales según `SameValueZero` tienen el mismo resumen: `1` y `1.0`, `0` y `-0`, todos los `NaN`.
fn hash(key: &Value) -> usize {
    let raw = match key {
        Value::Int(n) => f64::from(*n).to_bits(),
        Value::Number(n) if n.is_nan() => f64::NAN.to_bits(),
        Value::Number(n) => (n + 0.0).to_bits(),
        Value::String(text) => u64::from(text.hash_code()),
        Value::Object(object) => object.address() as u64,
        Value::Symbol(symbol) => symbol.address() as u64,
        Value::BigInt(n) => {
            let mut hasher = DefaultHasher::new();
            n.hash(&mut hasher);
            hasher.finish()
        }
        Value::Bool(b) => u64::from(*b) + 2,
        Value::Null => 1,
        Value::Undefined | Value::Empty => 0,
    };
    // Los números pequeños solo se distinguen en los bits altos.
    spread((raw ^ (raw >> 32)) as usize)
}

impl Table {
    pub(crate) fn len(&self) -> usize {
        self.live
    }

    fn find(&self, key: &Value) -> Option<(usize, usize)> {
        if self.buckets.is_empty() {
            return None;
        }
        let mask = self.buckets.len() - 1;
        let mut at = hash(key) & mask;
        loop {
            match self.buckets[at] {
                VACANT => return None,
                position if self.entries[position as usize].key.same_value_zero(key) => {
                    return Some((at, position as usize));
                }
                _ => at = (at + 1) & mask,
            }
        }
    }

    pub(crate) fn get(&self, key: &Value) -> Option<&Value> {
        self.find(key).map(|(_, position)| &self.entries[position].value)
    }

    pub(crate) fn has(&self, key: &Value) -> bool {
        self.find(key).is_some()
    }

    /// Añade o cambia. Devuelve el valor anterior, para soltarlo cuando la tabla ya no esté prestada.
    pub(crate) fn set(&mut self, key: Value, value: Value) -> Option<Value> {
        if let Some((_, position)) = self.find(&key) {
            return Some(std::mem::replace(&mut self.entries[position].value, value));
        }
        if (self.entries.len() + 1) * 4 > self.buckets.len() * 3 {
            self.rebuild();
        }
        // `-0` se guarda como `0`.
        let key = if key.as_number() == Some(0.0) { Value::Int(0) } else { key };
        self.place(hash(&key), self.entries.len() as u32);
        self.entries.push(Entry { number: self.next_number, key, value });
        self.next_number += 1;
        self.live += 1;
        None
    }

    /// Otra con las copias de lo mismo y en el mismo orden. Las claves que son objetos cambian de sitio en la tabla.
    pub(crate) fn fork(&self, forker: &mut Forker) -> Table {
        let mut copy = Table::default();
        for entry in self.entries.iter().filter(|entry| !entry.key.is_empty_marker()) {
            copy.set(forker.value(&entry.key), forker.value(&entry.value));
        }
        copy
    }

    fn place(&mut self, hash: usize, position: u32) {
        let mask = self.buckets.len() - 1;
        let mut at = hash & mask;
        while self.buckets[at] != VACANT {
            at = (at + 1) & mask;
        }
        self.buckets[at] = position;
    }

    fn rebuild(&mut self) {
        if self.live < self.entries.len() {
            self.entries.edit(|entries| entries.retain(|entry| !entry.key.is_empty_marker()));
            self.generation = self.generation.wrapping_add(1);
        }
        let capacity = ((self.live + 1) * 2).next_power_of_two().max(8);
        self.buckets.edit(|buckets| {
            buckets.clear();
            buckets.resize(capacity, VACANT);
        });
        for position in 0..self.entries.len() {
            self.place(hash(&self.entries[position].key), position as u32);
        }
    }

    /// Quita una clave y devuelve lo que había, si estaba.
    pub(crate) fn remove(&mut self, key: &Value) -> Option<(Value, Value)> {
        let (_, position) = self.find(key)?;
        // El puesto de la tabla se queda: una clave vacía no es igual a ninguna, y quitarlo cortaría el sondeo.
        let entry = &mut self.entries[position];
        self.live -= 1;
        Some((std::mem::replace(&mut entry.key, Value::Empty), std::mem::take(&mut entry.value)))
    }

    /// Quita todo y devuelve lo que había.
    pub(crate) fn clear(&mut self) -> impl Sized + use<> {
        self.live = 0;
        self.generation = self.generation.wrapping_add(1);
        self.buckets = List::default();
        std::mem::take(&mut self.entries)
    }

    /// El siguiente elemento de un recorrido.
    pub(crate) fn next(&self, cursor: &mut Cursor) -> Option<(Value, Value)> {
        if cursor.generation != self.generation {
            cursor.generation = self.generation;
            cursor.position = self.entries.partition_point(|entry| entry.number < cursor.after);
        }
        loop {
            let entry = self.entries.get(cursor.position)?;
            cursor.position += 1;
            cursor.after = entry.number + 1;
            if !entry.key.is_empty_marker() {
                return Some((entry.key.clone(), entry.value.clone()));
            }
        }
    }

    /// Las claves que hay ahora, en orden.
    pub(crate) fn keys(&self) -> Vec<Value> {
        self.entries.iter().filter(|entry| !entry.key.is_empty_marker()).map(|entry| entry.key.clone()).collect()
    }
}

impl Clone for Table {
    /// Copia sin los huecos.
    fn clone(&self) -> Table {
        let mut copy = Table::default();
        for entry in self.entries.iter().filter(|entry| !entry.key.is_empty_marker()) {
            copy.set(entry.key.clone(), entry.value.clone());
        }
        copy
    }
}

impl Trace for Table {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for entry in self.entries.iter() {
            entry.key.trace(tracer);
            entry.value.trace(tracer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_recorrido_aguanta_los_cambios() {
        let mut table = Table::default();
        for n in 0..100 {
            table.set(Value::Int(n), Value::Int(n));
        }
        let mut cursor = Cursor::default();
        let mut seen = Vec::new();
        while let Some((key, _)) = table.next(&mut cursor) {
            let Value::Int(n) = key else { unreachable!() };
            seen.push(n);
            // Borra el siguiente y añade otros, lo que obliga a compactar varias veces.
            table.remove(&Value::Int(n + 1));
            if n < 1000 {
                table.set(Value::Int(n + 1000), Value::Null);
            }
        }
        assert_eq!(seen[..3], [0, 2, 4]);
        assert_eq!(seen.len(), 100);
        assert!(seen.windows(2).all(|pair| pair[0] < pair[1]));
        let old = table.clear();
        drop(old);
        table.set(Value::from("nuevo"), Value::Null);
        assert!(table.next(&mut cursor).is_some() && table.next(&mut cursor).is_none());
    }

    #[test]
    fn claves_iguales() {
        let mut table = Table::default();
        table.set(Value::Number(-0.0), Value::Int(1));
        assert!(table.has(&Value::Int(0)) && matches!(table.keys()[..], [Value::Int(0)]));
        table.set(Value::Number(f64::NAN), Value::Int(2));
        assert!(table.has(&Value::Number(-f64::NAN)));
        table.set(Value::Number(7.0), Value::Int(3));
        assert!(table.set(Value::Int(7), Value::Int(4)).is_some());
        assert_eq!(table.len(), 3);
    }
}
