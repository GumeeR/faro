//! Fechas, zonas horarias, números y listas según el idioma: lo que hay debajo de `Date` y de `Intl` en JavaScript.
//!
//! Los textos, los redondeos y los errores son los de ECMA-262 y ECMA-402 con los datos de ICU 79 (CLDR 49), los mismos que usa
//! V8. Donde V8 se aparta de la norma, se hace lo de V8, y un comentario lo dice.
//!
//! ```
//! use faro_intl::{DateTimeFormat, DateTimeFormatOptions, DateTimeStyle, Locales, NumberFormat, NumberFormatOptions};
//!
//! let locales = Locales::new(&["es-CO"])?;
//! let numbers = NumberFormat::new(&locales, NumberFormatOptions::default())?;
//! assert_eq!(numbers.format(&1234567.891.into()), "1.234.567,891");
//!
//! let options = DateTimeFormatOptions {
//!     date_style: Some(DateTimeStyle::Full),
//!     time_zone: Some("America/Bogota".to_string()),
//!     ..Default::default()
//! };
//! let dates = DateTimeFormat::new(&locales, options)?;
//! assert_eq!(dates.format(0.0)?, "miércoles, 31 de diciembre de 1969");
//! # Ok::<(), faro_intl::Error>(())
//! ```
//!
//! # Cómo se usa desde JavaScript
//!
//! - Cada servicio de `Intl` es un tipo que se crea con [`Locales`] y sus opciones. Cada opción es un `enum` con `parse` y `as_str`,
//!   que leen y dan el texto de JavaScript: quien ponga los objetos solo convierte valores.
//! - Un [`Error`] dice si es `RangeError` o `TypeError` y trae el mensaje de V8.
//! - Los instantes son `f64` en milisegundos desde 1970, y `NaN` es una fecha no válida.
//! - Un número es un [`Decimal`]: así un `bigint` o una cadena larga no pierden cifras.
//! - Crear un formateador cuesta más que usarlo, sobre todo el de fechas (unos 10 µs, frente a menos de 1): conviene guardarlo.
//!
//! # Los datos
//!
//! `datos/*.txt` los escribe `herramientas/intl-datos.mjs` a partir de Node. Van dentro del programa y se leen la primera vez que se
//! usa un idioma. Las zonas horarias son las del sistema (`/usr/share/zoneinfo`), leídas también al usarlas.
//!
//! # Lo que no hay
//!
//! - Lenguas: español, inglés, francés, alemán, portugués e italiano. Las demás etiquetas válidas caen en inglés de Estados Unidos.
//!   Las variantes regionales menores (`es-BO`, `en-BE`) conservan su nombre, pero usan los datos de la más parecida que sí está.
//! - Calendarios: solo el gregoriano. Con otro en las opciones o en la etiqueta se usa el gregoriano, como si no se conociera.
//! - [`DisplayNames`] conoce las lenguas, escrituras y monedas corrientes, no todas las de ICU.
//! - Comparar y partir textos, que lo hace `faro-unicode`: de `Intl.Collator` aquí solo se elige el idioma ([`Locales::collation`]).
//! - `Temporal`.
//! - Las etiquetas más probables ([`LanguageTag::maximize`]) son las de las lenguas que Node sabe nombrar, unas 600. ICU tiene 7000.
//! - Zonas: las que el sistema no traiga. Sin `/usr/share/zoneinfo` solo hay UTC y los desplazamientos fijos.

mod date;
mod datetime;
mod duration;
mod error;
mod list;
mod locale;
mod names;
mod number;
mod parts;
mod plural;
mod relative;
mod supported;
mod text_enum;
mod tz;
mod validate;

pub use date::{
    DateFields, DateText, MS_PER_DAY, MS_PER_HOUR, MS_PER_MINUTE, MS_PER_SECOND, day, make_date, make_day, make_time,
    parse_date, time_clip, time_within_day, to_iso_string, to_utc_string,
};
pub use datetime::{
    DateTimeFormat, DateTimeFormatOptions, DateTimeStyle, DefaultFields, HourCycle, NumericWidth,
    ResolvedDateTimeOptions, TextOrNumericWidth, TextWidth,
};
pub use duration::{
    Duration, DurationFormat, DurationFormatOptions, DurationPart, DurationStyle, DurationUnit, DurationUnitStyle,
    ResolvedDurationUnit,
};
pub use error::{Error, ErrorKind};
pub use list::{ListFormat, ListType};
pub use locale::{CaseFirst, Collation, LanguageTag, Locales, WeekInfo};
pub use names::{DisplayNameType, DisplayNames, LanguageDisplay};
pub use number::{
    CompactDisplay, CurrencyDisplay, CurrencySign, Decimal, DigitOptions, Notation, NumberFormat, NumberFormatOptions,
    NumberStyle, ResolvedDigits, ResolvedNumberOptions, RoundingMode, RoundingPriority, SignDisplay,
    TrailingZeroDisplay, UseGrouping,
};
pub use parts::{Part, PartKind, PartSource};
pub use plural::{PluralCategory, PluralRules, PluralRulesOptions, PluralType};
pub use relative::{RelativeNumeric, RelativeTimeFormat, RelativeTimeFormatOptions, RelativeUnit};
pub use supported::supported_values_of;
pub use tz::{TimeZone, TimeZoneStyle};
pub use validate::check_keyword_option;

text_enum::text_enum! {
    /// Lo que ocupa un nombre o un formato: «kilómetros», «km».
    pub enum Width {
        /// Completo.
        Long = "long",
        /// Abreviado.
        Short = "short",
        /// Lo mínimo, aunque sea ambiguo.
        Narrow = "narrow",
    }
}
