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
//! Lo que sobrevive es **reciente**, y lo que lleva más tiempo, viejo. Una página que cambia de sitio sin volver a cargarse crea cientos de miles de
//! objetos que mueren en el cambio siguiente, y están entre el millón y medio que no va a morir nunca. Para encontrarlos basta con mirar los recientes
//! ([`Scope::Recent`]), y es correcto por lo mismo. De los viejos se ocupa una recolección completa ([`Scope::All`]).
//!
//! La edad de cada nodo es un número, su [`era`](Header::era): son recientes los que tienen el de ahora. Así, dar por viejo todo lo que hay, que es lo
//! que se hace al acabar de cargar, es sumarle uno.
//!
//! # Lo que el anfitrión guarda sin usarlo
//!
//! Un navegador tiene que recordar el objeto de cada nodo, para dar siempre el mismo, pero recordarlo no es usarlo: si nadie más llega a él,
//! sobra. Y los de un mismo árbol van juntos, porque desde uno se llega a todos. Eso son los [`Group`]. El recolector solo los tiene en cuenta
//! cuando se lo pide el anfitrión con la pila vacía ([`Scope::Recent`] y [`Scope::Deep`]): en mitad de un guion, alguna función de Rust puede estar
//! contando con un objeto que no tiene en la mano.
//!
//! Si no se examina todo, de un grupo que tiene algo sin examinar no se sabe si vive: se da por vivo entero.
//!
//! # Dejarlo a medias
//!
//! Mirar un millón de objetos a fondo es lo único que puede notarse, si justo entonces vuelve la persona. Contar y marcar no cambian ninguno, así que mientras
//! no se empiece a soltar se puede dejar sin perder nada más que el tiempo, y por eso ahí marcar tampoco escribe edades: lo nuevo pasa a reciente antes de
//! empezar, y lo reciente a viejo al acabar una completa.

use faro_base::hash::{HashMap, HashSet};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use faro_js_syntax::ast::Name;

use crate::Value;
use crate::builtins::regexp::RegexEngine;
use crate::code::Template;
use crate::env::{Env, EnvInner};
use crate::key::{AtomTable, NameTable};
use crate::memory::Meter;
use crate::object::{Object, ObjectInner, Shells, WeakObject};
use crate::realm::{Realm, RealmInner};
use crate::tally::Tally;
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
/// La [`era`](Header::era) de lo creado desde la última recolección.
const NEW: u32 = u32::MAX;
/// Y la de lo que ha pasado por una completa.
const OLD: u32 = 0;
/// Lo que pone en [`Registry::counts`] de un nodo que ya se sabe que está vivo.
const MARKED: u32 = 1 << 31;
/// Con menos puestos que estos no compensa encoger el registro.
const MIN_PLACES: usize = 1 << 14;
/// Los nodos que se recorren de una vez (ver [`Registry::visit`]). Después de cada tanda se pregunta si hay que dejarlo.
const BATCH: usize = 32;
/// Cada cuántos puestos se pregunta cuando solo se repasan las cuentas.
const GLANCE: usize = 256;
type Batch = Vec<(u32, Rc<dyn Node>)>;
/// En [`Registry::free`], que el hueco ya está en la lista de los nuevos.
const LISTED: u32 = 1 << 31;

/// Qué examina una recolección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Lo creado desde la anterior.
    New,
    /// Eso y lo que ha sobrevivido desde que se miró todo, y además lo que el anfitrión solo recuerda (ver [`Group`]).
    Recent,
    All,
    /// Todo, y además lo que el anfitrión solo recuerda (ver [`Group`]).
    Deep,
}

impl Scope {
    /// Verdadero si examina todos los nodos.
    pub(crate) fn is_full(self) -> bool {
        matches!(self, Scope::All | Scope::Deep)
    }

    /// Verdadero si mira también lo que solo recuerda el anfitrión.
    fn is_deep(self) -> bool {
        matches!(self, Scope::Recent | Scope::Deep)
    }
}

