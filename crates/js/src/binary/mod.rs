//! Datos binarios: los búferes y las vistas que se abren sobre ellos.
//!
//! Un `ArrayBuffer` es un objeto con un [`BufferData`]. Un array con tipo o un `DataView` lleva una [`View`]: en qué búfer mira, desde dónde y
//! cuántos elementos. La vista guarda, además del objeto del búfer, una referencia directa a sus octetos, para que leer un elemento no
//! tenga que pasar por él.
//!
//! El búfer puede encoger, o quedarse sin octetos, en cualquier momento en que se ejecute JavaScript. Por eso una vista no guarda si está
//! dentro de sus límites: se mira cada vez.

mod element;

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::rc::Rc;

pub(crate) use element::Element;
pub use element::ElementType;

use crate::memory::{self, List, Reservation};
use crate::object::{Kind, NativeData, Object, new_typed_array};
use crate::{Context, JsResult, Trace, Tracer, Value};

/// El contenido de un `ArrayBuffer` o de un `SharedArrayBuffer`.
pub(crate) struct BufferData {
    pub(crate) bytes: RefCell<List<u8>>,
    /// Hasta dónde puede crecer, si puede cambiar de tamaño.
    max_length: Option<usize>,
    is_shared: bool,
    is_detached: Cell<bool>,
    waiters: RefCell<Vec<Waiter>>,
}

/// Alguien que espera con `Atomics.waitAsync`.
pub(crate) struct Waiter {
    /// El octeto que vigila.
    pub(crate) at: usize,
    pub(crate) promise: Object,
}

impl Trace for BufferData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Ok(waiters) = self.waiters.try_borrow() {
            waiters.iter().for_each(|waiter| waiter.promise.trace(tracer));
        }
    }
}

impl NativeData for BufferData {
    fn class_name(&self) -> &'static str {
        if self.is_shared { "SharedArrayBuffer" } else { "ArrayBuffer" }
    }
}

impl BufferData {
    pub(crate) fn new(bytes: Vec<u8>, max_length: Option<usize>, is_shared: bool) -> BufferData {
        BufferData {
            bytes: RefCell::new(bytes.into()),
            max_length,
            is_shared,
            is_detached: Cell::new(false),
            waiters: RefCell::default(),
        }
    }

    #[inline]
    pub(crate) fn bytes(&self) -> Ref<'_, [u8]> {
        Ref::map(self.bytes.borrow(), |bytes| &**bytes)
    }

    #[inline]
    pub(crate) fn bytes_mut(&self) -> RefMut<'_, [u8]> {
        RefMut::map(self.bytes.borrow_mut(), |bytes| &mut **bytes)
    }

    pub(crate) fn len(&self) -> usize {
        self.bytes.borrow().len()
    }

    pub(crate) fn max_length(&self) -> Option<usize> {
        self.max_length
    }

    pub(crate) fn is_shared(&self) -> bool {
        self.is_shared
    }

    pub(crate) fn is_detached(&self) -> bool {
        self.is_detached.get()
    }

    /// Se lleva los octetos y lo deja separado: ya no se puede usar.
    pub(crate) fn detach(&self) -> Vec<u8> {
        self.is_detached.set(true);
        self.bytes.borrow_mut().take()
    }

    /// Cambia el tamaño. Lo nuevo vale cero. Falso si no hay memoria.
    pub(crate) fn resize(&self, length: usize) -> bool {
        let mut bytes = self.bytes.borrow_mut();
        if length > bytes.capacity() {
            // Se pide de más, para que crecer poco a poco no obligue a copiarlo todo cada vez.
            let ample = (bytes.capacity() * 2).clamp(length, self.max_length.unwrap_or(length).max(length));
            let missing = |capacity: usize| capacity - bytes.capacity();
            let capacity = if memory::fits(missing(ample)) { ample } else { length };
            if !memory::fits(missing(capacity)) {
                return false;
            }
            bytes.edit(|bytes| bytes.reserve_exact(capacity - bytes.len()));
        }
        bytes.edit(|bytes| bytes.resize(length, 0));
        true
    }

    pub(crate) fn wait(&self, waiter: Waiter) {
        self.waiters.borrow_mut().push(waiter);
    }

    /// Saca a los primeros `count` que esperan en un octeto.
    pub(crate) fn wake(&self, at: usize, count: f64) -> Vec<Object> {
        let mut left = count;
        let chosen = |waiter: &mut Waiter| {
            let is_chosen = waiter.at == at && left >= 1.0;
            left -= f64::from(u8::from(is_chosen));
            is_chosen
        };
        self.waiters.borrow_mut().extract_if(.., chosen).map(|waiter| waiter.promise).collect()
    }
}

