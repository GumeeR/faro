//! Propiedades con índice: lista densa cuando se puede, árbol cuando no.
//!
//! Están en [`Kind`], en el mismo sitio que los datos propios de las demás clases: un objeto corriente o un array no tiene datos, y una función, un nodo o un
//! `Map` casi nunca tienen propiedades con índice. Cuando uno de estos tiene alguna, va a [`Rare`](super::Rare).

use std::collections::BTreeMap;
use std::ops::Deref;

use super::property::Slot;
use super::{Flags, Kind, Object, Property};
use crate::key::PropertyKey;
use crate::memory::{self, List};
use crate::shape::{Attrs, Integrity};
use crate::{Trace, Tracer, Value};

/// Huecos seguidos que se admiten en una lista densa antes de pasar al árbol, si no son menos que los puestos que ya hay.
const MAX_GAP: usize = 1024;
/// De cada cuántos puestos tiene que estar ocupado uno para que una lista de más de [`MAX_GAP`] crezca dejando huecos.
const MAX_SPREAD: usize = 8;
/// Lo mismo para volver del árbol a una lista: con esto ocupa más o menos lo que él, y leerla cuesta mucho menos.
const SPREAD_TO_RETURN: usize = 4;
/// El [`Sparse::retry`] de un árbol que no puede volver a ser una lista.
const NEVER: u32 = u32::MAX;

/// Propiedades con índice, cada una con sus atributos. Apunta lo que ocupa.
#[derive(Default)]
pub(crate) struct ElementMap(BTreeMap<u32, (Slot, Attrs)>);

/// Lo que ocupa cada una en el árbol, más o menos: si llegan en orden, sus nodos se quedan a medio llenar.
const MAP_ENTRY: usize = 2 * size_of::<(u32, Slot, Attrs)>();

impl ElementMap {
    fn insert(&mut self, index: u32, property: (Slot, Attrs)) -> Option<Slot> {
        let old = self.0.insert(index, property);
        if old.is_none() {
            memory::add(MAP_ENTRY);
        }
        old.map(|(slot, _)| slot)
    }

    fn remove(&mut self, index: u32) -> Option<Slot> {
        let (slot, _) = self.0.remove(&index)?;
        memory::remove(MAP_ENTRY);
        Some(slot)
    }

    pub(super) fn pop_last(&mut self) -> Option<Slot> {
        let (_, (slot, _)) = self.0.pop_last()?;
        memory::remove(MAP_ENTRY);
        Some(slot)
    }

    /// Se las lleva todas.
    fn take(&mut self) -> BTreeMap<u32, (Slot, Attrs)> {
        memory::remove(self.0.len() * MAP_ENTRY);
        std::mem::take(&mut self.0)
    }
}

