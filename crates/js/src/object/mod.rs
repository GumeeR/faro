//! Objetos: dónde guardan sus propiedades y qué datos internos llevan.
//!
//! Aquí está el **almacén**, que no ejecuta JavaScript ni falla. Las operaciones de la norma (`[[Get]]`, `[[Set]]`…), que
//! sí pueden hacerlo, están en [`internal`].

mod arguments;
pub(crate) mod array;
mod elements;
mod exotic;
mod fork;
mod internal;
mod lineage;
mod namespace;
mod path;
mod property;
mod proxy;
mod shells;
mod string;
mod typed;

use faro_base::hash::HashMap;
use std::any::Any;
use std::cell::{Cell, OnceCell, Ref, RefCell, RefMut};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};

use crate::memory::List;

pub(crate) use arguments::{Arguments, new_sloppy_arguments, new_strict_arguments, untouched_arguments};
pub(crate) use elements::{Dense, ElementMap, Sparse};
pub use exotic::{IndexedAccess, KnowsName, NamedAccess};
pub use internal::InternalMethods;
pub(crate) use internal::{ORDINARY, new_immutable_prototype};
use lineage::Lineage;
pub(crate) use namespace::{Export, Namespace, fill_namespace, new_namespace};
pub(crate) use path::Path;
pub(crate) use property::{Accessor, Slot};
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
use crate::{Context, Forker, Preview, Trace, Tracer, Value};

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

    /// Una copia para el objeto que corresponde a este al [copiar su mundo](Context::fork_realm), con los valores y los objetos que da `forker` en lugar de los
    /// suyos. Si no se dice cómo, un mundo en el que haya alguno de estos no se puede copiar.
    ///
    /// ```
    /// use faro_js::{Context, Forker, NativeData, Trace, Tracer, Value};
    /// use std::rc::Rc;
    ///
    /// struct Holder(Value);
    /// impl Trace for Holder {
    ///     fn trace(&self, tracer: &mut Tracer<'_>) { self.0.trace(tracer); }
    /// }
    /// impl NativeData for Holder {
    ///     fn class_name(&self) -> &'static str { "Holder" }
    ///     fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> { Some(Rc::new(Holder(forker.value(&self.0)))) }
    /// }
    ///
    /// let mut ctx = Context::new();
    /// let model = ctx.new_realm();
    /// let holder = ctx.in_realm(&model, |ctx| { let held = ctx.eval("globalThis.held = {}").unwrap(); ctx.new_instance(Holder(held)) });
    /// let (frame, copies) = ctx.fork_realm(&model, &[holder]).unwrap();
    /// let held = ctx.in_realm(&frame, |ctx| ctx.eval("held")).unwrap();
    /// assert!(copies[0].data::<Holder>().unwrap().0.strict_equals(&held));
    /// ```
    fn fork(&self, forker: &mut Forker) -> Option<Rc<dyn NativeData>> {
        let _ = forker;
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
    annex: OnceCell<Box<Annex>>,
}

/// Rasgos de un objeto que se consultan sin mirar su interior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Flags(u16);

impl Flags {
    pub(crate) const NONE: Flags = Flags(0);
    pub(crate) const NOT_EXTENSIBLE: Flags = Flags(1);
    /// Es prototipo de otro, o lo va a ser. Cambiar su estructura invalida cachés, y en cuanto cambia deja de [compartir](Object::separate) su forma.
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
    pub(crate) proto: Option<Object>,
}

/// Datos internos, según la clase de objeto. La representación está fijada para que la conozca el código máquina.
///
/// Los de una función pueden estar prestados mientras se ejecuta: no se pueden tomar para cambiarlos.
#[repr(C, u8)]
pub(crate) enum Kind {
    /// Objeto corriente o array, que no tienen más datos que sus propiedades con índice. Ninguno es [`Flags::EXOTIC_INDICES`]: el código máquina no lo mira.
    Dense(Dense),
    /// Función escrita en JavaScript.
    Closure(Closure),
    /// Función escrita en Rust.
    Native(NativeFunction),
    /// Array con tipo.
    Typed(View),
    /// Todo lo demás: predefinidos con estado y objetos del anfitrión.
    Data(Rc<dyn NativeData>),
    /// Como [`Kind::Dense`], con las propiedades con índice en un árbol.
    Sparse(Sparse),
    /// El objeto `arguments`.
    Arguments(Arguments),
}

