//! Comprobaciones que comparten varios servicios.

use crate::Error;
use crate::locale::is_type_sequence;

/// Comprueba una opción que acaba siendo el valor de una clave de `-u-`: `calendar`, `numberingSystem` y `collation`.
///
/// Que esté bien escrita no quiere decir que se conozca: de una desconocida no se hace caso.
///
/// # Errors
///
/// Un `RangeError` si no son grupos de tres a ocho letras o cifras.
pub fn check_keyword_option(name: &str, value: &str) -> Result<(), Error> {
    if is_type_sequence(value) { Ok(()) } else { Err(Error::range(format!("Invalid {name} : {value}"))) }
}
