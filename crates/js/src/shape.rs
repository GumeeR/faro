//! Formas: qué propiedades tiene un objeto, en qué orden y en qué hueco está cada una.
//!
//! Los objetos creados igual comparten forma, y cada uno solo guarda sus valores. Añadir una propiedad lleva a otra
//! forma, y la transición se recuerda: `{x: 1, y: 2}` repetido un millón de veces recorre siempre las mismas tres. Con
//! eso, el código que lee `p.x` puede apuntarse «con la forma 17, `x` está en el hueco 0» y no volver a buscar.
//!
//! Los objetos que se usan como diccionarios (muchas claves, borrados) tienen una forma para ellos solos que se modifica
//! en el sitio. Y también los prototipos: solo hay uno de cada, y nadie volvería a pasar por las formas que dejaran atrás.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use crate::gc::Heap;
use crate::key::{PropertyKey, spread};
use crate::memory::{List, Reservation};

/// Hasta este número de propiedades se busca en fila, que es más rápido que cualquier tabla.
const LINEAR: usize = 8;
/// Con más propiedades que estas, un objeto deja de compartir forma.
const MAX_SHARED: usize = 512;
/// Con más transiciones que estas, las propiedades nuevas ya no crean formas compartidas.
const MAX_TRANSITIONS: usize = 1024;
/// Lo que ocupa una forma, con su puesto en las transiciones de otra.
const SHAPE_BYTES: usize = 256;

/// Atributos de una propiedad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Attrs(u8);

impl Attrs {
    /// Se puede cambiar su valor.
    pub const WRITABLE: Attrs = Attrs(1);
    /// Aparece en `for…in` y `Object.keys`.
    pub const ENUMERABLE: Attrs = Attrs(2);
    /// Se puede borrar y redefinir.
    pub const CONFIGURABLE: Attrs = Attrs(4);
    /// Tiene `get` o `set` en lugar de valor.
    pub(crate) const ACCESSOR: Attrs = Attrs(8);
    /// Hueco de una propiedad borrada en modo diccionario.
    const DELETED: Attrs = Attrs(16);

    /// Ninguno: ni escribir, ni enumerar, ni configurar.
    pub const NONE: Attrs = Attrs(0);
    /// Los de una asignación normal.
    pub const ALL: Attrs = Attrs(7);
    /// Los de los métodos predefinidos: todo menos aparecer al enumerar.
    pub const HIDDEN: Attrs = Attrs(5);
    /// Los de `length` y `name` en las funciones.
    pub const READONLY: Attrs = Attrs(4);

    /// Verdadero si tiene todos los de `other`.
    #[inline]
    pub const fn has(self, other: Attrs) -> bool {
        self.0 & other.0 == other.0
    }

    /// Añade los de `other`.
    pub const fn with(self, other: Attrs) -> Attrs {
        Attrs(self.0 | other.0)
    }

    /// Quita los de `other`.
    pub const fn without(self, other: Attrs) -> Attrs {
        Attrs(self.0 & !other.0)
    }

    pub(crate) fn when(self, condition: bool) -> Attrs {
        if condition { self } else { Attrs::NONE }
    }

    /// Verdadero si se puede cambiar su valor.
    pub const fn is_writable(self) -> bool {
        self.has(Attrs::WRITABLE)
    }

    /// Verdadero si aparece al enumerar.
    pub const fn is_enumerable(self) -> bool {
        self.has(Attrs::ENUMERABLE)
    }

    /// Verdadero si se puede borrar y redefinir.
    pub const fn is_configurable(self) -> bool {
        self.has(Attrs::CONFIGURABLE)
    }

    /// Verdadero si tiene `get` o `set` en lugar de valor.
    pub const fn is_accessor(self) -> bool {
        self.has(Attrs::ACCESSOR)
    }
}

