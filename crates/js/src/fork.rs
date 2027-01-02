//! Copiar un mundo entero.
//!
//! Llenar el mundo de un `<iframe>` es ejecutar miles de líneas que hacen siempre lo mismo. Si ya hay uno lleno que no ha usado nadie, basta con duplicar
//! lo que se alcanza desde él: los objetos, los ámbitos y las formas. Lo que no cambia nunca se comparte: los programas, los textos, los símbolos y las
//! claves.
//!
//! La copia de un objeto nace vacía la primera vez que alguien lo nombra y se llena después, así que da igual que se apunten en círculo. Cuál es la de
//! cada uno lo dice una lista por su puesto en el registro del montículo.
//!
//! Si aparece algo que no se sabe copiar, como un generador a medias o una función de otro mundo, no hay copia: lo que se hubiera hecho se vacía y desaparece.

use faro_base::hash::HashMap;
use std::rc::Rc;

use crate::env::{Env, Extra};
use crate::gc::{Heap, Node};
use crate::object::{Accessor, Object, Slot};
use crate::realm::Realm;
use crate::shape::Shape;
use crate::{Context, Symbol, Value};

/// Cada cuántos objetos se mira si queda memoria.
const GLANCE: usize = 256;

/// Una copia en marcha. Dice cuál es la copia de cada cosa: ver [`NativeData::fork`](crate::NativeData::fork).
pub struct Forker {
    heap: Rc<Heap>,
    from: Realm,
    /// El mundo nuevo. Existe en cuanto existen sus predefinidos, todavía vacíos, y nada se llena antes.
    into: Option<Realm>,
    /// Qué número tiene la copia de cada nodo entre las de su clase, más uno.
    places: Vec<u32>,
    /// Cada objeto con su copia. Se llenan en este orden.
    objects: Vec<(Object, Object)>,
    envs: Vec<Env>,
    shapes: HashMap<*const Shape, Rc<Shape>>,
    /// El número nuevo de cada `WeakMap` copiado.
    weak_maps: HashMap<u64, u64>,
    /// Lo que tienen apuntado los `WeakMap` en una clave: la copia de la clave, el número del mapa y el valor. Solo se copia si se copia el mapa.
    weak_entries: Vec<(Object, u64, Value)>,
    /// Símbolos que son clave de algún `WeakMap`. No tienen copia, así que no pueden serlo también del mapa nuevo.
    symbols: Vec<Symbol>,
    is_lost: bool,
}

impl Forker {
    /// La copia de un objeto. Está vacía hasta que se termina: se puede guardar, y nada más.
    pub fn object(&mut self, object: &Object) -> Object {
        let header = object.header();
        // El puesto de un objeto de otro montículo no diría nada.
        match self.places.get(header.index()).filter(|_| Rc::ptr_eq(&header.heap, &self.heap)) {
            Some(0) => {}
            Some(&at) => return self.objects[at as usize - 1].1.clone(),
            None => {
                self.is_lost = true;
                return object.clone();
            }
        }
        let copy = object.blank_fork();
        self.objects.push((object.clone(), copy.clone()));
        self.places[header.index()] = self.objects.len() as u32;
        copy
    }

    /// La copia de un valor: él mismo, si no es un objeto.
    pub fn value(&mut self, value: &Value) -> Value {
        match value {
            Value::Object(object) => Value::Object(self.object(object)),
            Value::Symbol(symbol) => {
                if !symbol.inner().weak_entries.borrow().is_empty() {
                    self.symbols.push(symbol.clone());
                }
                value.clone()
            }
            _ => value.clone(),
        }
    }

    pub(crate) fn slot(&mut self, slot: &Slot) -> Slot {
        match slot {
            Slot::Data(value) => Slot::Data(self.value(value)),
            Slot::Accessor(pair) => {
                let (get, set) = (pair.get.as_ref(), pair.set.as_ref());
                let pair = Accessor { get: get.map(|f| self.object(f)), set: set.map(|f| self.object(f)) };
                Slot::Accessor(Box::new(pair))
            }
        }
    }

