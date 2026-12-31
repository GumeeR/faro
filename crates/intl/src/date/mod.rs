//! Fechas de ECMAScript: aritmética, lectura y escritura.

mod math;
mod parse;
mod text;

pub use math::{
    DateFields, MS_PER_DAY, MS_PER_HOUR, MS_PER_MINUTE, MS_PER_SECOND, day, make_date, make_day, make_time, time_clip,
    time_within_day,
};
pub(crate) use math::{civil_from_days, days_from_civil};
pub use parse::parse_date;
pub use text::{DateText, to_iso_string, to_utc_string};
