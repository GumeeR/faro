//! `Intl.DateTimeFormat`: de unas opciones a un patrón (`d 'de' MMMM`), y de un patrón y un instante a un texto.
//!
//! - [`skeleton`]: qué campos pide un patrón, y cuánto se parecen dos peticiones.
//! - [`generator`]: el patrón de un idioma que mejor atiende una petición.
//! - [`writer`]: escribe un instante según un patrón.
//! - [`format`] y [`range`]: el objeto de JavaScript, para un instante y para un intervalo.

mod format;
mod generator;
mod options;
mod range;
mod skeleton;
mod writer;

pub use format::DateTimeFormat;
pub use options::{
    DateTimeFormatOptions, DateTimeStyle, DefaultFields, HourCycle, NumericWidth, ResolvedDateTimeOptions,
    TextOrNumericWidth, TextWidth,
};