/// Lo más que puede medir un búfer: así lo que dice una vista cabe en 32 bits, con sitio para [`TRACKING`].
pub(crate) const MAX_BYTES: usize = u32::MAX as usize - 1;

/// Longitud de una vista que llega hasta el final de su búfer, esté donde esté. Es más que [`MAX_BYTES`]: al código máquina le parece una vista que se sale.
const TRACKING: u32 = u32::MAX;

/// Lo que ven un array con tipo o un `DataView`.
#[derive(Clone)]
pub(crate) struct View {
    buffer: Object,
    pub(crate) data: Rc<BufferData>,
    /// Octeto en el que empieza.
    pub(crate) offset: u32,
    /// Elementos que tiene, o [`TRACKING`].
    pub(crate) length: u32,
    pub(crate) element: ElementType,
}

impl Trace for View {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.buffer.trace(tracer);
    }
}

impl View {
    /// Vista de un búfer. Sin longitud, llega siempre hasta su final. `None` si el objeto no es un búfer.
    pub(crate) fn new(buffer: &Object, element: ElementType, offset: usize, length: Option<usize>) -> Option<View> {
        let data = buffer.data::<BufferData>()?;
        // Los dos son menores que el búfer.
        let (offset, length) = (narrow(offset), length.map_or(TRACKING, narrow));
        Some(View { buffer: buffer.clone(), data, offset, length, element })
    }

    pub(crate) fn element(&self) -> ElementType {
        self.element
    }

    pub(crate) fn buffer(&self) -> &Object {
        &self.buffer
    }

    pub(crate) fn data(&self) -> &BufferData {
        &self.data
    }

    pub(crate) fn offset(&self) -> usize {
        self.offset as usize
    }

    /// Verdadero si su longitud es la que tenga el búfer.
    pub(crate) fn is_tracking(&self) -> bool {
        self.length == TRACKING
    }

    /// Verdadero si las dos miran en el mismo búfer.
    pub(crate) fn shares_buffer(&self, other: &View) -> bool {
        Rc::ptr_eq(&self.data, &other.data)
    }

    /// Elementos que tiene si el búfer mide `total` octetos. `None` si se sale de él.
    #[inline(always)]
    fn len_within(&self, total: usize) -> Option<usize> {
        let (size, length) = (self.element.size(), self.length as usize);
        if self.is_tracking() {
            return total.checked_sub(self.offset()).map(|bytes| bytes / size);
        }
        (self.offset() + length * size <= total).then_some(length)
    }

    /// Elementos que tiene ahora. `None` si el búfer está separado o ha encogido tanto que la vista se sale.
    pub(crate) fn len(&self) -> Option<usize> {
        if self.data.is_detached() { None } else { self.len_within(self.data.len()) }
    }

    /// Un elemento.
    #[inline]
    pub(crate) fn load(&self, index: usize) -> Option<Element> {
        let bytes = self.data.bytes.borrow();
        if index >= self.len_within(bytes.len())? {
            return None;
        }
        self.element.load(&bytes, self.offset() + index * self.element.size())
    }

    /// Un elemento como valor, o `undefined` si ya no existe.
    pub(crate) fn get(&self, index: usize) -> Value {
        self.load(index).map_or(Value::Undefined, Value::from)
    }

