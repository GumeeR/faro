//! Un mundo: el objeto global con todos los objetos predefinidos.
//!
//! Un [`Context`](crate::Context) puede tener varios, uno por cada documento: dos `iframe` comparten objetos, pero cada uno
//! tiene su propio `Array`. Cada función recuerda en qué mundo se creó.

use faro_base::hash::HashMap;
use std::any::{Any, TypeId};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};

use crate::builtins::regexp::RegexState;
use crate::code::TaggedTemplate;
use crate::gc::{Alloc, Header, Heap, Node, NodeKind};
use crate::key::PropertyKey;
use crate::names::Names;
use crate::object::{self, NewObject, Object};
use crate::shape::{Attrs, Shape};
use crate::{Trace, Tracer, Value};

/// Mundo. Clonarlo da otra referencia al mismo.
#[derive(Clone)]
pub struct Realm(Rc<RealmInner>);

impl Realm {
    /// Dónde está lo que guarda, que no cambia mientras viva.
    pub(crate) fn address(&self) -> usize {
        Rc::as_ptr(&self.0).addr()
    }
}

pub(crate) struct RealmInner {
    header: Header,
    id: u32,
    /// Lo que guarda aquí el anfitrión: en un navegador, el documento.
    state: RefCell<Option<Rc<dyn RealmState>>>,
    names: Rc<Names>,
    global: Object,
    /// Lo que vale `this` en el nivel superior: el objeto global, salvo que el anfitrión ponga otro delante.
    global_this: RefCell<Object>,
    intrinsics: Intrinsics,
    function_shapes: [OnceCell<Rc<Shape>>; 4],
    /// La de los objetos `{value, done}`.
    iter_result_shape: OnceCell<Rc<Shape>>,
    /// Variables `let`, `const` y `class` del nivel superior de los guiones.
    lexicals: RefCell<Lexicals>,
    pub(crate) templates: RefCell<TemplateMap>,
    /// Prototipo y constructor de las clases del anfitrión, por el tipo de sus datos.
    pub(crate) classes: RefCell<HashMap<TypeId, (Object, Option<Object>)>>,
    pub(crate) modules: RefCell<crate::module::ModuleMap>,
    /// Funciones de la biblioteca escritas en JavaScript, por su código. Se compilan la primera vez que hacen falta.
    pub(crate) helpers: RefCell<HashMap<&'static str, Object>>,
    pub(crate) array_iteration: Cell<ArrayIteration>,
    pub(crate) regex: OnceCell<RegexState>,
}

/// Lo que puede guardar el anfitrión en un mundo.
trait RealmState: Any + Trace {}

impl<T: Any + Trace> RealmState for T {}

/// Mundo que no se mantiene vivo.
pub(crate) struct WeakRealm(u32, Weak<RealmInner>);

impl WeakRealm {
    /// El mundo, si es el de ese número y todavía existe.
    pub(crate) fn find(&self, id: u32) -> Option<Realm> {
        if self.0 == id { self.1.upgrade().map(Realm) } else { None }
    }

    pub(crate) fn is_alive(&self) -> bool {
        self.1.strong_count() > 0
    }
}

/// Dónde están las dos propiedades de las que depende recorrer un array, para comprobar deprisa que siguen como al
/// principio: si es así, no hace falta crear el iterador.
#[derive(Clone, Copy, Default)]
pub(crate) struct ArrayIteration {
    /// `Heap::proto_epoch` cuando se miró. Si ha cambiado, hay que volver a mirar.
    pub(crate) epoch: u32,
    /// Puestos de `Array.prototype[Symbol.iterator]` y de `next` en el prototipo de los iteradores, si todo es corriente.
    pub(crate) slots: Option<(u32, u32)>,
}

/// Primer argumento de cada plantilla etiquetada, por el sitio del programa en que está. Vale mientras exista ese programa.
#[derive(Default)]
pub(crate) struct TemplateMap(HashMap<*const TaggedTemplate, (Weak<TaggedTemplate>, Object)>);

impl TemplateMap {
    pub(crate) fn get(&self, site: &Rc<TaggedTemplate>) -> Option<Object> {
        self.0.get(&Rc::as_ptr(site)).map(|(_, object)| object.clone())
    }

    pub(crate) fn insert(&mut self, site: &Rc<TaggedTemplate>, object: Object) {
        self.0.insert(Rc::as_ptr(site), (Rc::downgrade(site), object));
    }

    /// Saca los de programas que ya no existen. Mientras no se haga, su referencia débil impide que otro ocupe su dirección.
    fn take_unused(&mut self) -> Vec<Object> {
        let is_unused =
            |_: &*const TaggedTemplate, (site, _): &mut (Weak<TaggedTemplate>, Object)| site.strong_count() == 0;
        self.0.extract_if(is_unused).map(|(_, (_, object))| object).collect()
    }
}

