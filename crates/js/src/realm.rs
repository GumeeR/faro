//! Un mundo: el objeto global con todos los objetos predefinidos.
//!
//! Un [`Context`](crate::Context) puede tener varios, uno por cada documento: dos `iframe` comparten objetos, pero cada uno
//! tiene su propio `Array`. Cada función recuerda en qué mundo se creó.

use faro_base::hash::HashMap;
use std::any::{Any, TypeId};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};

use crate::builtins::console::ConsoleState;
use crate::builtins::regexp::RegexState;
use crate::code::TaggedTemplate;
use crate::gc::{Alloc, Header, Heap, Node, NodeKind};
use crate::key::PropertyKey;
use crate::names::Names;
use crate::object::{self, NewObject, Object};
use crate::shape::{Attrs, Shape};
use crate::{Forker, Trace, Tracer, Value};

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
    /// Las de los objetos `arguments`: el de las funciones que no son estrictas y el de las que sí.
    arguments_shapes: [OnceCell<Rc<Shape>>; 2],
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
    pub(crate) console: RefCell<ConsoleState>,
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
    /// La última época (`Heap::proto_epoch`) en la que se sabe que era así.
    pub(crate) epoch: u64,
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

            fn fork(&self, forker: &mut Forker) -> Intrinsics {
                Intrinsics { $($field: forker.object(&self.$field),)+ }
            }
        }
    };
}

fn plain(heap: &Rc<Heap>) -> Object {
    NewObject::with_proto(heap, None).alloc(heap)
}

fn prototype(heap: &Rc<Heap>) -> Object {
    object::new_prototype(heap, None)
}

