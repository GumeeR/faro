//! Un valor de cualquier propiedad, sin que quien lo guarda tenga que saber de qué tipo es.

use std::any::Any;
use std::fmt::Debug;
use std::sync::Arc;

use crate::values::{CssWriter, ToCss, Value};

/// Lo que hace falta de un valor cuando se ha olvidado su tipo.
trait AnyValue: Any + Debug + Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn equals(&self, other: &dyn AnyValue) -> bool;
    fn write(&self, w: &mut CssWriter);
}

impl<T: Value> AnyValue for T {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn equals(&self, other: &dyn AnyValue) -> bool {
        other.as_any().downcast_ref::<T>() == Some(self)
    }

    fn write(&self, w: &mut CssWriter) {
        self.to_css(w);
    }
}

/// Valor de una propiedad, escrito o calculado. Copiarlo es copiar un puntero.
///
/// Una declaración puede ser de cualquiera de las más de trescientas propiedades, cada una con su tipo. Un enumerado con todas
/// ellas mediría lo que la mayor; así, la tabla de propiedades sabe a qué tipo hay que volver y los demás no preguntan.
#[derive(Debug, Clone)]
pub struct PropertyValue(Arc<dyn AnyValue>);

impl PropertyValue {
    pub(crate) fn new<T: Value>(value: T) -> PropertyValue {
        PropertyValue(Arc::new(value))
    }

    /// El valor, si es de ese tipo.
    pub(crate) fn get<T: 'static>(&self) -> Option<&T> {
        (*self.0).as_any().downcast_ref()
    }
}

impl PartialEq for PropertyValue {
    fn eq(&self, other: &PropertyValue) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.equals(&*other.0)
    }
}

impl ToCss for PropertyValue {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.write(w);
    }
}
