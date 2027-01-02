//! Dónde está cada cosa en la memoria.
//!
//! El código máquina lee los objetos sin pasar por Rust, así que necesita saber en qué octeto está cada campo. Lo que Rust deja fijar está fijado en cada tipo; lo
//! que decide el compilador, como el orden de los campos de un `Vec`, se averigua mirando uno de verdad. Si algo no es como se espera, no se genera código: el
//! intérprete vale para todo.

use std::cell::RefCell;
use std::mem::offset_of;
use std::rc::Rc;
use std::sync::OnceLock;

use crate::binary::{BufferData, View};
use crate::env::{Env, EnvInner};
use crate::function::Closure;
use crate::memory::List;
use crate::object::{Accessor, Dense, Kind, ObjectInner, Props, Slot, Sparse};
use crate::realm::Lexicals;
use crate::vm::Frame;
use crate::{Context, JsString, Object, Value};

/// Las clases de [`Value`], por el número que las distingue.
pub(super) mod tag {
    pub const UNDEFINED: u32 = 0;
    pub const NULL: u32 = 1;
    pub const BOOL: u32 = 2;
    pub const INT: u32 = 3;
    pub const NUMBER: u32 = 4;
    pub const STRING: u32 = 5;
    /// Las que están entre esta y [`STRING`] son un puntero a algo que lleva la cuenta de sus dueños.
    pub const OBJECT: u32 = 8;
    pub const EMPTY: u32 = 9;
}

/// Dónde está el contenido de cada clase de valor.
pub(super) const BOOL_AT: u32 = 1;
pub(super) const INT_AT: u32 = 4;
pub(super) const WIDE_AT: u32 = 8;

/// Distancias en octetos. Las de lo que está en un `Rc` se cuentan desde el puntero que hay en el valor, que lleva a la cuenta de dueños.
#[derive(Debug, Clone, Copy)]
pub(super) struct Layout {
    pub shape: u32,
    pub flags: u32,
    pub slots: u32,
    pub slots_len: u32,
    /// Las dos funciones de una propiedad que las tiene, desde el puntero que hay en su puesto, que está donde el contenido de un valor.
    pub getter: u32,
    pub setter: u32,
    /// Lo de un objeto corriente o un array.
    pub dense: u32,
    pub dense_len: u32,
    pub dense_start: u32,
    /// También si los elementos están en un árbol.
    pub length: u32,
    pub kind_tag: u32,
    pub view_data: u32,
    pub view_offset: u32,
    pub view_length: u32,
    pub view_element: u32,
    /// Desde el puntero que hay en `view_data`.
    pub bytes: u32,
    pub bytes_len: u32,
    /// Lo de una función escrita en JavaScript.
    pub closure_template: u32,
    pub closure_env: u32,
    pub closure_realm: u32,
    /// Dentro de un `Vec`: el puntero, la longitud y la capacidad.
    pub vec: [u32; 3],
    pub env_parent: u32,
    pub env_slots: u32,
    pub env_slots_len: u32,
    pub text_len: u32,
    /// Desde el principio del `RefCell` de las variables globales.
    pub lexicals: u32,
    /// El valor, dentro de cada una.
    pub lexical_value: u32,
}

/// Números de [`Kind::Dense`], de [`Kind::Typed`] y de [`Kind::Closure`].
pub(super) const DENSE: u32 = 0;
pub(super) const TYPED: u32 = 3;
pub(super) const CLOSURE: u32 = 1;
/// Lo que ocupa una variable global.
pub(super) const LEXICAL_SIZE: usize = size_of::<(Value, bool)>();

/// Las dos cuentas que hay delante de lo que guarda un `Rc`.
const COUNTS: usize = 16;

/// El primer octeto y la segunda mitad de un valor.
fn words(value: &Value) -> (u8, u64) {
    let at = std::ptr::from_ref(value).cast::<u8>();
    // SAFETY: un `Value` tiene 16 octetos y está alineado a 8. Solo se mira la segunda mitad de las clases que la usan.
    unsafe { (at.read(), at.add(8).cast::<u64>().read()) }
}

fn offset_in<T, U>(whole: &T, part: *const U) -> usize {
    part.addr() - std::ptr::from_ref(whole).addr()
}

/// En qué puesto de un `Vec` están el puntero y la longitud.
fn vec_words() -> Option<(usize, usize, usize)> {
    let mut sample: Vec<u64> = Vec::with_capacity(11);
    sample.extend([1, 2, 3]);
    // SAFETY: un `Vec` son tres palabras: se comprueba que cada una sea lo que se espera.
    let raw: [usize; 3] = unsafe { std::ptr::from_ref(&sample).cast::<[usize; 3]>().read() };
    let pointer = raw.iter().position(|word| *word == sample.as_ptr().addr())?;
    let length = raw.iter().position(|word| *word == sample.len())?;
    let capacity = raw.iter().position(|word| *word == sample.capacity())?;
    Some((pointer * 8, length * 8, capacity * 8))
}

