//! Objetos muertos que se guardan enteros para el próximo que haga falta.
//!
//! Casi todos los objetos mueren jóvenes y casi todos son iguales: `{x, y}`, `[a, b]`. Devolver su memoria al sistema para pedirla otra vez enseguida, con su
//! puesto en el registro del recolector y su lista de propiedades, costaba más que todo lo que el programa hacía con ellos. En vez de eso, al soltar la
//! última referencia de un objeto se vacía y se aparta su [`ObjectInner`], que aquí se llama **cáscara**: conserva el bloque de memoria, el puesto en el
//! registro y una lista vacía con sitio para sus pocas propiedades.
//!
//! Lo que lo hace correcto:
//!
//! - Solo se aparta si nadie más puede verlo: es la última referencia y no hay ninguna débil aparte de la del registro. Un [`WeakObject`](super::WeakObject)
//!   tiene que dejar de encontrarlo, así que un objeto con alguno muere de verdad.
//! - Una cáscara no posee nada que un programa pueda echar en falta: ni valores, ni prototipo, ni datos. Sí conserva la forma, que casi siempre es la que va a
//!   necesitar el siguiente; las que son de un solo objeto no se guardan.
//! - Para el recolector es un nodo más, vivo porque lo sujeta esta lista y sin referencias a nadie. No cuenta entre los objetos vivos ni en la memoria usada.
//! - Se guardan pocas ([`MAX_SHELLS`]), y se sueltan al recolectar todo y al cerrar el contexto.

use std::cell::RefMut;
use std::rc::Rc;

use super::{Dense, Flags, Kind, NewObject, ORDINARY, Object, ObjectInner, Props, Slot, array};
use crate::Value;
use crate::gc::Heap;
use crate::shape::Shape;

/// Cáscaras que se guardan. Con sus listas ocupan unos pocos megabytes.
const MAX_SHELLS: usize = 1 << 14;
/// Las que se dejan al recolectar lo nuevo, que es también lo que se hace cuando la página está quieta.
const FEW_SHELLS: usize = 1 << 10;
/// Una lista con más sitio que este no se guarda: se quedaría en un objeto que quizá no lo necesita.
const MAX_ROOM: usize = 8;
/// Sitio de más que se le puede dar a un objeto. Es el que toma una lista vacía con su primer elemento.
const SPARE_ROOM: usize = 4;

/// Las cáscaras de un montículo. Las de los arrays van aparte: lo que conservan es la lista de los elementos, y las demás la de las propiedades.
#[derive(Default)]
pub(crate) struct Shells {
    plain: Stacks,
    arrays: Stacks,
    count: usize,
    /// Sin esto no se guarda ninguna: cada una sujeta el montículo, y quien lo crea tiene que comprometerse a vaciar la lista.
    is_open: bool,
}

/// Una pila por cada tamaño de lista. La última que entra es la primera que sale, que es la que está en la caché del procesador.
#[derive(Default)]
struct Stacks {
    by_room: [Vec<Rc<ObjectInner>>; MAX_ROOM + 1],
    /// Un bit por cada una que tiene algo.
    filled: u32,
}

impl Stacks {
    /// Una cáscara para una lista de `needed`: mejor si le sobra poco sitio, y si no, una a la que le falte.
    #[inline]
    fn pop(&mut self, needed: usize) -> Option<Rc<ObjectInner>> {
        let needed = if needed > MAX_ROOM { 0 } else { needed };
        let below = (1 << needed) - 1;
        let enough = self.filled & !below & ((2 << needed.max(SPARE_ROOM)) - 1);
        let candidates = if enough != 0 { enough } else { self.filled & below };
        if candidates == 0 {
            return None;
        }
        self.pop_from(candidates.trailing_zeros() as usize)
    }

    #[inline]
    fn pop_from(&mut self, room: usize) -> Option<Rc<ObjectInner>> {
        let stack = &mut self.by_room[room];
        let shell = stack.pop();
        if stack.is_empty() {
            self.filled &= !(1 << room);
        }
        shell
    }

    #[inline]
    fn push(&mut self, room: usize, shell: Rc<ObjectInner>) {
        self.by_room[room].push(shell);
        self.filled |= 1 << room;
    }

