//! `Intl.RelativeTimeFormat`: «dentro de 3 días», «ayer».

use crate::locale::{Extensions, split};
use crate::parts::{Part, PartKind, Parts, Sink};
use crate::plural::PluralCategory;
use crate::text_enum::text_enum;
use crate::{
    Decimal, DigitOptions, Error, Locales, NumberFormat, NumberFormatOptions, RoundingMode, Width, check_keyword_option,
};

text_enum! {
    /// `numeric`: si se admiten palabras en lugar de un número.
    pub enum RelativeNumeric {
        /// «hace 1 día».
        Always = "always",
        /// «ayer».
        Auto = "auto",
    }
}

text_enum! {
    /// La unidad de tiempo.
    pub enum RelativeUnit {
        /// Segundos.
        Second = "second",
        /// Minutos.
        Minute = "minute",
        /// Horas.
        Hour = "hour",
        /// Días.
        Day = "day",
        /// Semanas.
        Week = "week",
        /// Meses.
        Month = "month",
        /// Trimestres.
        Quarter = "quarter",
        /// Años.
        Year = "year",
    }
}

impl RelativeUnit {
    /// La que nombra un argumento de JavaScript, en singular o plural.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no es una de las ocho.
    pub fn from_argument(text: &str) -> Result<RelativeUnit, Error> {
        RelativeUnit::parse(text.strip_suffix('s').unwrap_or(text)).ok_or_else(|| {
            Error::range(format!("Invalid unit argument for Intl.RelativeTimeFormat.prototype.format() '{text}'"))
        })
    }
}

/// Las opciones de `Intl.RelativeTimeFormat`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(missing_docs, reason = "son las de ECMA-402")]
pub struct RelativeTimeFormatOptions {
    pub numbering_system: Option<String>,
    pub style: Option<Width>,
    pub numeric: Option<RelativeNumeric>,
}

/// `Intl.RelativeTimeFormat`.
///
/// ```
/// use faro_intl::{Locales, RelativeNumeric, RelativeTimeFormat, RelativeTimeFormatOptions, RelativeUnit};
/// let options = RelativeTimeFormatOptions { numeric: Some(RelativeNumeric::Auto), ..Default::default() };
/// let relative = RelativeTimeFormat::new(&Locales::new(&["es"])?, options)?;
/// assert_eq!(relative.format(2.0, RelativeUnit::Day)?, "pasado mañana");
/// assert_eq!(relative.format(-3.0, RelativeUnit::Month)?, "hace 3 meses");
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct RelativeTimeFormat {
    style: Width,
    numeric: RelativeNumeric,
    numbers: NumberFormat,
}

impl RelativeTimeFormat {
    /// Comprueba las opciones.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si el sistema de cifras está mal escrito.
    pub fn new(locales: &Locales, options: RelativeTimeFormatOptions) -> Result<RelativeTimeFormat, Error> {
        let numbering = options.numbering_system.as_deref();
        numbering.map_or(Ok(()), |system| check_keyword_option("numberingSystem", system))?;
        let lower = numbering.map(str::to_ascii_lowercase);
        let locale = locales.resolve(Extensions { numbering: Some(lower.as_deref()), ..Extensions::default() });
        // A diferencia de `NumberFormat`, aquí ICU redondea los empates al par.
        let digits = DigitOptions { rounding_mode: Some(RoundingMode::HalfEven), ..DigitOptions::default() };
        Ok(RelativeTimeFormat {
            style: options.style.unwrap_or(Width::Long),
            numeric: options.numeric.unwrap_or(RelativeNumeric::Always),
            numbers: NumberFormat::with_locale(locale, NumberFormatOptions { digits, ..Default::default() })?,
        })
    }

    /// El texto. Un valor negativo es pasado, y `-0` también.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si el valor no es finito.
    pub fn format(&self, value: f64, unit: RelativeUnit) -> Result<String, Error> {
        let mut out = String::with_capacity(32);
        self.write(value, unit, &mut out)?;
        Ok(out)
    }

    /// Los trozos. A los del número, JavaScript les añade además la unidad.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si el valor no es finito.
    pub fn format_to_parts(&self, value: f64, unit: RelativeUnit) -> Result<Vec<Part>, Error> {
        let mut out = Parts::new();
        self.write(value, unit, &mut out)?;
        Ok(out.finish())
    }

    fn write(&self, value: f64, unit: RelativeUnit, out: &mut impl Sink) -> Result<(), Error> {
        if !value.is_finite() {
            return Err(Error::range("Value need to be finite number for Intl.RelativeTimeFormat.prototype.format()"));
        }
        let data = self.numbers.data();
        // Las diferencias entre fechas rara vez son exactas: ICU da por entero lo que se aparta menos de media centésima.
        let hundredths = (value * 100.0).round();
        if self.numeric == RelativeNumeric::Auto && hundredths % 100.0 == 0.0 && hundredths.abs() <= 200.0 {
            let words: [&str; 5] = split(data.by_width("relative", &format!("{unit}/auto"), self.style));
            let word = words[(hundredths / 100.0 + 2.0) as usize];
            if !word.is_empty() {
                out.push(PartKind::Literal, word);
                return Ok(());
            }
        }
        let direction = if value.is_sign_negative() { "past" } else { "future" };
        let number = self.numbers.prepare(&Decimal::from(value.abs()));
        let [other, one] = split(data.by_width("relative", &format!("{unit}/{direction}"), self.style));
        let is_one = number.plural(data) == PluralCategory::One && !one.is_empty();
        let (before, after) = (if is_one { one } else { other }).split_once("{0}").unwrap_or_default();
        out.push(PartKind::Literal, before);
        self.numbers.write(&number, out);
        out.push(PartKind::Literal, after);
        Ok(())
    }

    /// El idioma elegido.
    pub fn locale(&self) -> &str {
        &self.numbers.resolved().locale
    }

    /// El sistema de cifras.
    pub fn numbering_system(&self) -> &'static str {
        self.numbers.resolved().numbering_system
    }

    /// El ancho.
    pub fn style(&self) -> Width {
        self.style
    }

    /// Si admite palabras.
    pub fn numeric(&self) -> RelativeNumeric {
        self.numeric
    }
}