fn values_are_as_expected(ctx: &Context) -> bool {
    use tag::*;
    let text = Value::from("una cadena cualquiera, para mirar su puntero");
    let object = Value::Object(ctx.current_realm().global().clone());
    let small = Value::Int(0x1234_5678);
    // SAFETY: la mitad de un `Int` que está en el octeto 4 es el número, si la representación es la fijada.
    let int = unsafe { std::ptr::from_ref(&small).cast::<i32>().add(1).read() };
    let flag = Value::Bool(true);
    // SAFETY: igual, con el octeto 1.
    let boolean = unsafe { std::ptr::from_ref(&flag).cast::<u8>().add(1).read() };
    let counted = |value: &Value| {
        let count = std::ptr::with_exposed_provenance::<usize>(words(value).1 as usize);
        // SAFETY: es el puntero de un `Rc` vivo, y lo primero que hay en él es la cuenta. Si no lo fuera, seguiría siendo memoria del `Rc`.
        let before = unsafe { count.read() };
        let copy = value.clone();
        // SAFETY: igual.
        let after = unsafe { count.read() };
        drop(copy);
        after == before + 1
    };
    let is_tag = |value: Value, tag: u32| u32::from(words(&value).0) == tag;
    // Un puesto con funciones de acceso tiene que distinguirse por el primer octeto.
    let pair: Box<Accessor> = Box::default();
    let pair_at = std::ptr::from_ref(&*pair).addr() as u64;
    let accessor = Slot::Accessor(pair);
    // SAFETY: el primer octeto de un `Slot` es siempre la clase.
    let accessor_tag = unsafe { std::ptr::from_ref(&accessor).cast::<u8>().read() };
    // SAFETY: igual; son dos palabras, y la segunda está escrita.
    let accessor_at = unsafe { std::ptr::from_ref(&accessor).cast::<u64>().add(1).read() };
    is_tag(Value::Undefined, UNDEFINED)
        && is_tag(Value::Null, NULL)
        && is_tag(Value::Bool(false), BOOL)
        && is_tag(Value::Int(0), INT)
        && is_tag(Value::Number(0.5), NUMBER)
        && is_tag(Value::Empty, EMPTY)
        && u32::from(words(&text).0) == STRING
        && u32::from(words(&object).0) == OBJECT
        && words(&Value::Number(1.5)).1 == 1.5_f64.to_bits()
        && int == 0x1234_5678
        && boolean == 1
        && counted(&text)
        && counted(&object)
        && u32::from(accessor_tag) > EMPTY
        && accessor_at == pair_at
}

fn measure(ctx: &mut Context) -> Option<Layout> {
    if !values_are_as_expected(ctx) {
        return None;
    }
    let (pointer, length, capacity) = vec_words()?;
    let global = &ctx.current_realm().global().clone();
    let inner = object_inner(global);
    let props = offset_in(inner, inner.props.as_ptr());
    let kind = offset_in(inner, inner.kind.as_ptr());
    let object = |offset: usize| (COUNTS + offset) as u32;
    let in_props = |offset: usize| object(props + offset);
    let data = kind + 8;
    let env = Env::sample(ctx.heap());
    let env_slots = offset_in(env.inner(), env.inner().slots.as_ptr());
    let realm = ctx.realm();
    let lexicals = realm.lexicals();
    let buffer = BufferData::new(vec![1, 2, 3], None, false);
    let bytes = offset_in(&buffer, buffer.bytes.as_ptr());
    let fits = size_of::<List<Slot>>() == 24 && size_of::<RefCell<Props>>() > size_of::<Props>();
    let layout = Layout {
        shape: object(offset_of!(ObjectInner, shape_id)),
        flags: object(offset_of!(ObjectInner, flags)),
        slots: in_props(offset_of!(Props, slots) + pointer),
        slots_len: in_props(offset_of!(Props, slots) + length),
        getter: offset_of!(Accessor, get) as u32,
        setter: offset_of!(Accessor, set) as u32,
        dense: object(data + offset_of!(Dense, data) + pointer),
        dense_len: object(data + offset_of!(Dense, data) + length),
        dense_start: object(data + offset_of!(Dense, start)),
        length: object(data + offset_of!(Dense, length)),
        kind_tag: object(kind),
        view_data: object(data + offset_of!(View, data)),
        view_offset: object(data + offset_of!(View, offset)),
        view_length: object(data + offset_of!(View, length)),
        view_element: object(data + offset_of!(View, element)),
        bytes: object(bytes + pointer),
        bytes_len: object(bytes + length),
        closure_template: object(data + offset_of!(Closure, template)),
        closure_env: object(data + offset_of!(Closure, env)),
        closure_realm: object(data + offset_of!(Closure, realm)),
        vec: [pointer as u32, length as u32, capacity as u32],
        env_parent: object(offset_of!(EnvInner, parent)),
        env_slots: object(env_slots + pointer),
        env_slots_len: object(env_slots + length),
        text_len: object(JsString::LENGTH_AT),
        lexicals: (offset_in(lexicals, lexicals.as_ptr()) + offset_of!(Lexicals, values) + pointer) as u32,
        lexical_value: offset_of!((Value, bool), 0) as u32,
    };
    let works = tag_of(&Kind::default()) == DENSE
        && offset_of!(Dense, length) == offset_of!(Sparse, length)
        && fits
        && empty_frames_are_zero()
        && layout.finds(ctx);
    works.then_some(layout)
}