impl Deref for ElementMap {
    type Target = BTreeMap<u32, (Slot, Attrs)>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl FromIterator<(u32, (Slot, Attrs))> for ElementMap {
    fn from_iter<I: IntoIterator<Item = (u32, (Slot, Attrs))>>(items: I) -> ElementMap {
        let map: BTreeMap<_, _> = items.into_iter().collect();
        memory::add(map.len() * MAP_ENTRY);
        ElementMap(map)
    }
}

impl Drop for ElementMap {
    #[inline]
    fn drop(&mut self) {
        // Casi siempre está vacío.
        if !self.0.is_empty() {
            memory::remove(self.0.len() * MAP_ENTRY);
        }
    }
}

/// Lista con los huecos marcados con `Value::Empty`. Todos sus elementos tienen los mismos atributos: los de [`Attrs::ALL`], salvo que el objeto esté sellado o
/// congelado.
///
/// Quitar del principio solo avanza `start`: `cola.shift()` en bucle sería cuadrático si moviera el resto cada vez.
///
/// La representación está fijada para que la conozca el código máquina. Las cuentas son de 32 bits, como los índices.
#[derive(Default)]
#[repr(C)]
pub(crate) struct Dense {
    pub(crate) data: List<Value>,
    /// `length`, si es un array. Puede ser mayor que los elementos guardados: los que faltan son huecos.
    pub(crate) length: u32,
    pub(crate) start: u32,
}

/// Lo mismo cuando cada uno tiene sus atributos o hay grandes huecos. `length` está donde en [`Dense`]: el código máquina la lee sin mirar cuál de las dos es.
#[repr(C)]
pub(crate) struct Sparse {
    pub(crate) items: ElementMap,
    pub(crate) length: u32,
    /// Cuántos elementos tiene que haber para mirar si ya cabrían bien en una lista. Pasar de un lado a otro cuesta un paso por elemento: entre dos cambios
    /// tiene que haber crecido otro tanto. Es [`NEVER`] desde que alguno tiene atributos propios.
    pub(super) retry: u32,
}

/// Las propiedades con índice que guarda un objeto, para leerlas.
pub(super) enum Stored<'a> {
    /// Con los atributos de [`Object::dense_attrs`].
    List(&'a [Value]),
    Map(&'a ElementMap),
}

impl Trace for Sparse {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        trace_elements(&self.items, tracer);
    }
}

pub(super) fn trace_elements(items: &ElementMap, tracer: &mut Tracer<'_>) {
    items.values().for_each(|(slot, _)| slot.trace(tracer));
}

/// Los elementos de una lista, como árbol.
fn to_map(items: Vec<Value>, attrs: Attrs) -> ElementMap {
    let present = (0..).zip(items).filter(|(_, value)| !value.is_empty_marker());
    present.map(|(index, value)| (index, (Slot::Data(value), attrs))).collect()
}

/// Las claves de los elementos que hay en una lista.
fn indices(items: &[Value]) -> impl Iterator<Item = PropertyKey> {
    let present = (0..).zip(items).filter(|(_, value)| !value.is_empty_marker());
    present.map(|(index, _)| PropertyKey::Index(index))
}

/// Verdadero si se puede escribir en `index` sin que los huecos ocupen demasiado. `room` es para cuántos elementos hay sitio.
///
/// Los nombres de una enumeración de TypeScript van doblando: `1 << 24` serían 256 MB de huecos. Contar los ocupados cuesta un paso por puesto, así que solo
/// se hace cuando hay que pedir memoria, que cada vez es al menos el doble.
#[inline]
fn is_near(items: &[Value], room: usize, index: usize) -> bool {
    index <= items.len()
        || index <= items.len() + MAX_GAP.max(items.len())
            && (index < room || index <= MAX_GAP || has_at_least(index / MAX_SPREAD, items))
}

/// Verdadero si entre estos puestos hay al menos `wanted` ocupados.
#[inline(never)]
fn has_at_least(wanted: usize, items: &[Value]) -> bool {
    let mut found = 0;
    // A trozos: contar uno entero cuesta menos que mirar en cada puesto si ya bastan. Son de los que caben en la cuenta más pequeña, que es la más rápida.
    items.chunks(255).any(|chunk| {
        found += usize::from(chunk.iter().map(|value| u8::from(!value.is_empty_marker())).sum::<u8>());
        found >= wanted
    })
}

/// Escribe en el puesto `at`, rellenando con huecos si hace falta.
fn write(data: &mut List<Value>, at: usize, value: Value) -> Option<Value> {
    if let Some(old) = data.get_mut(at) {
        return Some(std::mem::replace(old, value));
    }
    if at > data.len() {
        data.pad(at, Value::Empty);
    }
    data.push(value);
    None
}

impl Default for Kind {
    /// La lista vacía y sin memoria con la que empiezan todos los objetos.
    #[inline(always)]
    fn default() -> Kind {
        Kind::Dense(Dense::default())
    }
}

impl Kind {
    #[inline(always)]
    pub(crate) fn dense(&self) -> Option<&Dense> {
        if let Kind::Dense(dense) = self { Some(dense) } else { None }
    }

    #[inline(always)]
    pub(crate) fn dense_mut(&mut self) -> Option<&mut Dense> {
        if let Kind::Dense(dense) = self { Some(dense) } else { None }
    }

    /// Un elemento que está en una lista. Leerlo no tiene más consecuencias: el de `arguments` que es la misma variable que un parámetro no está.
    #[inline(always)]
    pub(crate) fn listed(&self, index: usize) -> Option<&Value> {
        match self {
            Kind::Dense(dense) => dense.stored(index),
            Kind::Arguments(arguments) => arguments.items.get(index).filter(|value| !value.is_empty_marker()),
            _ => None,
        }
    }

    /// Se lleva las propiedades con índice. Las que no tenían atributos propios reciben estos.
    fn take_elements(&mut self, attrs: Attrs) -> ElementMap {
        match self {
            Kind::Dense(dense) => to_map(dense.take(), attrs),
            Kind::Sparse(sparse) => std::mem::take(&mut sparse.items),
            Kind::Arguments(arguments) => to_map(arguments.items.take(), attrs),
            Kind::Closure(_) | Kind::Native(_) | Kind::Typed(_) | Kind::Data(_) => ElementMap::default(),
        }
    }