/// Forma de un objeto. La propiedad que ocupa el puesto `i` guarda su valor en el hueco `i`.
pub(crate) struct Shape {
    /// Identifica a la forma en las cachés. Las exclusivas valen 0: el número lo lleva el objeto, porque cambian.
    pub(crate) id: u64,
    layout: Rc<Layout>,
    /// Cuántas propiedades de `layout` son de esta forma.
    count: Cell<u32>,
    is_dictionary: bool,
    transitions: RefCell<Transitions>,
    /// La mayor cantidad de huecos que ha llegado a tener un objeto que empezó con esta forma.
    expected: Cell<u8>,
    _memory: Reservation,
}

/// Lista de propiedades. Una forma y las que salen de ella añadiendo propiedades comparten la misma lista, y cada una mira
/// solo su principio; así, encadenar `n` propiedades ocupa `n` y no `n²`.
#[derive(Default)]
struct Layout {
    entries: RefCell<List<Entry>>,
    index: RefCell<KeyIndex>,
    deleted: Cell<u32>,
}

#[derive(Clone)]
struct Entry {
    key: PropertyKey,
    attrs: Attrs,
}

/// Cómo se pasa de una forma a otra.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Transition {
    Add(PropertyKey, Attrs),
    /// La propiedad del puesto dado cambia de atributos.
    Change(u32, Attrs),
    /// Se cierra el objeto entero.
    Close(Integrity),
}

/// Las formas que salen de una. Casi siempre hay una sola: los objetos que se crean en un sitio se llenan todos en el mismo orden, y entonces basta con
/// comparar.
#[derive(Default)]
enum Transitions {
    #[default]
    None,
    One(Transition, Rc<Shape>),
    Many(HashMap<Transition, Rc<Shape>, BuildHasherDefault<KeyHasher>>),
}

impl Transitions {
    fn get(&self, by: &Transition) -> Option<&Rc<Shape>> {
        match self {
            Transitions::None => None,
            Transitions::One(only, next) => (only == by).then_some(next),
            Transitions::Many(all) => all.get(by),
        }
    }

    /// La que añade una propiedad.
    #[inline]
    fn get_add(&self, key: &PropertyKey, attrs: Attrs) -> Option<&Rc<Shape>> {
        match self {
            Transitions::One(Transition::Add(only, with), next) if only == key && *with == attrs => Some(next),
            Transitions::Many(all) => all.get(&Transition::Add(key.clone(), attrs)),
            _ => None,
        }
    }

    fn insert(&mut self, by: Transition, next: Rc<Shape>) {
        *self = match std::mem::take(self) {
            Transitions::None => Transitions::One(by, next),
            Transitions::One(first, to) => Transitions::Many(HashMap::from_iter([(first, to), (by, next)])),
            Transitions::Many(mut all) => {
                all.insert(by, next);
                Transitions::Many(all)
            }
        };
    }

    fn len(&self) -> usize {
        match self {
            Transitions::None => 0,
            Transitions::One(..) => 1,
            Transitions::Many(all) => all.len(),
        }
    }

    fn for_each(&self, mut visit: impl FnMut(&Rc<Shape>)) {
        match self {
            Transitions::None => {}
            Transitions::One(_, next) => visit(next),
            Transitions::Many(all) => all.values().for_each(visit),
        }
    }

    fn retain(&mut self, keep: impl Fn(&Rc<Shape>) -> bool) {
        match self {
            Transitions::One(_, next) if !keep(next) => *self = Transitions::None,
            Transitions::Many(all) => all.retain(|_, next| keep(next)),
            _ => {}
        }
    }
}

/// Resumen de una transición. Sus partes son direcciones y números pequeños que no elige la página, así que basta con repartir los bits.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&byte| self.write_u64(u64::from(byte)));
    }

    fn write_u8(&mut self, n: u8) {
        self.write_u64(u64::from(n));
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }

    fn write_isize(&mut self, n: isize) {
        self.write_u64(n as u64);
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    fn finish(&self) -> u64 {
        // La tabla usa los bits de los dos extremos.
        self.0 ^ (self.0 >> 32)
    }
}