intrinsics! {
    object: plain,
    object_prototype: object::new_immutable_prototype,
    /// `Object.prototype.toString`
    object_to_string: plain,
    function: plain,
    function_prototype: prototype,
    /// `Function.prototype[Symbol.hasInstance]`
    has_instance: plain,
    array: plain,
    array_prototype: object::array::new_blank_array,
    /// `Array.prototype.values`, que es también el iterador de los arrays.
    array_values: plain,
    string: plain,
    string_prototype: prototype,
    number: plain,
    number_prototype: prototype,
    boolean: plain,
    boolean_prototype: prototype,
    symbol: plain,
    symbol_prototype: prototype,
    bigint: plain,
    bigint_prototype: prototype,
    error: plain,
    error_prototype: prototype,
    /// `Error.prototype.toString`
    error_to_string: plain,
    /// Las dos funciones de la propiedad `stack` de los errores.
    stack_getter: plain,
    stack_setter: plain,
    eval_error_prototype: prototype,
    range_error_prototype: prototype,
    reference_error_prototype: prototype,
    syntax_error_prototype: prototype,
    type_error_prototype: prototype,
    uri_error_prototype: prototype,
    aggregate_error_prototype: prototype,
    iterator: plain,
    iterator_prototype: prototype,
    async_iterator_prototype: prototype,
    /// `[Symbol.asyncIterator]` de los iteradores asíncronos.
    async_iterator: plain,
    array_iterator_prototype: prototype,
    /// El `next` de los iteradores de array.
    array_iterator_next: plain,
    string_iterator_prototype: prototype,
    map_iterator_prototype: prototype,
    map_iterator_next: plain,
    set_iterator_prototype: prototype,
    set_iterator_next: plain,
    /// Lo que devuelven los ayudantes de `Iterator.prototype`, como `map`.
    iterator_helper_prototype: prototype,
    /// Lo que devuelve `Iterator.from` con un iterador que no hereda de `Iterator.prototype`.
    wrap_iterator_prototype: prototype,
    /// Adapta un iterador corriente para `for await`.
    async_from_sync_iterator_prototype: prototype,
    generator_function: plain,
    generator_function_prototype: prototype,
    generator_prototype: prototype,
    generator_next: plain,
    async_function: plain,
    async_function_prototype: prototype,
    async_generator_function: plain,
    async_generator_function_prototype: prototype,
    async_generator_prototype: prototype,
    date: plain,
    date_prototype: prototype,
    regexp: plain,
    regexp_prototype: prototype,
    /// `RegExp.prototype.exec`
    regexp_exec: plain,
    /// Lo que devuelve `matchAll`.
    regexp_string_iterator_prototype: prototype,
    regexp_string_iterator_next: plain,
    promise: plain,
    promise_prototype: prototype,
    /// `Promise.prototype.then`
    promise_then: plain,
    map: plain,
    map_prototype: prototype,
    set: plain,
    set_prototype: prototype,
    weak_map: plain,
    weak_map_prototype: prototype,
    weak_set: plain,
    weak_set_prototype: prototype,
    weak_ref: plain,
    weak_ref_prototype: prototype,
    finalization_registry: plain,
    finalization_registry_prototype: prototype,
    proxy: plain,
    array_buffer: plain,
    array_buffer_prototype: prototype,
    shared_array_buffer: plain,
    shared_array_buffer_prototype: prototype,
    /// `%TypedArray%`, del que heredan los doce siguientes.
    typed_array: plain,
    typed_array_prototype: prototype,
    /// La función que lee `length` en los arrays con tipo.
    typed_array_length: plain,
    uint8_array: plain,
    uint8_array_prototype: prototype,
    int8_array: plain,
    int8_array_prototype: prototype,
    uint16_array: plain,
    uint16_array_prototype: prototype,
    int16_array: plain,
    int16_array_prototype: prototype,
    uint32_array: plain,
    uint32_array_prototype: prototype,
    int32_array: plain,
    int32_array_prototype: prototype,
    biguint64_array: plain,
    biguint64_array_prototype: prototype,
    bigint64_array: plain,
    bigint64_array_prototype: prototype,
    uint8_clamped_array: plain,
    uint8_clamped_array_prototype: prototype,
    float32_array: plain,
    float32_array_prototype: prototype,
    float64_array: plain,
    float64_array_prototype: prototype,
    float16_array: plain,
    float16_array_prototype: prototype,
    data_view: plain,
    data_view_prototype: prototype,
    intl_number_format_prototype: prototype,
    intl_date_time_format_prototype: prototype,
    intl_plural_rules_prototype: prototype,
    intl_relative_time_format_prototype: prototype,
    intl_list_format_prototype: prototype,
    intl_display_names_prototype: prototype,
    intl_collator_prototype: prototype,
    intl_segmenter_prototype: prototype,
    intl_locale_prototype: prototype,
    intl_duration_format_prototype: prototype,
    /// Lo que devuelve `Intl.Segmenter.prototype.segment`, y su iterador.
    intl_segments_prototype: prototype,
    intl_segment_iterator_prototype: prototype,
    /// La función global `eval`: una llamada a ella con ese nombre ve las variables que la rodean.
    eval: plain,
    /// La función que lanza el `TypeError` de `arguments.callee` en modo estricto.
    throw_type_error: plain,
}

