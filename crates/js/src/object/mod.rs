//! Objetos: dónde guardan sus propiedades y qué datos internos llevan.
//!
//! Aquí está el **almacén**, que no ejecuta JavaScript ni falla. Las operaciones de la norma (`[[Get]]`, `[[Set]]`…), que
//! sí pueden hacerlo, están en [`internal`].

mod arguments;
pub(crate) mod array;
mod elements;
mod exotic;
mod internal;
mod namespace;
mod path;
mod property;
mod proxy;
mod shells;
mod string;
mod typed;

use faro_base::hash::HashMap;
use std::any::Any;
use std::cell::{Cell, OnceCell, Ref, RefCell};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};

use crate::memory::List;

pub(crate) use arguments::{ArgumentsMap, new_sloppy_arguments, new_strict_arguments};
pub(crate) use elements::{Dense, Elements};
pub use exotic::{IndexedAccess, NamedAccess};
pub use internal::InternalMethods;
pub(crate) use internal::{ORDINARY, new_immutable_prototype};
pub(crate) use namespace::{Export, Namespace, fill_namespace, new_namespace};
pub(crate) use path::Path;
pub(crate) use property::Slot;
pub use property::{Property, PropertyDescriptor};
pub(crate) use proxy::{ProxyData, new_proxy, refusal};
pub(crate) use shells::Shells;
pub(crate) use string::new_string_object;
pub(crate) use typed::new_typed_array;

use crate::binary::View;
use crate::function::{Closure, NativeFunction};
use crate::gc::{Alloc, Header, Heap, Node, NodeKind};
use crate::key::PropertyKey;
use crate::shape::{Attrs, Integrity, Shape};
use crate::{Context, Preview, Trace, Tracer, Value};

/// Objeto de JavaScript. Clonarlo da otra referencia al mismo objeto; comparar compara la identidad.
///
/// Un `Object` guardado en cualquier estructura de Rust mantiene vivo el objeto.
#[derive(Clone)]
pub struct Object(Rc<ObjectInner>);

/// Referencia que no mantiene vivo al objeto.
#[derive(Clone)]
pub struct WeakObject(Weak<ObjectInner>);

/// Datos de Rust dentro de un objeto.
///
/// Es como guardan su estado tanto los objetos predefinidos (`Map`, `Promise`…) como los del anfitrión. Se leen con
/// [`Object::data`], que da un `Rc`: se puede conservar mientras se llama a JavaScript, así que lo que tenga que cambiar va
/// en un `Cell` o un `RefCell`.
///
/// ```
/// use faro_js::{NativeData, Trace, Tracer, Value};
/// use std::cell::RefCell;
///
/// #[derive(Default)]
/// struct Emitter { listeners: RefCell<Vec<Value>> }
///
/// impl Trace for Emitter {
///     fn trace(&self, tracer: &mut Tracer<'_>) {
///         self.listeners.trace(tracer);
///     }
/// }
/// impl NativeData for Emitter {
///     fn class_name(&self) -> &'static str { "Emitter" }
/// }
/// ```
pub trait NativeData: Any + Trace {
    /// Nombre de la clase, para el inspector y los mensajes de error.
    fn class_name(&self) -> &'static str;

    /// Acceso por índice, si lo tiene. Tiene que responder siempre lo mismo.
    fn indexed(&self) -> Option<&'static IndexedAccess> {
        None
    }

    /// Acceso por nombre, si lo tiene. Tiene que responder siempre lo mismo.
    fn named(&self) -> Option<&'static NamedAccess> {
        None
    }

    /// Sus métodos internos, si no son los corrientes. Tiene que responder siempre lo mismo.
    fn methods(&self) -> Option<&'static InternalMethods> {
        None
    }

    /// Qué enseña de él la consola, además de sus propiedades. Si no dice nada, solo se ven estas.
    fn preview(&self, ctx: &mut Context, object: &Object) -> Option<Preview> {
        let _ = (ctx, object);
        None
    }
}

/// Interior de un objeto.
pub(crate) struct ObjectInner {
    header: Header,
    methods: Cell<&'static InternalMethods>,
    /// Número de la forma, o 0 si ninguna caché puede conocerla: porque es exclusiva y nadie ha pedido uno desde su último
    /// cambio, o porque el objeto tiene propiedades que la forma no dice.
    pub(crate) shape_id: Cell<u64>,
    pub(crate) flags: Cell<Flags>,
    /// Uno más que el número del mundo en el que hay que atenderlo, si es un objeto del anfitrión.
    home: Cell<u32>,
    pub(crate) props: RefCell<Props>,
    pub(crate) kind: RefCell<Kind>,
    rare: OnceCell<Box<RefCell<Rare>>>,
}