/// Hasta dónde se cierra un objeto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Integrity {
    /// `Object.preventExtensions`: no admite propiedades nuevas. Las que hay no cambian, pero la forma sí: una caché que
    /// recuerde cómo añadir una propiedad no puede valer para este objeto.
    Closed,
    /// `Object.seal`: además, ninguna se puede borrar ni redefinir.
    Sealed,
    /// `Object.freeze`: además, ninguna se puede escribir.
    Frozen,
}

impl Integrity {
    /// Atributos que le quedan a una propiedad.
    pub(crate) fn restrict(self, attrs: Attrs) -> Attrs {
        match self {
            Integrity::Closed => attrs,
            Integrity::Frozen if !attrs.is_accessor() => attrs.without(Attrs::CONFIGURABLE).without(Attrs::WRITABLE),
            Integrity::Sealed | Integrity::Frozen => attrs.without(Attrs::CONFIGURABLE),
        }
    }
}

impl Shape {
    /// Forma sin propiedades, de la que salen las demás.
    pub(crate) fn root(heap: &Heap) -> Rc<Shape> {
        Rc::new(Shape::shared(heap, Rc::default(), 0))
    }

    /// Forma exclusiva sin propiedades.
    pub(crate) fn empty_dictionary() -> Rc<Shape> {
        Rc::new(Shape::exclusive(Layout::default(), 0))
    }

    fn exclusive(layout: Layout, count: usize) -> Shape {
        Shape { is_dictionary: true, ..Shape::build(0, Rc::new(layout), count) }
    }

    fn shared(heap: &Heap, layout: Rc<Layout>, count: usize) -> Shape {
        Shape::build(heap.unique_id(), layout, count)
    }

    fn build(id: u64, layout: Rc<Layout>, count: usize) -> Shape {
        Shape {
            id,
            layout,
            count: Cell::new(count as u32),
            is_dictionary: false,
            transitions: RefCell::default(),
            expected: Cell::new(0),
            _memory: Reservation::new(SHAPE_BYTES),
        }
    }

    /// Otra igual, para los objetos de otro mundo. Comparten la lista de propiedades: la primera que la cambie se hace la suya.
    pub(crate) fn fork(&self, heap: &Heap) -> Rc<Shape> {
        let id = if self.is_dictionary { 0 } else { heap.unique_id() };
        let shape = Shape { is_dictionary: self.is_dictionary, ..Shape::build(id, self.layout.clone(), self.count()) };
        shape.expected.set(self.expected.get());
        Rc::new(shape)
    }

    /// Ella misma, o una copia si su lista la usa también otra. Hay que pasar por aquí antes de cambiar una exclusiva en el sitio.
    #[inline]
    fn alone(self: &Rc<Shape>) -> Rc<Shape> {
        debug_assert!(self.is_dictionary);
        if Rc::strong_count(&self.layout) == 1 { self.clone() } else { self.detach() }
    }

    #[cold]
    fn detach(&self) -> Rc<Shape> {
        let layout = self.layout.prefix(self.count(), |attrs| attrs);
        layout.deleted.set(self.layout.deleted.get());
        // Las claves están en los mismos puestos, así que la tabla también vale.
        layout.index.replace(self.layout.index.borrow().duplicate());
        Rc::new(Shape::exclusive(layout, self.count()))
    }

    /// Número de puestos, contando los de propiedades borradas.
    #[inline]
    pub(crate) fn count(&self) -> usize {
        self.count.get() as usize
    }

    pub(crate) fn is_dictionary(&self) -> bool {
        self.is_dictionary
    }

    /// Huecos que conviene reservar al crear un objeto con esta forma.
    #[inline]
    pub(crate) fn expected(&self) -> usize {
        usize::from(self.expected.get())
    }

    pub(crate) fn expect(&self, slots: usize) {
        self.expected.set(self.expected.get().max(slots.min(32) as u8));
    }

    /// Puesto y atributos de una propiedad.
    pub(crate) fn lookup(&self, key: &PropertyKey) -> Option<(usize, Attrs)> {
        let entries = self.layout.entries.borrow();
        let count = self.count();
        let at = if count <= LINEAR {
            entries[..count].iter().position(|e| e.key == *key && !e.attrs.has(Attrs::DELETED))?
        } else {
            self.layout.index.borrow_mut().find(&entries, key).filter(|&at| at < count)?
        };
        Some((at, entries[at].attrs))
    }

