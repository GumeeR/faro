//! El contexto: todo lo que necesita un programa para ejecutarse.

use faro_base::hash::HashMap;
use std::any::{Any, TypeId};
use std::rc::Rc;

use crate::code::{Code, Source};
use crate::gc::{Heap, Scope};
use crate::host::{DefaultHost, Host};
use crate::jobs::Jobs;
use crate::memory::Meter;
use crate::names::Names;
use crate::object::{NativeData, NewObject, Object, Path};
use crate::realm::{Realm, WeakRealm};
use crate::tally::Sweep;
use crate::vm::Frame;
use crate::{JsResult, Value};

/// Pila de Rust que se puede gastar si no se dice otra cosa. Los hilos que crea Rust tienen 2 MB.
const DEFAULT_STACK: usize = 1 << 20;
/// Niveles de anidamiento que admite el analizador, y la pila que gasta en cada uno en el peor de los casos. Él no puede mirar cuánta
/// queda.
const PARSER_LEVELS: usize = 16_000;
const PARSER_LEVEL_BYTES: usize = 4_600;
/// Llamadas anidadas que se admiten: más o menos las mismas que V8 con su pila habitual.
pub(crate) const MAX_FRAMES: usize = 10_000;

/// Entorno de ejecución de JavaScript.
///
/// Reúne el montículo, uno o varios mundos ([`Realm`]), la cola de microtareas y lo que el anfitrión haya puesto en él.
/// Todo ocurre en un solo hilo.
///
/// ```
/// use faro_js::Context;
///
/// let mut ctx = Context::new();
/// let value = ctx.eval("[1, 2, 3].map(x => x * 2).join('-')").unwrap();
/// assert_eq!(value.to_std_string(&mut ctx).unwrap(), "2-4-6");
/// ```
pub struct Context {
    heap: Rc<Heap>,
    names: Rc<Names>,
    /// Mundo de la función que se está ejecutando.
    realm: Realm,
    /// Todos los mundos que se han creado. Casi siempre es uno.
    realms: Vec<WeakRealm>,
    last_realm: u32,
    /// Llamadas en curso, de la más antigua a la más reciente.
    pub(crate) frames: Vec<Frame>,
    /// Registros que ocupan las pilas en uso, sin contar la que está en marcha.
    pub(crate) registers_below: usize,
    /// Pilas de registros que ya no se usan, para no pedir memoria en cada llamada desde Rust.
    pub(crate) spare_stacks: Vec<Vec<Value>>,
    /// Pilas de registros con su tamaño puesto y sin nada que soltar, para las funciones traducidas a las que llama Rust.
    pub(crate) ready_stacks: Vec<Vec<Value>>,
    pub(crate) new_target: Option<Object>,
    pub(crate) jobs: Jobs,
    host: Rc<dyn Host>,
    state: HashMap<TypeId, Rc<dyn Any>>,
    /// Dirección que la pila de Rust no debe pasar. Crece hacia abajo.
    stack_limit: usize,
    stack_size: usize,
    /// Memoria que ocupan los programas de este hilo, y lo que falta para el próximo control.
    pub(crate) meter: Rc<Meter>,
    /// El anfitrión ha pedido parar: nada puede capturar el error que se lanza.
    pub(crate) is_stopping: bool,
    /// Y es porque el programa no cabía.
    is_out_of_memory: bool,
    /// Se están creando los objetos predefinidos.
    pub(crate) is_installing: bool,
    /// Dónde está el último `throw` ejecutado.
    pub(crate) thrown_at: Option<(Rc<Source>, u32)>,
    /// Lo que ya ha compilado [`run_shared`](Self::run_shared), por la dirección de su texto en memoria.
    pub(crate) shared: HashMap<(usize, usize), Rc<Code>>,
    /// Arrays que se están convirtiendo en texto, para no dar vueltas en los que se contienen a sí mismos.
    pub(crate) joining: Path,
}

/// Dirección aproximada del final de la pila de Rust.
#[inline(always)]
pub(crate) fn stack_pointer() -> usize {
    let marker = 0_u8;
    std::hint::black_box(&raw const marker) as usize
}

