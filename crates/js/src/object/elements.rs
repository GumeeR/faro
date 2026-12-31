//! Propiedades con índice: lista densa cuando se puede, árbol cuando no.

use std::collections::BTreeMap;

use super::property::Slot;
use crate::key::PropertyKey;
use crate::memory::List;
use crate::shape::Attrs;
use crate::{Trace, Tracer, Value};

/// Huecos seguidos que se admiten en una lista densa antes de pasar al árbol.
const MAX_GAP: usize = 1024;

/// Valores de las claves que son índices de array. La representación está fijada para que la conozca el código máquina.
#[repr(C, u8)]
pub(crate) enum Elements {
    /// Todas tienen los mismos atributos: los de [`Attrs::ALL`], salvo que el objeto esté sellado o congelado.
    Dense(Dense),
    /// Cada una con los suyos. También es la forma de los arrays con grandes huecos.
    Sparse(BTreeMap<u32, (Slot, Attrs)>),
}

/// Lista con los huecos marcados con `Value::Empty`.
///
/// Quitar del principio solo avanza `start`: `cola.shift()` en bucle sería cuadrático si moviera el resto cada vez.
#[derive(Default)]
#[repr(C)]
pub(crate) struct Dense {
    pub(crate) data: List<Value>,
    pub(crate) start: usize,
}

impl Default for Elements {
    fn default() -> Elements {
        Elements::Dense(Dense::default())
    }
}

impl Trace for Elements {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Elements::Dense(dense) => dense.data.trace(tracer),
            Elements::Sparse(map) => map.values().for_each(|(slot, _)| slot.trace(tracer)),
        }
    }
}

impl Elements {
    /// Verdadero si es la lista vacía y sin memoria con la que empiezan todos los objetos.
    #[inline]
    pub(crate) fn is_blank(&self) -> bool {
        matches!(self, Elements::Dense(dense) if dense.data.capacity() == 0)
    }

    /// Lo suelta todo y se queda en una lista densa. Conserva su memoria si no tiene sitio para más de `max_room`, y devuelve para cuántos.
    #[inline(always)]
    pub(super) fn empty(&mut self, max_room: usize) -> usize {
        match self {
            Elements::Dense(dense) => {
                dense.start = 0;
                dense.data.empty(max_room, Value::is_heap)
            }
            Elements::Sparse(_) => {
                *self = Elements::default();
                0
            }
        }
    }

    #[inline(always)]
    pub(crate) fn dense(&self) -> Option<&Dense> {
        if let Elements::Dense(dense) = self { Some(dense) } else { None }
    }

    #[inline(always)]
    pub(crate) fn dense_mut(&mut self) -> Option<&mut Dense> {
        if let Elements::Dense(dense) = self { Some(dense) } else { None }
    }

    /// Convierte en árbol, con los atributos que tenían los elementos densos.
    pub(crate) fn make_sparse(&mut self, attrs: Attrs) -> &mut BTreeMap<u32, (Slot, Attrs)> {
        if let Elements::Dense(dense) = self {
            let map = dense
                .take()
                .into_iter()
                .enumerate()
                .filter(|(_, value)| !value.is_empty_marker())
                .map(|(i, value)| (i as u32, (Slot::Data(value), attrs)))
                .collect();
            *self = Elements::Sparse(map);
        }
        match self {
            Elements::Sparse(map) => map,
            Elements::Dense(_) => unreachable!("se acaba de convertir"),
        }
    }
}

impl From<Vec<Value>> for Dense {
    fn from(data: Vec<Value>) -> Dense {
        Dense { data: data.into(), start: 0 }
    }
}