/// Rasgos de un objeto que se consultan sin mirar su interior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Flags(u16);

impl Flags {
    pub(crate) const NONE: Flags = Flags(0);
    pub(crate) const NOT_EXTENSIBLE: Flags = Flags(1);
    /// Es prototipo de otro: cambiar su estructura invalida cachés.
    pub(crate) const PROTOTYPE: Flags = Flags(2);
    pub(crate) const CALLABLE: Flags = Flags(4);
    pub(crate) const CONSTRUCTOR: Flags = Flags(8);
    /// Es un array: tiene `length` y se comporta como la norma dice de los arrays.
    pub(crate) const ARRAY: Flags = Flags(16);
    /// `length` no se puede cambiar.
    pub(crate) const FIXED_LENGTH: Flags = Flags(32);
    /// Los elementos densos no son configurables.
    pub(crate) const SEALED: Flags = Flags(64);
    /// Los elementos densos no se pueden escribir.
    pub(crate) const FROZEN: Flags = Flags(128);
    /// Función que aún no ha creado sus propiedades `length`, `name` y `prototype`. La forma ya las tiene; los huecos, no.
    pub(crate) const LAZY: Flags = Flags(256);
    /// Tiene propiedades con nombre que su forma no conoce, así que ninguna caché puede fiarse de ella.
    pub(crate) const EXOTIC_NAMES: Flags = Flags(512);
    /// Sus propiedades con índice no están (o no todas) en los elementos.
    pub(crate) const EXOTIC_INDICES: Flags = Flags(1024);
    /// Función de clase: llamarla sin `new` es un error.
    pub(crate) const CLASS: Flags = Flags(2048);
    /// Leer, escribir o preguntar por una propiedad no sigue el algoritmo corriente: hay que pasar por sus métodos.
    pub(crate) const OPAQUE: Flags = Flags(4096);

    /// No sale en las trazas de la pila: solo sirve para llamar a otra función.
    pub(crate) const UNTRACED: Flags = Flags(8192);
    /// Es un array con tipo: las claves que son números no se buscan en sus prototipos.
    pub(crate) const INTEGER_INDEXED: Flags = Flags(16384);
    /// Se hace pasar por `undefined`: es `document.all` (ECMA-262 §B.3.6).
    pub(crate) const PHANTOM: Flags = Flags(32768);

    /// Con cualquiera de estos, la forma no basta para saber qué propiedades hay.
    pub(crate) const UNCACHEABLE: Flags = Flags(512 | 4096);

    #[inline]
    pub(crate) const fn has(self, other: Flags) -> bool {
        self.0 & other.0 == other.0
    }

    /// El puesto de un rasgo suelto, para el código máquina.
    pub(crate) const fn bit(self) -> u8 {
        self.0.trailing_zeros() as u8
    }

    pub(crate) const fn with(self, other: Flags) -> Flags {
        Flags(self.0 | other.0)
    }

    pub(crate) const fn without(self, other: Flags) -> Flags {
        Flags(self.0 & !other.0)
    }
}

/// Propiedades y prototipo.
pub(crate) struct Props {
    pub(crate) shape: Rc<Shape>,
    /// Contenido de cada puesto de la forma.
    pub(crate) slots: List<Slot>,
    pub(crate) elements: Elements,
    pub(crate) proto: Option<Object>,
    /// `length` de los arrays. Puede ser mayor que los elementos guardados: los que faltan son huecos.
    pub(crate) length: u32,
}

/// Datos internos, según la clase de objeto. La representación está fijada para que la conozca el código máquina.
#[repr(C, u8)]
pub(crate) enum Kind {
    Ordinary,
    /// Función escrita en JavaScript.
    Closure(Closure),
    /// Función escrita en Rust.
    Native(NativeFunction),
    /// Array con tipo.
    Typed(View),
    /// Todo lo demás: predefinidos con estado y objetos del anfitrión.
    Data(Rc<dyn NativeData>),
}

/// Lo que casi ningún objeto necesita.
#[derive(Default)]
pub(crate) struct Rare {
    /// Forma inicial de los objetos que tienen a este por prototipo.
    root_shape: Option<Rc<Shape>>,
    /// Valores que le asocian los `WeakMap`, por el número del mapa.
    pub(crate) weak_entries: HashMap<u64, Value>,
    pub(crate) finalizers: Finalizers,
}

