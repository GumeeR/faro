//! Los campos de fechas y horas: `date`, `time`, `datetime-local`, `month` y `week`.
//!
//! Un valor es a la vez un texto (`2024-03-05`, lo que ve la página), un número (con el que se comprueban `min`, `max` y `step`) y unas partes (día, mes,
//! año…, que son lo que ve y escribe la persona, en el orden de su idioma). [`value`] pasa de unos a otros, [`steps`] tiene las cuentas de los límites,
//! que comparten los campos de números, y [`pattern`] y [`typing`] son el campo por partes.

mod pattern;
mod steps;
mod typing;
mod value;

pub(crate) use pattern::{Pattern, Patterns, Piece, Unit};
pub(crate) use steps::{Steps, number, number_text, range_value, step_text};
pub(crate) use typing::{Desk, Done, Typing, Values, range};
pub(crate) use value::{Kind, clean, parse, write};
