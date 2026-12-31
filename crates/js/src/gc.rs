//! El montículo y su recolector de ciclos.
//!
//! Los objetos cuentan sus referencias (`Rc`) y desaparecen en cuanto nadie los usa. Lo que un contador no puede ver son
//! los ciclos: dos objetos que se apuntan entre sí nunca llegan a cero. De eso se encarga [`Heap::collect`], con la idea
//! de CPython:
//!
//! 1. Se recorren los nodos que se van a examinar y, por cada referencia de uno a otro, se apunta en el segundo que esa ya está
//!    explicada.
//! 2. El que tiene más referencias que las explicadas las recibe **de fuera**: de la pila de Rust, de los registros de la máquina
//!    virtual, del anfitrión… Está vivo.
//! 3. Y también todo lo que se alcanza desde él.
//! 4. El resto es basura. Se vacían sus contenidos, los ciclos se rompen y los contadores hacen lo demás.
//!
//! La gracia es que las raíces no hay que declararlas: cualquier `Value` guardado en cualquier sitio de Rust cuenta como
//! una. El precio es que cada nodo tiene que decir **exactamente** qué referencias posee (ver [`Trace`]).
//!
//! # Nuevos y viejos
//!
//! Casi todo lo que muere, muere joven. Mirar un millón de objetos para encontrar cuatro ciclos sería tirar el tiempo, y además de golpe:
//! la página se quedaría parada. Así que lo normal es examinar solo los nodos creados desde la última vez ([`Scope::New`]).
//!
//! Lo que lo hace correcto son otra vez los contadores: si a un nodo nuevo lo apunta uno viejo, le queda una referencia sin explicar, y con
//! eso ya se sabe que vive. Un recolector que no cuente referencias tiene que vigilar cada escritura para enterarse; este no.
//!
//! Lo que sobrevive pasa a ser viejo. De los ciclos viejos que se rompan después se ocupa una recolección completa ([`Scope::All`]), que solo
//! llega cuando la memoria se ha doblado desde la anterior.

use faro_base::hash::{HashMap, HashSet};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use crate::Value;
use crate::builtins::regexp::RegexEngine;
use crate::code::Template;
use crate::env::{Env, EnvInner};
use crate::key::AtomTable;
use crate::memory::Meter;
use crate::object::{Object, ObjectInner, Shells, WeakObject};
use crate::realm::{Realm, RealmInner};
use crate::vm::Lookups;

/// Lo que se espera a que se llame a una función antes de soltar su árbol. Casi todas las que se usan se usan enseguida.
const TREE_PATIENCE: Duration = Duration::from_secs(2);

/// Lo que se puede tardar en soltarlos de una vez, si no urge.
const RELEASE_TIME: Duration = Duration::from_millis(3);

/// Lo que hay que contar por un nodo además de su tamaño: el contador de referencias, su puesto en el registro y las listas de sus pocas
/// propiedades.
const EXTRA_BYTES: usize = 88;
/// Anidamiento a partir del cual soltar un objeto se aplaza en vez de hacerse de forma recursiva.
const MAX_DROP_DEPTH: u32 = 64;
/// Lo que pone en [`Header::explained`] de un nodo que no se está examinando: es viejo, o ya se sabe que está vivo.
const SETTLED: u32 = u32::MAX;
/// En [`Registry::free`], que el hueco ya está en la lista de los nuevos.
const LISTED: u32 = 1 << 31;

/// Qué examina una recolección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Lo creado desde la anterior.
    New,
    All,
}

/// Algo que puede formar parte de un ciclo: objetos, ámbitos y mundos.
pub(crate) trait Node: 'static {
    fn header(&self) -> &Header;
    /// Comunica todas las referencias que posee, una vez cada una.
    fn trace(&self, tracer: &mut Tracer<'_>);
    /// Suelta las referencias que pueden cerrar ciclos.
    fn clear(&self);
    /// Suelta lo que guarda por si vuelve a hacer falta y ahora no usa nadie.
    fn tidy(&self) {}
}

/// Las clases de nodo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NodeKind {
    Object,
    Env,
    Realm,
}