/// Quién quiere saber que un objeto o un símbolo ha muerto: cada `FinalizationRegistry`, con el número de su anotación. Se les
/// avisa al soltar esta lista.
#[derive(Default)]
pub(crate) struct Finalizers(Vec<(WeakObject, u64)>);

impl Finalizers {
    pub(crate) fn push(&mut self, registry: &Object, cell: u64) {
        self.0.push((registry.downgrade(), cell));
    }
}

impl Drop for Finalizers {
    fn drop(&mut self) {
        for (registry, cell) in self.0.drain(..) {
            if let Some(owner) = registry.upgrade() {
                owner.heap().finalized.borrow_mut().push((registry, cell));
            }
        }
    }
}

/// Lo que hace falta para crear un objeto.
pub(crate) struct NewObject {
    pub(crate) shape: Rc<Shape>,
    pub(crate) proto: Option<Object>,
    pub(crate) slots: Vec<Slot>,
    pub(crate) elements: Elements,
    pub(crate) length: u32,
    pub(crate) kind: Kind,
    pub(crate) flags: Flags,
    pub(crate) methods: &'static InternalMethods,
}

impl NewObject {
    /// Objeto corriente y vacío.
    pub(crate) fn ordinary(shape: Rc<Shape>, proto: Option<Object>) -> NewObject {
        NewObject {
            slots: Vec::new(),
            // Quien guarda una forma para muchos objetos puede haberse quedado con una de las que solo valen para uno.
            shape: if shape.is_dictionary() { shape.for_object() } else { shape },
            proto,
            elements: Elements::default(),
            length: 0,
            kind: Kind::Ordinary,
            flags: Flags::NONE,
            methods: &ORDINARY,
        }
    }

    /// Igual, a partir solo del prototipo.
    pub(crate) fn with_proto(heap: &Heap, proto: Option<&Object>) -> NewObject {
        let shape = proto.map_or_else(|| Shape::root(heap), Object::root_shape);
        NewObject::ordinary(shape, proto.cloned())
    }

    pub(crate) fn data(mut self, data: impl NativeData) -> NewObject {
        if exotic::needs_host_methods(&data) {
            self.methods = &exotic::HOST_METHODS;
            self.flags = Flags::EXOTIC_INDICES;
            if data.named().is_some() {
                self.flags = self.flags.with(Flags::EXOTIC_NAMES);
            }
        }
        if let Some(methods) = data.methods() {
            self.methods = methods;
            self.flags = Flags::OPAQUE.with(Flags::EXOTIC_NAMES).with(Flags::EXOTIC_INDICES);
        }
        self.kind = Kind::Data(Rc::new(data));
        self
    }

    /// Lo crea, aprovechando si se puede uno que ya no se usa.
    pub(crate) fn alloc(mut self, heap: &Rc<Heap>) -> Object {
        let is_array = self.flags.has(Flags::ARRAY);
        // Una función deja sus propiedades para luego, y un array rara vez tiene alguna.
        let needed =
            if is_array || !self.slots.is_empty() || self.flags.has(Flags::LAZY) { 0 } else { self.shape.expected() };
        let Some(shell) = heap.take_shell(is_array, needed) else {
            self.slots.reserve_exact(needed);
            return self.build(heap);
        };
        let is_cacheable = self.flags.0 & Flags::UNCACHEABLE.0 == 0;
        shell.shape_id.set(if is_cacheable { self.shape.id } else { 0 });
        shell.methods.set(self.methods);
        shell.flags.set(self.flags);
        if !matches!(self.kind, Kind::Ordinary) {
            *shell.kind.borrow_mut() = self.kind;
        }
        let mut props = shell.props.borrow_mut();
        props.shape = self.shape;
        props.proto = self.proto;
        props.length = self.length;
        if self.slots.is_empty() {
            props.slots.make_room(needed);
        } else {
            props.slots = self.slots.into();
        }
        if !self.elements.is_blank() {
            props.elements = self.elements;
        }
        drop(props);
        Object(shell)
    }