    /// Escribe un elemento, si existe.
    #[inline]
    pub(crate) fn store(&self, index: usize, bits: u64) -> bool {
        let mut bytes = self.data.bytes.borrow_mut();
        if self.len_within(bytes.len()).is_none_or(|length| index >= length) {
            return false;
        }
        self.element.store_bits(&mut bytes, self.offset() + index * self.element.size(), bits)
    }

    /// Los octetos de los elementos que hay entre dos, sin pasarse de los que quedan.
    pub(crate) fn part(&self, start: usize, end: usize) -> Ref<'_, [u8]> {
        Ref::map(self.data.bytes(), |bytes| {
            let length = self.len_within(bytes.len()).unwrap_or(0);
            let (end, size) = (end.min(length), self.element.size());
            bytes.get(self.offset() + start.min(end) * size..self.offset() + end * size).unwrap_or_default()
        })
    }

    /// Igual, para cambiarlos.
    pub(crate) fn part_mut(&self, start: usize, end: usize) -> RefMut<'_, [u8]> {
        RefMut::map(self.data.bytes_mut(), |bytes| {
            let length = self.len_within(bytes.len()).unwrap_or(0);
            let (end, size) = (end.min(length), self.element.size());
            bytes.get_mut(self.offset() + start.min(end) * size..self.offset() + end * size).unwrap_or_default()
        })
    }
}

/// Una medida de un búfer, en 32 bits. Uno del anfitrión que pasara de [`MAX_BYTES`] se vería solo hasta ahí.
fn narrow(size: usize) -> u32 {
    size.min(MAX_BYTES) as u32
}

/// Un `DataView`: una vista de octetos sueltos.
pub(crate) struct DataViewData(pub(crate) View);

impl Trace for DataViewData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl NativeData for DataViewData {
    fn class_name(&self) -> &'static str {
        "DataView"
    }
}

/// Los octetos de un `ArrayBuffer`, un array con tipo o un `DataView`: lo que Web IDL llama `BufferSource`. Lo da
/// [`Object::byte_view`].
///
/// Guardarla mantiene vivo el búfer. Los octetos se toman prestados con [`bytes`](ByteView::bytes) y [`bytes_mut`](ByteView::bytes_mut), y
/// cada vez se ven como estén en ese momento: si el programa ha encogido el búfer o lo ha transferido, puede haber menos o ninguno.
///
/// **Mientras estén prestados no se puede ejecutar JavaScript**: si el programa tocara ese búfer, el préstamo haría entrar en pánico al
/// motor.
///
/// ```
/// use faro_js::Context;
///
/// let mut ctx = Context::new();
/// let pixels = ctx.eval("globalThis.pixels = new Uint8ClampedArray(8).fill(7, 4); pixels").unwrap();
/// let view = pixels.as_object().and_then(|object| object.byte_view()).unwrap();
/// assert_eq!(*view.bytes(), [0, 0, 0, 0, 7, 7, 7, 7]);
///
/// view.bytes_mut()[..4].copy_from_slice(&[255, 128, 0, 255]);
/// assert_eq!(ctx.eval("pixels.join()").unwrap().to_std_string(&mut ctx).unwrap(), "255,128,0,255,7,7,7,7");
/// ```
#[derive(Clone)]
pub struct ByteView(View);

impl ByteView {
    /// Octetos que hay ahora.
    pub fn len(&self) -> usize {
        self.bytes().len()
    }

    /// Verdadero si no hay ninguno.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Los octetos, para leerlos.
    pub fn bytes(&self) -> Ref<'_, [u8]> {
        self.0.part(0, usize::MAX)
    }

    /// Los octetos, para cambiarlos.
    pub fn bytes_mut(&self) -> RefMut<'_, [u8]> {
        self.0.part_mut(0, usize::MAX)
    }

    /// El `ArrayBuffer` en el que están.
    pub fn buffer(&self) -> &Object {
        self.0.buffer()
    }

    /// En qué octeto del búfer empieza.
    pub fn byte_offset(&self) -> usize {
        self.0.offset()
    }

    /// Verdadero si están en un `SharedArrayBuffer`, que muchas funciones de la web no admiten.
    pub fn is_shared(&self) -> bool {
        self.0.data().is_shared()
    }

    /// Verdadero si el búfer ya no tiene octetos porque se ha transferido.
    pub fn is_detached(&self) -> bool {
        self.0.data().is_detached()
    }
}