impl Default for Context {
    fn default() -> Context {
        Context::new()
    }
}

impl Context {
    /// Contexto con un mundo recién creado.
    pub fn new() -> Context {
        Context::with_host(Rc::new(DefaultHost))
    }

    /// Contexto que atiende un anfitrión concreto.
    pub fn with_host(host: Rc<dyn Host>) -> Context {
        let heap = Heap::new();
        let names = Rc::new(Names::new(&heap));
        let realm = Realm::new(&heap, &names, 0);
        let mut ctx = Context {
            realms: vec![realm.downgrade()],
            last_realm: 0,
            heap,
            names,
            realm,
            frames: Vec::new(),
            registers_below: 0,
            spare_stacks: Vec::new(),
            ready_stacks: Vec::new(),
            new_target: None,
            jobs: Jobs::default(),
            host,
            state: HashMap::default(),
            stack_limit: 0,
            stack_size: 0,
            meter: Meter::current(),
            is_stopping: false,
            is_out_of_memory: false,
            is_installing: false,
            thrown_at: None,
            shared: HashMap::default(),
            joining: Path::default(),
        };
        ctx.set_stack_size(DEFAULT_STACK);
        ctx.install_builtins();
        ctx.heap.open_shells();
        ctx
    }

    /// Crea otro mundo, con su propio objeto global y sus propios predefinidos. Es lo que necesita un `iframe`.
    pub fn new_realm(&mut self) -> Realm {
        let id = self.next_realm();
        let realm = Realm::new(&self.heap, &self.names, id);
        self.adopt_realm(&realm);
        self.in_realm(&realm, Context::install_builtins);
        realm
    }

    /// El número del próximo mundo.
    pub(crate) fn next_realm(&mut self) -> u32 {
        self.last_realm += 1;
        self.last_realm
    }

    /// Apunta un mundo recién creado.
    pub(crate) fn adopt_realm(&mut self, realm: &Realm) {
        self.realms.retain(WeakRealm::is_alive);
        self.realms.push(realm.downgrade());
    }

    fn install_builtins(&mut self) {
        let old = std::mem::replace(&mut self.is_installing, true);
        crate::builtins::install(self);
        self.is_installing = old;
    }

    /// Hace algo con otro mundo como actual: lo que se cree será suyo.
    pub fn in_realm<T>(&mut self, realm: &Realm, action: impl FnOnce(&mut Context) -> T) -> T {
        let old = self.switch_realm(realm.clone());
        let result = action(self);
        self.restore_realm(old);
        result
    }

    /// El mundo en el que hay que atender a un objeto del anfitrión, si dice tener uno y no es el actual.
    #[inline]
    pub(crate) fn home_of(&self, object: &Object) -> Option<Realm> {
        if self.realms.len() < 2 {
            return None;
        }
        let id = object.home().filter(|id| *id != self.realm.id())?;
        self.realms.iter().find_map(|realm| realm.find(id))
    }

    /// Hace algo con un objeto del anfitrión en el mundo al que pertenece.
    pub fn at_home<T>(&mut self, object: &Object, action: impl FnOnce(&mut Context) -> T) -> T {
        match self.home_of(object) {
            Some(realm) => self.in_realm(&realm, action),
            None => action(self),
        }
    }

    /// El mundo actual.
    #[inline]
    pub fn realm(&self) -> Realm {
        self.realm.clone()
    }

    #[inline]
    pub(crate) fn current_realm(&self) -> &Realm {
        &self.realm
    }

    /// Cambia de mundo y devuelve el anterior si era otro.
    #[inline]
    pub(crate) fn switch_realm(&mut self, realm: Realm) -> Option<Realm> {
        if realm.ptr_eq(&self.realm) { None } else { Some(std::mem::replace(&mut self.realm, realm)) }
    }

    #[inline]
    pub(crate) fn restore_realm(&mut self, old: Option<Realm>) {
        if let Some(realm) = old {
            self.realm = realm;
        }
    }