    /// Lo crea en memoria nueva.
    fn build(self, heap: &Rc<Heap>) -> Object {
        let is_cacheable = self.flags.0 & Flags::UNCACHEABLE.0 == 0;
        let shape_id = Cell::new(if is_cacheable { self.shape.id } else { 0 });
        Object(heap.alloc(|header| ObjectInner {
            header,
            methods: Cell::new(self.methods),
            shape_id,
            flags: Cell::new(self.flags),
            home: Cell::new(0),
            props: RefCell::new(Props {
                shape: self.shape,
                slots: self.slots.into(),
                elements: self.elements,
                proto: self.proto,
                length: self.length,
            }),
            kind: RefCell::new(self.kind),
            rare: OnceCell::new(),
        }))
    }
}

impl Alloc for ObjectInner {
    const KIND: NodeKind = NodeKind::Object;
}

impl Node for ObjectInner {
    fn header(&self) -> &Header {
        &self.header
    }

    fn trace(&self, tracer: &mut Tracer<'_>) {
        // Si está prestado para escribir, no recorrerlo es seguro: lo suyo contará como referencias de fuera.
        if let Ok(props) = self.props.try_borrow() {
            props.slots.trace(tracer);
            props.elements.trace(tracer);
            props.proto.trace(tracer);
        }
        if let Ok(kind) = self.kind.try_borrow() {
            match &*kind {
                Kind::Ordinary => {}
                Kind::Closure(closure) => closure.trace(tracer),
                Kind::Native(native) => native.trace(tracer),
                Kind::Typed(view) => view.trace(tracer),
                Kind::Data(data) => data.trace(tracer),
            }
        }
        if let Some(rare) = self.rare.get()
            && let Ok(rare) = rare.try_borrow()
        {
            for (map, value) in &rare.weak_entries {
                tracer.weak_entry(*map, value);
            }
        }
    }

    fn clear(&self) {
        let (slots, elements, proto) = {
            let mut props = self.props.borrow_mut();
            // La forma sigue diciendo qué propiedades había: sin huecos que las respalden, no puede quedarse.
            props.shape = Shape::empty_dictionary();
            props.length = 0;
            (std::mem::take(&mut props.slots), std::mem::take(&mut props.elements), props.proto.take())
        };
        self.shape_id.set(0);
        self.flags.set(self.flags.get().without(Flags::LAZY));
        let kind = self.kind.replace(Kind::Ordinary);
        let rare = self.rare.get().map(|rare| rare.take());
        drop((slots, elements, proto, kind, rare));
    }

    fn tidy(&self) {
        if let Some(shape) = self.rare.get().and_then(|rare| rare.borrow().root_shape.clone()) {
            shape.forget_unused();
        }
    }
}

impl Drop for ObjectInner {
    fn drop(&mut self) {
        let heap = &self.header.heap;
        let props = self.props.get_mut();
        if heap.enter_drop() {
            props.slots.clear();
            props.elements = Elements::default();
            props.proto = None;
            *self.kind.get_mut() = Kind::Ordinary;
            self.rare.take();
            heap.leave_drop();
        } else {
            let slots = std::mem::take(&mut props.slots);
            let elements = std::mem::take(&mut props.elements);
            let kind = std::mem::replace(self.kind.get_mut(), Kind::Ordinary);
            heap.discard(Box::new((slots, elements, props.proto.take(), kind, self.rare.take())));
        }
    }
}

impl Drop for Object {
    #[inline(always)]
    fn drop(&mut self) {
        // Es la última referencia: en vez de devolver la memoria se guarda para otro. Si no se puede, al salir de aquí se suelta y muere.
        if Rc::strong_count(&self.0) == 1 {
            self.recycle();
        }
    }
}

impl Object {
    #[inline]
    pub(crate) fn header(&self) -> &Header {
        &self.0.header
    }

    #[inline]
    pub(crate) fn heap(&self) -> &Rc<Heap> {
        &self.0.header.heap
    }

    /// Verdadero si los dos son el mismo objeto.
    #[inline]
    pub fn ptr_eq(&self, other: &Object) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Número que identifica al objeto mientras viva.
    pub fn address(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }

    /// Referencia que no lo mantiene vivo.
    pub fn downgrade(&self) -> WeakObject {
        WeakObject(Rc::downgrade(&self.0))
    }

    #[inline]
    pub(crate) fn has_flag(&self, flag: Flags) -> bool {
        self.0.flags.get().has(flag)
    }

    #[inline]
    pub(crate) fn has_any_flag(&self, flags: Flags) -> bool {
        self.0.flags.get().0 & flags.0 != 0
    }

    pub(crate) fn set_flag(&self, flag: Flags) {
        self.0.flags.set(self.0.flags.get().with(flag));
    }

    pub(crate) fn unset_flag(&self, flag: Flags) {
        self.0.flags.set(self.0.flags.get().without(flag));
    }