impl Object {
    /// Los octetos que hay detrás de un `ArrayBuffer`, un array con tipo o un `DataView`. `None` si es otra cosa.
    pub fn byte_view(&self) -> Option<ByteView> {
        if let Some(view) = self.owned_view() {
            return Some(ByteView(view));
        }
        if let Some(view) = self.data::<DataViewData>() {
            return Some(ByteView(view.0.clone()));
        }
        View::new(self, ElementType::Uint8, 0, None).map(ByteView)
    }

    /// El tipo de los elementos, si es un array con tipo.
    pub fn element_type(&self) -> Option<ElementType> {
        self.view().map(|view| view.element)
    }

    /// Verdadero si es un `ArrayBuffer`. Un `SharedArrayBuffer` no lo es.
    pub fn is_array_buffer(&self) -> bool {
        self.data::<BufferData>().is_some_and(|data| !data.is_shared)
    }

    /// Separa un `ArrayBuffer` y da sus octetos sin copiarlos: es lo que hacen `structuredClone` y `postMessage` con lo que se
    /// transfiere. `None` si no lo es o si ya estaba separado.
    pub fn detach_array_buffer(&self) -> Option<Vec<u8>> {
        let data = self.data::<BufferData>()?;
        (!data.is_shared && !data.is_detached()).then(|| data.detach())
    }

    /// La vista de un array con tipo.
    #[inline(always)]
    pub(crate) fn view(&self) -> Option<Ref<'_, View>> {
        Ref::filter_map(self.kind(), |kind| if let Kind::Typed(view) = kind { Some(view) } else { None }).ok()
    }

    /// Igual, sin nada prestado: para quien va a ejecutar JavaScript.
    pub(crate) fn owned_view(&self) -> Option<View> {
        self.view().map(|view| view.clone())
    }
}

impl Context {
    /// Un `ArrayBuffer` que se queda con estos octetos, sin copiarlos.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// let body = ctx.new_array_buffer(b"hola".to_vec());
    /// ctx.global().set(&mut ctx, "body", body).unwrap();
    /// assert_eq!(ctx.eval("new DataView(body).getUint16(0)").unwrap().as_number(), Some(f64::from(0x686f)));
    /// ```
    pub fn new_array_buffer(&mut self, bytes: Vec<u8>) -> Object {
        let proto = self.realm().intrinsics().array_buffer_prototype.clone();
        self.new_object_with(&proto, BufferData::new(bytes, None, false))
    }

    /// Un `Uint8Array` que se queda con estos octetos, sin copiarlos.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// let bytes = ctx.new_uint8_array("ñu".into());
    /// assert_eq!(ctx.inspect(&bytes.into()).unwrap(), "Uint8Array(3) [ 195, 177, 117 ]");
    /// ```
    pub fn new_uint8_array(&mut self, bytes: Vec<u8>) -> Object {
        self.new_typed_array(ElementType::Uint8, bytes)
    }

    /// Un `Uint8ClampedArray` que se queda con estos octetos, sin copiarlos. Es el de `ImageData`.
    pub fn new_uint8_clamped_array(&mut self, bytes: Vec<u8>) -> Object {
        self.new_typed_array(ElementType::Uint8Clamped, bytes)
    }

    /// Un array con tipo sobre un búfer nuevo con estos octetos, que no se copian. Cada elemento empieza por el menos significativo. Si
    /// sobran octetos al final, están en el búfer pero no en el array.
    pub fn new_typed_array(&mut self, element: ElementType, bytes: Vec<u8>) -> Object {
        let length = narrow(bytes.len() / element.size());
        let buffer = self.new_array_buffer(bytes);
        let data = buffer.data::<BufferData>().expect("se acaba de crear con él");
        let proto = element.prototype()(self.realm().intrinsics()).clone();
        new_typed_array(self.heap(), &proto, View { buffer, data, offset: 0, length, element })
    }

