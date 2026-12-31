//! `función.caller` y `función.arguments`: quién ha llamado a una función y con qué, mientras está en marcha.
//!
//! La norma los prohíbe en las funciones estrictas y no dice nada de las demás, en las que todos los navegadores los conservan
//! porque hay páginas antiguas que los usan.

use super::Frame;
use crate::object::{Kind, Object};
use crate::{Context, Value};

impl Context {
    /// La llamada más reciente a una función que sigue en marcha.
    fn active_call(&self, function: &Object) -> Option<usize> {
        self.frames.iter().rposition(|frame| frame.function.as_ref() == Some(function))
    }

    /// Quién ha llamado a una función. No se dice si es estricta o está escrita en Rust.
    pub(crate) fn caller_of(&self, function: &Object) -> Option<Object> {
        let at = self.active_call(function)?;
        // El código de un `eval` cuenta como parte de la función que lo llama.
        let is_eval =
            |frame: &Frame| frame.function.is_none() && frame.code.as_ref().is_some_and(|code| code.source.is_eval());
        let caller = self.frames[..at].iter().rev().find(|frame| !is_eval(frame))?;
        let is_strict = caller.code.as_ref().is_none_or(|code| code.strict);
        if is_strict { None } else { caller.function.clone() }
    }

    /// Los argumentos con los que se ha llamado a una función, si los ha guardado: lo hacen las que usan `arguments`, solo o
    /// detrás del nombre de una función.
    pub(crate) fn arguments_of(&self, function: &Object) -> Option<Vec<Value>> {
        let frame = &self.frames[self.active_call(function)?];
        frame.args.as_ref().map(|args| args.to_vec())
    }
}

/// Verdadero si es una de las funciones que se dejan mirar: escritas con `function`, sin modo estricto y sin nada especial.
pub(crate) fn is_transparent(function: &Object) -> bool {
    match &*function.kind() {
        Kind::Closure(closure) => {
            let template = &closure.template;
            template.is_constructor() && !template.is_class() && !template.is_strict()
        }
        _ => false,
    }
}