    /// La copia de un ámbito, con las de los que lo rodean.
    pub(crate) fn env(&mut self, env: &Env) -> Env {
        let (mut line, mut next, mut parent) = (Vec::new(), Some(env), None);
        while let Some(env) = next {
            match self.places.get(env.header().index()) {
                Some(&at) if at > 0 => {
                    parent = Some(self.envs[at as usize - 1].clone());
                    break;
                }
                Some(_) => line.push(env),
                None => self.is_lost = true,
            }
            next = env.parent();
        }
        for env in line.into_iter().rev() {
            let slots = env.inner().slots.borrow().iter().map(|value| self.value(value)).collect();
            let extra = env.extra().and_then(|extra| self.extra(extra));
            let copy = Env::new(&self.heap, env.scope().clone(), parent.take(), slots, extra);
            self.envs.push(copy.clone());
            self.places[env.header().index()] = self.envs.len() as u32;
            parent = Some(copy);
        }
        parent.unwrap_or_else(|| env.clone())
    }

    fn extra(&mut self, extra: &Extra) -> Option<Extra> {
        match extra {
            Extra::With(object) => Some(Extra::With(self.object(object))),
            Extra::Dynamic(vars) => {
                let vars = vars.borrow().iter().map(|(key, value)| (key.clone(), self.value(value))).collect();
                Some(Extra::Dynamic(std::cell::RefCell::new(vars)))
            }
            Extra::Imports(_) => {
                self.is_lost = true;
                None
            }
        }
    }

    /// La copia de una forma. `proto` es el prototipo de los objetos que la tienen, el de antes. Las intermedias que llevaran a ella no se copian.
    pub(crate) fn shape(&mut self, shape: &Rc<Shape>, proto: Option<&Object>) -> Rc<Shape> {
        if shape.is_dictionary() {
            return shape.fork(&self.heap);
        }
        let key = Rc::as_ptr(shape);
        if let Some(known) = self.shapes.get(&key) {
            return known.clone();
        }
        let copy = match proto.filter(|proto| proto.is_root_shape(shape)) {
            Some(proto) => {
                let root = self.object(proto).root_shape();
                root.expect(shape.expected());
                root
            }
            None => shape.fork(&self.heap),
        };
        self.shapes.insert(key, copy.clone());
        copy
    }

    /// El número de la copia de un `WeakMap`.
    pub(crate) fn weak_map(&mut self, id: u64) -> u64 {
        let heap = &self.heap;
        *self.weak_maps.entry(id).or_insert_with(|| heap.unique_id())
    }

    pub(crate) fn weak_entry(&mut self, key: &Object, map: u64, value: &Value) {
        self.weak_entries.push((key.clone(), map, value.clone()));
    }

    /// El mundo de la copia de una función de ese. `None` si no es el que se está copiando.
    pub(crate) fn realm(&self, realm: &Realm) -> Option<Realm> {
        self.into.clone().filter(|_| realm.ptr_eq(&self.from))
    }

    /// Lo mismo, para el número del mundo en el que se atiende a un objeto.
    pub(crate) fn home(&self, home: Option<u32>) -> Option<Option<u32>> {
        match home {
            None => Some(None),
            Some(id) => self.into.as_ref().filter(|_| id == self.from.id()).map(|into| Some(into.id())),
        }
    }

