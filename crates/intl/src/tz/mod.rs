//! Zonas horarias: qué desplazamiento hay en cada instante y cómo se llama.

pub(crate) mod names;
mod posix;
mod tzif;
mod zone;

pub use names::TimeZoneStyle;
pub use zone::TimeZone;
