//! Propiedades y descriptores.

use crate::shape::Attrs;
use crate::{Context, JsResult, Object, Trace, Tracer, Value};

/// Dónde guarda un objeto el contenido de una propiedad.
#[derive(Clone)]
pub(crate) enum Slot {
    Data(Value),
    Accessor(Box<Accessor>),
}

const _: () = assert!(size_of::<Slot>() == 16);

impl Slot {
    /// El valor, si no son funciones de acceso.
    #[inline(always)]
    pub(crate) fn value(&self) -> Option<&Value> {
        if let Slot::Data(value) = self { Some(value) } else { None }
    }
}

/// Función que lee y función que escribe.
#[derive(Clone, Default)]
pub(crate) struct Accessor {
    pub(crate) get: Option<Object>,
    pub(crate) set: Option<Object>,
}

impl Trace for Slot {
    #[inline]
    fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Slot::Data(value) => value.trace(tracer),
            Slot::Accessor(accessor) => {
                accessor.get.trace(tracer);
                accessor.set.trace(tracer);
            }
        }
    }
}

/// Propiedad propia de un objeto.
#[derive(Clone)]
pub enum Property {
    /// Con valor.
    Data {
        /// El valor.
        value: Value,
        /// Sus atributos.
        attrs: Attrs,
    },
    /// Con funciones. `None` es `undefined`.
    Accessor {
        /// Función que la lee.
        get: Option<Object>,
        /// Función que la escribe.
        set: Option<Object>,
        /// Sus atributos. [`WRITABLE`](Attrs::WRITABLE) no significa nada aquí.
        attrs: Attrs,
    },
}

impl Property {
    /// Propiedad con valor.
    pub fn data(value: impl Into<Value>, attrs: Attrs) -> Property {
        Property::Data { value: value.into(), attrs }
    }

    /// Atributos.
    pub fn attrs(&self) -> Attrs {
        match self {
            Property::Data { attrs, .. } | Property::Accessor { attrs, .. } => *attrs,
        }
    }

    pub(crate) fn from_slot(slot: &Slot, attrs: Attrs) -> Property {
        match slot {
            Slot::Data(value) => Property::Data { value: value.clone(), attrs },
            Slot::Accessor(pair) => Property::Accessor {
                get: pair.get.clone(),
                set: pair.set.clone(),
                attrs: attrs.without(Attrs::ACCESSOR),
            },
        }
    }

    /// Lo que se guarda en el hueco y en la forma.
    pub(crate) fn into_slot(self) -> (Slot, Attrs) {
        match self {
            Property::Data { value, attrs } => (Slot::Data(value), attrs),
            Property::Accessor { get, set, attrs } => {
                (Slot::Accessor(Box::new(Accessor { get, set })), attrs.without(Attrs::WRITABLE).with(Attrs::ACCESSOR))
            }
        }
    }

    /// Lee la propiedad: el valor, o lo que devuelva `get` llamado sobre `receiver`.
    pub(crate) fn read(self, ctx: &mut Context, receiver: &Value) -> JsResult {
        match self {
            Property::Data { value, .. } => Ok(value),
            Property::Accessor { get: Some(get), .. } => get.call(ctx, receiver, &[]),
            Property::Accessor { get: None, .. } => Ok(Value::Undefined),
        }
    }
}

/// Descripción, quizá incompleta, de una propiedad: el argumento de `Object.defineProperty`.
#[derive(Clone, Default)]
pub struct PropertyDescriptor {
    /// Valor.
    pub value: Option<Value>,
    /// Función que la lee; `Some(None)` es `get: undefined`.
    pub get: Option<Option<Object>>,
    /// Función que la escribe; `Some(None)` es `set: undefined`.
    pub set: Option<Option<Object>>,
    /// Si se puede escribir.
    pub writable: Option<bool>,
    /// Si aparece al enumerar.
    pub enumerable: Option<bool>,
    /// Si se puede borrar y redefinir.
    pub configurable: Option<bool>,
}

impl From<Property> for PropertyDescriptor {
    fn from(property: Property) -> PropertyDescriptor {
        let attrs = property.attrs();
        let common = PropertyDescriptor {
            enumerable: Some(attrs.is_enumerable()),
            configurable: Some(attrs.is_configurable()),
            ..PropertyDescriptor::default()
        };
        match property {
            Property::Data { value, .. } => {
                PropertyDescriptor { value: Some(value), writable: Some(attrs.is_writable()), ..common }
            }
            Property::Accessor { get, set, .. } => PropertyDescriptor { get: Some(get), set: Some(set), ..common },
        }
    }
}

fn descriptor_field(ctx: &mut Context, object: &Object, name: &str) -> JsResult<Option<Value>> {
    let key = ctx.heap().key_from_str(name);
    if object.has_property(ctx, &key)? { object.get(ctx, &key).map(Some) } else { Ok(None) }
}

fn accessor_function(ctx: &mut Context, object: &Object, name: &str, title: &str) -> JsResult<Option<Option<Object>>> {
    match descriptor_field(ctx, object, name)? {
        None => Ok(None),
        Some(Value::Undefined) => Ok(Some(None)),
        Some(Value::Object(function)) if function.is_callable() => Ok(Some(Some(function))),
        Some(other) => {
            let text = ctx.describe(&other);
            Err(ctx.type_error(format!("{title} must be a function: {text}")))
        }
    }
}

