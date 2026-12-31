//! Las opciones de `Intl.DateTimeFormat`.

use crate::text_enum::text_enum;
use crate::{Error, TimeZoneStyle};

text_enum! {
    /// `weekday`, `era`, `dayPeriod`: lo que se escribe en letras.
    pub enum TextWidth {
        /// «viernes».
        Long = "long",
        /// «vie».
        Short = "short",
        /// «V».
        Narrow = "narrow",
    }
}

text_enum! {
    /// `year`, `day`, `hour`, `minute`, `second`: lo que se escribe en cifras.
    pub enum NumericWidth {
        /// Las que haga falta.
        Numeric = "numeric",
        /// Dos.
        TwoDigit = "2-digit",
    }
}

text_enum! {
    /// `month`: en cifras o en letras.
    pub enum TextOrNumericWidth {
        /// «1».
        Numeric = "numeric",
        /// «01».
        TwoDigit = "2-digit",
        /// «enero».
        Long = "long",
        /// «ene».
        Short = "short",
        /// «E».
        Narrow = "narrow",
    }
}

text_enum! {
    /// `dateStyle` y `timeStyle`.
    pub enum DateTimeStyle {
        /// «viernes, 5 de enero de 2024».
        Full = "full",
        /// «5 de enero de 2024».
        Long = "long",
        /// «5 ene 2024».
        Medium = "medium",
        /// «5/1/24».
        Short = "short",
    }
}

text_enum! {
    /// Cómo se numeran las horas.
    pub enum HourCycle {
        /// De 0 a 11.
        H11 = "h11",
        /// De 12 a 11: la medianoche son las doce.
        H12 = "h12",
        /// De 0 a 23.
        H23 = "h23",
        /// De 1 a 24.
        H24 = "h24",
    }
}

impl HourCycle {
    /// Si es de doce horas: el campo `hour12` de `resolvedOptions`.
    pub fn is_12_hour(self) -> bool {
        matches!(self, HourCycle::H11 | HourCycle::H12)
    }

    /// La letra que le corresponde en un patrón.
    pub(super) fn letter(self) -> char {
        match self {
            HourCycle::H11 => 'K',
            HourCycle::H12 => 'h',
            HourCycle::H23 => 'H',
            HourCycle::H24 => 'k',
        }
    }
}

/// Qué se escribe si las opciones no piden ningún campo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DefaultFields {
    /// La fecha: `new Intl.DateTimeFormat()`.
    #[default]
    Format,
    /// La fecha y la hora: `toLocaleString`.
    DateAndTime,
    /// La fecha, aunque se pidan campos de la hora, y sin admitir `timeStyle`: `toLocaleDateString`.
    Date,
    /// La hora, aunque se pidan campos de la fecha, y sin admitir `dateStyle`: `toLocaleTimeString`.
    Time,
}

/// Las opciones, con los nombres de ECMA-402. Las que quedan en `None` toman el valor de la norma o el del idioma.
#[derive(Debug, Clone, PartialEq, Default)]
#[expect(missing_docs, reason = "son las de ECMA-402")]
pub struct DateTimeFormatOptions {
    /// Solo hay `gregory`: cualquier otro bien escrito se toma por él.
    pub calendar: Option<String>,
    pub numbering_system: Option<String>,
    pub hour12: Option<bool>,
    pub hour_cycle: Option<HourCycle>,
    /// Sin ella, la del equipo.
    pub time_zone: Option<String>,
    pub weekday: Option<TextWidth>,
    pub era: Option<TextWidth>,
    pub year: Option<NumericWidth>,
    pub month: Option<TextOrNumericWidth>,
    pub day: Option<NumericWidth>,
    pub day_period: Option<TextWidth>,
    pub hour: Option<NumericWidth>,
    pub minute: Option<NumericWidth>,
    pub second: Option<NumericWidth>,
    pub fractional_second_digits: Option<f64>,
    pub time_zone_name: Option<TimeZoneStyle>,
    pub date_style: Option<DateTimeStyle>,
    pub time_style: Option<DateTimeStyle>,
}

impl DateTimeFormatOptions {
    /// Comprueba solo `fractionalSecondDigits`.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no está entre 1 y 3.
    pub fn check_fractional_second_digits(&self) -> Result<(), Error> {
        match self.fractional_second_digits {
            Some(n) if !(1.0..=3.0).contains(&n) => Err(Error::range("fractionalSecondDigits value is out of range.")),
            _ => Ok(()),
        }
    }
}

/// Las opciones que han quedado, para `resolvedOptions()`.
///
/// Los campos no son los pedidos, sino los del patrón elegido: en inglés, pedir `minute: 'numeric'` con la hora da `'2-digit'`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(missing_docs, reason = "son las de ECMA-402")]
pub struct ResolvedDateTimeOptions {
    pub locale: String,
    pub calendar: &'static str,
    pub numbering_system: &'static str,
    pub time_zone: String,
    /// Solo si se escribe la hora.
    pub hour_cycle: Option<HourCycle>,
    pub weekday: Option<TextWidth>,
    pub era: Option<TextWidth>,
    pub year: Option<NumericWidth>,
    pub month: Option<TextOrNumericWidth>,
    pub day: Option<NumericWidth>,
    pub day_period: Option<TextWidth>,
    pub hour: Option<NumericWidth>,
    pub minute: Option<NumericWidth>,
    pub second: Option<NumericWidth>,
    pub fractional_second_digits: Option<u8>,
    pub time_zone_name: Option<TimeZoneStyle>,
    pub date_style: Option<DateTimeStyle>,
    pub time_style: Option<DateTimeStyle>,
}