    /// Los atributos de la propiedad de un puesto.
    #[inline]
    pub(crate) fn attrs(&self, at: usize) -> Attrs {
        self.layout.entries.borrow()[at].attrs
    }

    /// Recorre las propiedades en orden de creación.
    pub(crate) fn for_each(&self, mut visit: impl FnMut(usize, &PropertyKey, Attrs)) {
        let entries = self.layout.entries.borrow();
        for (at, entry) in entries[..self.count()].iter().enumerate() {
            if !entry.attrs.has(Attrs::DELETED) {
                visit(at, &entry.key, entry.attrs);
            }
        }
    }

    fn transition(self: &Rc<Shape>, by: Transition, make: impl FnOnce() -> Shape) -> Rc<Shape> {
        debug_assert!(!self.is_dictionary);
        if let Some(next) = self.transitions.borrow().get(&by) {
            return next.clone();
        }
        let next = Rc::new(make());
        self.transitions.borrow_mut().insert(by, next.clone());
        next
    }

    /// La forma de un objeto literal con estas claves. Las claves están escritas en el programa, así que no pueden crecer sin fin y no
    /// cuentan para [`MAX_TRANSITIONS`]. Con demasiadas propiedades sale una exclusiva: cada objeto necesita [la suya](Shape::for_object).
    pub(crate) fn literal(self: &Rc<Shape>, heap: &Heap, keys: &[PropertyKey]) -> Rc<Shape> {
        keys.iter().fold(self.clone(), |shape, key| {
            let is_shared = !shape.is_dictionary && shape.count() < MAX_SHARED;
            if is_shared { shape.follow(heap, key, Attrs::ALL) } else { shape.add(heap, key, Attrs::ALL) }
        })
    }

    /// La forma para un objeto nuevo: ella misma si se comparte, o una copia si es de las que solo puede tener un objeto.
    #[inline]
    pub(crate) fn for_object(self: &Rc<Shape>) -> Rc<Shape> {
        if self.is_dictionary {
            return Rc::new(Shape::exclusive(self.layout.prefix(self.count(), |a| a), self.count()));
        }
        self.clone()
    }

    /// La forma que resulta de añadir una propiedad que no está.
    pub(crate) fn add(self: &Rc<Shape>, heap: &Heap, key: &PropertyKey, attrs: Attrs) -> Rc<Shape> {
        let count = self.count();
        if self.is_dictionary {
            let own = self.alone();
            own.layout.push(key, attrs);
            own.count.set(count as u32 + 1);
            return own;
        }
        if let Some(next) = self.transitions.borrow().get_add(key, attrs) {
            return next.clone();
        }
        if count >= MAX_SHARED || self.transitions.borrow().len() >= MAX_TRANSITIONS {
            return self.to_dictionary().add(heap, key, attrs);
        }
        self.follow(heap, key, attrs)
    }

    /// Añade una propiedad a una forma compartida.
    fn follow(self: &Rc<Shape>, heap: &Heap, key: &PropertyKey, attrs: Attrs) -> Rc<Shape> {
        let count = self.count();
        self.transition(Transition::Add(key.clone(), attrs), || {
            // Si otra forma ya ha seguido esta lista por otro camino, hace falta una copia.
            let is_last = self.layout.entries.borrow().len() == count;
            let layout = if is_last { self.layout.clone() } else { Rc::new(self.layout.prefix(count, |a| a)) };
            layout.push(key, attrs);
            Shape::shared(heap, layout, count + 1)
        })
    }

