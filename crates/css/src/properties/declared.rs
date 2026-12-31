//! Lo que puede haber a la derecha de los dos puntos de una declaración.

use std::sync::Arc;

use super::{PropertyValue, ShorthandId};
use crate::context::ParseContext;
use crate::values::macros::keywords;
use crate::values::{CssWriter, ToCss};

keywords! {
    /// Palabras que valen en cualquier propiedad y remiten a otro valor.
    pub enum WideKeyword {
        /// El valor inicial de la propiedad.
        Initial = "initial",
        /// El valor del padre.
        Inherit = "inherit",
        /// `inherit` si la propiedad se hereda y, si no, `initial`.
        Unset = "unset",
        /// Lo que diría el origen anterior: para una página, la hoja del navegador.
        Revert = "revert",
        /// Lo que diría la capa anterior.
        RevertLayer = "revert-layer",
        /// Lo que diría la regla anterior.
        RevertRule = "revert-rule",
    }
}

/// Valor que lleva `var()`, `env()` o `attr()`: hasta que se sustituyan no se puede saber ni si es válido.
#[derive(Debug, Clone)]
pub(crate) struct Unparsed {
    pub text: Arc<str>,
    /// Abreviada en la que se escribió; el mismo valor sin analizar lo comparten entonces todas sus largas.
    pub shorthand: Option<ShorthandId>,
    /// Con qué licencias hay que analizar el resultado.
    pub cx: ParseContext,
}

impl PartialEq for Unparsed {
    fn eq(&self, other: &Unparsed) -> bool {
        self.text == other.text && self.shorthand == other.shorthand
    }
}

/// Valor declarado de una propiedad larga.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DeclaredValue {
    Value(PropertyValue),
    Wide(WideKeyword),
    Unparsed(Arc<Unparsed>),
}

impl ToCss for DeclaredValue {
    /// El valor de una larga que se escribió dentro de una abreviada con variables no se puede saber, y se lee vacío.
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            DeclaredValue::Value(value) => value.to_css(w),
            DeclaredValue::Wide(wide) => wide.to_css(w),
            DeclaredValue::Unparsed(unparsed) if unparsed.shorthand.is_none() => w.raw(&unparsed.text),
            DeclaredValue::Unparsed(_) => {}
        }
    }
}