impl Realm {
    /// Mundo con sus objetos predefinidos vacíos: los llena `builtins::install`.
    pub(crate) fn new(heap: &Rc<Heap>, names: &Rc<Names>, id: u32) -> Realm {
        let intrinsics = Intrinsics::new(heap);
        let global = object::new_singleton(heap, Some(intrinsics.object_prototype.clone()));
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
            arguments_shapes: Default::default(),
            lexicals: RefCell::default(),
            templates: RefCell::default(),
            classes: RefCell::default(),
            modules: RefCell::default(),
            helpers: RefCell::default(),
            array_iteration: Cell::default(),
            regex: OnceCell::new(),
            console: RefCell::default(),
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

    /// Forma de los objetos `arguments`, con `length`, el iterador y `callee`.
    pub(crate) fn arguments_shape(&self, is_strict: bool) -> Rc<Shape> {
        let build = || {
            let (heap, names) = (&self.0.header.heap, &self.0.names);
            let root = self.0.intrinsics.object_prototype.root_shape();
            let shape = root.add(heap, &names.length, Attrs::HIDDEN).add(heap, &names.symbol_iterator, Attrs::HIDDEN);
            shape.add(heap, &names.callee, if is_strict { Attrs::ACCESSOR } else { Attrs::HIDDEN })
        };
        self.0.arguments_shapes[usize::from(is_strict)].get_or_init(build).clone()
    }
}

impl Realm {
    /// Una copia que solo tiene sus predefinidos, todavía vacíos.
    pub(crate) fn blank_fork(&self, forker: &mut Forker, id: u32) -> Realm {
        let own = &*self.0;
        let intrinsics = own.intrinsics.fork(forker);
        let (global, global_this) = (forker.object(&own.global), forker.object(&own.global_this.borrow()));
        Realm(own.header.heap.alloc(|header| RealmInner {
            header,
            id,
            state: RefCell::default(),
            names: own.names.clone(),
            global,
            global_this: RefCell::new(global_this),
            intrinsics,
            function_shapes: Default::default(),
            iter_result_shape: OnceCell::new(),
            arguments_shapes: Default::default(),
            lexicals: RefCell::default(),
            templates: RefCell::default(),
            classes: RefCell::default(),
            modules: RefCell::default(),
            helpers: RefCell::default(),
            array_iteration: Cell::default(),
            regex: OnceCell::new(),
            console: RefCell::default(),
        }))
    }

    /// Lo demás, salvo lo que guarda el anfitrión. `None` si hay algo que no se puede copiar.
    pub(crate) fn fill_fork(&self, copy: &Realm, forker: &mut Forker) -> Option<()> {
        let (own, new) = (&*self.0, &*copy.0);
        if !own.modules.borrow().is_empty() {
            return None;
        }
        for (own, new) in self.0.function_shapes.iter().zip(&new.function_shapes) {
            if let Some(shape) = own.get() {
                let _ = new.set(forker.shape(shape, Some(&self.0.intrinsics.function_prototype)));
            }
        }
        if let Some(shape) = own.iter_result_shape.get() {
            let _ = new.iter_result_shape.set(forker.shape(shape, Some(&own.intrinsics.object_prototype)));
        }
        for (own_shape, new_shape) in own.arguments_shapes.iter().zip(&new.arguments_shapes) {
            if let Some(shape) = own_shape.get() {
                let _ = new_shape.set(forker.shape(shape, Some(&own.intrinsics.object_prototype)));
            }
        }
        let lexicals = own.lexicals.borrow();
        let values = lexicals.values.iter().map(|(value, is_const)| (forker.value(value), *is_const)).collect();
        *new.lexicals.borrow_mut() = Lexicals { index: lexicals.index.clone(), values };
        let templates = own.templates.borrow();
        let templates = templates.0.iter().map(|(site, (weak, object))| (*site, (weak.clone(), forker.object(object))));
        *new.templates.borrow_mut() = TemplateMap(templates.collect());
        let classes = own.classes.borrow();
        let classes = classes.iter().map(|(class, (prototype, constructor))| {
            let constructor = constructor.as_ref().map(|constructor| forker.object(constructor));
            (*class, (forker.object(prototype), constructor))
        });
        *new.classes.borrow_mut() = classes.collect();
        let helpers = own.helpers.borrow();
        *new.helpers.borrow_mut() = helpers.iter().map(|(code, object)| (*code, forker.object(object))).collect();
        Some(())
    }

    /// Lo que recuerda de las expresiones regulares. Sus prototipos tienen que estar ya llenos.
    pub(crate) fn fork_regex(&self, copy: &Realm, forker: &mut Forker) {
        if let Some(state) = self.0.regex.get() {
            let _ = copy.0.regex.set(state.fork(&self.0.intrinsics, &copy.0.intrinsics, forker));
        }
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

    fn touch(&self) -> bool {
        false
    }

    fn purge(&self) {
        let state = self.state.borrow().clone();
        if let Some(state) = state {
            state.purge();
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
