//! Los arrays: objetos cuya propiedad `length` va siempre por delante del último índice.

use std::rc::Rc;

use super::internal::{ordinary_define_own_property, ordinary_delete};
use super::{Dense, Elements, Flags, InternalMethods, NewObject, Object, Property, PropertyDescriptor};
use crate::gc::Heap;
use crate::key::PropertyKey;
use crate::shape::Attrs;
use crate::{Context, JsResult, Value};

/// Métodos internos de los arrays.
pub(crate) static ARRAY: InternalMethods = InternalMethods {
    get_own_property: |ctx, object, key| {
        if is_length(ctx, key) {
            return Ok(Some(Property::data(object.array_length(), length_attrs(object))));
        }
        Ok(object.own(key))
    },
    define_own_property,
    delete: |ctx, object, key| {
        if is_length(ctx, key) {
            return Ok(false);
        }
        ordinary_delete(ctx, object, key)
    },
    own_keys: |ctx, object| {
        let mut keys = object.stored_keys();
        let after_indices = keys.iter().position(|k| !matches!(k, PropertyKey::Index(_))).unwrap_or(keys.len());
        keys.insert(after_indices, ctx.names().length.clone());
        Ok(keys)
    },
    ..InternalMethods::ORDINARY
};

fn is_length(ctx: &Context, key: &PropertyKey) -> bool {
    *key == ctx.names().length
}

fn length_attrs(object: &Object) -> Attrs {
    Attrs::WRITABLE.when(!object.has_flag(Flags::FIXED_LENGTH))
}

fn define_own_property(
    ctx: &mut Context,
    object: &Object,
    key: &PropertyKey,
    desc: PropertyDescriptor,
) -> JsResult<bool> {
    if is_length(ctx, key) {
        return define_length(ctx, object, desc);
    }
    if let PropertyKey::Index(index) = key
        && *index >= object.array_length()
        && object.has_flag(Flags::FIXED_LENGTH)
    {
        return Ok(false);
    }
    ordinary_define_own_property(ctx, object, key, desc)
}

/// `ArraySetLength`
fn define_length(ctx: &mut Context, object: &Object, mut desc: PropertyDescriptor) -> JsResult<bool> {
    let wanted = match desc.value.take() {
        None => None,
        Some(value) => {
            // La norma convierte dos veces, y un `valueOf` lo puede notar.
            let length = value.to_uint32(ctx)?;
            if f64::from(length) != value.to_number(ctx)? {
                return Err(ctx.range_error("Invalid array length"));
            }
            Some(length)
        }
    };
    let current = Property::data(object.array_length(), length_attrs(object));
    desc.value = wanted.map(Value::from);
    let Some(property) = desc.apply(Some(current), true) else { return Ok(false) };
    let done = wanted.is_none_or(|length| object.set_array_length(length));
    if !property.attrs().is_writable() {
        object.set_flag(Flags::FIXED_LENGTH);
    }
    Ok(done)
}

impl Object {
    /// Longitud guardada. Solo tiene sentido en un array.
    #[inline]
    pub(crate) fn array_length(&self) -> u32 {
        self.props().borrow().length
    }

    /// Cambia la longitud borrando lo que sobra. Si algún elemento no se puede borrar, se queda justo detrás de él y
    /// devuelve falso.
    pub(crate) fn set_array_length(&self, length: u32) -> bool {
        let sealed = self.has_flag(Flags::SEALED);
        let mut props = self.props().borrow_mut();
        let mut reached = length;
        let mut removed = Vec::new();
        let mut removed_slots = Vec::new();
        match &mut props.elements {
            Elements::Dense(dense) if sealed => reached = length.max(dense.len() as u32),
            Elements::Dense(dense) => removed = dense.truncate(length as usize),
            Elements::Sparse(map) => {
                while let Some((&last, (_, attrs))) = map.last_key_value()
                    && last >= length
                {
                    if !attrs.is_configurable() {
                        reached = last + 1;
                        break;
                    }
                    removed_slots.extend(map.pop_last().map(|(_, (slot, _))| slot));
                }
            }
        }
        props.length = reached;
        drop(props);
        drop((removed, removed_slots));
        reached == length
    }

    /// Los elementos, si es un array denso, sin huecos y corriente en todo: el caso que los métodos de `Array.prototype`
    /// pueden tratar sin consultar propiedades una a una.
    pub(crate) fn packed_elements(&self) -> Option<Vec<Value>> {
        if !self.is_array() {
            return None;
        }
        let props = self.props().borrow();
        let dense = props.elements.dense()?;
        (dense.len() == props.length as usize && dense.is_packed()).then(|| dense.as_slice().to_vec())
    }