impl Dense {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.data.len() - self.start
    }

    /// Un elemento que no es un hueco.
    #[inline(always)]
    pub(crate) fn stored(&self, index: usize) -> Option<&Value> {
        self.get(index).filter(|value| !value.is_empty_marker())
    }

    /// Un elemento, que puede ser un hueco.
    #[inline]
    pub(crate) fn get(&self, index: usize) -> Option<&Value> {
        self.data.get(self.start + index)
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut Value> {
        self.data.get_mut(self.start + index)
    }

    pub(crate) fn as_slice(&self) -> &[Value] {
        &self.data[self.start..]
    }

    /// Las claves de los elementos que hay.
    pub(crate) fn indices(&self) -> impl Iterator<Item = PropertyKey> {
        let present = (0..).zip(self.as_slice()).filter(|(_, value)| !value.is_empty_marker());
        present.map(|(index, _)| PropertyKey::Index(index))
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [Value] {
        &mut self.data[self.start..]
    }

    #[inline]
    pub(crate) fn push(&mut self, value: Value) {
        self.data.push(value);
    }

    pub(crate) fn extend(&mut self, items: Vec<Value>) {
        self.data.extend(items.into_iter());
    }

    pub(crate) fn pop(&mut self) -> Option<Value> {
        if self.len() == 0 { None } else { self.data.pop() }
    }

    pub(crate) fn shift(&mut self) -> Option<Value> {
        let first = std::mem::replace(self.data.get_mut(self.start)?, Value::Empty);
        self.start += 1;
        if self.start * 2 > self.data.len() {
            self.compact();
        }
        Some(first)
    }

    /// Verdadero si escribir en `index` no dejaría un hueco demasiado grande.
    pub(crate) fn accepts(&self, index: usize, array_length: usize) -> bool {
        let len = self.len();
        index <= len + MAX_GAP.max(len) || (index < array_length && array_length <= 1 << 22)
    }

    /// Escribe, rellenando con huecos si hace falta.
    pub(crate) fn set(&mut self, index: usize, value: Value) -> Option<Value> {
        if let Some(old) = self.get_mut(index) {
            return Some(std::mem::replace(old, value));
        }
        let at = self.start + index;
        if at > self.data.len() {
            self.data.edit(|data| data.resize(at, Value::Empty));
        }
        self.data.push(value);
        None
    }

    /// Añade huecos al final hasta llegar a `len`.
    pub(crate) fn pad(&mut self, len: usize) {
        if len > self.len() {
            let end = self.start + len;
            self.data.edit(|data| data.resize(end, Value::Empty));
        }
    }

    pub(crate) fn truncate(&mut self, len: usize) -> Vec<Value> {
        let end = self.start + len;
        if end < self.data.len() { self.data.edit(|data| data.split_off(end)) } else { Vec::new() }
    }

    /// Cambia `remove` elementos a partir de `at` por los de `insert`, y devuelve los quitados.
    pub(crate) fn splice(&mut self, at: usize, remove: usize, insert: &[Value]) -> Vec<Value> {
        let from = self.start + at;
        self.data.edit(|data| data.splice(from..from + remove, insert.iter().cloned()).collect())
    }

    /// Quita los huecos del final, que no hace falta guardar.
    pub(crate) fn trim(&mut self) {
        while self.len() > 0 && self.data.last().is_some_and(Value::is_empty_marker) {
            self.data.pop();
        }
    }

    pub(crate) fn take(&mut self) -> Vec<Value> {
        self.compact();
        self.data.take()
    }

    /// Quita de verdad lo que [`shift`](Dense::shift) solo ha saltado.
    fn compact(&mut self) {
        let start = std::mem::take(&mut self.start);
        self.data.edit(|data| _ = data.drain(..start));
    }

    /// Verdadero si no hay huecos.
    pub(crate) fn is_packed(&self) -> bool {
        !self.as_slice().iter().any(Value::is_empty_marker)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitar_del_principio_no_mueve_el_resto() {
        let mut dense = Dense::default();
        for i in 0..200_000 {
            dense.push(Value::Int(i));
        }
        for i in 0..200_000 {
            assert!(matches!(dense.shift(), Some(Value::Int(n)) if n == i));
            if i % 1000 == 0 {
                assert!(dense.get(3).is_none_or(|v| matches!(v, Value::Int(n) if *n == i + 4)));
                assert_eq!(dense.len(), 199_999 - i as usize);
            }
        }
        assert!(dense.shift().is_none() && dense.pop().is_none());
    }
}