    /// Las de un objeto corriente o un array, como árbol.
    fn make_sparse(&mut self, attrs: Attrs) -> Option<&mut Sparse> {
        if let Kind::Dense(dense) = self {
            let length = dense.length;
            let items = self.take_elements(attrs);
            let retry = 2 * items.len() as u32;
            *self = Kind::Sparse(Sparse { items, length, retry });
        }
        if let Kind::Sparse(sparse) = self { Some(sparse) } else { None }
    }
}

impl Sparse {
    /// Los elementos como lista, si ya hay bastantes para que compense. Deja el árbol vacío.
    #[inline(never)]
    fn take_dense(&mut self) -> Option<Dense> {
        let count = self.items.len();
        if count < self.retry as usize {
            return None;
        }
        self.retry = (count as u32).saturating_mul(2);
        let len = *self.items.last_key_value()?.0 as usize + 1;
        // Si la memoria anda justa, no es momento de pedir otra lista.
        if len > count * SPREAD_TO_RETURN || !memory::fits(2 * len * size_of::<Value>()) {
            return None;
        }
        let mut data = Vec::with_capacity(len);
        for (index, (slot, _)) in self.items.take() {
            data.resize(index as usize, Value::Empty);
            data.push(slot.value().cloned().unwrap_or(Value::Empty));
        }
        Some(Dense { data: data.into(), length: self.length, start: 0 })
    }

    /// Han desaparecido elementos.
    pub(super) fn shrunk(&mut self) {
        if self.retry != NEVER {
            self.retry = self.retry.min((self.items.len() as u32).saturating_mul(2));
        }
    }
}

impl Object {
    /// Cambia los datos internos. Las propiedades con índice se quedan.
    pub(crate) fn replace_kind(&self, kind: Kind) -> Kind {
        debug_assert!(!self.is_array(), "un array no puede tener otros datos");
        let mut old = self.0.kind.replace(kind);
        let elements = old.take_elements(self.dense_attrs());
        if !elements.is_empty() {
            self.rare().borrow_mut().elements = elements;
        }
        old
    }