    /// Lee la lista de elementos si basta con ella para saber qué hay en cada índice: la guarda entera y ningún prototipo
    /// asoma por los huecos.
    pub(crate) fn with_elements<T>(&self, read: impl FnOnce(&[Value]) -> T) -> Option<T> {
        if !self.is_array() {
            return None;
        }
        let props = self.props().borrow();
        let dense = props.elements.dense()?;
        let is_plain = dense.len() == props.length as usize && props.proto.as_ref().is_none_or(Object::has_no_elements);
        is_plain.then(|| read(dense.as_slice()))
    }

    /// Igual, para cambiarla: el array tiene que ser además ampliable y con todo escribible. Después, `length` pasa a ser lo
    /// que mida la lista.
    pub(crate) fn with_dense<T>(&self, edit: impl FnOnce(&mut Dense) -> T) -> Option<T> {
        if !self.is_array() || self.has_any_flag(Flags::NOT_EXTENSIBLE.with(Flags::FIXED_LENGTH)) {
            return None;
        }
        let mut props = self.props().borrow_mut();
        let props = &mut *props;
        let dense = props.elements.dense_mut()?;
        if dense.len() != props.length as usize || !props.proto.as_ref().is_none_or(Object::has_no_elements) {
            return None;
        }
        let result = edit(dense);
        props.length = dense.len() as u32;
        Some(result)
    }

    /// Añade elementos, o huecos, a un array que solo conoce el motor: como los crea en vez de asignarlos, da igual lo que haya
    /// en su prototipo.
    pub(crate) fn extend_new_array(&self, items: Vec<Value>) {
        let mut props = self.props().borrow_mut();
        let props = &mut *props;
        if let Some(dense) = props.elements.dense_mut() {
            dense.extend(items);
            props.length = dense.len() as u32;
        }
    }

    /// Se queda con los elementos de un array de los de [`extend_new_array`](Object::extend_new_array).
    pub(crate) fn take_elements(&self) -> Vec<Value> {
        let mut props = self.props().borrow_mut();
        props.length = 0;
        props.elements.dense_mut().map(Dense::take).unwrap_or_default()
    }

    /// Rellena de huecos la lista de un array hasta que tenga al menos `length` elementos, sin pasar de su longitud. Falso si
    /// no puede ser.
    pub(crate) fn make_dense(&self, length: usize) -> bool {
        if !self.is_array() || self.has_flag(Flags::NOT_EXTENSIBLE) {
            return false;
        }
        let mut props = self.props().borrow_mut();
        let total = props.length as usize;
        match props.elements.dense_mut() {
            Some(dense) if length <= total => {
                dense.pad(length);
                true
            }
            _ => false,
        }
    }

    /// Añade un elemento si `index` es justo el siguiente. Si no, devuelve el valor.
    #[inline]
    pub(crate) fn push_element(&self, index: u64, value: Value) -> Result<(), Value> {
        if !self.is_array() || self.has_any_flag(Flags::NOT_EXTENSIBLE.with(Flags::FIXED_LENGTH)) {
            return Err(value);
        }
        let mut props = self.props().borrow_mut();
        let length = props.length;
        match props.elements.dense_mut() {
            Some(dense) if u64::from(length) == index && dense.len() as u64 == index && length < u32::MAX => {
                dense.push(value);
                props.length += 1;
                Ok(())
            }
            _ => Err(value),
        }
    }

    /// Un elemento de la lista densa, si está ahí y leerlo no puede tener más consecuencias.
    #[inline]
    pub(crate) fn dense_element(&self, index: u32) -> Option<Value> {
        if self.has_any_flag(Flags::EXOTIC_INDICES.with(Flags::OPAQUE)) {
            return None;
        }
        match self.props().borrow().elements.dense()?.get(index as usize)? {
            Value::Empty => None,
            value => Some(value.clone()),
        }
    }

    /// Verdadero si ni el objeto ni sus prototipos tienen propiedades con índice: asignar a una nueva solo puede crearla, y
    /// leer un hueco da `undefined`.
    pub(crate) fn has_no_elements(&self) -> bool {
        if self.has_any_flag(Flags::EXOTIC_INDICES.with(Flags::OPAQUE)) {
            return false;
        }
        let props = self.props().borrow();
        props.elements.dense().is_some_and(|dense| dense.len() == 0)
            && props.proto.as_ref().is_none_or(Object::has_no_elements)
    }
}