    /// Hace que se haga pasar por `undefined` en `typeof`, en las condiciones y al comparar con `==`. Solo hay un objeto así, `document.all`: existe para que
    /// las páginas de los noventa sigan funcionando sin que las demás crean estar en Internet Explorer.
    pub fn pass_for_undefined(&self) {
        self.set_flag(Flags::PHANTOM);
    }

    #[inline]
    pub(crate) fn is_phantom(&self) -> bool {
        self.has_flag(Flags::PHANTOM)
    }

    /// Verdadero si se puede llamar.
    #[inline]
    pub fn is_callable(&self) -> bool {
        self.has_flag(Flags::CALLABLE)
    }

    /// Verdadero si se puede usar con `new`.
    #[inline]
    pub fn is_constructor(&self) -> bool {
        self.has_flag(Flags::CONSTRUCTOR)
    }

    /// Verdadero si es un array de verdad. Para seguir también a los `Proxy` está `Context::is_array`.
    #[inline]
    pub fn is_array(&self) -> bool {
        self.has_flag(Flags::ARRAY)
    }

    #[inline]
    pub(crate) fn methods(&self) -> &'static InternalMethods {
        self.0.methods.get()
    }

    #[inline]
    pub(crate) fn props(&self) -> &RefCell<Props> {
        &self.0.props
    }

    #[inline]
    pub(crate) fn kind(&self) -> Ref<'_, Kind> {
        self.0.kind.borrow()
    }

    pub(crate) fn replace_kind(&self, kind: Kind) -> Kind {
        self.0.kind.replace(kind)
    }

    /// Lo que casi ningún objeto tiene. Lo crea si hace falta.
    pub(crate) fn rare(&self) -> &RefCell<Rare> {
        self.0.rare.get_or_init(Box::default)
    }

    /// Como [`rare`](Object::rare), sin crearlo.
    pub(crate) fn existing_rare(&self) -> Option<&RefCell<Rare>> {
        self.0.rare.get().map(|rare| &**rare)
    }

    /// Los datos de Rust que lleva dentro, si son de tipo `T`.
    ///
    /// Devuelve un `Rc` para que se puedan seguir usando mientras se ejecuta JavaScript, que podría soltar el objeto.
    pub fn data<T: NativeData>(&self) -> Option<Rc<T>> {
        let data: Rc<dyn Any> = match &*self.kind() {
            Kind::Data(data) => data.clone(),
            _ => return None,
        };
        data.downcast().ok()
    }

    /// El [`Realm::id`](crate::Realm::id) del mundo al que pertenece un objeto del anfitrión: aquel en el que se creó, salvo que se haya cambiado.
    ///
    /// Las funciones del anfitrión que lo reciben como `this` y sus accesos por índice o por nombre se atienden en ese mundo aunque la función sea
    /// de otro. Sin esto, el `appendChild` de un `iframe` llamado sobre un nodo de la página lo buscaría en el documento equivocado.
    #[inline]
    pub fn home(&self) -> Option<u32> {
        self.0.home.get().checked_sub(1)
    }

    /// Lo pasa a otro mundo.
    pub fn set_home(&self, realm: &crate::Realm) {
        self.0.home.set(realm.id() + 1);
    }

    /// Verdadero si lleva datos de Rust de tipo `T`.
    pub fn is<T: NativeData>(&self) -> bool {
        matches!(&*self.kind(), Kind::Data(data) if (&**data as &dyn Any).is::<T>())
    }

    /// Mete datos de Rust en un objeto corriente, o cambia los que tenía. Las clases del anfitrión que admiten herencia lo
    /// usan en su constructor.
    pub fn set_data(&self, data: impl NativeData) {
        let old = self.replace_kind(Kind::Data(Rc::new(data)));
        debug_assert!(!matches!(old, Kind::Closure(_) | Kind::Native(_)), "una función no puede cambiar de datos");
        drop(old);
    }

    /// Nombre de la clase de sus datos internos: `Object`, `Function`, `Array`, `Map`…
    pub fn class_name(&self) -> &'static str {
        match &*self.kind() {
            Kind::Ordinary if self.is_array() => "Array",
            Kind::Ordinary => "Object",
            Kind::Closure(_) | Kind::Native(_) => "Function",
            Kind::Typed(view) => view.element().array_name(),
            Kind::Data(data) => data.class_name(),
        }
    }

    /// Prototipo guardado, sin pasar por `getPrototypeOf` de un `Proxy`.
    pub(crate) fn raw_proto(&self) -> Option<Object> {
        self.0.props.borrow().proto.clone()
    }

    /// Forma inicial de los objetos que tengan a este por prototipo.
    pub(crate) fn root_shape(&self) -> Rc<Shape> {
        self.with_root_shape(Rc::clone)
    }

    /// Lo mismo, prestada. `action` no puede cambiar nada de este objeto.
    #[inline]
    pub(crate) fn with_root_shape<T>(&self, action: impl FnOnce(&Rc<Shape>) -> T) -> T {
        if let Some(rare) = self.0.rare.get()
            && let Some(shape) = &rare.borrow().root_shape
        {
            return action(shape);
        }
        action(&self.make_root_shape())
    }

    #[cold]
    fn make_root_shape(&self) -> Rc<Shape> {
        self.set_flag(Flags::PROTOTYPE);
        let shape = Shape::root(self.heap());
        self.rare().borrow_mut().root_shape = Some(shape.clone());
        shape
    }

    /// Un constructor ha terminado de llenar el objeto: los próximos que cree necesitarán más o menos los mismos huecos.
    pub(crate) fn note_final_size(&self) {
        let props = self.0.props.borrow();
        if let Some(rare) = props.proto.as_ref().and_then(Object::existing_rare)
            && let Some(root) = &rare.borrow().root_shape
        {
            root.expect(props.slots.len());
        }
    }

    /// Cambia el prototipo sin comprobar nada. Las propiedades pasan a colgar de otra raíz, porque la forma también dice
    /// quién es el prototipo.
    pub(crate) fn set_raw_proto(&self, proto: Option<Object>) {
        self.structure_changed();
        let root = proto.as_ref().map_or_else(|| Shape::root(self.heap()), Object::root_shape);
        let mut props = self.0.props.borrow_mut();
        let old = std::mem::replace(&mut props.proto, proto);
        let mut shape = if props.shape.is_dictionary() { props.shape.clone() } else { root };
        if !props.shape.is_dictionary() {
            props.shape.for_each(|_, key, attrs| shape = shape.add(self.heap(), key, attrs));
        }
        self.shape_changed(shape.id);
        props.shape = shape;
        drop(props);
        drop(old);
    }

    /// Hay que llamarla antes de cambiar qué propiedades tiene o sus atributos.
    fn structure_changed(&self) {
        if self.has_flag(Flags::PROTOTYPE) {
            self.heap().invalidate_prototypes();
        }
    }

    /// Número de la forma para una caché. A una forma exclusiva se le asigna uno, que dura hasta su próximo cambio. Solo
    /// vale para objetos sin [`Flags::UNCACHEABLE`].
    pub(crate) fn cacheable_shape_id(&self) -> u64 {
        debug_assert!(!self.has_any_flag(Flags::UNCACHEABLE));
        if self.0.shape_id.get() == 0 {
            self.0.shape_id.set(self.heap().unique_id());
        }
        self.0.shape_id.get()
    }

    /// Anota el número de la forma que acaba de cambiar.
    #[inline]
    fn shape_changed(&self, id: u64) {
        self.0.shape_id.set(if self.has_any_flag(Flags::UNCACHEABLE) { 0 } else { id });
    }

    #[inline]
    pub(crate) fn shape_id(&self) -> u64 {
        self.0.shape_id.get()
    }

    /// Cambia la forma y añade el contenido de la propiedad nueva. Es la mitad rápida de [`put_own`](Object::put_own): quien
    /// llama ya sabe, por una caché, que `shape` es la que toca.
    #[inline]
    pub(crate) fn extend(&self, shape: &Rc<Shape>, value: Value) {
        let mut props = self.0.props.borrow_mut();
        self.0.shape_id.set(shape.id);
        props.shape = shape.clone();
        props.slots.push(Slot::Data(value));
    }

    /// Puesto y atributos de una propiedad propia con nombre. Si la función aún no tenía sus huecos, los crea.
    pub(crate) fn find_own(&self, key: &PropertyKey) -> Option<(usize, Attrs)> {
        let found = self.0.props.borrow().shape.lookup(key)?;
        self.materialize();
        Some(found)
    }

    /// Crea las propiedades que una función deja para cuando alguien las mire.
    #[inline]
    pub(crate) fn materialize(&self) {
        if self.has_flag(Flags::LAZY) {
            self.unset_flag(Flags::LAZY);
            crate::function::materialize(self);
        }
    }

    /// Atributos de los elementos densos.
    pub(crate) fn dense_attrs(&self) -> Attrs {
        let flags = self.0.flags.get();
        if flags.has(Flags::FROZEN) {
            Attrs::ENUMERABLE
        } else if flags.has(Flags::SEALED) {
            Attrs::WRITABLE.with(Attrs::ENUMERABLE)
        } else {
            Attrs::ALL
        }
    }

    /// Propiedad propia guardada en el objeto. No incluye las que calcula un objeto exótico.
    pub(crate) fn own(&self, key: &PropertyKey) -> Option<Property> {
        if let PropertyKey::Index(index) = key {
            let props = self.0.props.borrow();
            return match &props.elements {
                Elements::Dense(dense) => match dense.get(*index as usize) {
                    None | Some(Value::Empty) => None,
                    Some(value) => Some(Property::Data { value: value.clone(), attrs: self.dense_attrs() }),
                },
                Elements::Sparse(map) => map.get(index).map(|(slot, attrs)| Property::from_slot(slot, *attrs)),
            };
        }
        let (at, attrs) = self.find_own(key)?;
        self.0.props.borrow().slots.get(at).map(|slot| Property::from_slot(slot, attrs))
    }

    /// Verdadero si tiene guardada esa propiedad.
    pub(crate) fn has_own(&self, key: &PropertyKey) -> bool {
        let props = self.0.props.borrow();
        match (key, &props.elements) {
            (PropertyKey::Index(index), Elements::Dense(dense)) => {
                dense.get(*index as usize).is_some_and(|v| !v.is_empty_marker())
            }
            (PropertyKey::Index(index), Elements::Sparse(map)) => map.contains_key(index),
            _ => props.shape.lookup(key).is_some(),
        }
    }

    /// Crea o sustituye una propiedad con sus atributos, sin comprobar si está permitido.
    pub(crate) fn put_own(&self, key: &PropertyKey, property: Property) {
        if let PropertyKey::Index(index) = key {
            return self.put_element(*index, property);
        }
        self.materialize();
        let (slot, attrs) = property.into_slot();
        let mut props = self.0.props.borrow_mut();
        let old = match props.shape.lookup(key) {
            Some((at, old_attrs)) => {
                if old_attrs != attrs {
                    self.structure_changed();
                    props.shape = props.shape.change(self.heap(), at, attrs);
                    self.shape_changed(props.shape.id);
                } else if !matches!(props.slots[at], Slot::Data(_)) {
                    // Una caché puede haber apuntado qué función era.
                    self.structure_changed();
                }
                Some(std::mem::replace(&mut props.slots[at], slot))
            }
            None => {
                self.structure_changed();
                props.shape = props.shape.add(self.heap(), key, attrs);
                self.shape_changed(props.shape.id);
                props.slots.push(slot);
                None
            }
        };
        // El valor anterior se suelta sin tener el objeto prestado: al soltarse puede llegar a otros objetos.
        drop(props);
        drop(old);
    }

    fn put_element(&self, index: u32, property: Property) {
        let mut props = self.0.props.borrow_mut();
        let length = props.length as usize;
        let dense_attrs = self.dense_attrs();
        let fits = match (&props.elements, &property) {
            (Elements::Dense(dense), Property::Data { attrs, .. }) => {
                *attrs == dense_attrs && dense.accepts(index as usize, length)
            }
            _ => false,
        };
        if !fits {
            self.structure_changed();
        }
        let old = match (&mut props.elements, property) {
            (Elements::Dense(dense), Property::Data { value, .. }) if fits => {
                dense.set(index as usize, value).map(Slot::Data)
            }
            (elements, property) => {
                elements.make_sparse(dense_attrs).insert(index, property.into_slot()).map(|(slot, _)| slot)
            }
        };
        if self.has_flag(Flags::ARRAY) {
            props.length = props.length.max(index + 1);
        }
        drop(props);
        drop(old);
    }

    /// Cambia el valor de una propiedad que ya existe y tiene valor.
    pub(crate) fn write_slot(&self, at: usize, value: Value) {
        let old = std::mem::replace(&mut self.0.props.borrow_mut().slots[at], Slot::Data(value));
        drop(old);
    }

    /// Quita una propiedad, sin comprobar si está permitido.
    pub(crate) fn remove_own(&self, key: &PropertyKey) {
        self.structure_changed();
        if let PropertyKey::Index(index) = key {
            let mut props = self.0.props.borrow_mut();
            let old = match &mut props.elements {
                Elements::Dense(dense) => {
                    let old = dense.get_mut(*index as usize).map(|v| Slot::Data(std::mem::replace(v, Value::Empty)));
                    dense.trim();
                    old
                }
                Elements::Sparse(map) => map.remove(index).map(|(slot, _)| slot),
            };
            drop(props);
            drop(old);
            return;
        }
        let Some((at, _)) = self.find_own(key) else { return };
        let mut props = self.0.props.borrow_mut();
        props.shape = props.shape.to_dictionary();
        self.shape_changed(0);
        let old = std::mem::replace(&mut props.slots[at], Slot::Data(Value::Undefined));
        if props.shape.remove(at) {
            let kept = props.shape.compact();
            let mut slots: Vec<Option<Slot>> = props.slots.take().into_iter().map(Some).collect();
            props.slots = kept.into_iter().filter_map(|at| slots[at].take()).collect::<Vec<Slot>>().into();
        }
        drop(props);
        drop(old);
    }

    /// Si guarda sus propiedades como todos: lo que hay guardado es todo lo que tiene (salvo la longitud de un array).
    pub(crate) fn is_plain(&self) -> bool {
        let methods: *const InternalMethods = self.methods();
        let known = [&raw const ORDINARY, &raw const array::ARRAY];
        known.contains(&methods) && !self.has_flag(Flags::OPAQUE)
    }

    /// Los nombres enumerables guardados, sin símbolos.
    fn stored_enumerable_names(&self) -> Vec<PropertyKey> {
        let props = self.0.props.borrow();
        let mut names = Vec::with_capacity(props.shape.count());
        match &props.elements {
            // Cerrar un objeto no quita que sus propiedades sean enumerables: las densas lo son siempre.
            Elements::Dense(dense) => names.extend(dense.indices()),
            Elements::Sparse(map) => {
                names.extend(
                    map.iter().filter(|(_, (_, attrs))| attrs.is_enumerable()).map(|(&i, _)| PropertyKey::Index(i)),
                );
            }
        }
        props.shape.for_each(|_, key, attrs| {
            if attrs.is_enumerable() && !key.is_symbol() {
                names.push(key.clone());
            }
        });
        names
    }

    /// Todas las claves guardadas, en el orden de la norma: índices, textos y símbolos. Los nombres privados no salen.
    pub(crate) fn stored_keys(&self) -> Vec<PropertyKey> {
        let props = self.0.props.borrow();
        let mut keys: Vec<PropertyKey> = match &props.elements {
            Elements::Dense(dense) => dense.indices().collect(),
            Elements::Sparse(map) => map.keys().map(|&i| PropertyKey::Index(i)).collect(),
        };
        let mut symbols = Vec::new();
        props.shape.for_each(|_, key, _| match key {
            PropertyKey::Symbol(symbol) if symbol.is_private() => {}
            PropertyKey::Symbol(_) => symbols.push(key.clone()),
            _ => keys.push(key.clone()),
        });
        keys.append(&mut symbols);
        keys
    }

    /// Cierra el objeto y todo lo que tiene guardado.
    pub(crate) fn close(&self, level: Integrity) {
        self.structure_changed();
        self.materialize();
        let mut props = self.0.props.borrow_mut();
        props.shape = props.shape.close(self.heap(), level);
        self.shape_changed(props.shape.id);
        if let Elements::Sparse(map) = &mut props.elements {
            map.values_mut().for_each(|(_, attrs)| *attrs = level.restrict(*attrs));
        }
        drop(props);
        self.set_flag(Flags::NOT_EXTENSIBLE);
        if level != Integrity::Closed {
            self.set_flag(Flags::SEALED);
        }
        if level == Integrity::Frozen {
            self.set_flag(Flags::FROZEN.with(Flags::FIXED_LENGTH));
        }
    }
}

impl WeakObject {
    /// El objeto, si sigue vivo.
    pub fn upgrade(&self) -> Option<Object> {
        self.0.upgrade().map(Object)
    }

    /// Verdadero si es una referencia a `object`.
    pub fn is(&self, object: &Object) -> bool {
        std::ptr::eq(self.0.as_ptr(), Rc::as_ptr(&object.0))
    }
}

impl PartialEq for Object {
    fn eq(&self, other: &Object) -> bool {
        self.ptr_eq(other)
    }
}

impl Eq for Object {}

impl Hash for Object {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.address().hash(state);
    }
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[object {}]", self.class_name())
    }
}