/// Variables léxicas globales.
#[derive(Default)]
pub(crate) struct Lexicals {
    index: HashMap<PropertyKey, u32>,
    pub(crate) values: Vec<(Value, bool)>,
}

/// Propiedades que tiene cada clase de función al crearse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FunctionShape {
    /// `length` y `name`.
    Method,
    /// Además, un `prototype` que se puede cambiar.
    Constructor,
    /// Igual, para los generadores: tienen otro prototipo, así que la forma no es la misma.
    Generator,
    /// Un `prototype` que no se puede cambiar.
    Class,
}

/// Declara los objetos predefinidos. Se crean todos a la vez, vacíos, y después cada archivo de `builtins` llena los suyos:
/// así ninguno tiene que esperar a que exista otro.
macro_rules! intrinsics {
    ($($(#[$doc:meta])* $field:ident: $make:expr,)+) => {
        /// Objetos predefinidos que el motor necesita encontrar aunque el programa cambie los globales.
        pub(crate) struct Intrinsics {
            $($(#[$doc])* pub(crate) $field: Object,)+
        }

        impl Intrinsics {
            fn new(heap: &Rc<Heap>) -> Intrinsics {
                Intrinsics { $($field: ($make)(heap),)+ }
            }

            fn trace(&self, tracer: &mut Tracer<'_>) {
                $(self.$field.trace(tracer);)+
            }
        }
    };
}

fn plain(heap: &Rc<Heap>) -> Object {
    NewObject::with_proto(heap, None).alloc(heap)
}

intrinsics! {
    object: plain,
    object_prototype: object::new_immutable_prototype,
    /// `Object.prototype.toString`
    object_to_string: plain,
    function: plain,
    function_prototype: plain,
    /// `Function.prototype[Symbol.hasInstance]`
    has_instance: plain,
    array: plain,
    array_prototype: object::array::new_blank_array,
    /// `Array.prototype.values`, que es también el iterador de los arrays.
    array_values: plain,
    string: plain,
    string_prototype: plain,
    number: plain,
    number_prototype: plain,
    boolean: plain,
    boolean_prototype: plain,
    symbol: plain,
    symbol_prototype: plain,
    bigint: plain,
    bigint_prototype: plain,
    error: plain,
    error_prototype: plain,
    /// `Error.prototype.toString`
    error_to_string: plain,
    /// Las dos funciones de la propiedad `stack` de los errores.
    stack_getter: plain,
    stack_setter: plain,
    eval_error_prototype: plain,
    range_error_prototype: plain,
    reference_error_prototype: plain,
    syntax_error_prototype: plain,
    type_error_prototype: plain,
    uri_error_prototype: plain,
    aggregate_error_prototype: plain,
    iterator: plain,
    iterator_prototype: plain,
    async_iterator_prototype: plain,
    /// `[Symbol.asyncIterator]` de los iteradores asíncronos.
    async_iterator: plain,
    array_iterator_prototype: plain,
    /// El `next` de los iteradores de array.
    array_iterator_next: plain,
    string_iterator_prototype: plain,
    map_iterator_prototype: plain,
    map_iterator_next: plain,
    set_iterator_prototype: plain,
    set_iterator_next: plain,
    /// Lo que devuelven los ayudantes de `Iterator.prototype`, como `map`.
    iterator_helper_prototype: plain,
    /// Lo que devuelve `Iterator.from` con un iterador que no hereda de `Iterator.prototype`.
    wrap_iterator_prototype: plain,
    /// Adapta un iterador corriente para `for await`.
    async_from_sync_iterator_prototype: plain,
    generator_function: plain,
    generator_function_prototype: plain,
    generator_prototype: plain,
    generator_next: plain,
    async_function: plain,
    async_function_prototype: plain,
    async_generator_function: plain,
    async_generator_function_prototype: plain,
    async_generator_prototype: plain,
    date: plain,
    date_prototype: plain,
    regexp: plain,
    regexp_prototype: plain,
    /// `RegExp.prototype.exec`
    regexp_exec: plain,
    /// Lo que devuelve `matchAll`.
    regexp_string_iterator_prototype: plain,
    regexp_string_iterator_next: plain,
    promise: plain,
    promise_prototype: plain,
    /// `Promise.prototype.then`
    promise_then: plain,
    map: plain,
    map_prototype: plain,
    set: plain,
    set_prototype: plain,
    weak_map: plain,
    weak_map_prototype: plain,
    weak_set: plain,
    weak_set_prototype: plain,
    weak_ref: plain,
    weak_ref_prototype: plain,
    finalization_registry: plain,
    finalization_registry_prototype: plain,
    proxy: plain,
    array_buffer: plain,
    array_buffer_prototype: plain,
    shared_array_buffer: plain,
    shared_array_buffer_prototype: plain,
    /// `%TypedArray%`, del que heredan los doce siguientes.
    typed_array: plain,
    typed_array_prototype: plain,
    /// La función que lee `length` en los arrays con tipo.
    typed_array_length: plain,
    uint8_array: plain,
    uint8_array_prototype: plain,
    int8_array: plain,
    int8_array_prototype: plain,
    uint16_array: plain,
    uint16_array_prototype: plain,
    int16_array: plain,
    int16_array_prototype: plain,
    uint32_array: plain,
    uint32_array_prototype: plain,
    int32_array: plain,
    int32_array_prototype: plain,
    biguint64_array: plain,
    biguint64_array_prototype: plain,
    bigint64_array: plain,
    bigint64_array_prototype: plain,
    uint8_clamped_array: plain,
    uint8_clamped_array_prototype: plain,
    float32_array: plain,
    float32_array_prototype: plain,
    float64_array: plain,
    float64_array_prototype: plain,
    float16_array: plain,
    float16_array_prototype: plain,
    data_view: plain,
    data_view_prototype: plain,
    intl_number_format_prototype: plain,
    intl_date_time_format_prototype: plain,
    intl_plural_rules_prototype: plain,
    intl_relative_time_format_prototype: plain,
    intl_list_format_prototype: plain,
    intl_display_names_prototype: plain,
    intl_collator_prototype: plain,
    intl_segmenter_prototype: plain,
    intl_locale_prototype: plain,
    intl_duration_format_prototype: plain,
    /// Lo que devuelve `Intl.Segmenter.prototype.segment`, y su iterador.
    intl_segments_prototype: plain,
    intl_segment_iterator_prototype: plain,
    /// La función global `eval`: una llamada a ella con ese nombre ve las variables que la rodean.
    eval: plain,
    /// La función que lanza el `TypeError` de `arguments.callee` en modo estricto.
    throw_type_error: plain,
}

impl Realm {
    /// Mundo con sus objetos predefinidos vacíos: los llena `builtins::install`.
    pub(crate) fn new(heap: &Rc<Heap>, names: &Rc<Names>, id: u32) -> Realm {
        let intrinsics = Intrinsics::new(heap);
        let global = NewObject::with_proto(heap, Some(&intrinsics.object_prototype)).alloc(heap);
        Realm(heap.alloc(|header| RealmInner {
            header,
            id,
            state: RefCell::default(),
            names: names.clone(),
            global_this: RefCell::new(global.clone()),
            global,
            intrinsics,
            function_shapes: Default::default(),
            iter_result_shape: OnceCell::new(),
            lexicals: RefCell::default(),
            templates: RefCell::default(),
            classes: RefCell::default(),
            modules: RefCell::default(),
            helpers: RefCell::default(),
            array_iteration: Cell::default(),
            regex: OnceCell::new(),
        }))
    }

    pub(crate) fn header(&self) -> &Header {
        &self.0.header
    }

    pub(crate) fn downgrade(&self) -> WeakRealm {
        WeakRealm(self.0.id, Rc::downgrade(&self.0))
    }

    /// Número que lo distingue de los demás mundos de su contexto. No se repite.
    pub fn id(&self) -> u32 {
        self.0.id
    }

    /// Guarda un dato del anfitrión en este mundo, en lugar del que hubiera. A diferencia de los de
    /// [`Context::set_state`](crate::Context::set_state), se va con él: por eso tiene que enseñar al recolector los valores que guarda.
    pub fn set_state<T: Trace + 'static>(&self, state: T) {
        let old = self.0.state.replace(Some(Rc::new(state)));
        drop(old);
    }

    /// El dato del anfitrión, si es de ese tipo.
    pub fn state<T: Trace + 'static>(&self) -> Option<Rc<T>> {
        let state: Rc<dyn Any> = self.0.state.borrow().clone()?;
        state.downcast().ok()
    }

    /// Suelta las plantillas etiquetadas de los programas que ya no existen.
    pub(crate) fn forget_unused_templates(&self) {
        let unused = self.0.templates.borrow_mut().take_unused();
        drop(unused);
    }

    #[inline]
    pub(crate) fn ptr_eq(&self, other: &Realm) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn names(&self) -> &Names {
        &self.0.names
    }

    /// El objeto global.
    #[inline]
    pub fn global(&self) -> &Object {
        &self.0.global
    }

    pub(crate) fn global_this(&self) -> Object {
        self.0.global_this.borrow().clone()
    }

    pub(crate) fn set_global_this(&self, object: Object) {
        let old = self.0.global_this.replace(object);
        drop(old);
    }

    #[inline]
    pub(crate) fn intrinsics(&self) -> &Intrinsics {
        &self.0.intrinsics
    }

    #[inline]
    pub(crate) fn lexicals(&self) -> &RefCell<Lexicals> {
        &self.0.lexicals
    }

    #[inline]
    pub(crate) fn inner(&self) -> &RealmInner {
        &self.0
    }

    /// Forma con la que se crean las funciones, que ya cuenta con sus propiedades.
    pub(crate) fn function_shape(&self, proto: &Object, kind: FunctionShape) -> Rc<Shape> {
        let names = &self.0.names;
        let build = || {
            let heap = &self.0.header.heap;
            let shape = proto.root_shape();
            let shape = shape.add(heap, &names.length, Attrs::READONLY).add(heap, &names.name, Attrs::READONLY);
            match kind {
                FunctionShape::Method => shape,
                FunctionShape::Constructor | FunctionShape::Generator => {
                    shape.add(heap, &names.prototype, Attrs::WRITABLE)
                }
                FunctionShape::Class => shape.add(heap, &names.prototype, Attrs::NONE),
            }
        };
        // Las que tienen otro prototipo son raras: su forma sale de la raíz de ese prototipo, que ya recuerda el camino.
        if kind == FunctionShape::Generator || !proto.ptr_eq(&self.0.intrinsics.function_prototype) {
            return build();
        }
        self.0.function_shapes[kind as usize].get_or_init(build).clone()
    }
}

impl Realm {
    /// Forma de los resultados de los iteradores.
    pub(crate) fn iter_result_shape(&self) -> Rc<Shape> {
        let build = || {
            let heap = &self.0.header.heap;
            let root = self.0.intrinsics.object_prototype.root_shape();
            root.add(heap, &self.0.names.value, Attrs::ALL).add(heap, &self.0.names.done, Attrs::ALL)
        };
        self.0.iter_result_shape.get_or_init(build).clone()
    }
}

impl Lexicals {
    #[inline]
    pub(crate) fn slot(&self, key: &PropertyKey) -> Option<u32> {
        if self.index.is_empty() { None } else { self.index.get(key).copied() }
    }

    #[inline]
    pub(crate) fn get(&self, slot: u32) -> Option<&(Value, bool)> {
        self.values.get(slot as usize)
    }

    /// Cambia el valor y devuelve el anterior, para soltarlo cuando la tabla ya no esté prestada.
    pub(crate) fn set(&mut self, slot: u32, value: Value) -> Option<Value> {
        self.values.get_mut(slot as usize).map(|(old, _)| std::mem::replace(old, value))
    }

    /// Declara una variable sin inicializar.
    pub(crate) fn declare(&mut self, key: PropertyKey, is_const: bool) {
        self.index.insert(key, self.values.len() as u32);
        self.values.push((Value::Empty, is_const));
    }
}

impl Alloc for RealmInner {
    const KIND: NodeKind = NodeKind::Realm;
}

impl Node for RealmInner {
    fn header(&self) -> &Header {
        &self.header
    }

    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.global.trace(tracer);
        self.global_this.trace(tracer);
        if let Ok(state) = self.state.try_borrow()
            && let Some(state) = &*state
        {
            state.trace(tracer);
        }
        self.intrinsics.trace(tracer);
        if let Ok(lexicals) = self.lexicals.try_borrow() {
            lexicals.values.iter().for_each(|(value, _)| value.trace(tracer));
        }
        if let Ok(templates) = self.templates.try_borrow() {
            templates.0.values().for_each(|(_, object)| object.trace(tracer));
        }
        self.helpers.trace(tracer);
        if let Some(regex) = self.regex.get() {
            regex.trace(tracer);
        }
        if let Ok(classes) = self.classes.try_borrow() {
            classes.values().for_each(|(prototype, constructor)| {
                prototype.trace(tracer);
                constructor.trace(tracer);
            });
        }
        if let Ok(modules) = self.modules.try_borrow() {
            modules.trace(tracer);
        }
    }

    // Los predefinidos no hace falta soltarlos: todos los caminos que vuelven aquí pasan por alguna función, y al vaciarla
    // suelta su mundo.
    fn clear(&self) {
        let lexicals = self.lexicals.take();
        let templates = self.templates.take();
        let helpers = self.helpers.take();
        let classes = self.classes.take();
        let modules = self.modules.take();
        let state = self.state.take();
        drop((lexicals, templates, helpers, classes, modules, state));
    }
}