    /// El objeto global del mundo actual.
    pub fn global(&self) -> Object {
        self.realm.global().clone()
    }

    /// Lo que vale `globalThis` en el mundo actual: el objeto global o el que se haya puesto delante con
    /// [`set_global_this`](Self::set_global_this).
    pub fn global_this(&self) -> Object {
        self.realm.global_this()
    }

    /// Pone otro objeto como `globalThis` y como `this` del nivel superior. Un navegador lo usa para que `window` siga siendo
    /// el mismo objeto aunque la página cambie.
    pub fn set_global_this(&mut self, object: Object) {
        self.realm.set_global_this(object.clone());
        let global = self.global();
        let property = crate::Property::data(object, crate::Attrs::HIDDEN);
        global.put_own(&self.heap.key_from_str("globalThis"), property);
    }

    #[inline]
    pub(crate) fn heap(&self) -> &Rc<Heap> {
        &self.heap
    }

    #[inline]
    pub(crate) fn names(&self) -> Rc<Names> {
        self.names.clone()
    }

    #[inline]
    pub(crate) fn names_ref(&self) -> &Names {
        &self.names
    }

    /// Lo que devuelve `typeof`, como valor. Los textos ya están hechos.
    pub(crate) fn type_name(&self, value: &Value) -> Value {
        let names = &self.names;
        let key = match value {
            Value::Undefined | Value::Empty => &names.type_undefined,
            Value::Null => &names.type_object,
            Value::Bool(_) => &names.type_boolean,
            Value::Int(_) | Value::Number(_) => &names.type_number,
            Value::String(_) => &names.type_string,
            Value::Symbol(_) => &names.type_symbol,
            Value::BigInt(_) => &names.type_bigint,
            Value::Object(object) if object.is_phantom() => &names.type_undefined,
            Value::Object(object) if object.is_callable() => &names.type_function,
            Value::Object(_) => &names.type_object,
        };
        key.to_value()
    }

    // ------------------------------------------------------------------ objetos

    /// `{}`
    pub fn new_object(&mut self) -> Object {
        self.realm.intrinsics().object_prototype.new_child(&self.heap)
    }

    /// Objeto con un prototipo y unos datos de Rust.
    pub fn new_object_with(&mut self, proto: &Object, data: impl NativeData) -> Object {
        let object = NewObject::with_proto(&self.heap, Some(proto)).data(data).alloc(&self.heap);
        object.set_home(&self.realm);
        object
    }

    /// Objeto sin prototipo con unos datos de Rust. Sirve para los que JavaScript no llega a ver.
    pub(crate) fn new_object_with_data(&mut self, data: impl NativeData) -> Object {
        NewObject::with_proto(&self.heap, None).data(data).alloc(&self.heap)
    }

    /// Objeto corriente con el prototipo dado, o sin prototipo.
    pub fn new_object_with_proto(&mut self, proto: Option<&Object>) -> Object {
        NewObject::with_proto(&self.heap, proto).alloc(&self.heap)
    }

    // ------------------------------------------------------------------ anfitrión

    /// El anfitrión.
    pub fn host(&self) -> Rc<dyn Host> {
        self.host.clone()
    }

    /// Cambia de anfitrión.
    pub fn set_host(&mut self, host: Rc<dyn Host>) {
        self.host = host;
    }