/// Lo que no cabe en todos porque solo lo necesitan unos pocos, y los que son prototipo de otros.
#[derive(Default)]
struct Annex {
    rare: RefCell<Rare>,
    /// Solo si alguna caché ha dependido de él.
    lineage: OnceCell<Box<Lineage>>,
}

/// Lo que casi ningún objeto necesita.
#[derive(Default)]
pub(crate) struct Rare {
    /// Forma inicial de los objetos que tienen a este por prototipo.
    root_shape: Option<Rc<Shape>>,
    /// Valores que le asocian los `WeakMap`, por el número del mapa.
    pub(crate) weak_entries: HashMap<u64, Value>,
    pub(crate) finalizers: Finalizers,
    /// Propiedades con índice de un objeto que no las puede guardar con sus datos.
    elements: ElementMap,
    /// En una clase, la función que crea los campos de cada instancia.
    pub(crate) fields: Option<Object>,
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
            shape: if shape.is_dictionary() && Rc::strong_count(&shape) > 1 { shape.for_object() } else { shape },
            proto,
            kind: Kind::default(),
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
            match data.named() {
                // Su forma cambia de número cuando cambian sus nombres, así que no puede ser la de otros.
                Some(named) if named.knows.is_some() => {
                    debug_assert!(named.overrides && self.slots.is_empty());
                    if let Some(proto) = &self.proto {
                        proto.mark_prototype();
                    }
                    self.shape = Shape::empty_dictionary();
                }
                Some(_) => self.flags = self.flags.with(Flags::EXOTIC_NAMES),
                None => {}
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
        match self.kind {
            // La cáscara de un array conserva su lista.
            Kind::Dense(dense) if dense.data.capacity() == 0 => {
                if dense.length > 0
                    && let Some(kept) = shell.kind.borrow_mut().dense_mut()
                {
                    kept.length = dense.length;
                }
            }
            kind => *shell.kind.borrow_mut() = kind,
        }
        let mut props = shell.props.borrow_mut();
        props.shape = self.shape;
        props.proto = self.proto;
        if self.slots.is_empty() {
            props.slots.make_room(needed);
        } else {
            props.slots = self.slots.into();
        }
        drop(props);
        Object(shell)
    }

    /// Lo crea en memoria nueva.
    fn build(self, heap: &Rc<Heap>) -> Object {
        debug_assert!(!self.flags.has(Flags::EXOTIC_INDICES) || self.kind.dense().is_none());
        let is_cacheable = self.flags.0 & Flags::UNCACHEABLE.0 == 0;
        let shape_id = Cell::new(if is_cacheable { self.shape.id } else { 0 });
        Object(heap.alloc(|header| ObjectInner {
            header,
            methods: Cell::new(self.methods),
            shape_id,
            flags: Cell::new(self.flags),
            home: Cell::new(0),
            props: RefCell::new(Props { shape: self.shape, slots: self.slots.into(), proto: self.proto }),
            kind: RefCell::new(self.kind),
            annex: OnceCell::new(),
        }))
    }
}

/// Un objeto corriente y vacío que va a tener propiedades que no tendrá ningún otro: no comparte su forma con nadie.
pub(crate) fn new_singleton(heap: &Rc<Heap>, proto: Option<Object>) -> Object {
    if let Some(proto) = &proto {
        proto.mark_prototype();
    }
    NewObject::ordinary(Shape::empty_dictionary(), proto).alloc(heap)
}