    /// La forma que resulta de cambiar los atributos de la propiedad del puesto `at`.
    pub(crate) fn change(self: &Rc<Shape>, heap: &Heap, at: usize, attrs: Attrs) -> Rc<Shape> {
        if self.is_dictionary {
            let own = self.alone();
            own.layout.entries.borrow_mut()[at].attrs = attrs;
            return own;
        }
        if self.transitions.borrow().len() >= MAX_TRANSITIONS {
            return self.to_dictionary().change(heap, at, attrs);
        }
        self.transition(Transition::Change(at as u32, attrs), || {
            let layout = self.layout.prefix(self.count(), |a| a);
            layout.entries.borrow_mut()[at].attrs = attrs;
            Shape::shared(heap, Rc::new(layout), self.count())
        })
    }

    /// La forma que resulta de cerrar el objeto.
    pub(crate) fn close(self: &Rc<Shape>, heap: &Heap, level: Integrity) -> Rc<Shape> {
        if self.is_dictionary {
            let own = self.alone();
            for entry in own.layout.entries.borrow_mut().iter_mut() {
                // Los nombres privados no son propiedades: congelar un objeto no los afecta.
                if !entry.key.is_private() && !entry.attrs.has(Attrs::DELETED) {
                    entry.attrs = level.restrict(entry.attrs);
                }
            }
            return own;
        }
        self.transition(Transition::Close(level), || {
            let layout = self.layout.prefix(self.count(), |attrs| level.restrict(attrs));
            Shape::shared(heap, Rc::new(layout), self.count())
        })
    }

    /// La forma que resulta de cambiar de una vez los atributos de muchas propiedades. No se recuerda el camino: es cosa de un solo objeto.
    pub(crate) fn change_all(self: &Rc<Shape>, heap: &Heap, attrs: impl Fn(&PropertyKey, Attrs) -> Attrs) -> Rc<Shape> {
        let own = if self.is_dictionary {
            self.alone()
        } else {
            Rc::new(Shape::shared(heap, Rc::new(self.layout.prefix(self.count(), |a| a)), self.count()))
        };
        for entry in own.layout.entries.borrow_mut().iter_mut() {
            if !entry.key.is_private() && !entry.attrs.has(Attrs::DELETED) {
                entry.attrs = attrs(&entry.key, entry.attrs);
            }
        }
        own
    }

    /// Para un solo objeto y con su propia lista: se puede modificar en el sitio.
    pub(crate) fn to_dictionary(self: &Rc<Shape>) -> Rc<Shape> {
        if self.is_dictionary {
            return self.alone();
        }
        Rc::new(Shape::exclusive(self.layout.prefix(self.count(), |a| a), self.count()))
    }

    /// Olvida las formas que salen de esta y que ya no tiene ningún objeto. Si no, un programa que usa objetos como tablas, con claves
    /// que no se repiten, las acumularía para siempre.
    pub(crate) fn forget_unused(self: &Rc<Shape>) {
        let mut all = vec![self.clone()];
        let mut at = 0;
        while let Some(shape) = all.get(at).cloned() {
            shape.transitions.borrow().for_each(|next| all.push(next.clone()));
            at += 1;
        }
        // Primero las más lejanas: cuando le toca a una, las suyas ya solo tienen los dueños de verdad.
        while let Some(shape) = all.pop() {
            let mut transitions = shape.transitions.borrow_mut();
            transitions.retain(|next| Rc::strong_count(next) > 1 || next.transitions.borrow().len() > 0);
        }
    }

    /// Borra la propiedad de un puesto en una forma que viene de [`to_dictionary`](Shape::to_dictionary). Devuelve verdadero si ya hay tantos huecos que
    /// conviene llamar a [`compact`](Shape::compact).
    pub(crate) fn remove(&self, at: usize) -> bool {
        debug_assert!(self.is_dictionary && Rc::strong_count(&self.layout) == 1);
        self.layout.entries.borrow_mut()[at].attrs = Attrs::DELETED;
        self.layout.deleted.set(self.layout.deleted.get() + 1);
        let deleted = self.layout.deleted.get() as usize;
        deleted > 8 && deleted * 2 > self.count()
    }