/// Lo que hay que saber de un tipo de nodo para crearlo.
pub(crate) trait Alloc: Node + Sized {
    const KIND: NodeKind;
}

impl NodeKind {
    /// Lo que se apunta por uno de estos.
    #[inline]
    const fn bytes(self) -> usize {
        EXTRA_BYTES
            + match self {
                NodeKind::Object => size_of::<ObjectInner>(),
                NodeKind::Env => size_of::<EnvInner>(),
                NodeKind::Realm => size_of::<RealmInner>(),
            }
    }
}

/// El puesto de un nodo en el registro, su clase y si está [retirado](Heap::retire), todo en 32 bits: de cada objeto hay millones, y ocho octetos más son un
/// bloque de memoria del tamaño siguiente.
#[derive(Clone, Copy)]
struct Place(u32);

impl Place {
    const RETIRED: u32 = 1 << 31;
    const KIND_SHIFT: u32 = 29;
    /// Los puestos que caben. Son más de cien gigabytes de objetos.
    const LIMIT: u32 = 1 << Self::KIND_SHIFT;

    #[inline]
    fn new(index: u32, kind: NodeKind) -> Place {
        Place(index | (kind as u32) << Self::KIND_SHIFT)
    }

    #[inline]
    fn index(self) -> u32 {
        self.0 & (Self::LIMIT - 1)
    }

    #[inline]
    fn kind(self) -> NodeKind {
        match (self.0 & !Self::RETIRED) >> Self::KIND_SHIFT {
            0 => NodeKind::Object,
            1 => NodeKind::Env,
            _ => NodeKind::Realm,
        }
    }

    #[inline]
    fn is_retired(self) -> bool {
        self.0 & Self::RETIRED != 0
    }
}

/// Lo que todo nodo lleva para que el montículo lo encuentre.
pub(crate) struct Header {
    pub(crate) heap: Rc<Heap>,
    place: Cell<Place>,
    /// Durante una recolección, cuántas de sus referencias se han encontrado dentro de otros nodos. En los nuevos, cero hasta que les
    /// toque; en los demás, [`SETTLED`].
    explained: Cell<u32>,
}

impl Drop for Header {
    fn drop(&mut self) {
        self.heap.forget(self);
    }
}

/// Dice al recolector qué valores posee un dato de Rust.
///
/// Hay que comunicar cada [`Value`] y cada [`Object`] que el dato posee, **exactamente una vez**:
///
/// - Olvidar uno es seguro pero, si participa en un ciclo, no se liberará nunca.
/// - Comunicar uno de más (o uno que en realidad es de otro, como el contenido de un `Rc` compartido) puede hacer pasar
///   por basura algo que se está usando. El programa seguiría siendo seguro, pero ese objeto aparecería vacío.
///
/// ```
/// use faro_js::{Trace, Tracer, Value};
///
/// struct Listener { callback: Value, name: String }
///
/// impl Trace for Listener {
///     fn trace(&self, tracer: &mut Tracer<'_>) {
///         self.callback.trace(tracer);
///     }
/// }
/// ```
pub trait Trace {
    /// Comunica cada valor a `tracer`.
    fn trace(&self, tracer: &mut Tracer<'_>);
}

/// Recibe las referencias de un nodo.
pub struct Tracer<'a> {
    heap: &'a Heap,
    phase: Phase<'a>,
}

enum Phase<'a> {
    /// Paso 1: apunta las referencias explicadas.
    Explain,
    /// Paso 3: marca lo alcanzable.
    Mark(&'a mut Marking),
}

struct Marking {
    scope: Scope,
    /// Nodos vivos cuyas referencias faltan por seguir.
    pending: Vec<u32>,
    /// `WeakMap` vivos encontrados hasta ahora.
    live_maps: HashSet<u64>,
    /// Valores cuya clave vive pero cuyo `WeakMap` aún no se sabe si vive.
    waiting: HashMap<u64, Vec<Object>>,
}

impl Marking {
    fn mark(&mut self, header: &Header) {
        if header.explained.replace(SETTLED) != SETTLED {
            self.pending.push(header.place.get().index());
        }
    }