/// Lo mismo, si va a ser prototipo de otros.
pub(crate) fn new_prototype(heap: &Rc<Heap>, proto: Option<Object>) -> Object {
    let object = new_singleton(heap, proto);
    object.mark_prototype();
    object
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
            props.proto.trace(tracer);
        }
        if let Ok(kind) = self.kind.try_borrow() {
            match &*kind {
                Kind::Dense(dense) => dense.data.trace(tracer),
                Kind::Closure(closure) => closure.trace(tracer),
                Kind::Native(native) => native.trace(tracer),
                Kind::Typed(view) => view.trace(tracer),
                Kind::Data(data) => data.trace(tracer),
                Kind::Sparse(sparse) => sparse.trace(tracer),
                Kind::Arguments(arguments) => arguments.trace(tracer),
            }
        }
        if let Some(annex) = self.annex.get()
            && let Ok(rare) = annex.rare.try_borrow()
        {
            for (map, value) in &rare.weak_entries {
                tracer.weak_entry(*map, value);
            }
            elements::trace_elements(&rare.elements, tracer);
            rare.fields.trace(tracer);
        }
    }

    fn touch(&self) -> bool {
        let has_object = |props: Ref<'_, Props>| matches!(props.slots.first(), Some(Slot::Data(Value::Object(_))));
        self.props.try_borrow().is_ok_and(has_object)
    }

    fn clear(&self) {
        let (slots, proto) = {
            let mut props = self.props.borrow_mut();
            // La forma sigue diciendo qué propiedades había: sin huecos que las respalden, no puede quedarse.
            props.shape = Shape::empty_dictionary();
            (std::mem::take(&mut props.slots), props.proto.take())
        };
        self.shape_id.set(0);
        self.flags.set(self.flags.get().without(Flags::LAZY));
        let kind = self.kind.take();
        let rare = self.annex.get().map(|annex| {
            if let Some(lineage) = annex.lineage.get() {
                lineage.clear();
            }
            annex.rare.take()
        });
        drop((slots, proto, kind, rare));
    }

    fn is_untidy(&self) -> bool {
        self.annex.get().is_some_and(|annex| annex.rare.borrow().root_shape.is_some())
    }

    fn tidy(&self) {
        if let Some(shape) = self.annex.get().and_then(|annex| annex.rare.borrow().root_shape.clone()) {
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
            props.proto = None;
            *self.kind.get_mut() = Kind::default();
            self.annex.take();
            heap.leave_drop();
        } else {
            let slots = std::mem::take(&mut props.slots);
            let kind = std::mem::take(self.kind.get_mut());
            heap.discard(Box::new((slots, props.proto.take(), kind, self.annex.take())));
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

    /// Verdadero si alguien tiene otra referencia al mismo, esté donde esté.
    #[inline]
    pub fn is_shared(&self) -> bool {
        Rc::strong_count(&self.0) > 1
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

    /// Para cambiarlos. Con una función no se puede: los suyos están prestados mientras se ejecuta.
    #[inline]
    pub(crate) fn kind_mut(&self) -> RefMut<'_, Kind> {
        debug_assert!(!self.is_callable());
        self.0.kind.borrow_mut()
    }

    fn annex(&self) -> &Annex {
        self.0.annex.get_or_init(Box::default)
    }

    /// Lo que casi ningún objeto tiene. Lo crea si hace falta.
    pub(crate) fn rare(&self) -> &RefCell<Rare> {
        &self.annex().rare
    }

    /// Como [`rare`](Object::rare), sin crearlo.
    pub(crate) fn existing_rare(&self) -> Option<&RefCell<Rare>> {
        self.0.annex.get().map(|annex| &annex.rare)
    }

    fn lineage(&self) -> &Lineage {
        self.annex().lineage.get_or_init(Box::default)
    }

    #[inline]
    fn existing_lineage(&self) -> Option<&Lineage> {
        self.0.annex.get()?.lineage.get().map(|lineage| &**lineage)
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
            Kind::Dense(_) | Kind::Sparse(_) if self.is_array() => "Array",
            Kind::Dense(_) | Kind::Sparse(_) => "Object",
            Kind::Closure(_) | Kind::Native(_) => "Function",
            Kind::Typed(view) => view.element().array_name(),
            Kind::Data(data) => data.class_name(),
            Kind::Arguments(_) => "Arguments",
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
        if let Some(annex) = self.0.annex.get()
            && let Some(shape) = &annex.rare.borrow().root_shape
        {
            return action(shape);
        }
        action(&self.make_root_shape())
    }

    #[cold]
    fn make_root_shape(&self) -> Rc<Shape> {
        self.mark_prototype();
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
        if let Some(proto) = &proto {
            proto.mark_prototype();
        }
        let mut props = self.0.props.borrow_mut();
        let old = std::mem::replace(&mut props.proto, proto);
        self.separate(&mut props);
        if !props.shape.is_dictionary() {
            let mut shape = props.proto.as_ref().map_or_else(|| Shape::root(self.heap()), Object::root_shape);
            props.shape.for_each(|_, key, attrs| shape = shape.add(self.heap(), key, attrs));
            props.shape = shape;
        }
        self.shape_changed(props.shape.id);
        drop(props);
        if let Some(old) = &old {
            self.leave_lineage(old);
        }
        drop(old);
    }

    /// Hay que llamarla antes de cambiar qué propiedades tiene o sus atributos.
    #[inline]
    fn structure_changed(&self) {
        if self.has_flag(Flags::PROTOTYPE) {
            self.lineage_changed();
        }
    }

    /// Hay que llamarla antes de cambiar la forma. La de un prototipo pasa a ser solo suya: no hay otro igual, y las que fuera dejando por el camino no las
    /// aprovecharía nadie.
    fn separate(&self, props: &mut Props) {
        if self.has_flag(Flags::PROTOTYPE) && !props.shape.is_dictionary() {
            props.shape = props.shape.to_dictionary();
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

    /// Su forma pasa a ser otra para todas las cachés, aunque tenga las mismas propiedades. Solo vale si no la comparte.
    fn forget_shape(&self) {
        self.structure_changed();
        self.0.shape_id.set(0);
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
            return self.own_element(*index);
        }
        let (at, attrs) = self.find_own(key)?;
        self.0.props.borrow().slots.get(at).map(|slot| Property::from_slot(slot, attrs))
    }

    /// Verdadero si tiene guardada esa propiedad.
    pub(crate) fn has_own(&self, key: &PropertyKey) -> bool {
        match key {
            PropertyKey::Index(index) => self.has_own_element(*index),
            _ => self.0.props.borrow().shape.lookup(key).is_some(),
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
                    self.separate(&mut props);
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
                self.separate(&mut props);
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

    /// Añade una propiedad corriente que se sabe que no está: es [`put_own`](Object::put_own) sin buscarla.
    pub(crate) fn append(&self, key: &PropertyKey, value: Value) {
        debug_assert!(!self.has_own(key));
        self.materialize();
        self.structure_changed();
        let mut props = self.0.props.borrow_mut();
        self.separate(&mut props);
        props.shape = props.shape.add(self.heap(), key, Attrs::ALL);
        self.shape_changed(props.shape.id);
        props.slots.push(Slot::Data(value));
    }

    /// Cambia el valor de la propiedad de un puesto, si se puede escribir en ella sin llamar a nadie. Si no, lo devuelve.
    #[inline]
    pub(crate) fn rewrite(&self, at: usize, value: Value) -> Result<(), Value> {
        let mut props = self.0.props.borrow_mut();
        if !props.shape.attrs(at).is_writable() {
            return Err(value);
        }
        let Some(Slot::Data(place)) = props.slots.get_mut(at) else { return Err(value) };
        let old = std::mem::replace(place, value);
        drop(props);
        drop(old);
        Ok(())
    }

    /// Cambia el valor de una propiedad que ya existe y tiene valor.
    pub(crate) fn write_slot(&self, at: usize, value: Value) {
        let old = std::mem::replace(&mut self.0.props.borrow_mut().slots[at], Slot::Data(value));
        drop(old);
    }

    /// Dice que va a ser prototipo de otros.
    pub(crate) fn mark_prototype(&self) {
        self.set_flag(Flags::PROTOTYPE);
    }

    /// Quita una propiedad, sin comprobar si está permitido.
    pub(crate) fn remove_own(&self, key: &PropertyKey) {
        self.structure_changed();
        if let PropertyKey::Index(index) = key {
            return self.remove_element(*index);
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
        self.add_index_keys(&mut names, true);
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
        let mut keys = Vec::with_capacity(props.shape.count());
        self.add_index_keys(&mut keys, false);
        let mut symbols = Vec::new();
        props.shape.for_each(|_, key, _| match key {
            PropertyKey::Symbol(symbol) if symbol.is_private() => {}
            PropertyKey::Symbol(_) => symbols.push(key.clone()),
            _ => keys.push(key.clone()),
        });
        keys.append(&mut symbols);
        keys
    }

    /// Hace que salgan al recorrerlo todas sus propiedades con nombre, menos las que se digan. Es lo que distingue a las clases del navegador de las
    /// que se escriben con `class`.
    pub fn show_members(&self, except: &[&str]) {
        self.structure_changed();
        self.materialize();
        let mut props = self.0.props.borrow_mut();
        self.separate(&mut props);
        props.shape = props.shape.change_all(self.heap(), |key, attrs| {
            let is_hidden = match key {
                PropertyKey::String(name) => except.iter().any(|known| *name.as_string() == **known),
                _ => true,
            };
            if is_hidden || !attrs.is_configurable() { attrs } else { attrs.with(Attrs::ENUMERABLE) }
        });
        self.shape_changed(props.shape.id);
    }

    /// Cierra el objeto y todo lo que tiene guardado.
    pub(crate) fn close(&self, level: Integrity) {
        self.structure_changed();
        self.materialize();
        let mut props = self.0.props.borrow_mut();
        self.separate(&mut props);
        props.shape = props.shape.close(self.heap(), level);
        self.shape_changed(props.shape.id);
        drop(props);
        self.close_elements(level);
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

    /// Verdadero si el objeto sigue vivo.
    fn is_alive(&self) -> bool {
        self.0.strong_count() > 0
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_objeto_cabe_justo_en_160_octetos() {
        // Con las dos cuentas del `Rc`. Los trozos de memoria son de 128, 160 o 192: con un octeto más, cada objeto costaría 32.
        assert_eq!(size_of::<ObjectInner>(), 144);
        assert_eq!(NodeKind::Object.bytes() - NodeKind::Env.bytes(), 144 - size_of::<crate::env::EnvInner>());
    }

    #[test]
    fn los_prototipos_que_cambian_no_comparten_su_forma() {
        let mut ctx = Context::new();
        let mut has_own_shape = |source: &str| {
            let object = ctx.eval(source).unwrap().as_object().cloned().unwrap();
            let props = object.0.props.borrow();
            props.shape.is_dictionary()
        };
        for source in [
            "(class { f() {} g() {} }).prototype",
            "(class extends Array { get f() { return 1; } }).prototype",
            "function F() {} F.prototype.f = 1; F.prototype",
            "function G() {} G.prototype = { a: 1 }; G.prototype.b = 2; G.prototype",
            "var p = { a: 1 }; Object.create(p); p.b = 2; p",
            "var q = { a: 1 }; Object.setPrototypeOf({}, q); q.b = 2; q",
            "Array.prototype",
            "globalThis",
        ] {
            assert!(has_own_shape(source), "{source}");
        }
        // Mientras no cambie no gasta una forma, y lo que se crea con una clase la comparte siempre.
        for source in [
            "(function () {}).prototype",
            "var r = { a: 1 }; Object.create(r); r",
            "class P { constructor() { this.a = 1; this.b = 2; } f() {} } new P()",
            "({ a: 1, b: 2 })",
        ] {
            assert!(!has_own_shape(source), "{source}");
        }
    }

    struct Plain;
    crate::no_trace!(Plain);

    impl NativeData for Plain {
        fn class_name(&self) -> &'static str {
            "Plain"
        }
    }

    #[test]
    fn los_elementos_se_quedan_al_recibir_datos() {
        let mut ctx = Context::new();
        for (source, before, after) in [
            ("({ 0: 'a', 2: 'c' })", "0:a:true 2:c:true", "0:z:true 2:c:true 9:n:true"),
            ("Object.freeze({ 0: 'a', 2: 'c' })", "0:a:false 2:c:false", "0:a:false 2:c:false"),
            ("Object.seal({ 0: 'a', 2: 'c' })", "0:a:true 2:c:true", "0:z:true 2:c:true"),
            ("({ 0: 'a', 7000000: 'c' })", "0:a:true 7000000:c:true", "0:z:true 9:n:true 7000000:c:true"),
            ("Object.defineProperty({}, 0, { value: 'a' })", "0:a:false", "0:a:false 9:n:true"),
            ("({})", "", "0:z:true 9:n:true"),
        ] {
            let object = ctx.eval(source).unwrap().as_object().cloned().unwrap();
            object.set_data(Plain);
            ctx.collect_garbage();
            assert!(object.is::<Plain>() && object.class_name() == "Plain");
            ctx.global().set(&mut ctx, "o", object.clone()).unwrap();
            let show = "Object.entries(Object.getOwnPropertyDescriptors(o)).map(([k, d]) => [k, d.value, d.writable].join(':')).join(' ')";
            let text = |ctx: &mut Context| ctx.eval(show).unwrap().to_std_string(ctx).unwrap();
            assert_eq!(text(&mut ctx), before, "{source}");
            ctx.eval("o[0] = 'z'; o[9] = 'n'").unwrap();
            // Otros datos no se llevan lo que había.
            object.set_data(Plain);
            assert_eq!(text(&mut ctx), after, "{source}");
            assert!(object.has_no_elements() == after.is_empty());
        }
    }
}