    /// Quita los puestos de las propiedades borradas y devuelve los que quedan, en orden.
    pub(crate) fn compact(&self) -> Vec<usize> {
        let mut kept = Vec::new();
        let mut entries = self.layout.entries.borrow_mut();
        let mut at = 0;
        entries.edit(|entries| {
            entries.retain(|entry| {
                let keep = !entry.attrs.has(Attrs::DELETED);
                if keep {
                    kept.push(at);
                }
                at += 1;
                keep
            });
        });
        self.count.set(entries.len() as u32);
        self.layout.deleted.set(0);
        *self.layout.index.borrow_mut() = KeyIndex::default();
        kept
    }
}

impl Layout {
    fn push(&self, key: &PropertyKey, attrs: Attrs) {
        let mut entries = self.entries.borrow_mut();
        entries.push(Entry { key: key.clone(), attrs });
        self.index.borrow_mut().added(&entries);
    }

    fn prefix(&self, count: usize, attrs: impl Fn(Attrs) -> Attrs) -> Layout {
        let change =
            |e: &Entry| Entry { key: e.key.clone(), attrs: if e.key.is_private() { e.attrs } else { attrs(e.attrs) } };
        let entries: Vec<Entry> = self.entries.borrow()[..count].iter().map(change).collect();
        Layout { entries: RefCell::new(entries.into()), ..Layout::default() }
    }
}

/// Tabla de claves a puestos. Se construye la primera vez que hace falta.
#[derive(Default)]
struct KeyIndex {
    /// Puesto más uno, o 0 si está libre.
    slots: List<u32>,
    /// Cuántas propiedades de la lista están ya en la tabla.
    indexed: usize,
}

impl KeyIndex {
    fn duplicate(&self) -> KeyIndex {
        KeyIndex { slots: self.slots.to_vec().into(), indexed: self.indexed }
    }

    fn find(&mut self, entries: &[Entry], key: &PropertyKey) -> Option<usize> {
        if self.slots.is_empty() {
            self.rebuild(entries);
        }
        let mask = self.slots.len() - 1;
        let mut at = spread(key.address()) & mask;
        loop {
            let place = self.slots[at].checked_sub(1)? as usize;
            let entry = &entries[place];
            if entry.key == *key && !entry.attrs.has(Attrs::DELETED) {
                return Some(place);
            }
            at = (at + 1) & mask;
        }
    }

    fn rebuild(&mut self, entries: &[Entry]) {
        self.slots = vec![0; (entries.len() * 2 + 2).next_power_of_two().max(32)].into();
        self.indexed = 0;
        self.catch_up(entries);
    }

    /// Avisa de que `entries` tiene un elemento más.
    fn added(&mut self, entries: &[Entry]) {
        if self.slots.is_empty() {
            return;
        }
        if entries.len() * 2 > self.slots.len() { self.rebuild(entries) } else { self.catch_up(entries) }
    }