    /// Verdadero si de ese `WeakMap` no se sabe si vive. Al examinar solo lo nuevo no se pasa por los mapas viejos, así que hay que darlos
    /// a todos por vivos.
    fn is_doubtful(&self, map: u64) -> bool {
        self.scope == Scope::All && !self.live_maps.contains(&map)
    }
}

impl Tracer<'_> {
    fn node(&mut self, header: &Header) {
        // Un valor de otro `Context` no es asunto de este montículo.
        if header.explained.get() == SETTLED || !std::ptr::eq(&raw const *header.heap, self.heap) {
            return;
        }
        match &mut self.phase {
            Phase::Explain => header.explained.set(header.explained.get() + 1),
            Phase::Mark(marking) => marking.mark(header),
        }
    }

    pub(crate) fn env(&mut self, env: &Env) {
        self.node(env.header());
    }

    pub(crate) fn realm(&mut self, realm: &Realm) {
        self.node(realm.header());
    }

    /// Un `WeakMap` vivo, con el número que lo identifica.
    pub(crate) fn weak_map(&mut self, id: u64) {
        if let Phase::Mark(marking) = &mut self.phase
            && marking.live_maps.insert(id)
        {
            for object in marking.waiting.remove(&id).unwrap_or_default() {
                marking.mark(object.header());
            }
        }
    }

    /// Valor asociado a una clave viva en un `WeakMap`. Solo está vivo si el mapa también lo está.
    pub(crate) fn weak_entry(&mut self, map: u64, value: &Value) {
        let Value::Object(object) = value else { return };
        if let Phase::Mark(marking) = &mut self.phase
            && marking.is_doubtful(map)
        {
            marking.waiting.entry(map).or_default().push(object.clone());
            return;
        }
        self.node(object.header());
    }
}

impl Trace for Object {
    #[inline]
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.node(self.header());
    }
}

impl Trace for Value {
    #[inline]
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Value::Object(object) = self {
            object.trace(tracer);
        }
    }
}

impl<T: Trace> Trace for Option<T> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(inner) = self {
            inner.trace(tracer);
        }
    }
}

impl<T: Trace + ?Sized> Trace for Box<T> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        (**self).trace(tracer);
    }
}

impl<T: Trace> Trace for [T] {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.iter().for_each(|item| item.trace(tracer));
    }
}

impl<T: Trace> Trace for Vec<T> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.as_slice().trace(tracer);
    }
}

impl<T: Trace> Trace for std::collections::VecDeque<T> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.iter().for_each(|item| item.trace(tracer));
    }
}

impl<K, V: Trace, S> Trace for std::collections::HashMap<K, V, S> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.values().for_each(|item| item.trace(tracer));
    }
}

impl<K, V: Trace> Trace for std::collections::BTreeMap<K, V> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.values().for_each(|item| item.trace(tracer));
    }
}

/// Si está prestado para escribir no se recorre. Es seguro: sus referencias cuentan entonces como de fuera.
impl<T: Trace> Trace for RefCell<T> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Ok(inner) = self.try_borrow() {
            inner.trace(tracer);
        }
    }
}

impl<A: Trace, B: Trace> Trace for (A, B) {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
        self.1.trace(tracer);
    }
}