    /// Guarda un dato del anfitrión, uno por cada tipo de Rust. Sustituye al que hubiera.
    ///
    /// ```
    /// use faro_js::Context;
    /// use std::cell::Cell;
    ///
    /// struct Clicks(Cell<u32>);
    ///
    /// let mut ctx = Context::new();
    /// ctx.set_state(Clicks(Cell::new(3)));
    /// assert_eq!(ctx.state::<Clicks>().unwrap().0.get(), 3);
    /// ```
    pub fn set_state<T: 'static>(&mut self, state: T) {
        self.state.insert(TypeId::of::<T>(), Rc::new(state));
    }

    /// El dato del anfitrión de ese tipo. Es un `Rc` para que se pueda usar mientras se ejecuta JavaScript; lo que tenga que
    /// cambiar va en un `Cell` o un `RefCell`.
    pub fn state<T: 'static>(&self) -> Option<Rc<T>> {
        self.state.get(&TypeId::of::<T>()).cloned().and_then(|state| state.downcast().ok())
    }

    // ------------------------------------------------------------------ límites

    /// Dice cuánta pila de Rust se puede gastar a partir de aquí, en bytes. Al pasarse, JavaScript recibe un `RangeError`.
    ///
    /// Las llamadas entre funciones de JavaScript no gastan pila de Rust, pero sí las que pasan por una función predefinida,
    /// como `sort` con un comparador. Hay que dejar un margen de al menos medio megabyte.
    ///
    /// Un programa con miles de paréntesis unos dentro de otros gasta hasta 75 MB al analizarlo. Con al menos 150 aquí, el motor
    /// comprueba antes que los haya. Con menos no puede exigirlos, así que no hay que analizar textos de los que no se fíe uno.
    pub fn set_stack_size(&mut self, bytes: usize) {
        self.stack_limit = stack_pointer().saturating_sub(bytes);
        self.stack_size = bytes;
    }

    /// Falla si puede no quedar pila para analizar un texto de esa longitud.
    pub(crate) fn check_parser_stack(&mut self, length: usize) -> JsResult<()> {
        let worst = length.min(PARSER_LEVELS) * PARSER_LEVEL_BYTES;
        let needed = worst.min(self.stack_size / 2);
        if stack_pointer() < self.stack_limit + needed { Err(self.stack_overflow()) } else { Ok(()) }
    }

    pub(crate) fn stack_limit(&self) -> usize {
        self.stack_limit
    }

    /// Se llama al empezar a ejecutar algo. Si viene de fuera, lo que se hubiera pedido parar ya se ha parado.
    #[inline]
    pub(crate) fn enter_vm(&mut self) -> JsResult<()> {
        if self.frames.is_empty() {
            self.is_stopping = false;
        }
        self.check_native_stack()
    }

    /// Falla si la pila de Rust está a punto de acabarse.
    #[inline]
    pub(crate) fn check_native_stack(&mut self) -> JsResult<()> {
        if stack_pointer() < self.stack_limit { Err(self.stack_overflow()) } else { Ok(()) }
    }

    #[cold]
    pub(crate) fn stack_overflow(&mut self) -> Value {
        self.range_error("Maximum call stack size exceeded")
    }

    #[inline]
    pub(crate) fn has_room_for_frame(&self) -> bool {
        self.frames.len() < MAX_FRAMES
    }

    /// Cuenta una vuelta de un bucle de Rust que puede ser muy largo, para que también se pueda interrumpir.
    #[inline]
    pub(crate) fn tick(&mut self) -> JsResult<()> {
        if self.meter.burn() { self.checkpoint() } else { Ok(()) }
    }

    /// Lo que se hace cada cierto número de saltos: recolectar si toca, y mirar si queda memoria y si el anfitrión quiere parar.
    #[cold]
    pub(crate) fn checkpoint(&mut self) -> JsResult<()> {
        self.meter.refuel();
        self.collect_if_due();
        self.is_out_of_memory = self.meter.is_exhausted();
        self.is_stopping |= self.is_out_of_memory || self.host.clone().should_stop(self);
        if self.is_stopping { Err(self.stop_error()) } else { Ok(()) }
    }

    /// El valor que se lanza al parar. No es un objeto para que nadie pueda hacer nada con él.
    pub(crate) fn stop_error(&self) -> Value {
        Value::from(if self.is_out_of_memory { "Out of memory" } else { "Script execution was interrupted" })
    }

    /// Verdadero si la última ejecución se paró: porque lo pidió [`Host::should_stop`] o porque se acabó la memoria (ver
    /// [`set_memory_limit`](Context::set_memory_limit)). Se apaga al volver a ejecutar algo.
    pub fn was_stopped(&self) -> bool {
        self.is_stopping
    }

    /// Libera ahora los ciclos de objetos que ya nadie usa y devuelve cuántos nodos tenían. Normalmente no hace falta: se
    /// hace solo cuando se han creado bastantes objetos.
    pub fn collect_garbage(&mut self) -> usize {
        self.collect_all(Scope::All)
    }

    /// Libera ahora los ciclos de objetos que ya nadie usa, y además los que el anfitrión solo recuerda por si vuelven a hacer falta: los que comunica con
    /// [`Tracer::owns`](crate::Tracer::owns) y a los que nadie más llega. No puede haber ningún guion en marcha, ni ninguna función de Rust que cuente con
    /// encontrar uno de esos objetos sin tenerlo.
    ///
    /// Con [`Sweep::Recent`] tarda según lo que se haya creado desde la última completa, y no según lo que hay.
    pub fn collect_deeply(&mut self, sweep: Sweep) -> usize {
        self.try_collect_deeply(sweep, || false).unwrap_or(0)
    }

    /// Lo mismo, pero se puede dejar a medias: pregunta cada pocos nodos, y en cuanto le dicen que sí devuelve `None` sin haber soltado nada. Se puede volver
    /// a empezar cuando se quiera. Una vez que empieza a soltar ya no pregunta.
    ///
    /// ```
    /// use faro_js::{Context, Sweep};
    ///
    /// let mut ctx = Context::new();
    /// ctx.eval("{ const o = {}; o.me = o; }").unwrap();
    /// let before = ctx.live_objects();
    /// assert_eq!(ctx.try_collect_deeply(Sweep::All, || true), None);
    /// assert_eq!(ctx.live_objects(), before);
    /// assert!(ctx.try_collect_deeply(Sweep::All, || false).unwrap() > 0);
    /// ```
    pub fn try_collect_deeply(&mut self, sweep: Sweep, is_unwanted: impl Fn() -> bool) -> Option<usize> {
        self.spare_stacks.clear();
        self.ready_stacks.clear();
        self.collect_unless(
            match sweep {
                Sweep::Recent => Scope::Recent,
                Sweep::All => Scope::Deep,
            },
            &is_unwanted,
        )
    }

    /// Recolecta porque no queda memoria: suelta también lo que se guardaba para no tener que volver a analizarlo.
    pub(crate) fn collect_everything(&mut self) -> usize {
        self.heap.release_all_trees();
        self.collect_all(Scope::All)
    }

    fn collect_all(&mut self, scope: Scope) -> usize {
        self.spare_stacks.clear();
        self.ready_stacks.clear();
        self.collect(scope)
    }

    /// Como [`collect_garbage`](Context::collect_garbage), pero solo entre lo creado desde la última vez. Tarda un par de milisegundos
    /// aunque haya millones de objetos, así que se puede pedir entre tarea y tarea para que la siguiente no tenga que pararse.
    pub fn collect_new_garbage(&mut self) -> usize {
        self.collect(Scope::New)
    }

    /// Suelta lo que se guardaba por si acaso de las funciones que llevan un rato sin llamarse. Solo cuesta si hay algo que soltar, así que se puede
    /// pedir a menudo. También se hace al recolectar, pero un programa que está quieto no recolecta.
    pub fn release_unused_code(&mut self) {
        self.heap.release_trees(Scope::New);
    }

    pub(crate) fn collect(&mut self, scope: Scope) -> usize {
        self.collect_unless(scope, &|| false).unwrap_or(0)
    }

    fn collect_unless(&mut self, scope: Scope, is_unwanted: &dyn Fn() -> bool) -> Option<usize> {
        if scope.is_full() {
            self.realm.forget_unused_templates();
        }
        self.heap.collect(scope, is_unwanted)
    }

    /// Objetos y ámbitos que hay ahora mismo en memoria.
    pub fn live_objects(&self) -> usize {
        self.heap.live()
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        self.frames.clear();
        self.jobs = Jobs::default();
        self.state.clear();
        self.new_target = None;
        self.heap.clear_all();
    }
}