/// Lo que no hay en un marco se escribe con ceros.
fn empty_frames_are_zero() -> bool {
    let frame = Frame::empty();
    let at = std::ptr::from_ref(&frame).cast::<u8>();
    let offsets = [
        offset_of!(Frame, code),
        offset_of!(Frame, env),
        offset_of!(Frame, function),
        offset_of!(Frame, new_target),
        offset_of!(Frame, owner),
        offset_of!(Frame, caller_realm),
        offset_of!(Frame, args),
    ];
    // SAFETY: cada uno es un puntero que ocupa ocho octetos, y al ser `None` está escrito.
    offsets.into_iter().all(|offset| unsafe { at.add(offset).cast::<u64>().read() } == 0)
}

/// El número que distingue la variante de un tipo de los que lo tienen fijado.
fn tag_of<T>(value: &T) -> u32 {
    // SAFETY: solo se usa con tipos `repr(C, u8)`, que empiezan por ese octeto.
    u32::from(unsafe { std::ptr::from_ref(value).cast::<u8>().read() })
}

/// Lo que hay detrás de un objeto.
fn object_inner(object: &Object) -> &ObjectInner {
    let at = std::ptr::with_exposed_provenance::<ObjectInner>(address(object) + COUNTS);
    // SAFETY: un `Object` es un `Rc` y su contenido va detrás de las dos cuentas; vive al menos tanto como la referencia.
    unsafe { &*at }
}

/// El puntero que hay en un objeto: el de su cuenta de dueños.
pub(super) fn address(object: &Object) -> usize {
    object.address() - COUNTS
}

/// Lo mismo, de un ámbito.
pub(super) fn env_address(env: Option<&Env>) -> usize {
    env.map_or(0, |env| std::ptr::from_ref(env.inner()).expose_provenance() - COUNTS)
}

impl Layout {
    /// La del programa. `None` si algo no está donde se esperaba.
    pub fn get(ctx: &mut Context) -> Option<&'static Layout> {
        static LAYOUT: OnceLock<Option<Layout>> = OnceLock::new();
        LAYOUT.get_or_init(|| measure(ctx)).as_ref()
    }

    /// Comprueba, con objetos de verdad, que por estas distancias se llega a lo que se busca.
    fn finds(&self, ctx: &mut Context) -> bool {
        let read = |base: usize, offset: u32| {
            let at = std::ptr::with_exposed_provenance::<u64>(base + offset as usize);
            // SAFETY: todas las distancias están dentro del contenido del `Rc` que se mira, que sigue vivo.
            unsafe { at.read() }
        };
        let array = ctx.new_array(vec![Value::Int(7), Value::Int(8), Value::Int(9)]);
        let at = address(&array);
        let first = std::ptr::with_exposed_provenance::<Value>(read(at, self.dense) as usize);
        let has_elements = read(at, self.dense_len) == 3
            && read(at, self.dense_start) as u32 == 0
            && read(at, self.length) as u32 == 3
            // SAFETY: es el principio de la lista, que tiene tres elementos.
            && matches!(unsafe { &*first }, Value::Int(7));
        let global = ctx.current_realm().global();
        let at = address(global);
        let props = global.props().borrow();
        let has_slots = read(at, self.slots) as usize == props.slots.as_ptr().addr()
            && read(at, self.slots_len) as usize == props.slots.len()
            && read(at, self.shape) == global.shape_id();
        let env = Env::sample(ctx.heap());
        let has_env = read(env_address(Some(&env)), self.env_slots_len) == 2
            && read(env_address(Some(&env)), self.env_parent) == 0;
        has_elements && has_slots && has_env
    }
}

/// La cadena, el objeto o lo que sea que hay en un valor, como las dos palabras que ocupa.
///
/// # Safety
///
/// Tienen que haber salido de un `Value` que ya no se va a usar.
pub(super) unsafe fn from_words(tag: u64, payload: u64) -> Value {
    let words = [tag, payload];
    // SAFETY: lo promete quien llama: siguen siendo un `Value`, y tiene un solo dueño.
    unsafe { std::mem::transmute::<[u64; 2], Value>(words) }
}

const _: () = assert!(size_of::<JsString>() == 8 && size_of::<Rc<BufferData>>() == 8);