    /// Octetos a cero para un búfer.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no caben en la memoria que puede usar el programa.
    pub(crate) fn zeroed(&mut self, length: u64) -> JsResult<Vec<u8>> {
        // La lista que se los quede los volverá a apuntar.
        let reserved = self.reserve_buffer(length, 0)?;
        drop(reserved);
        Ok(vec![0; length as usize])
    }

    /// Aparta memoria para un búfer de `length` octetos, de los que ya hay `existing`.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no cabe o si ninguno puede medir tanto.
    pub(crate) fn reserve_buffer(&mut self, length: u64, existing: usize) -> JsResult<Reservation> {
        // Con `u64::MAX` no cabe nunca.
        let length = if length > MAX_BYTES as u64 { u64::MAX } else { length };
        self.reserve_bytes(length.saturating_sub(existing as u64))
    }

    /// Aparta memoria para algo que ocupa lo que diga el programa.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no cabe.
    pub(crate) fn reserve_bytes(&mut self, length: u64) -> JsResult<Reservation> {
        let reserved = usize::try_from(length).ok().and_then(|length| self.reserve_memory(length));
        reserved.ok_or_else(|| self.range_error("Array buffer allocation failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ningun_bufer_mide_mas_de_lo_que_puede_decir_una_vista() {
        let mut ctx = Context::new();
        // Sin esto no cabría nada tan grande. Ninguno de los que se crean llega a tener esos octetos.
        ctx.set_memory_limit(1 << 40);
        let mut run = |source: &str| match ctx.eval(source) {
            Ok(value) => value.to_std_string(&mut ctx).unwrap(),
            Err(error) => ctx.describe(&error),
        };
        for source in [
            "new ArrayBuffer(2 ** 32 - 1)",
            "new ArrayBuffer(2 ** 33)",
            "new SharedArrayBuffer(2 ** 32)",
            "new ArrayBuffer(8, { maxByteLength: 2 ** 32 - 1 })",
            "new Uint8Array(2 ** 32 - 1)",
            "new Float64Array(2 ** 29)",
            "new ArrayBuffer(8).transfer(2 ** 32 - 1)",
        ] {
            assert_eq!(run(source), "RangeError: Array buffer allocation failed", "{source}");
        }
        let largest = "var b = new ArrayBuffer(10, { maxByteLength: 2 ** 32 - 2 }); var u = new Uint16Array(b, 4);";
        assert_eq!(run(&format!("{largest} [b.maxByteLength, u.length, u.byteOffset]")), "4294967294,3,4");
        assert_eq!(run("b.resize(70000); u[34997] = 9; [u.length, u[34997], u[34998]]"), "34998,9,");
        assert_eq!(run("b.resize(3); [u.length, u.byteOffset, u[0]]"), "0,0,");
        assert_eq!(run("b.resize(4); [u.length, u.byteOffset]"), "0,4");
    }

    #[test]
    fn una_vista_de_mas_se_ve_como_una_que_se_sale() {
        assert!(TRACKING as usize > MAX_BYTES && narrow(usize::MAX) as usize == MAX_BYTES);
        let mut ctx = Context::new();
        let buffer = ctx.new_array_buffer(vec![1; 64]);
        for (offset, length, seen) in [
            (0, None, Some(16)),
            (64, None, Some(0)),
            (60, Some(1), Some(1)),
            (60, Some(2), None),
            (4, Some(MAX_BYTES), None),
        ] {
            let view = View::new(&buffer, ElementType::Int32, offset, length).unwrap();
            assert_eq!((view.len(), view.offset(), view.is_tracking()), (seen, offset, length.is_none()));
            assert_eq!(view.load(0).is_some(), seen.is_some_and(|seen| seen > 0));
            assert_eq!(view.part(0, usize::MAX).len(), seen.unwrap_or(0) * 4);
        }
    }
}