    /// Una cualquiera que no sea de la pila `room`.
    fn pop_other(&mut self, room: usize) -> Option<Rc<ObjectInner>> {
        let others = self.filled & !(1_u32.checked_shl(room as u32).unwrap_or(0));
        if others == 0 { None } else { self.pop_from(others.trailing_zeros() as usize) }
    }
}

impl Shells {
    #[inline]
    fn stacks(&mut self, is_array: bool) -> &mut Stacks {
        if is_array { &mut self.arrays } else { &mut self.plain }
    }

    #[inline]
    fn pop(&mut self, is_array: bool, needed: usize) -> Option<Rc<ObjectInner>> {
        let shell = self.stacks(is_array).pop(needed)?;
        self.count -= 1;
        Some(shell)
    }

    /// Guarda una. Si no cabe, sale otra de las que se usan menos, o ella misma. La que sale hay que soltarla cuando esto ya no esté prestado.
    #[inline]
    fn push(&mut self, is_array: bool, room: usize, shell: Rc<ObjectInner>) -> Option<Rc<ObjectInner>> {
        if self.count < MAX_SHELLS {
            self.count += 1;
            self.stacks(is_array).push(room, shell);
            return None;
        }
        self.replace(is_array, room, shell)
    }

    /// Si un programa cambia de clase de objetos, los de antes no pueden ocupar el sitio para siempre.
    #[cold]
    fn replace(&mut self, is_array: bool, room: usize, shell: Rc<ObjectInner>) -> Option<Rc<ObjectInner>> {
        let old = self.stacks(!is_array).pop_other(usize::MAX).or_else(|| self.stacks(is_array).pop_other(room));
        if old.is_none() {
            return Some(shell);
        }
        self.stacks(is_array).push(room, shell);
        old
    }

    /// Saca todas menos `kept`.
    fn drain(&mut self, kept: usize) -> Vec<Rc<ObjectInner>> {
        let mut drained = Vec::with_capacity(self.count.saturating_sub(kept));
        while self.count > kept {
            let Some(shell) = self.plain.pop_other(usize::MAX).or_else(|| self.arrays.pop_other(usize::MAX)) else {
                break;
            };
            self.count -= 1;
            drained.push(shell);
        }
        drained
    }
}

impl Heap {
    /// Empieza a guardar cáscaras. Quien lo pide tiene que llamar al final a [`close_shells`](Heap::close_shells).
    pub(crate) fn open_shells(&self) {
        self.shells.borrow_mut().is_open = true;
    }

    /// Suelta las que hay y no guarda más.
    pub(crate) fn close_shells(&self) {
        self.shells.borrow_mut().is_open = false;
        self.empty_shells();
    }

    /// Suelta todas las que hay.
    pub(crate) fn empty_shells(&self) {
        let shells = std::mem::take(&mut *self.shells.borrow_mut());
        self.shells.borrow_mut().is_open = shells.is_open;
        drop(shells);
    }

    /// Deja solo unas pocas.
    pub(crate) fn trim_shells(&self) {
        let extra = self.shells.borrow_mut().drain(FEW_SHELLS);
        drop(extra);
    }

    /// Una cáscara para un objeto con `needed` propiedades, o para un array con `needed` elementos. Ya cuenta como objeto vivo.
    #[inline]
    pub(super) fn take_shell(&self, is_array: bool, needed: usize) -> Option<Rc<ObjectInner>> {
        let shell = self.shells.borrow_mut().pop(is_array, needed)?;
        self.revive(&shell.header);
        Some(shell)
    }

    #[inline]
    fn keep_shell(&self, is_array: bool, room: usize, shell: Rc<ObjectInner>) {
        self.retire(&shell.header);
        let extra = self.shells.borrow_mut().push(is_array, room, shell);
        drop(extra);
    }
}

impl Object {
    /// Un objeto corriente: lo mismo que [`NewObject::ordinary`](NewObject::ordinary) con estas propiedades, que tienen que ser las de la forma.
    #[inline]
    pub(crate) fn plain(
        heap: &Rc<Heap>,
        shape: &Rc<Shape>,
        proto: &Object,
        slots: impl ExactSizeIterator<Item = Slot>,
    ) -> Object {
        let needed = slots.len().max(shape.expected());
        let Some(shell) = heap.take_shell(false, needed) else {
            let mut new = NewObject::ordinary(shape.clone(), Some(proto.clone()));
            new.slots.reserve_exact(needed);
            new.slots.extend(slots);
            return new.build(heap);
        };
        let mut props = shell.fit(shape, Some(proto.clone()));
        props.slots.fill(needed, slots);
        drop(props);
        Object(shell)
    }