    /// Lee sus propiedades con índice, estén donde estén. `read` no puede ejecutar JavaScript.
    #[inline]
    pub(super) fn with_stored<T>(&self, read: impl FnOnce(Stored<'_>) -> T) -> T {
        match &*self.kind() {
            Kind::Dense(dense) => return read(Stored::List(dense.as_slice())),
            Kind::Sparse(sparse) => return read(Stored::Map(&sparse.items)),
            Kind::Arguments(arguments) if !arguments.items.is_empty() => {
                return read(Stored::List(&arguments.items));
            }
            _ => {}
        }
        match self.existing_rare() {
            Some(rare) => read(Stored::Map(&rare.borrow().elements)),
            None => read(Stored::List(&[])),
        }
    }

    /// Una propiedad con índice.
    #[inline]
    pub(super) fn own_element(&self, index: u32) -> Option<Property> {
        let with_attrs = |value: &Value| Property::Data { value: value.clone(), attrs: self.dense_attrs() };
        if let Kind::Dense(dense) = &*self.kind() {
            return dense.stored(index as usize).map(with_attrs);
        }
        self.with_stored(|stored| match stored {
            Stored::List(items) => items.get(index as usize).filter(|value| !value.is_empty_marker()).map(with_attrs),
            Stored::Map(items) => items.get(&index).map(|(slot, attrs)| Property::from_slot(slot, *attrs)),
        })
    }

    pub(super) fn has_own_element(&self, index: u32) -> bool {
        self.with_stored(|stored| match stored {
            Stored::List(items) => items.get(index as usize).is_some_and(|value| !value.is_empty_marker()),
            Stored::Map(items) => items.contains_key(&index),
        })
    }

    /// Añade las claves de sus propiedades con índice: todas, o solo las enumerables. La lista viene vacía y con sitio para las demás.
    pub(super) fn add_index_keys(&self, keys: &mut Vec<PropertyKey>, only_enumerable: bool) {
        self.with_stored(|stored| match stored {
            Stored::List([]) => {}
            // Cerrar un objeto no quita que sus propiedades sean enumerables: las de una lista lo son siempre.
            Stored::List(items) => {
                keys.reserve_exact(items.len() + keys.capacity());
                keys.extend(indices(items));
            }
            Stored::Map(items) => {
                let wanted = items.iter().filter(|(_, (_, attrs))| !only_enumerable || attrs.is_enumerable());
                keys.extend(wanted.map(|(&index, _)| PropertyKey::Index(index)));
            }
        });
    }

    /// Verdadero si `object[index] = value` no puede hacer más que [poner el elemento](Object::put_own). Falso también si no se ve enseguida.
    #[inline(always)]
    pub(crate) fn is_simple_element(&self, index: u32) -> bool {
        const SPECIAL: Flags = Flags::NOT_EXTENSIBLE
            .with(Flags::FIXED_LENGTH)
            .with(Flags::PROTOTYPE)
            .with(Flags::CALLABLE)
            .with(Flags::EXOTIC_INDICES);
        !self.has_any_flag(SPECIAL) && self.is_plain() && self.is_free_element(index)
    }

    fn is_free_element(&self, index: u32) -> bool {
        // Si se puede cambiar el que hay. Nada si no hay ninguno.
        let writable = match &*self.kind() {
            Kind::Dense(dense) => dense.stored(index as usize).map(|_| true),
            Kind::Sparse(sparse) => {
                sparse.items.get(&index).map(|(slot, attrs)| *attrs == Attrs::ALL && slot.value().is_some())
            }
            _ => Some(false),
        };
        writable.unwrap_or_else(|| self.inherits_no_elements())
    }

    /// Crea o sustituye una propiedad con índice, sin comprobar si está permitido.
    pub(super) fn put_element(&self, index: u32, mut property: Property) {
        let attrs = self.dense_attrs();
        // Los datos de una función pueden estar prestados, porque se está ejecutando. Pero nunca son elementos.
        if self.is_callable() {
            return self.put_rare_element(index, property);
        }
        let mut kind = self.kind_mut();
        property = match property {
            Property::Data { value, attrs: own } if own == attrs => match &mut *kind {
                // Casi siempre.
                Kind::Dense(dense) if dense.accepts(index as usize) => {
                    let old = dense.set(index as usize, value);
                    if self.is_array() {
                        dense.length = dense.length.max(index + 1);
                    }
                    drop(kind);
                    drop(old);
                    return;
                }
                Kind::Arguments(arguments)
                    if is_near(&arguments.items, arguments.items.capacity(), index as usize)
                        && !self.has_rare_elements() =>
                {
                    let old = write(&mut arguments.items, index as usize, value);
                    drop(kind);
                    drop(old);
                    return;
                }
                _ => Property::Data { value, attrs: own },
            },
            property => property,
        };
        if let Some(sparse) = kind.make_sparse(attrs) {
            self.structure_changed();
            if self.is_array() {
                sparse.length = sparse.length.max(index + 1);
            }
            let property = property.into_slot();
            if property.1 != attrs || property.0.value().is_none() {
                sparse.retry = NEVER;
            }
            let old = sparse.items.insert(index, property);
            if old.is_none()
                && let Some(dense) = sparse.take_dense()
            {
                *kind = Kind::Dense(dense);
            }
            drop(kind);
            drop(old);
            return;
        }
        let items = kind.take_elements(attrs);
        drop(kind);
        if !items.is_empty() {
            self.rare().borrow_mut().elements = items;
        }
        self.put_rare_element(index, property);
    }

    /// Lo mismo en un objeto que no tiene dónde guardarlas.
    fn put_rare_element(&self, index: u32, property: Property) {
        self.structure_changed();
        let old = self.rare().borrow_mut().elements.insert(index, property.into_slot());
        drop(old);
    }

    fn has_rare_elements(&self) -> bool {
        self.existing_rare().is_some_and(|rare| !rare.borrow().elements.is_empty())
    }

    /// Quita una propiedad con índice, sin comprobar si está permitido.
    pub(super) fn remove_element(&self, index: u32) {
        if !self.is_callable() {
            let mut kind = self.kind_mut();
            let old = match &mut *kind {
                Kind::Dense(dense) => {
                    let old = dense.get_mut(index as usize).map(|value| std::mem::replace(value, Value::Empty));
                    dense.trim();
                    old.map(Slot::Data)
                }
                Kind::Sparse(sparse) => {
                    let old = sparse.items.remove(index);
                    sparse.shrunk();
                    old
                }
                Kind::Arguments(arguments) => {
                    let place = arguments.items.get_mut(index as usize);
                    place.map(|value| Slot::Data(std::mem::replace(value, Value::Empty)))
                }
                _ => None,
            };
            drop(kind);
            drop(old);
        }
        if let Some(rare) = self.existing_rare() {
            let old = rare.borrow_mut().elements.remove(index);
            drop(old);
        }
    }

    /// Quita a cada propiedad con índice lo que ya no se puede hacer con ella. Las de una lista no tienen atributos: los dice el objeto.
    pub(super) fn close_elements(&self, level: Integrity) {
        let restrict = |items: &mut ElementMap| {
            items.0.values_mut().for_each(|(_, attrs)| *attrs = level.restrict(*attrs));
        };
        if !self.is_callable()
            && let Kind::Sparse(sparse) = &mut *self.kind_mut()
        {
            restrict(&mut sparse.items);
            sparse.retry = NEVER;
        }
        if let Some(rare) = self.existing_rare() {
            restrict(&mut rare.borrow_mut().elements);
        }
    }
}

impl From<Vec<Value>> for Dense {
    /// Los elementos de un array.
    fn from(data: Vec<Value>) -> Dense {
        Dense { length: data.len() as u32, data: data.into(), start: 0 }
    }
}

impl Dense {
    /// Los que hay guardados, con sus huecos.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.data.len() - self.start as usize
    }