impl PropertyDescriptor {
    /// Descripción completa de una propiedad con valor.
    pub fn data(value: Value, attrs: Attrs) -> PropertyDescriptor {
        Property::Data { value, attrs }.into()
    }

    /// Solo cambia el valor.
    pub fn value(value: Value) -> PropertyDescriptor {
        PropertyDescriptor { value: Some(value), ..PropertyDescriptor::default() }
    }

    /// Verdadero si habla de `get` o `set`.
    pub fn is_accessor(&self) -> bool {
        self.get.is_some() || self.set.is_some()
    }

    /// Verdadero si habla de `value` o `writable`.
    pub fn is_data(&self) -> bool {
        self.value.is_some() || self.writable.is_some()
    }

    /// `ToPropertyDescriptor`
    pub(crate) fn from_object(ctx: &mut Context, value: &Value) -> JsResult<PropertyDescriptor> {
        let Value::Object(object) = value else {
            let text = ctx.describe(value);
            return Err(ctx.type_error(format!("Property description must be an object: {text}")));
        };
        let mut field = |name: &str| descriptor_field(ctx, object, name);
        let mut desc = PropertyDescriptor {
            enumerable: field("enumerable")?.map(|v| v.to_boolean()),
            configurable: field("configurable")?.map(|v| v.to_boolean()),
            value: field("value")?,
            writable: field("writable")?.map(|v| v.to_boolean()),
            ..PropertyDescriptor::default()
        };
        desc.get = accessor_function(ctx, object, "get", "Getter")?;
        desc.set = accessor_function(ctx, object, "set", "Setter")?;
        if desc.is_accessor() && desc.is_data() {
            let what = ctx.describe(value);
            return Err(ctx.type_error(format!(
                "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute, {what}"
            )));
        }
        Ok(desc)
    }

    /// `FromPropertyDescriptor`
    pub(crate) fn to_object(&self, ctx: &mut Context) -> Object {
        let object = ctx.new_object();
        let function = |f: &Option<Object>| f.clone().map_or(Value::Undefined, Value::Object);
        let put = |name: &str, value: Option<Value>| {
            if let Some(value) = value {
                let key = ctx.heap().key_from_str(name);
                object.put_own(&key, Property::Data { value, attrs: Attrs::ALL });
            }
        };
        put("value", self.value.clone());
        put("writable", self.writable.map(Value::Bool));
        put("get", self.get.as_ref().map(function));
        put("set", self.set.as_ref().map(function));
        put("enumerable", self.enumerable.map(Value::Bool));
        put("configurable", self.configurable.map(Value::Bool));
        object
    }

    /// Atributos, tomando los que falten de `base`.
    fn attrs_over(&self, base: Attrs) -> Attrs {
        let pick = |given: Option<bool>, attr: Attrs| attr.when(given.unwrap_or(base.has(attr)));
        pick(self.writable, Attrs::WRITABLE)
            .with(pick(self.enumerable, Attrs::ENUMERABLE))
            .with(pick(self.configurable, Attrs::CONFIGURABLE))
    }

    /// `ValidateAndApplyPropertyDescriptor`, sin la parte de aplicar: la propiedad que hay que guardar, o `None` si el cambio
    /// no se permite.
    pub(crate) fn apply(&self, current: Option<Property>, extensible: bool) -> Option<Property> {
        let Some(current) = current else {
            return extensible.then(|| {
                let attrs = self.attrs_over(Attrs::NONE);
                if self.is_accessor() {
                    let (get, set) = (self.get.clone().flatten(), self.set.clone().flatten());
                    Property::Accessor { get, set, attrs: attrs.without(Attrs::WRITABLE) }
                } else {
                    Property::Data { value: self.value.clone().unwrap_or_default(), attrs }
                }
            });
        };
        let old = current.attrs();
        if !old.is_configurable() {
            if self.configurable == Some(true) || self.enumerable.is_some_and(|e| e != old.is_enumerable()) {
                return None;
            }
            let allowed = match &current {
                Property::Accessor { get, set, .. } => {
                    !self.is_data()
                        && self.get.as_ref().is_none_or(|new| new == get)
                        && self.set.as_ref().is_none_or(|new| new == set)
                }
                Property::Data { value, .. } => {
                    !self.is_accessor()
                        && (old.is_writable()
                            || (self.writable != Some(true)
                                && self.value.as_ref().is_none_or(|new| new.same_value(value))))
                }
            };
            if !allowed {
                return None;
            }
        }
        Some(match current {
            Property::Data { value, .. } if !self.is_accessor() => {
                Property::Data { value: self.value.clone().unwrap_or(value), attrs: self.attrs_over(old) }
            }
            Property::Accessor { get, set, .. } if !self.is_data() => Property::Accessor {
                get: self.get.clone().unwrap_or(get),
                set: self.set.clone().unwrap_or(set),
                attrs: self.attrs_over(old).without(Attrs::WRITABLE),
            },
            // Cambia de una clase a la otra: solo se conservan los atributos comunes.
            _ if self.is_accessor() => Property::Accessor {
                get: self.get.clone().flatten(),
                set: self.set.clone().flatten(),
                attrs: self.attrs_over(old).without(Attrs::WRITABLE),
            },
            _ => Property::Data {
                value: self.value.clone().unwrap_or_default(),
                attrs: self.attrs_over(old.without(Attrs::WRITABLE)),
            },
        })
    }
}