    /// Un objeto corriente y vacío que tiene a este por prototipo.
    #[inline]
    pub(crate) fn new_child(&self, heap: &Rc<Heap>) -> Object {
        self.with_root_shape(|shape| Object::plain(heap, shape, self, std::iter::empty()))
    }

    /// Un array con estos elementos. `proto` es su prototipo.
    #[inline]
    pub(crate) fn array(heap: &Rc<Heap>, proto: &Object, items: impl ExactSizeIterator<Item = Value>) -> Object {
        let count = items.len();
        let Some(shell) = heap.take_shell(true, count) else {
            return Object::array_from(heap, proto, items.collect());
        };
        drop(proto.with_root_shape(|shape| shell.fit(shape, Some(proto.clone()))));
        if count > 0
            && let Some(dense) = shell.kind.borrow_mut().dense_mut()
        {
            dense.data.fill(count, items);
            dense.length = count as u32;
        }
        shell.flags.set(Flags::ARRAY);
        shell.methods.set(&array::ARRAY);
        Object(shell)
    }

    /// Lo mismo, con una lista que ya está hecha.
    pub(crate) fn array_from(heap: &Rc<Heap>, proto: &Object, items: Vec<Value>) -> Object {
        let mut new = NewObject::ordinary(proto.root_shape(), Some(proto.clone()));
        new.kind = Kind::Dense(Dense::from(items));
        new.flags = Flags::ARRAY;
        new.methods = &array::ARRAY;
        new.alloc(heap)
    }

    /// Ya no lo va a usar nadie. Si se puede, se vacía y se guarda; si no, no se le hace nada y morirá al soltar la referencia que queda.
    #[inline(never)]
    pub(super) fn recycle(&self) {
        let inner = &*self.0;
        let heap = &inner.header.heap;
        // La referencia débil que siempre hay es la del registro.
        if Rc::weak_count(&self.0) != 1 || inner.annex.get().is_some() || !heap.shells.borrow().is_open {
            return;
        }
        let mut props = inner.props.borrow_mut();
        // Muy anidado, lo de dentro hay que soltarlo por turnos: de eso se encarga `ObjectInner::drop`.
        if props.shape.is_dictionary() || !heap.enter_drop() {
            return;
        }
        let is_array = inner.flags.replace(Flags::NONE).has(Flags::ARRAY);
        // Cada una conserva una sola lista. La otra sería sitio de más en el próximo objeto.
        let (max_slots, max_elements) = if is_array { (0, MAX_ROOM) } else { (MAX_ROOM, 0) };
        // Soltar lo que tiene puede llevar a cualquier otro objeto, pero a este no: no queda quien lo conozca.
        let slots = props.slots.empty(max_slots, |slot| slot.value().is_none_or(Value::is_heap));
        props.proto = None;
        drop(props);
        inner.methods.set(&ORDINARY);
        let elements = match &mut *inner.kind.borrow_mut() {
            Kind::Dense(dense) => dense.empty(max_elements),
            other => {
                *other = Kind::default();
                0
            }
        };
        inner.home.set(0);
        heap.leave_drop();
        heap.keep_shell(is_array, slots.max(elements), self.0.clone());
    }
}

impl ObjectInner {
    /// Pone lo que tienen todos los objetos en una cáscara recién sacada.
    #[inline]
    pub(super) fn fit(&self, shape: &Rc<Shape>, proto: Option<Object>) -> RefMut<'_, Props> {
        let mut props = self.props.borrow_mut();
        if !Rc::ptr_eq(&props.shape, shape) {
            props.shape = shape.for_object();
        }
        self.shape_id.set(props.shape.id);
        props.proto = proto;
        props
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::NativeData;
    use crate::{Context, Trace, Tracer};