    fn catch_up(&mut self, entries: &[Entry]) {
        let mask = self.slots.len() - 1;
        for (place, entry) in entries.iter().enumerate().skip(self.indexed) {
            if entry.attrs.has(Attrs::DELETED) {
                continue;
            }
            let mut at = spread(entry.key.address()) & mask;
            while self.slots[at] != 0 {
                at = (at + 1) & mask;
            }
            self.slots[at] = place as u32 + 1;
        }
        self.indexed = entries.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(shape: &Shape) -> Vec<String> {
        let mut out = Vec::new();
        shape.for_each(|_, key, _| out.push(key.to_string()));
        out
    }

    #[test]
    fn el_mismo_camino_lleva_a_la_misma_forma() {
        let heap = Heap::new();
        let root = Shape::root(&heap);
        let key = |name: &str| heap.key_from_str(name);
        let build = |path: &[&str]| path.iter().fold(root.clone(), |s, name| s.add(&heap, &key(name), Attrs::ALL));
        let (a, b) = (build(&["x", "y", "z"]), build(&["x", "y", "z"]));
        assert!(Rc::ptr_eq(&a, &b));
        // Una rama distinta no puede ver las propiedades de la otra, aunque hayan compartido lista.
        let c = build(&["x", "w"]);
        assert_eq!((names(&a), names(&c)), (vec!["x".into(), "y".into(), "z".into()], vec!["x".into(), "w".into()]));
        assert!(c.lookup(&key("y")).is_none() && a.lookup(&key("w")).is_none());
        assert!(build(&["x"]).lookup(&key("y")).is_none());
        assert_eq!(a.lookup(&key("z")), Some((2, Attrs::ALL)));
    }

    #[test]
    fn las_formas_que_ya_no_usa_nadie_se_olvidan() {
        let heap = Heap::new();
        let root = Shape::root(&heap);
        let keys: Vec<_> = (0..5).map(|i| heap.key_from_str(&format!("p{i}"))).collect();
        let one = root.add(&heap, &keys[0], Attrs::ALL);
        assert!(matches!(&*root.transitions.borrow(), Transitions::One(..)));
        // La misma clave con otros atributos es otro camino.
        let other = root.add(&heap, &keys[0], Attrs::NONE);
        assert!(!Rc::ptr_eq(&one, &other) && Rc::ptr_eq(&one, &root.add(&heap, &keys[0], Attrs::ALL)));
        let far = keys[1..].iter().fold(one.clone(), |shape, key| shape.add(&heap, key, Attrs::ALL));
        let closed = one.close(&heap, Integrity::Sealed);
        assert_eq!((root.transitions.borrow().len(), one.transitions.borrow().len()), (2, 2));
        drop((other, closed));
        root.forget_unused();
        assert_eq!((root.transitions.borrow().len(), one.transitions.borrow().len()), (1, 1));
        assert!(Rc::ptr_eq(&far, &keys[1..].iter().fold(one.clone(), |shape, key| shape.add(&heap, key, Attrs::ALL))));
        drop((one, far));
        root.forget_unused();
        assert_eq!(root.transitions.borrow().len(), 0);
    }

    #[test]
    fn muchas_propiedades_y_borrados() {
        let heap = Heap::new();
        let keys: Vec<_> = (0..2000).map(|i| heap.key_from_str(&format!("p{i}"))).collect();
        let mut shape = Shape::root(&heap);
        for (i, key) in keys.iter().enumerate() {
            assert!(shape.lookup(key).is_none());
            shape = shape.add(&heap, key, Attrs::ALL);
            assert_eq!(shape.lookup(key), Some((i, Attrs::ALL)));
        }
        assert!(shape.is_dictionary());
        let mut asked = false;
        for key in keys.iter().step_by(3) {
            let (at, _) = shape.lookup(key).unwrap();
            asked |= shape.remove(at);
            assert!(shape.lookup(key).is_none());
        }
        assert!(!asked);
        shape = shape.add(&heap, &keys[0], Attrs::NONE);
        assert_eq!(shape.lookup(&keys[0]), Some((2000, Attrs::NONE)));
        let kept = shape.compact();
        assert_eq!(kept.len(), shape.count());
        assert_eq!(kept[..3], [1, 2, 4]);
        for (i, key) in keys.iter().enumerate() {
            assert_eq!(shape.lookup(key).is_some(), i == 0 || i % 3 != 0, "p{i}");
        }
        assert_eq!(names(&shape).last().map(String::as_str), Some("p0"));
    }

    #[test]
    fn congelar_no_afecta_a_quien_no_se_congela() {
        let heap = Heap::new();
        let (x, y) = (heap.key_from_str("x"), heap.key_from_str("y"));
        let open = Shape::root(&heap).add(&heap, &x, Attrs::ALL);
        let frozen = open.close(&heap, Integrity::Frozen);
        assert!(Rc::ptr_eq(&frozen, &open.close(&heap, Integrity::Frozen)));
        assert_eq!(frozen.lookup(&x), Some((0, Attrs::ENUMERABLE)));
        assert_eq!(open.lookup(&x), Some((0, Attrs::ALL)));
        let changed = open.change(&heap, 0, Attrs::HIDDEN).add(&heap, &y, Attrs::ALL);
        assert_eq!(changed.lookup(&x), Some((0, Attrs::HIDDEN)));
        assert_eq!(changed.lookup(&y), Some((1, Attrs::ALL)));
    }
}