/// Algo que puede formar parte de un ciclo: objetos, ámbitos y mundos.
pub(crate) trait Node: 'static {
    fn header(&self) -> &Header;
    /// Comunica todas las referencias que posee, una vez cada una.
    fn trace(&self, tracer: &mut Tracer<'_>);
    /// Lee algo de cada sitio por el que va a pasar [`trace`](Node::trace), y devuelve cualquier cosa. Ver [`Registry::visit`].
    fn touch(&self) -> bool;
    /// Suelta las referencias que pueden cerrar ciclos.
    fn clear(&self);
    /// Puede tener algo que soltar en [`tidy`](Node::tidy).
    fn is_untidy(&self) -> bool {
        false
    }
    /// Suelta lo que guarda por si vuelve a hacer falta y ahora no usa nadie.
    fn tidy(&self) {}
    /// Olvida los objetos que recordaba sin usarlos y se acaban de vaciar.
    fn purge(&self) {}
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
    pub(crate) const fn bytes(self) -> usize {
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

    /// El mismo, en otro puesto.
    fn moved_to(self, index: u32) -> Place {
        Place(self.0 & !(Self::LIMIT - 1) | index)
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
    /// [`NEW`], [`OLD`] o el número que tenía [`Recent::era`] cuando dejó de ser nuevo.
    era: Cell<u32>,
}

impl Header {
    /// Su puesto en el registro. Cambia si se recolecta.
    #[inline]
    pub(crate) fn index(&self) -> usize {
        self.place.get().index() as usize
    }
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

    /// Después de una recolección [a fondo](crate::Context::collect_deeply), para lo que se guarda en un [`Realm`](crate::Realm): los objetos que se
    /// comunicaron con [`Tracer::owns`] y ya no usa nadie están vacíos, y hay que olvidarlos antes de que los vea algún guion.
    fn purge(&self) {}
}

/// Unos objetos que viven o mueren juntos, como los de los nodos de un árbol que no está en la página.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Group(NonZeroU64);

impl Group {
    /// El de un mundo ([`Realm::id`](crate::Realm::id)) con ese número, que pone el anfitrión.
    pub fn new(realm: u32, number: u32) -> Group {
        // Los mundos no llegan nunca al último número.
        Group(NonZeroU64::MIN.saturating_add(u64::from(realm) << 32 | u64::from(number)))
    }
}

/// Recibe las referencias de un nodo.
pub struct Tracer<'a> {
    heap: &'a Heap,
    scope: Scope,
    /// Se examinan los nodos de esta era en adelante.
    first_era: u32,
    step: Step,
    /// De cada nodo examinado, las referencias que le quedan por explicar, o [`MARKED`].
    counts: Vec<u32>,
    recent: Recent,
    /// Nodos vivos cuyas referencias faltan por seguir, y cuántos van.
    pending: Vec<u32>,
    marked: usize,
    /// `WeakMap` vivos encontrados hasta ahora.
    live_maps: HashSet<u64>,
    /// Valores cuya clave vive pero cuyo `WeakMap` aún no se sabe si vive.
    waiting: HashMap<u64, Vec<Object>>,
    groups: HashMap<Group, GroupState>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Apunta las referencias explicadas.
    Explain,
    /// Marca lo alcanzable.
    Mark,
}

/// Lo que se sabe de un grupo.
#[derive(Default)]
struct GroupState {
    is_alive: bool,
    /// Mientras no se sepa si vive, lo que vivirá con él.
    members: Vec<Object>,
    links: Vec<Group>,
}

impl Tracer<'_> {
    /// Verdadero si es de los que se examinan. Un valor de otro `Context` no es asunto de este montículo.
    #[inline]
    fn sees(&self, header: &Header) -> bool {
        header.era.get() >= self.first_era && std::ptr::eq(&raw const *header.heap, self.heap)
    }

    #[inline]
    fn node(&mut self, header: &Header) {
        if !self.sees(header) {
            return;
        }
        match self.step {
            Step::Explain => self.explain(header),
            Step::Mark => self.mark(header),
        }
    }

    #[inline]
    fn explain(&mut self, header: &Header) {
        let count = &mut self.counts[header.place.get().index() as usize];
        *count = count.wrapping_sub(1);
    }

    /// Apunta que uno de los examinados está vivo. Si se mira lo nuevo, desde aquí ya no lo es.
    fn mark(&mut self, header: &Header) {
        let place = header.place.get();
        if std::mem::replace(&mut self.counts[place.index() as usize], MARKED) == MARKED {
            return;
        }
        self.pending.push(place.index());
        self.marked += 1;
        if self.scope == Scope::New {
            self.recent.welcome(header);
        }
    }

    /// Verdadero si de ese `WeakMap` no se sabe si vive. Si no se examina todo no se pasa por los mapas viejos, así que hay que darlos a todos por
    /// vivos.
    fn is_doubtful(&self, map: u64) -> bool {
        self.scope.is_full() && !self.live_maps.contains(&map)
    }

    fn revive(&mut self, group: Group) {
        let mut groups = vec![group];
        while let Some(group) = groups.pop() {
            let state = self.groups.entry(group).or_default();
            if state.is_alive {
                continue;
            }
            state.is_alive = true;
            groups.append(&mut state.links);
            for member in std::mem::take(&mut state.members) {
                self.mark(member.header());
            }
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
        if self.step == Step::Mark && self.live_maps.insert(id) {
            for object in self.waiting.remove(&id).unwrap_or_default() {
                self.node(object.header());
            }
        }
    }

    /// Valor asociado a una clave viva en un `WeakMap`. Solo está vivo si el mapa también lo está.
    pub(crate) fn weak_entry(&mut self, map: u64, value: &Value) {
        let Value::Object(object) = value else { return };
        if self.step == Step::Mark && self.is_doubtful(map) {
            self.waiting.entry(map).or_default().push(object.clone());
            return;
        }
        self.node(object.header());
    }

    /// Verdadero si se mira también lo que solo recuerda el anfitrión. Si no, tiene que comunicarlo como todo lo demás.
    pub fn is_deep(&self) -> bool {
        self.scope.is_deep()
    }

    /// Verdadero en la primera de las dos vueltas, la que cuenta quién tiene a quién. En ella no se decide todavía qué vive.
    pub fn is_counting(&self) -> bool {
        self.step != Step::Mark
    }

    /// Verdadero si se está mirando si ese objeto vive. Los demás se dan por vivos sin recorrerlos: lo que el anfitrión sepa que se alcanza desde uno, y
    /// no sea una referencia, tiene que decirlo él.
    pub fn examines(&self, object: &Object) -> bool {
        self.sees(object.header())
    }

    /// Un objeto que se recuerda pero no se usa: no vive por esto. Cuenta como comunicarlo, así que va una vez por cada referencia.
    pub fn owns(&mut self, object: &Object) {
        if self.is_counting() && self.sees(object.header()) {
            self.explain(object.header());
        }
    }

    /// Un objeto vive si vive ese grupo. No dice nada de quién lo tiene: eso es [`owns`](Tracer::owns). Uno que no se examina vive seguro, y con él su
    /// grupo.
    pub fn member(&mut self, group: Group, object: &Object) {
        if self.is_counting() {
            return;
        }
        if !self.examines(object) {
            return self.revive(group);
        }
        let state = self.groups.entry(group).or_default();
        if state.is_alive {
            self.mark(object.header());
        } else {
            state.members.push(object.clone());
        }
    }

    /// Quien se está comunicando mantiene vivo un grupo.
    pub fn reaches(&mut self, group: Group) {
        if !self.is_counting() && self.is_deep() {
            self.revive(group);
        }
    }

    /// Mientras viva un grupo, vive también otro. Al revés, no.
    pub fn link(&mut self, from: Group, to: Group) {
        if self.is_counting() {
            return;
        }
        let state = self.groups.entry(from).or_default();
        if state.is_alive {
            self.revive(to);
        } else {
            state.links.push(to);
        }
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
    recent: Recent,
    /// La cuenta de cada nodo mientras se recolecta, por su puesto. Va aparte y toda junta para no volver a pasar por los nodos, que están repartidos por
    /// toda la memoria. Entre una vez y otra está a cero.
    counts: Vec<u32>,
}

/// Los nodos recientes.
struct Recent {
    era: u32,
    /// Un bit por puesto.
    places: Vec<u64>,
    count: usize,
}

impl Default for Recent {
    fn default() -> Recent {
        Recent { era: OLD + 1, places: Vec::new(), count: 0 }
    }
}

impl Recent {
    fn insert(&mut self, index: u32) {
        let word = index as usize / 64;
        if word >= self.places.len() {
            self.places.resize(word + 1, 0);
        }
        self.places[word] |= 1 << (index % 64);
        self.count += 1;
    }

    /// Uno nuevo pasa a ser reciente. Los retirados no lo son nunca: los recientes son los que aún se usan.
    fn welcome(&mut self, header: &Header) {
        let place = header.place.get();
        if place.is_retired() {
            header.era.set(OLD);
        } else {
            header.era.set(self.era);
            self.insert(place.index());
        }
    }

    fn remove(&mut self, index: u32) {
        self.places[index as usize / 64] &= !(1 << (index % 64));
        self.count -= 1;
    }

    /// Todos pasan a ser viejos.
    fn clear(&mut self) {
        self.places.clear();
        (self.era, self.count) = (self.era + 1, 0);
    }

    fn iter(&self) -> impl Iterator<Item = u32> {
        let bits = |(at, word): (usize, &u64)| {
            let next = |left: &u64| Some(left & (left - 1)).filter(|left| *left != 0);
            let word = Some(*word).filter(|word| *word != 0);
            std::iter::successors(word, next).map(move |left| at as u32 * 64 + left.trailing_zeros())
        };
        self.places.iter().enumerate().flat_map(bits)
    }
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

    /// Uno que no es nuevo deja de contar entre los recientes, si era de esos, y pasa a ser viejo.
    fn age(&mut self, header: &Header) {
        if header.era.replace(OLD) == self.recent.era {
            self.recent.remove(header.place.get().index());
        }
    }

    /// Los nodos creados desde la última recolección. Desde aquí ninguno está en la lista de los nuevos.
    fn take_new(&mut self) -> Vec<u32> {
        let list = std::mem::take(&mut self.new);
        // Los huecos que están en la lista son los últimos que han quedado libres. De los otros puede haber millones.
        let mut listed = list.iter().filter(|index| self.nodes[**index as usize].is_none()).count();
        for hole in self.free.iter_mut().rev() {
            if listed == 0 {
                break;
            }
            listed -= usize::from(*hole & LISTED != 0);
            *hole &= !LISTED;
        }
        list
    }

    /// Todo lo nuevo pasa a ser reciente, sin mirarlo. Hay que ir nodo por nodo, pero nunca hay mucho.
    fn welcome_new(&mut self) {
        for index in self.take_new() {
            if let Some(node) = self.get(index) {
                self.recent.welcome(node.header());
            }
        }
    }

    /// Lo mismo, solo con los que se han apuntado en la lista desde que tenía `start`. Los que han muerto siguen en ella: su hueco cuenta con eso. Devuelve
    /// cuántos eran.
    fn welcome_since(&mut self, start: usize) -> usize {
        let start = start.min(self.new.len());
        let list = self.new.split_off(start);
        let mut count = 0;
        for index in list {
            match self.get(index) {
                Some(node) => {
                    self.recent.welcome(node.header());
                    count += 1;
                }
                None => self.new.push(index),
            }
        }
        count
    }

    /// Los nodos que hay que examinar.
    fn take(&mut self, scope: Scope) -> Examined {
        match scope {
            Scope::New => Examined { list: self.take_new(), all: 0 },
            Scope::Recent => {
                self.welcome_new();
                Examined { list: self.recent.iter().collect(), all: 0 }
            }
            Scope::All | Scope::Deep => {
                self.welcome_new();
                Examined { list: Vec::new(), all: self.nodes.len() as u32 }
            }
        }
    }

    /// Las cuentas, con sitio para todos. Solo se tocan las de los nodos que se examinan, así que las demás casi nunca ocupan memoria de verdad.
    fn take_counts(&mut self) -> Vec<u32> {
        let mut counts = std::mem::take(&mut self.counts);
        if counts.is_empty() {
            return vec![0; self.nodes.len()];
        }
        counts.resize(counts.len().max(self.nodes.len()), 0);
        counts
    }

    fn get(&self, index: u32) -> Option<Rc<dyn Node>> {
        self.nodes[index as usize].as_ref().and_then(Weak::upgrade)
    }

    /// Pasa por unos pocos nodos, en orden. En una página que lleva un rato abierta están desperdigados por toda la memoria, y casi todo el tiempo se va
    /// en esperarla. Si primero se pide un poco de cada uno, el procesador los espera a la vez. `batch` es para no reservar una lista cada vez.
    #[inline]
    fn visit(&self, batch: &mut Batch, places: impl Iterator<Item = u32>, mut work: impl FnMut(u32, &Rc<dyn Node>)) {
        let mut nodes = places.filter_map(|index| Some((index, self.get(index)?)));
        if batch.capacity() == 0 {
            return nodes.for_each(|(index, node)| work(index, &node));
        }
        batch.extend(&mut nodes);
        std::hint::black_box(batch.iter().filter(|(_, node)| node.touch()).count());
        batch.drain(..).for_each(|(index, node)| work(index, &node));
    }

    fn all(&self) -> impl Iterator<Item = Rc<dyn Node>> {
        self.nodes.iter().flatten().filter_map(Weak::upgrade)
    }

    /// Después de una recolección completa: si sobra más de la mitad de los puestos, junta los nodos al principio y devuelve el resto de la memoria.
    fn compact(&mut self) {
        let used = self.nodes.len() - self.free.len();
        if self.nodes.len() < MIN_PLACES || used * 2 > self.nodes.len() || !self.new.is_empty() || self.recent.count > 0
        {
            return;
        }
        let mut hole = 0;
        for index in used..self.nodes.len() {
            let Some(node) = self.get(index as u32) else { continue };
            while self.nodes[hole].is_some() {
                hole += 1;
            }
            let place = &node.header().place;
            place.set(place.get().moved_to(hole as u32));
            self.nodes.swap(hole, index);
        }
        let end = self.nodes.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
        self.nodes.truncate(end);
        self.nodes.shrink_to(end + end / 4);
        self.free = (0..end as u32).rev().filter(|index| self.nodes[*index as usize].is_none()).collect();
        (self.recent.places, self.new) = Default::default();
    }
}

/// Los puestos que mira una recolección: los de una lista, o los `all` primeros.
struct Examined {
    list: Vec<u32>,
    all: u32,
}

impl Examined {
    fn iter(&self) -> impl DoubleEndedIterator<Item = u32> + '_ {
        self.list.iter().copied().chain(0..self.all)
    }
}

/// Lo que encuentra una recolección.
struct Findings {
    /// Lo que ya no usa nadie.
    garbage: Vec<Rc<dyn Node>>,
    /// Cuántos nodos se han examinado.
    seen: usize,
    /// Los puestos de los que tienen algo que soltar después.
    untidy: Vec<u32>,
}

/// Lo que comparten todos los objetos de un contexto: el registro de nodos, los átomos y algunos contadores.
pub(crate) struct Heap {
    pub(crate) meter: Rc<Meter>,
    registry: RefCell<Registry>,
    live: Cell<usize>,
    /// Los mundos, que no siempre se examinan y aun así tienen algo que decir (ver [`Heap::find_garbage`]).
    realms: RefCell<Vec<Weak<dyn Node>>>,
    /// Cuánto ha crecido.
    pub(crate) tally: Tally,
    /// Objetos que ya no usa nadie y se guardan para los próximos.
    pub(crate) shells: RefCell<Shells>,
    collecting: Cell<bool>,
    drop_depth: Cell<u32>,
    trash: RefCell<Vec<Box<dyn Any>>>,
    pub(crate) atoms: RefCell<AtomTable>,
    /// Las expresiones regulares compiladas.
    pub(crate) regexes: RegexEngine,
    next_id: Cell<u64>,
    /// Crece cada vez que cambia la estructura de un prototipo del que depende alguna caché. Mientras sea el mismo valen todas, y si no, hay que mirar si el
    /// cambio les toca: de eso sabe [`Object::inherits_as_in`]. No da la vuelta nunca.
    pub(crate) proto_epoch: Cell<u64>,
    /// Dónde se han encontrado las últimas propiedades.
    pub(crate) lookups: Lookups,
    /// Destinos de `FinalizationRegistry` que han muerto: el registro y el número de la anotación.
    pub(crate) finalized: RefCell<Vec<(WeakObject, u64)>>,
    /// Funciones que nadie ha llamado y guardan su árbol, con el momento en que se crearon. Las más antiguas, delante.
    trees: RefCell<VecDeque<(Weak<Template>, Instant)>>,
    /// Los nombres que siguen haciendo falta cuando se suelta el árbol del que salieron. Si alguno fuera el del árbol, sujetaría la hoja entera.
    names: RefCell<NameTable>,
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
            realms: RefCell::default(),
            tally: Tally::default(),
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
            names: RefCell::default(),
            last_full: Cell::default(),
            is_frugal: Cell::default(),
        })
    }

    /// Número que no se repite.
    pub(crate) fn unique_id(&self) -> u64 {
        self.next_id.set(self.next_id.get() + 1);
        self.next_id.get()
    }

    /// Empieza otra época, porque va a cambiar un prototipo.
    pub(crate) fn next_proto_epoch(&self) -> u64 {
        self.proto_epoch.set(self.proto_epoch.get() + 1);
        self.proto_epoch.get()
    }

    /// Crea un nodo y lo apunta en el registro.
    #[inline]
    pub(crate) fn alloc<T: Alloc>(self: &Rc<Heap>, make: impl FnOnce(Header) -> T) -> Rc<T> {
        let index = self.registry.borrow_mut().reserve();
        let place = Cell::new(Place::new(index, T::KIND));
        let node = Rc::new(make(Header { heap: self.clone(), place, era: Cell::new(NEW) }));
        let weak = Rc::downgrade(&node);
        if matches!(T::KIND, NodeKind::Realm) {
            self.realms.borrow_mut().push(weak.clone());
        }
        self.registry.borrow_mut().nodes[index as usize] = Some(weak);
        self.live.set(self.live.get() + 1);
        self.meter.add(T::KIND.bytes());
        node
    }

    #[inline]
    fn forget(&self, header: &Header) {
        if !header.place.get().is_retired() {
            self.retire(header);
        }
        self.registry.borrow_mut().release(header.place.get().index(), header.era.get() == NEW);
    }

    /// Un nodo que se guarda para otra vez deja de contar entre los vivos. Conserva su puesto en el registro, y si era de los nuevos sigue en su lista.
    /// Si no, ya es como uno viejo: los recientes son los que aún se usan.
    #[inline]
    pub(crate) fn retire(&self, header: &Header) {
        let place = header.place.get();
        header.place.set(Place(place.0 | Place::RETIRED));
        if header.era.get() != NEW {
            self.registry.borrow_mut().age(header);
            // Durante una recolección puede morir alguno que no estaba en la cuenta. Al acabar se vuelve a hacer.
            self.tally.settled.set(self.tally.settled.get().saturating_sub(1));
        }
        self.live.set(self.live.get() - 1);
        self.meter.remove(place.kind().bytes());
    }

    /// Un nodo retirado vuelve a usarse, y es otra vez nuevo.
    #[inline]
    pub(crate) fn revive(&self, header: &Header) {
        let place = Place(header.place.get().0 & !Place::RETIRED);
        header.place.set(place);
        if header.era.replace(NEW) != NEW {
            self.registry.borrow_mut().new.push(place.index());
        }
        self.live.set(self.live.get() + 1);
        self.meter.add(place.kind().bytes());
    }

    /// Nodos vivos.
    pub(crate) fn live(&self) -> usize {
        self.live.get()
    }

    pub(crate) fn recent_objects(&self) -> usize {
        self.registry.borrow().recent.count
    }

    /// Todo lo que hay pasa a ser viejo.
    pub(crate) fn age_all(&self) {
        let mut registry = self.registry.borrow_mut();
        registry.welcome_new();
        registry.recent.clear();
    }

    /// Cuántos puestos tiene el registro. Todos los nodos están en uno de ellos.
    pub(crate) fn places(&self) -> usize {
        self.registry.borrow().nodes.len()
    }

    /// Cuántos nodos hay en la lista de los nuevos.
    pub(crate) fn listed(&self) -> usize {
        self.registry.borrow().new.len()
    }

    /// Lo que se ha creado desde que había `start` en la lista de los nuevos pasa a ser reciente, sin mirarlo. Devuelve cuánto era.
    pub(crate) fn welcome_since(&self, start: usize) -> usize {
        self.registry.borrow_mut().welcome_since(start)
    }

    /// Libera los ciclos inalcanzables y devuelve cuántos nodos tenían. Si es a fondo, pregunta cada poco si hay que dejarlo: entonces no suelta nada, todo
    /// queda como estaba y devuelve `None`.
    pub(crate) fn collect(&self, scope: Scope, is_unwanted: &dyn Fn() -> bool) -> Option<usize> {
        if self.collecting.replace(true) {
            return Some(0);
        }
        match scope {
            Scope::New | Scope::Recent => self.trim_shells(),
            Scope::All | Scope::Deep => self.empty_shells(),
        }
        let start = Instant::now();
        let Some(Findings { garbage, seen, untidy }) = self.find_garbage(scope, is_unwanted) else {
            self.collecting.set(false);
            return None;
        };
        let count = garbage.len();
        garbage.iter().for_each(|node| node.clear());
        drop(garbage);
        match scope {
            Scope::New => self.note_pace(seen, start.elapsed()),
            Scope::Recent => self.note_yield(seen, count),
            Scope::All | Scope::Deep => {}
        }
        if scope.is_deep() {
            self.realms().for_each(|realm| realm.purge());
        }
        if scope.is_full() {
            self.lookups.clear();
            self.atoms.borrow_mut().sweep();
            self.names.borrow_mut().sweep();
            untidy.into_iter().filter_map(|index| self.registry.borrow().get(index)).for_each(|node| node.tidy());
            self.registry.borrow_mut().compact();
        }
        self.release_trees(scope);
        self.note_collection(scope);
        self.collecting.set(false);
        Some(count)
    }

    /// El mismo nombre, pero que no sale del árbol. Cada uno se guarda una vez: en un programa se repiten mucho.
    pub(crate) fn lasting_name(&self, name: &Name) -> Name {
        self.names.borrow_mut().keep(name)
    }

    /// Apunta una función recién creada, por si nadie la llama. En una página, eso le pasa a la mayor parte de su código.
    pub(crate) fn watch_tree(&self, template: &Rc<Template>) {
        if !template.is_releasable() {
            return;
        }
        if self.is_frugal.get() {
            template.release_tree(self);
        } else {
            self.trees.borrow_mut().push_back((Rc::downgrade(template), Instant::now()));
        }
    }

    /// Suelta ya todos los árboles que se puedan volver a sacar del texto: falta memoria.
    pub(crate) fn release_all_trees(&self) {
        let trees = self.trees.take();
        trees.iter().filter_map(|(template, _)| template.upgrade()).for_each(|template| template.release_tree(self));
    }

    /// Suelta los árboles de las funciones que llevan un rato sin llamarse. Al recolectarlo todo no se espera tanto: basta con que ya estuvieran la vez
    /// anterior.
    pub(crate) fn release_trees(&self, scope: Scope) {
        if self.trees.borrow().is_empty() {
            return;
        }
        let now = Instant::now();
        let last_full = if scope.is_full() { self.last_full.replace(Some(now)) } else { None };
        let is_old = |at: Instant| now - at > TREE_PATIENCE || last_full.is_some_and(|last| at < last);
        // Entre tarea y tarea se hace a ratos: son muchos trozos pequeños.
        let limit = (!scope.is_full()).then(|| now + RELEASE_TIME);
        while limit.is_none_or(|limit| Instant::now() < limit) {
            // Soltar un árbol puede acabar aquí otra vez: la lista no puede estar cogida.
            let next = self.trees.borrow_mut().pop_front_if(|(_, at)| is_old(*at));
            let Some((template, _)) = next else { return };
            if let Some(template) = template.upgrade().filter(|template| template.is_releasable()) {
                template.release_tree(self);
            }
        }
    }

    /// Los mundos que hay.
    fn realms(&self) -> impl Iterator<Item = Rc<dyn Node>> + use<> {
        let mut realms = self.realms.borrow_mut();
        realms.retain(|realm| realm.strong_count() > 0);
        realms.iter().filter_map(Weak::upgrade).collect::<Vec<_>>().into_iter()
    }

    /// Busca lo que ya no usa nadie. `None` si lo ha dejado a medias, y entonces no ha cambiado nada.
    fn find_garbage(&self, scope: Scope, is_unwanted: &dyn Fn() -> bool) -> Option<Findings> {
        let (examined, counts, recent) = {
            let mut registry = self.registry.borrow_mut();
            (registry.take(scope), registry.take_counts(), std::mem::take(&mut registry.recent))
        };
        let mut tracer = Tracer {
            heap: self,
            scope,
            first_era: match scope {
                Scope::New => NEW,
                Scope::Recent => recent.era,
                Scope::All | Scope::Deep => OLD,
            },
            step: Step::Explain,
            counts,
            recent,
            pending: Vec::new(),
            marked: 0,
            live_maps: HashSet::default(),
            waiting: HashMap::default(),
            groups: HashMap::default(),
        };
        let findings = self.search(&examined, &mut tracer, is_unwanted);

        let Tracer { mut counts, recent, .. } = tracer;
        if scope.is_full() {
            counts = Vec::new();
        } else {
            examined.iter().for_each(|index| counts[index as usize] = 0);
        }
        let mut registry = self.registry.borrow_mut();
        (registry.counts, registry.recent) = (counts, recent);
        let findings = findings?;
        if scope.is_full() {
            registry.recent.clear();
        }
        findings.garbage.iter().for_each(|node| registry.age(node.header()));
        Some(findings)
    }

    /// Cuenta y marca. Solo escribe en el `tracer`, salvo la edad de lo nuevo cuando es eso lo que se mira.
    fn search(&self, examined: &Examined, tracer: &mut Tracer<'_>, is_unwanted: &dyn Fn() -> bool) -> Option<Findings> {
        let (registry, scope) = (self.registry.borrow(), tracer.scope);
        // Lo que no es a fondo es corto, o lo ha pedido quien no puede esperar.
        let is_over = || scope.is_deep() && is_unwanted();
        // Con la memoria en orden no hay nada que esperar, y preparar las tandas costaría más que lo que ahorran. A fondo no se limpia hasta que la página
        // lleva un rato abierta.
        let size = if scope.is_deep() || self.is_slow() { BATCH } else { 1 };
        let (mut seen, mut batch) = (0, Batch::with_capacity(if size > 1 { size } else { 0 }));
        let mut places = examined.iter().peekable();
        while places.peek().is_some() {
            if is_over() {
                return None;
            }
            registry.visit(&mut batch, places.by_ref().take(size), |index, node| {
                // La que no cuenta es la de este recorrido. Da igual que se sume antes o después de restar las explicadas.
                let held = Rc::strong_count(node) as u32 - 1;
                let count = &mut tracer.counts[index as usize];
                *count = count.wrapping_add(held);
                node.trace(tracer);
                seen += 1;
            });
        }
        // Los mundos que no se examinan viven, pero lo que solo recuerdan, no por ellos: se les pregunta también, y al marcar son los primeros.
        let hosts: Vec<_> = self.realms().filter(|realm| scope.is_deep() && !tracer.sees(realm.header())).collect();
        for realm in &hosts {
            if is_over() {
                return None;
            }
            realm.trace(tracer);
        }

        tracer.step = Step::Mark;
        for (turn, index) in examined.iter().enumerate() {
            if turn % GLANCE == 0 && is_over() {
                return None;
            }
            // Le quedan referencias que nadie ha explicado.
            if (tracer.counts[index as usize] as i32) > 0
                && let Some(node) = registry.get(index)
            {
                tracer.mark(node.header());
            }
        }
        for realm in &hosts {
            if is_over() {
                return None;
            }
            realm.trace(tracer);
        }
        let mut untidy = Vec::new();
        let mut next = Vec::with_capacity(size);
        while !tracer.pending.is_empty() {
            if is_over() {
                return None;
            }
            next.extend(tracer.pending.drain(tracer.pending.len().saturating_sub(size)..));
            registry.visit(&mut batch, next.drain(..), |index, node| {
                node.trace(tracer);
                if scope.is_full() && node.is_untidy() {
                    untidy.push(index);
                }
            });
        }

        // Lo que no se ha alcanzado suele ser lo último que se creó: se busca desde el final y solo hasta que esté todo.
        let mut garbage = Vec::with_capacity(seen - tracer.marked);
        for (turn, index) in examined.iter().rev().enumerate() {
            if garbage.len() == seen - tracer.marked {
                break;
            }
            if turn % GLANCE == 0 && is_over() {
                return None;
            }
            if tracer.counts[index as usize] != MARKED {
                garbage.extend(registry.get(index));
            }
        }
        garbage.reverse();
        Some(Findings { garbage, seen, untidy })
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
    use crate::{Context, Object, Sweep};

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
        assert_eq!(ctx.collect_new_garbage(), 0);
        assert_eq!(listed(&ctx), 0);
        // Los huecos que quedaban libres ya no están en la lista: quien los aproveche tiene que apuntarse.
        let more = [ctx.new_object(), ctx.new_object(), ctx.new_object()];
        assert_eq!(listed(&ctx), more.len());
    }

    #[test]
    fn los_recientes_se_cuentan_aunque_mueran_y_otros_ocupen_su_sitio() {
        let mut ctx = Context::new();
        ctx.collect_garbage();
        let count = |ctx: &Context| {
            let registry = ctx.heap().registry.borrow();
            let living = registry.recent.iter().filter(|index| registry.nodes[*index as usize].is_some()).count();
            assert_eq!((living, registry.recent.iter().count()), (registry.recent.count, registry.recent.count));
            living
        };
        let mut kept: Vec<_> = (0..100).map(|_| ctx.new_object()).collect();
        assert_eq!(count(&ctx), 0);
        ctx.collect_new_garbage();
        assert_eq!(count(&ctx), 100);
        // Unos se guardan para otra vez y otros dejan el puesto libre: con una referencia débil no se pueden guardar.
        let weak: Vec<_> = kept.iter().step_by(2).map(Object::downgrade).collect();
        kept.truncate(50);
        assert_eq!(count(&ctx), 50);
        kept.extend((0..80).map(|_| ctx.new_object()));
        assert_eq!(count(&ctx), 50);
        ctx.collect_deeply(Sweep::Recent);
        assert_eq!(count(&ctx), 130);
        ctx.accept_survivors();
        assert_eq!(count(&ctx), 0);
        drop((weak, kept));
        assert_eq!(count(&ctx), 0);
        assert!(ctx.heap().registry.borrow().counts.iter().all(|count| *count == 0));
    }

    #[test]
    fn el_registro_encoge_despues_de_un_pico() {
        let mut ctx = Context::new();
        ctx.eval("globalThis.many = Array.from({ length: 60_000 }, (_, i) => ({ i }))").unwrap();
        ctx.eval("globalThis.kept = many.filter((o) => o.i % 10 === 0)").unwrap();
        let places = |ctx: &Context| ctx.heap().registry.borrow().nodes.len();
        assert!(places(&ctx) > 60_000);
        ctx.eval("many = null").unwrap();
        ctx.collect_garbage();
        assert!(places(&ctx) < 15_000, "{}", places(&ctx));
        {
            let registry = ctx.heap().registry.borrow();
            assert!(registry.nodes.capacity() < 20_000 && registry.free.is_empty());
            let is_right =
                |index: u32| registry.get(index).is_some_and(|node| node.header().place.get().index() == index);
            assert!((0..registry.nodes.len() as u32).all(is_right), "cada uno sabe dónde está");
        }
        // Todo sigue en su sitio, y lo que viene después también.
        let program = "kept.forEach((o) => { o.me = o; }); let s = 0; for (const o of kept) s += o.me.i; s";
        assert_eq!(ctx.eval(program).unwrap().as_number(), Some(179_970_000.0));
        ctx.eval("kept = null").unwrap();
        assert_eq!(ctx.collect_garbage(), 6000);
    }
}