    fn kept(ctx: &Context) -> usize {
        let shells = ctx.heap().shells.borrow();
        let count = |stacks: &Stacks| stacks.by_room.iter().map(Vec::len).sum::<usize>();
        assert_eq!(count(&shells.plain) + count(&shells.arrays), shells.count);
        for stacks in [&shells.plain, &shells.arrays] {
            for (room, stack) in stacks.by_room.iter().enumerate() {
                assert_eq!(stacks.filled & 1 << room != 0, !stack.is_empty());
            }
        }
        shells.count
    }

    fn fresh() -> Context {
        let mut ctx = Context::new();
        ctx.collect_garbage();
        assert_eq!(kept(&ctx), 0);
        ctx
    }

    #[test]
    fn lo_que_se_suelta_se_vuelve_a_usar_como_nuevo() {
        let mut ctx = fresh();
        let live = ctx.live_objects();
        let proto = ctx.new_object();
        let object = ctx.new_object_with_proto(Some(&proto));
        for name in ["uno", "dos", "tres"] {
            object.set(&mut ctx, name, 1).unwrap();
        }
        object.set_flag(Flags::NOT_EXTENSIBLE);
        object.set_home(&ctx.realm());
        let address = object.address();
        drop(object);
        assert_eq!((kept(&ctx), ctx.live_objects()), (1, live + 1));
        let again = ctx.new_object();
        assert_eq!((again.address(), kept(&ctx), ctx.live_objects()), (address, 0, live + 2));
        assert!(again.home().is_none() && !again.has_flag(Flags::NOT_EXTENSIBLE));
        assert!(again.stored_keys().is_empty() && again.props().borrow().slots.is_empty());
        assert!(again.raw_proto() == Some(ctx.current_realm().intrinsics().object_prototype.clone()));
        drop((again, proto));
        assert_eq!(ctx.live_objects(), live);
        // Guardada no cuenta como memoria usada.
        let used = ctx.memory_used();
        let object = ctx.new_object();
        assert!(ctx.memory_used() > used);
        drop(object);
        assert_eq!((kept(&ctx), ctx.memory_used()), (1, used));
        ctx.collect_garbage();
        assert_eq!((kept(&ctx), ctx.live_objects()), (0, live));
    }

    #[test]
    fn quien_tiene_una_referencia_debil_no_encuentra_a_otro() {
        let mut ctx = fresh();
        let object = ctx.new_object();
        let weak = object.downgrade();
        drop(object);
        assert_eq!(kept(&ctx), 0);
        let others: Vec<_> = (0..10).map(|_| ctx.new_object()).collect();
        assert!(weak.upgrade().is_none());
        drop((weak, others));
        assert_eq!(kept(&ctx), 10);
    }

    #[test]
    fn cada_uno_recibe_una_lista_de_su_medida() {
        let mut ctx = fresh();
        let make = |ctx: &mut Context, count: usize| {
            let object = ctx.new_object();
            for index in 0..count {
                object.set(ctx, format!("p{index}").as_str(), index as i32).unwrap();
            }
            object
        };
        let big = make(&mut ctx, 100);
        let medium = make(&mut ctx, 7);
        let room = medium.props().borrow().slots.capacity();
        assert!((7..=MAX_ROOM).contains(&room));
        drop((big, medium));
        // La lista del grande no se ha guardado, y la del mediano es demasiado para uno vacío.
        let small = [ctx.new_object(), ctx.new_object()];
        assert!(small.iter().all(|object| object.props().borrow().slots.capacity() <= SPARE_ROOM));
        assert_eq!(kept(&ctx), 1);
        // Un array no se queda con las propiedades de un objeto, ni al revés.
        drop(ctx.new_array(vec![Value::Int(1); 3]));
        assert_eq!(kept(&ctx), 2);
        let array = ctx.new_array_of([Value::Int(7), Value::from("x")].into_iter());
        assert!(array.is_array() && array.props().borrow().slots.capacity() == 0 && kept(&ctx) == 1);
        assert!(matches!(array.kind().dense().map(Dense::as_slice), Some([Value::Int(7), Value::String(_)])));
    }