impl Object {
    /// El primer índice, desde `from`, en el que puede haber un elemento.
    ///
    /// Con esto, recorrer un array de cuatro mil millones de huecos y un elemento cuesta lo que un elemento.
    pub(crate) fn next_stored(&self, from: u64) -> u64 {
        if !self.has_plain_elements() {
            return from;
        }
        let small = u32::try_from(from).ok().and_then(|from| match &self.props().borrow().elements {
            Elements::Dense(dense) => {
                let items = dense.as_slice().iter().enumerate().skip(from as usize);
                items.filter(|(_, item)| !item.is_empty_marker()).map(|(at, _)| at as u64).next()
            }
            Elements::Sparse(map) => map.range(from..).next().map(|(at, _)| u64::from(*at)),
        });
        small.or_else(|| self.huge_indices().into_iter().filter(|at| *at >= from).min()).unwrap_or(u64::MAX)
    }

    /// El que sigue al último índice, antes de `end`, en el que puede haber un elemento.
    pub(crate) fn end_of_stored(&self, end: u64) -> u64 {
        if !self.has_plain_elements() {
            return end;
        }
        let huge = if end > u64::from(u32::MAX) { self.huge_indices() } else { Vec::new() };
        let last = huge.into_iter().filter(|at| *at < end).max().or_else(|| match &self.props().borrow().elements {
            Elements::Dense(dense) => {
                let items = dense.as_slice().iter().enumerate().take(end as usize);
                items.rev().find(|(_, item)| !item.is_empty_marker()).map(|(at, _)| at as u64)
            }
            Elements::Sparse(map) => {
                let end = u32::try_from(end).unwrap_or(u32::MAX);
                map.range(..end).next_back().map(|(at, _)| u64::from(*at))
            }
        });
        last.map_or(0, |at| at + 1)
    }

    /// Verdadero si todos los elementos que puede tener están en `elements`.
    fn has_plain_elements(&self) -> bool {
        !self.has_any_flag(Flags::EXOTIC_INDICES.with(Flags::OPAQUE))
            && self.raw_proto().is_none_or(|proto| proto.has_no_elements())
    }

    /// Claves que parecen índices pero no caben en 32 bits: se guardan con las que tienen nombre.
    fn huge_indices(&self) -> Vec<u64> {
        let mut found = Vec::new();
        self.props().borrow().shape.for_each(|_, key, _| {
            if let PropertyKey::String(_) = key
                && let text = key.text().to_std_string()
                && let Ok(index) = text.parse::<u64>()
                && index.to_string() == text
            {
                found.push(index);
            }
        });
        found
    }
}

/// El prototipo de los arrays, que también lo es.
pub(crate) fn new_blank_array(heap: &Rc<Heap>) -> Object {
    let mut new = NewObject::with_proto(heap, None);
    new.flags = Flags::ARRAY;
    new.methods = &ARRAY;
    new.alloc(heap)
}

impl Context {
    /// Array nuevo con estos elementos.
    pub fn new_array(&mut self, items: Vec<Value>) -> Object {
        Object::array_from(self.heap(), &self.current_realm().intrinsics().array_prototype, items)
    }

    /// Lo mismo, si aún no están en una lista: si son pocos, puede que no haga falta pedir memoria.
    #[inline]
    pub(crate) fn new_array_of(&mut self, items: impl ExactSizeIterator<Item = Value>) -> Object {
        Object::array(self.heap(), &self.current_realm().intrinsics().array_prototype, items)
    }

    pub(crate) fn new_array_with(&mut self, proto: Object, items: Vec<Value>) -> Object {
        Object::array_from(self.heap(), &proto, items)
    }

    /// `IsArray`: sigue a los `Proxy` hasta su destino.
    ///
    /// # Errors
    ///
    /// Un `TypeError` si alguno está revocado.
    pub fn is_array(&mut self, value: &Value) -> JsResult<bool> {
        match value {
            Value::Object(object) => self.is_array_for(object, "IsArray"),
            _ => Ok(false),
        }
    }

    /// Igual que [`is_array`](Context::is_array), con el nombre de la función que lo pregunta para el error.
    pub(crate) fn is_array_for(&mut self, object: &Object, asker: &'static str) -> JsResult<bool> {
        let mut object = object.clone();
        loop {
            if object.is_array() {
                return Ok(true);
            }
            let Some(proxy) = object.data::<super::ProxyData>() else { return Ok(false) };
            object = proxy.parts(self, asker)?.0;
        }
    }
}