/// Implementa [`Trace`] para tipos que no contienen valores de JavaScript.
///
/// ```
/// struct Canvas { width: u32, height: u32 }
/// faro_js::no_trace!(Canvas);
/// ```
#[macro_export]
macro_rules! no_trace {
    ($($t:ty),+ $(,)?) => {
        $(impl $crate::Trace for $t {
            fn trace(&self, _: &mut $crate::Tracer<'_>) {}
        })+
    };
}

no_trace!(bool, i32, u32, u64, usize, f64, String, crate::JsString);

/// Dónde está cada nodo.
#[derive(Default)]
struct Registry {
    nodes: Vec<Option<Weak<dyn Node>>>,
    /// Huecos de `nodes` que se pueden volver a usar.
    free: Vec<u32>,
    /// Puestos de los nodos creados desde la última recolección. Los que ya han muerto dejan aquí su hueco: quien lo aproveche ya estará
    /// en la lista, y así esta no crece mientras se crean y se tiran objetos.
    new: Vec<u32>,
}

impl Registry {
    /// Un puesto para un nodo nuevo.
    #[inline]
    fn reserve(&mut self) -> u32 {
        let hole = self.free.pop().unwrap_or_else(|| self.grow());
        let index = hole & !LISTED;
        if hole == index {
            self.new.push(index);
        }
        index
    }

    #[cold]
    fn grow(&mut self) -> u32 {
        self.nodes.push(None);
        let index = u32::try_from(self.nodes.len() - 1).ok().filter(|index| *index < Place::LIMIT);
        index.expect("quinientos millones de objetos no caben en la memoria")
    }

    #[inline]
    fn release(&mut self, index: u32, is_new: bool) {
        self.nodes[index as usize] = None;
        self.free.push(if is_new { index | LISTED } else { index });
    }

    /// Los nodos que hay que examinar. Desde aquí ninguno es nuevo.
    fn take(&mut self, scope: Scope) -> Vec<u32> {
        self.free.iter_mut().for_each(|hole| *hole &= !LISTED);
        let new = std::mem::take(&mut self.new);
        match scope {
            Scope::New => new,
            Scope::All => (0..self.nodes.len() as u32).collect(),
        }
    }

    fn get(&self, index: u32) -> Option<Rc<dyn Node>> {
        self.nodes[index as usize].as_ref().and_then(Weak::upgrade)
    }

    fn all(&self) -> impl Iterator<Item = Rc<dyn Node>> {
        self.nodes.iter().flatten().filter_map(Weak::upgrade)
    }
}

/// Lo que comparten todos los objetos de un contexto: el registro de nodos, los átomos y algunos contadores.
pub(crate) struct Heap {
    meter: Rc<Meter>,
    registry: RefCell<Registry>,
    live: Cell<usize>,
    /// Objetos que ya no usa nadie y se guardan para los próximos.
    pub(crate) shells: RefCell<Shells>,
    collecting: Cell<bool>,
    drop_depth: Cell<u32>,
    trash: RefCell<Vec<Box<dyn Any>>>,
    pub(crate) atoms: RefCell<AtomTable>,
    /// Las expresiones regulares compiladas.
    pub(crate) regexes: RegexEngine,
    next_id: Cell<u64>,
    /// Cambia cada vez que se modifica la estructura de un objeto que es prototipo de otro. Las cachés que dependen de la
    /// cadena de prototipos lo comparan para saber si siguen valiendo.
    pub(crate) proto_epoch: Cell<u32>,
    /// Dónde se han encontrado las últimas propiedades.
    pub(crate) lookups: Lookups,
    /// Destinos de `FinalizationRegistry` que han muerto: el registro y el número de la anotación.
    pub(crate) finalized: RefCell<Vec<(WeakObject, u64)>>,
    /// Funciones que nadie ha llamado y guardan su árbol, con el momento en que se crearon. Las más antiguas, delante.
    trees: RefCell<VecDeque<(Weak<Template>, Instant)>>,
    /// Cuándo se recolectó todo por última vez.
    last_full: Cell<Option<Instant>>,
    /// No se espera: se suelta el árbol de cada función nada más crearla.
    pub(crate) is_frugal: Cell<bool>,
}

impl Heap {
    pub(crate) fn new() -> Rc<Heap> {
        Rc::new(Heap {
            meter: Meter::current(),
            registry: RefCell::default(),
            live: Cell::default(),
            shells: RefCell::default(),
            collecting: Cell::default(),
            drop_depth: Cell::default(),
            trash: RefCell::default(),
            atoms: RefCell::default(),
            regexes: RegexEngine::default(),
            next_id: Cell::default(),
            proto_epoch: Cell::default(),
            lookups: Lookups::default(),
            finalized: RefCell::default(),
            trees: RefCell::default(),
            last_full: Cell::default(),
            is_frugal: Cell::default(),
        })
    }

    /// Número que no se repite.
    pub(crate) fn unique_id(&self) -> u64 {
        self.next_id.set(self.next_id.get() + 1);
        self.next_id.get()
    }

    pub(crate) fn invalidate_prototypes(&self) {
        self.proto_epoch.set(self.proto_epoch.get().wrapping_add(1));
    }

    /// Crea un nodo y lo apunta en el registro.
    #[inline]
    pub(crate) fn alloc<T: Alloc>(self: &Rc<Heap>, make: impl FnOnce(Header) -> T) -> Rc<T> {
        let index = self.registry.borrow_mut().reserve();
        let place = Cell::new(Place::new(index, T::KIND));
        let node = Rc::new(make(Header { heap: self.clone(), place, explained: Cell::new(0) }));
        let weak = Rc::downgrade(&node);
        self.registry.borrow_mut().nodes[index as usize] = Some(weak);
        self.live.set(self.live.get() + 1);
        self.meter.add(T::KIND.bytes());
        node
    }

    #[inline]
    fn forget(&self, header: &Header) {
        let place = header.place.get();
        self.registry.borrow_mut().release(place.index(), header.explained.get() != SETTLED);
        if !place.is_retired() {
            self.retire(header);
        }
    }

    /// Un nodo que se guarda para otra vez deja de contar entre los vivos. Conserva su puesto en el registro, y si era de los nuevos sigue en su lista.
    #[inline]
    pub(crate) fn retire(&self, header: &Header) {
        let place = header.place.get();
        header.place.set(Place(place.0 | Place::RETIRED));
        self.live.set(self.live.get() - 1);
        self.meter.remove(place.kind().bytes());
    }

    /// Un nodo retirado vuelve a usarse, y es otra vez nuevo.
    #[inline]
    pub(crate) fn revive(&self, header: &Header) {
        let place = Place(header.place.get().0 & !Place::RETIRED);
        header.place.set(place);
        if header.explained.get() == SETTLED {
            header.explained.set(0);
            self.registry.borrow_mut().new.push(place.index());
        }
        self.live.set(self.live.get() + 1);
        self.meter.add(place.kind().bytes());
    }

    /// Nodos vivos.
    pub(crate) fn live(&self) -> usize {
        self.live.get()
    }

    /// Libera los ciclos inalcanzables y devuelve cuántos nodos tenían.
    pub(crate) fn collect(&self, scope: Scope) -> usize {
        if self.collecting.replace(true) {
            return 0;
        }
        match scope {
            Scope::New => self.trim_shells(),
            Scope::All => self.empty_shells(),
        }
        let garbage = self.find_garbage(scope);
        let count = garbage.len();
        garbage.iter().for_each(|node| node.clear());
        drop(garbage);
        if scope == Scope::All {
            self.lookups.clear();
            self.atoms.borrow_mut().sweep();
            self.registry.borrow().all().for_each(|node| node.tidy());
        }
        self.release_trees(scope);
        self.meter.rearm(scope);
        self.collecting.set(false);
        count
    }

    /// Apunta una función recién creada, por si nadie la llama. En una página, eso le pasa a la mayor parte de su código.
    pub(crate) fn watch_tree(&self, template: &Rc<Template>) {
        if !template.is_releasable() {
            return;
        }
        if self.is_frugal.get() {
            template.release_tree();
        } else {
            self.trees.borrow_mut().push_back((Rc::downgrade(template), Instant::now()));
        }
    }

    /// Suelta los árboles de las funciones que llevan un rato sin llamarse. Si falta memoria no se espera tanto: basta con que ya estuvieran la última
    /// vez que se recolectó todo.
    pub(crate) fn release_trees(&self, scope: Scope) {
        if self.trees.borrow().is_empty() {
            return;
        }
        let now = Instant::now();
        let last_full = if scope == Scope::All { self.last_full.replace(Some(now)) } else { None };
        let is_old = |at: Instant| now - at > TREE_PATIENCE || last_full.is_some_and(|last| at < last);
        // Entre tarea y tarea se hace a ratos: son muchos trozos pequeños.
        let limit = (scope == Scope::New).then(|| now + RELEASE_TIME);
        while limit.is_none_or(|limit| Instant::now() < limit) {
            // Soltar un árbol puede acabar aquí otra vez: la lista no puede estar cogida.
            let next = self.trees.borrow_mut().pop_front_if(|(_, at)| is_old(*at));
            let Some((template, _)) = next else { return };
            if let Some(template) = template.upgrade().filter(|template| template.is_releasable()) {
                template.release_tree();
            }
        }
    }

    fn find_garbage(&self, scope: Scope) -> Vec<Rc<dyn Node>> {
        let examined = self.registry.borrow_mut().take(scope);
        let registry = self.registry.borrow();
        let nodes = || examined.iter().filter_map(|&index| registry.get(index));
        if scope == Scope::All {
            nodes().for_each(|node| node.header().explained.set(0));
        }
        for node in nodes() {
            node.trace(&mut Tracer { heap: self, phase: Phase::Explain });
        }
        let mut marking =
            Marking { scope, pending: Vec::new(), live_maps: HashSet::default(), waiting: HashMap::default() };
        for node in nodes() {
            // La que no cuenta es la de este bucle.
            if Rc::strong_count(&node) - 1 > node.header().explained.get() as usize {
                marking.mark(node.header());
            }
        }
        while let Some(index) = marking.pending.pop() {
            if let Some(node) = registry.get(index) {
                node.trace(&mut Tracer { heap: self, phase: Phase::Mark(&mut marking) });
            }
        }
        nodes().filter(|node| node.header().explained.replace(SETTLED) != SETTLED).collect()
    }

    /// Vacía todos los nodos, estén en uso o no. Es lo que pasa al cerrar un contexto: sin él ya no se puede ejecutar nada,
    /// y así ningún ciclo sobrevive aunque el anfitrión conserve algún valor.
    pub(crate) fn clear_all(&self) {
        self.close_shells();
        let all: Vec<_> = self.registry.borrow().all().collect();
        all.iter().for_each(|node| node.clear());
    }

    /// Pide permiso para soltar el contenido de un nodo de forma recursiva. Si dice que no, hay que entregarlo a
    /// [`discard`](Heap::discard): así una lista enlazada de un millón de objetos se libera en fila y no con un millón de
    /// llamadas anidadas. Si dice que sí, hay que llamar después a [`leave_drop`](Heap::leave_drop).
    #[inline]
    pub(crate) fn enter_drop(&self) -> bool {
        let depth = self.drop_depth.get();
        self.drop_depth.set(depth + u32::from(depth < MAX_DROP_DEPTH));
        depth < MAX_DROP_DEPTH
    }

    #[inline]
    pub(crate) fn leave_drop(&self) {
        let depth = self.drop_depth.get() - 1;
        self.drop_depth.set(depth);
        if depth == 0 && !self.trash.borrow().is_empty() {
            self.empty_trash();
        }
    }

    /// Guarda algo para soltarlo cuando la pila esté más vacía.
    pub(crate) fn discard(&self, contents: Box<dyn Any>) {
        self.trash.borrow_mut().push(contents);
    }

    #[cold]
    fn empty_trash(&self) {
        self.drop_depth.set(1);
        loop {
            // El préstamo tiene que acabar antes de soltar: soltar puede volver a llenar la papelera.
            let next = self.trash.borrow_mut().pop();
            let Some(contents) = next else { break };
            drop(contents);
        }
        self.drop_depth.set(0);
    }
}

#[cfg(test)]
mod tests {
    use crate::Context;

    #[test]
    fn la_lista_de_los_nuevos_no_crece_con_lo_que_se_tira() {
        let mut ctx = Context::new();
        ctx.collect_garbage();
        let kept: Vec<_> = (0..10).map(|_| ctx.new_object()).collect();
        for _ in 0..1000 {
            drop([ctx.new_object(), ctx.new_object()]);
        }
        let listed = |ctx: &Context| ctx.heap().registry.borrow().new.len();
        assert_eq!(listed(&ctx), kept.len() + 2);
        assert_eq!(ctx.collect_recent_garbage(), 0);
        assert_eq!(listed(&ctx), 0);
        // Los huecos que quedaban libres ya no están en la lista: quien los aproveche tiene que apuntarse.
        let more = [ctx.new_object(), ctx.new_object(), ctx.new_object()];
        assert_eq!(listed(&ctx), more.len());
    }
}