    /// Llena todo lo que falte. Falso si no se puede.
    fn fill(&mut self, next: &mut usize) -> bool {
        loop {
            while let Some((from, copy)) = self.objects.get(*next).cloned() {
                *next += 1;
                let has_room = !next.is_multiple_of(GLANCE) || !self.heap.meter.is_short();
                if self.is_lost || !has_room || from.fill_fork(&copy, self).is_none() {
                    return false;
                }
            }
            // Un valor solo cuenta si se ha copiado también su mapa, y desde él se puede llegar a otro.
            let known = &self.weak_maps;
            let found: Vec<_> = self.weak_entries.extract_if(.., |(_, map, _)| known.contains_key(map)).collect();
            if found.is_empty() {
                return !self.is_lost;
            }
            for (key, map, value) in found {
                let (map, value) = (self.weak_map(map), self.value(&value));
                key.rare().borrow_mut().weak_entries.insert(map, value);
            }
        }
    }

    fn run(&mut self, id: u32) -> Option<Realm> {
        let (from, mut next) = (self.from.clone(), 0);
        let into = from.blank_fork(self, id);
        self.into = Some(into.clone());
        from.fill_fork(&into, self)?;
        if !self.fill(&mut next) {
            return None;
        }
        // Lo que recuerda de sus prototipos se mira con ellos ya llenos.
        from.fork_regex(&into, self);
        let is_key = |symbol: &Symbol| {
            let entries = symbol.inner().weak_entries.borrow();
            entries.keys().any(|map| self.weak_maps.contains_key(map))
        };
        if self.symbols.iter().any(is_key) || !self.fill(&mut next) {
            return None;
        }
        Some(into)
    }

    /// Vacía lo que se haya hecho, para que no quede nada en círculo.
    fn undo(&self) {
        self.objects.iter().for_each(|(_, copy)| copy.vacate());
        self.envs.iter().for_each(|env| env.inner().clear());
        if let Some(realm) = &self.into {
            realm.inner().clear();
        }
    }
}

impl Context {
    /// Otro mundo igual que ese, sin ejecutar nada: con todos sus objetos, sus variables y sus clases, pero con los suyos. Es mucho más barato que crearlo
    /// y volver a llenarlo. Lo que se cambie después en uno no se nota en el otro. No se copia lo que guarde el anfitrión con [`Realm::set_state`]; los
    /// objetos de ese mundo que tenga por otro lado se pasan en `others`, y se devuelven sus copias en el mismo orden.
    ///
    /// `None` si hay algo que no se puede duplicar o no queda memoria. Entonces no ha pasado nada. Nunca se puede con microtareas pendientes, generadores
    /// a medias o módulos, ni si se llega a objetos de otro mundo; los del anfitrión tienen que decir cómo
    /// ([`NativeData::fork`](crate::NativeData::fork)).
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// let model = ctx.new_realm();
    /// ctx.in_realm(&model, |ctx| ctx.eval("class Point { #x = 1; get x() { return this.#x; } } globalThis.Point = Point")).unwrap();
    /// let (frame, _) = ctx.fork_realm(&model, &[]).unwrap();
    /// let value = ctx.in_realm(&frame, |ctx| ctx.eval("Point.extra = 5; new Point().x + Point.extra")).unwrap();
    /// assert_eq!(value.as_number(), Some(6.0));
    /// assert!(ctx.in_realm(&model, |ctx| ctx.eval("Point.extra")).unwrap().is_undefined());
    /// ```
    pub fn fork_realm(&mut self, realm: &Realm, others: &[Object]) -> Option<(Realm, Vec<Object>)> {
        if self.jobs.mentions(realm) {
            return None;
        }
        let id = self.next_realm();
        let mut forker = Forker {
            heap: self.heap().clone(),
            from: realm.clone(),
            into: None,
            places: vec![0; self.heap().places()],
            objects: Vec::new(),
            envs: Vec::new(),
            shapes: HashMap::default(),
            weak_maps: HashMap::default(),
            weak_entries: Vec::new(),
            symbols: Vec::new(),
            is_lost: false,
        };
        let others = others.iter().map(|object| forker.object(object)).collect();
        let Some(copy) = forker.run(id) else {
            forker.undo();
            return None;
        };
        self.adopt_realm(&copy);
        Some((copy, others))
    }
}