    /// Lo suelta todo. Conserva su memoria si no tiene sitio para más de `max_room`, y devuelve para cuántos.
    #[inline(always)]
    pub(super) fn empty(&mut self, max_room: usize) -> usize {
        (self.length, self.start) = (0, 0);
        self.data.empty(max_room, Value::is_heap)
    }

    /// Un elemento que no es un hueco.
    #[inline(always)]
    pub(crate) fn stored(&self, index: usize) -> Option<&Value> {
        self.get(index).filter(|value| !value.is_empty_marker())
    }

    /// Un elemento, que puede ser un hueco.
    #[inline]
    pub(crate) fn get(&self, index: usize) -> Option<&Value> {
        self.data.get(self.start as usize + index)
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut Value> {
        self.data.get_mut(self.start as usize + index)
    }

    pub(crate) fn as_slice(&self) -> &[Value] {
        &self.data[self.start as usize..]
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [Value] {
        &mut self.data[self.start as usize..]
    }

    #[inline]
    pub(crate) fn push(&mut self, value: Value) {
        if self.data.len() < self.data.capacity() {
            self.data.push(value);
        } else {
            self.push_growing(value);
        }
    }

    /// Va aparte para que quien añade no cargue con ello: pasa pocas veces.
    #[inline(never)]
    fn push_growing(&mut self, value: Value) {
        self.data.push(value);
    }

    pub(crate) fn extend(&mut self, items: Vec<Value>) {
        self.data.extend(items.into_iter());
    }

    pub(crate) fn pop(&mut self) -> Option<Value> {
        if self.len() == 0 { None } else { self.data.pop() }
    }

    pub(crate) fn shift(&mut self) -> Option<Value> {
        let first = std::mem::replace(self.data.get_mut(self.start as usize)?, Value::Empty);
        self.start += 1;
        if self.start as usize * 2 > self.data.len() {
            self.compact();
        }
        Some(first)
    }

    /// Verdadero si escribir en `index` no dejaría un hueco demasiado grande.
    fn accepts(&self, index: usize) -> bool {
        (index < self.length as usize && self.length <= 1 << 22)
            || is_near(self.as_slice(), self.data.capacity() - self.start as usize, index)
    }

    /// Escribe, rellenando con huecos si hace falta.
    pub(crate) fn set(&mut self, index: usize, value: Value) -> Option<Value> {
        write(&mut self.data, self.start as usize + index, value)
    }

    /// Añade huecos al final hasta llegar a `len`.
    pub(crate) fn pad(&mut self, len: usize) {
        if len > self.len() {
            let end = self.start as usize + len;
            self.data.edit(|data| data.resize(end, Value::Empty));
        }
    }

    pub(crate) fn truncate(&mut self, len: usize) -> Vec<Value> {
        let end = self.start as usize + len;
        if end < self.data.len() { self.data.edit(|data| data.split_off(end)) } else { Vec::new() }
    }

    /// Cambia `remove` elementos a partir de `at` por los de `insert`, y devuelve los quitados.
    pub(crate) fn splice(&mut self, at: usize, remove: usize, insert: &[Value]) -> Vec<Value> {
        let from = self.start as usize + at;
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
        self.data.edit(|data| _ = data.drain(..start as usize));
    }

    /// Verdadero si no hay huecos.
    pub(crate) fn is_packed(&self) -> bool {
        !self.as_slice().iter().any(Value::is_empty_marker)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Context;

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

    /// Las propiedades con índice de `source`, que da un objeto: cuántas están en una lista, contando los huecos, o nada si están en un árbol.
    fn listed(source: &str) -> Option<usize> {
        let mut ctx = Context::new();
        let Ok(Value::Object(object)) = ctx.eval(source) else { panic!("{source}") };
        match &*object.kind() {
            Kind::Dense(dense) => Some(dense.len()),
            Kind::Arguments(arguments) => Some(arguments.items.len()),
            _ => None,
        }
    }

    #[test]
    fn una_lista_tiene_que_estar_ocupada_en_parte() {
        for (source, expected) in [
            // De atrás adelante, de dos en dos y salteando poco, como siempre.
            ("const a = []; for (let i = 1024; i >= 0; i--) a[i] = i; a", Some(1025)),
            ("const a = new Array(50000); for (let i = 49999; i >= 0; i--) a[i] = i; a", Some(50000)),
            ("const a = []; for (let i = 0; i < 50000; i += 2) a[i] = i; a", Some(49999)),
            ("const a = {}; for (let i = 0; i < 50000; i += 7) a[i] = i; a", Some(49995)),
            // Doblando, o salteando mucho.
            ("const e = {}; for (let i = 0; i < 11; i++) e[1 << i] = i; e", Some(1025)),
            ("const e = {}; for (let i = 0; i < 12; i++) e[1 << i] = i; e", None),
            ("const e = []; for (let i = 0; i < 31; i++) e[1 << i] = i; e", None),
            ("const a = []; for (let i = 0; i < 50000; i += 500) a[i] = i; a", None),
            ("(function () { arguments[1000] = arguments[1900] = 1; return arguments; })()", Some(0)),
        ] {
            assert_eq!(listed(source), expected, "{source}");
        }
    }

    #[test]
    fn un_arbol_que_se_llena_vuelve_a_ser_una_lista() {
        for (source, expected) in [
            ("const a = []; a[2000] = 1; for (let i = 0; i < 2000; i++) a[i] = i; a", Some(2001)),
            ("const a = {}; for (let i = 9999; i >= 0; i--) a[i] = i; a", Some(10000)),
            (
                "const a = []; for (let i = 0; i < 1000; i++) a[i] = i; for (let i = 2500; i >= 1000; i--) a[i] = i; a",
                Some(2501),
            ),
            // El lejano ya no está.
            ("const a = {}; a[1e6] = 1; delete a[1e6]; a[0] = a[1] = 1; a", Some(2)),
            (
                "const a = []; for (let i = 0; i < 1e3; i++) a[i] = i; a[1e6] = 1; a.length = 10; for (let i = 10; i < 20; i++) a[i] = i; a",
                Some(20),
            ),
            // Con el lejano, no.
            ("const a = []; a[1e6] = 1; for (let i = 0; i < 2000; i++) a[i] = i; a", None),
            // En una lista todos tienen los mismos atributos.
            ("const a = []; Object.defineProperty(a, 5, { value: 1 }); for (let i = 0; i < 5; i++) a[i] = i; a", None),
            ("const a = { get 5() { return 1; } }; for (let i = 0; i < 5; i++) a[i] = i; a", None),
        ] {
            assert_eq!(listed(source), expected, "{source}");
        }
    }

    /// Poner y quitar el mismo no lleva cada vez todos de un lado a otro.
    #[test]
    fn un_arbol_no_va_y_viene() {
        let mut dense = Kind::Dense((0..1023).map(Value::Int).collect::<Vec<_>>().into());
        let sparse = dense.make_sparse(Attrs::ALL).unwrap();
        for _ in 0..10 {
            assert!(sparse.items.insert(2500, (Slot::Data(Value::Int(1)), Attrs::ALL)).is_none());
            assert!(sparse.take_dense().is_none());
            sparse.items.remove(2500);
            sparse.shrunk();
        }
        assert_eq!(sparse.retry, 2046);
    }
}
