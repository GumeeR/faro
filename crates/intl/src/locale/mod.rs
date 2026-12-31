//! Etiquetas de idioma, negociación con los que hay y lectura de sus datos.

mod collation;
mod data;
mod digits;
mod files;
mod negotiate;
mod places;
mod tag;

pub use collation::{CaseFirst, Collation};
pub(crate) use data::{LocaleData, split, world, world_section};
pub(crate) use digits::Digits;
pub use negotiate::Locales;
pub(crate) use negotiate::{Extensions, Resolved};
pub use places::WeekInfo;
pub use tag::LanguageTag;
pub(crate) use tag::is_type_sequence;