    #[test]
    fn no_se_guardan_mas_de_la_cuenta() {
        let mut ctx = fresh();
        let many: Vec<_> = (0..MAX_SHELLS + 50).map(|_| ctx.new_object()).collect();
        drop(many);
        assert_eq!(kept(&ctx), MAX_SHELLS);
        // Los de otra clase echan a los que sobran.
        let arrays: Vec<_> = (0..100).map(|_| ctx.new_array(Vec::new())).collect();
        drop(arrays);
        assert_eq!((kept(&ctx), ctx.heap().shells.borrow().arrays.by_room[0].len()), (MAX_SHELLS, 100));
        ctx.collect_new_garbage();
        assert_eq!(kept(&ctx), FEW_SHELLS);
    }

    #[test]
    fn una_cascara_pasa_de_una_clase_a_otra() {
        const MAKERS: [&str; 14] = [
            "({})",
            "({ 0: {}, 1: 'b', x: 1 })",
            "({ 5000000: {} })",
            "[{}, 'b']",
            "[]",
            "new Array(7)",
            "Object.defineProperty([1, 2], 5000000, { value: {} })",
            "(() => 1)",
            "(() => 1).bind(null, 2)",
            "new Map([[1, {}]])",
            "new Uint16Array(3)",
            "(function () { return arguments; })({}, 'b')",
            "(function (p, q) { return arguments; })({}, 'b')",
            "class { x = 1; static 0 = {}; }",
        ];
        let describe = |ctx: &mut Context, object: &Object| {
            let text = ctx.inspect(&Value::Object(object.clone())).unwrap();
            let (flags, length) = (object.0.flags.get(), object.array_length());
            let mut keys = Vec::new();
            object.add_index_keys(&mut keys, false);
            format!("{text} {} {flags:?} {length} {keys:?} {}", object.class_name(), object.is_plain())
        };
        let make =
            |ctx: &mut Context, source: &str| ctx.eval(&format!("({source})")).unwrap().as_object().cloned().unwrap();
        let expected = MAKERS.map(|source| {
            let mut ctx = fresh();
            ctx.heap().close_shells();
            let object = make(&mut ctx, source);
            describe(&mut ctx, &object)
        });
        let mut reused = 0;
        for first in MAKERS {
            for (second, expected) in MAKERS.iter().zip(&expected) {
                let mut ctx = fresh();
                let old: Vec<_> = (0..40).map(|_| make(&mut ctx, first)).collect();
                let places: Vec<_> = old.iter().map(Object::address).collect();
                drop(old);
                let new: Vec<_> = (0..40).map(|_| make(&mut ctx, second)).collect();
                reused += new.iter().filter(|object| places.contains(&object.address())).count();
                ctx.collect_new_garbage();
                for object in &new {
                    assert_eq!(&describe(&mut ctx, object), expected, "{first} y después {second}");
                }
            }
        }
        assert!(reused > 1000, "{reused}");
    }

    /// Al soltarse crea y suelta otros objetos.
    struct Busy(std::cell::RefCell<Context>);

    impl Trace for Busy {
        fn trace(&self, _: &mut Tracer<'_>) {}
    }

    impl NativeData for Busy {
        fn class_name(&self) -> &'static str {
            "Busy"
        }
    }

    impl Drop for Busy {
        fn drop(&mut self) {
            let ctx = self.0.get_mut();
            let value = ctx.eval("[{}, [], { a: [{}] }].length").unwrap();
            assert_eq!(value.as_number(), Some(3.0));
        }
    }

    #[test]
    fn soltar_puede_llevar_a_cualquier_parte() {
        let mut ctx = fresh();
        let holder = ctx.new_object();
        for name in ["a", "b"] {
            let busy = ctx.new_instance(Busy(std::cell::RefCell::new(Context::new())));
            holder.set(&mut ctx, name, busy).unwrap();
        }
        let live = ctx.live_objects();
        drop(holder);
        assert_eq!(ctx.live_objects(), live - 3);
        // Con el contexto cerrado ya no se guarda nada: si no, el montículo se sujetaría a sí mismo.
        let (object, heap) = (ctx.new_object(), Rc::downgrade(ctx.heap()));
        drop(ctx);
        assert_eq!(heap.upgrade().map(|heap| heap.shells.borrow().count), Some(0));
        drop(object);
        assert!(heap.upgrade().is_none());
    }
}
