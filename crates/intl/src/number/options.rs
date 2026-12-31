//! Las opciones de `Intl.NumberFormat` y la parte que comparte con `Intl.PluralRules`: cuántas cifras se escriben.

use super::format::is_sanctioned_unit;
use crate::locale::world;
use crate::text_enum::text_enum;
use crate::{Error, Width};

text_enum! {
    /// Qué se escribe: la opción `style`.
    pub enum NumberStyle {
        /// Un número.
        Decimal = "decimal",
        /// Un tanto por ciento: 0,5 es «50 %».
        Percent = "percent",
        /// Dinero.
        Currency = "currency",
        /// Una medida.
        Unit = "unit",
    }
}

text_enum! {
    /// Cómo se nombra la moneda: la opción `currencyDisplay`.
    pub enum CurrencyDisplay {
        /// «COP».
        Code = "code",
        /// «US$».
        Symbol = "symbol",
        /// «$», aunque haya otras monedas con ese signo.
        NarrowSymbol = "narrowSymbol",
        /// «pesos colombianos».
        Name = "name",
    }
}

text_enum! {
    /// Cómo se escriben las cantidades negativas de dinero: la opción `currencySign`.
    pub enum CurrencySign {
        /// Con signo menos.
        Standard = "standard",
        /// Entre paréntesis, si el idioma lo hace en contabilidad.
        Accounting = "accounting",
    }
}

text_enum! {
    /// La opción `notation`.
    pub enum Notation {
        /// «1234,5».
        Standard = "standard",
        /// «1,2E3».
        Scientific = "scientific",
        /// Científica con exponentes múltiplos de tres.
        Engineering = "engineering",
        /// «1,2 mil».
        Compact = "compact",
    }
}

text_enum! {
    /// La opción `compactDisplay`.
    pub enum CompactDisplay {
        /// «2 M».
        Short = "short",
        /// «2 millones».
        Long = "long",
    }
}

text_enum! {
    /// Cuándo se separan los millares: la opción `useGrouping`.
    pub enum UseGrouping {
        /// Si el primer grupo tiene al menos dos cifras.
        Min2 = "min2",
        /// Como sea costumbre en el idioma.
        Auto = "auto",
        /// Siempre.
        Always = "always",
        /// Nunca. En JavaScript es `false`, no un texto.
        Never = "false",
    }
}

text_enum! {
    /// La opción `signDisplay`.
    pub enum SignDisplay {
        /// Solo en los negativos, y también en el cero negativo.
        Auto = "auto",
        /// Nunca.
        Never = "never",
        /// Siempre.
        Always = "always",
        /// Siempre menos en el cero.
        ExceptZero = "exceptZero",
        /// Solo en los negativos, pero no en el cero negativo.
        Negative = "negative",
    }
}

text_enum! {
    /// Hacia dónde se redondea: la opción `roundingMode`.
    pub enum RoundingMode {
        /// Hacia +∞.
        Ceil = "ceil",
        /// Hacia −∞.
        Floor = "floor",
        /// Alejándose de cero.
        Expand = "expand",
        /// Hacia cero.
        Trunc = "trunc",
        /// Al más cercano; los empates, hacia +∞.
        HalfCeil = "halfCeil",
        /// Al más cercano; los empates, hacia −∞.
        HalfFloor = "halfFloor",
        /// Al más cercano; los empates, alejándose de cero.
        HalfExpand = "halfExpand",
        /// Al más cercano; los empates, hacia cero.
        HalfTrunc = "halfTrunc",
        /// Al más cercano; los empates, al par.
        HalfEven = "halfEven",
    }
}

text_enum! {
    /// Quién manda si se piden a la vez decimales y cifras significativas: la opción `roundingPriority`.
    pub enum RoundingPriority {
        /// Las cifras significativas.
        Auto = "auto",
        /// Lo que dé más precisión.
        MorePrecision = "morePrecision",
        /// Lo que dé menos.
        LessPrecision = "lessPrecision",
    }
}

text_enum! {
    /// Qué se hace con los ceros del final: la opción `trailingZeroDisplay`.
    pub enum TrailingZeroDisplay {
        /// Los que pidan los mínimos.
        Auto = "auto",
        /// Se quitan si el número es entero: «5 €» y «5,50 €».
        StripIfInteger = "stripIfInteger",
    }
}

/// Las opciones que deciden cuántas cifras se escriben. Los números son `f64` porque quien los comprueba y los trunca es la crate.
#[derive(Debug, Clone, Default)]
pub struct DigitOptions {
    /// De 1 a 21.
    pub minimum_integer_digits: Option<f64>,
    /// De 0 a 100.
    pub minimum_fraction_digits: Option<f64>,
    /// De 0 a 100.
    pub maximum_fraction_digits: Option<f64>,
    /// De 1 a 21.
    pub minimum_significant_digits: Option<f64>,
    /// De 1 a 21.
    pub maximum_significant_digits: Option<f64>,
    /// 1, 2, 5, 10, 20, 25, 50… hasta 5000: el último decimal se redondea a un múltiplo.
    pub rounding_increment: Option<f64>,
    /// `halfExpand` si falta.
    pub rounding_mode: Option<RoundingMode>,
    /// `auto` si falta.
    pub rounding_priority: Option<RoundingPriority>,
    /// `auto` si falta.
    pub trailing_zero_display: Option<TrailingZeroDisplay>,
}

/// Las opciones de `Intl.NumberFormat`. Las que faltan toman el valor de la norma.
#[derive(Debug, Clone, Default)]
pub struct NumberFormatOptions {
    /// Sistema de cifras: `latn`, `arab`… Uno desconocido se ignora.
    pub numbering_system: Option<String>,
    /// `decimal` si falta.
    pub style: Option<NumberStyle>,
    /// Código ISO 4217 en mayúsculas o minúsculas. Obligatorio con `style: currency`.
    pub currency: Option<String>,
    /// `symbol` si falta.
    pub currency_display: Option<CurrencyDisplay>,
    /// `standard` si falta.
    pub currency_sign: Option<CurrencySign>,
    /// Una unidad admitida o dos unidas por `-per-`. Obligatoria con `style: unit`.
    pub unit: Option<String>,
    /// `short` si falta.
    pub unit_display: Option<Width>,
    /// `standard` si falta.
    pub notation: Option<Notation>,
    /// `short` si falta.
    pub compact_display: Option<CompactDisplay>,
    /// `auto` si falta, o `min2` con la notación compacta.
    pub use_grouping: Option<UseGrouping>,
    /// `auto` si falta.
    pub sign_display: Option<SignDisplay>,
    /// Cuántas cifras.
    pub digits: DigitOptions,
}

/// Cada una de estas comprobaciones es la que hace [`NumberFormat::new`](crate::NumberFormat::new) sobre unas opciones. Quien las lee de
/// un objeto de JavaScript las necesita sueltas: allí se nota que una opción mala se descubre antes de leer la siguiente.
impl NumberFormatOptions {
    /// La moneda, que con `style: currency` tiene que estar.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no son tres letras, y un `TypeError` si falta.
    pub fn check_currency(&self) -> Result<(), Error> {
        match &self.currency {
            Some(code) if code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic()) => Ok(()),
            Some(code) => Err(Error::range(format!("Invalid currency code : {code}"))),
            None if self.style == Some(NumberStyle::Currency) => {
                Err(Error::type_error("Currency code is required with currency style."))
            }
            None => Ok(()),
        }
    }

    /// La unidad, que con `style: unit` tiene que estar.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no se conoce, y un `TypeError` si falta.
    pub fn check_unit(&self) -> Result<(), Error> {
        let message = |unit: &str| format!("Invalid unit argument for Intl.NumberFormat() '{unit}'");
        match &self.unit {
            Some(unit) if !is_sanctioned_unit(unit) => Err(Error::range(message(unit))),
            None if self.style == Some(NumberStyle::Unit) => Err(Error::type_error(message(""))),
            _ => Ok(()),
        }
    }

    /// Las cifras, que dependen del estilo, de la moneda y de la notación.
    ///
    /// # Errors
    ///
    /// Los `RangeError` y `TypeError` de la norma.
    pub fn check_digits(&self) -> Result<(), Error> {
        self.resolve_digits().map(drop)
    }

    pub(super) fn resolve_digits(&self) -> Result<ResolvedDigits, Error> {
        let is_standard = self.notation.is_none_or(|n| n == Notation::Standard);
        let (minimum_fraction, maximum_fraction) = match (self.style, &self.currency) {
            (Some(NumberStyle::Currency), Some(code)) if is_standard => {
                let digits = world("currency-digits", &code.to_ascii_uppercase());
                let digits = digits.and_then(|d| d.parse().ok()).unwrap_or(2);
                (digits, digits)
            }
            (Some(NumberStyle::Percent), _) => (0, 0),
            _ => (0, 3),
        };
        let compact = self.notation == Some(Notation::Compact);
        self.digits.resolve(DigitDefaults { minimum_fraction, maximum_fraction, compact })
    }
}

/// Cuántos decimales se escriben si las opciones no lo dicen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DigitDefaults {
    pub minimum_fraction: u32,
    pub maximum_fraction: u32,
    pub compact: bool,
}

/// Lo que ha quedado de [`DigitOptions`] una vez comprobadas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedDigits {
    /// Mínimo de cifras enteras.
    pub minimum_integer: u32,
    /// Mínimo y máximo de decimales, si cuentan.
    pub fraction: Option<(u32, u32)>,
    /// Mínimo y máximo de cifras significativas, si cuentan.
    pub significant: Option<(u32, u32)>,
    /// El incremento de redondeo.
    pub increment: u32,
    /// El modo de redondeo.
    pub mode: RoundingMode,
    /// Quién manda si hay las dos cosas.
    pub priority: RoundingPriority,
    /// Qué se hace con los ceros del final.
    pub trailing_zeros: TrailingZeroDisplay,
}

const INCREMENTS: [u32; 15] = [1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000];

/// `DefaultNumberOption`: comprueba los límites y trunca.
fn number_option(name: &str, value: Option<f64>, min: u32, max: u32) -> Result<Option<u32>, Error> {
    match value {
        None => Ok(None),
        Some(v) if v >= f64::from(min) && v <= f64::from(max) => Ok(Some(v as u32)),
        Some(_) => Err(out_of_range(name)),
    }
}

fn out_of_range(name: &str) -> Error {
    Error::range(format!("{name} value is out of range."))
}

impl DigitOptions {
    /// Comprueba solo `minimumIntegerDigits`.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no está entre 1 y 21.
    pub fn check_minimum_integer(&self) -> Result<(), Error> {
        self.minimum_integer().map(drop)
    }

    /// Comprueba solo `roundingIncrement`.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no es uno de los admitidos.
    pub fn check_increment(&self) -> Result<(), Error> {
        self.increment().map(drop)
    }

    fn minimum_integer(&self) -> Result<u32, Error> {
        Ok(number_option("minimumIntegerDigits", self.minimum_integer_digits, 1, 21)?.unwrap_or(1))
    }

    fn increment(&self) -> Result<u32, Error> {
        let increment = number_option("roundingIncrement", self.rounding_increment, 1, 5000)?.unwrap_or(1);
        if INCREMENTS.contains(&increment) { Ok(increment) } else { Err(out_of_range("roundingIncrement")) }
    }

    /// `SetNumberFormatDigitOptions` de ECMA-402.
    pub(crate) fn resolve(&self, defaults: DigitDefaults) -> Result<ResolvedDigits, Error> {
        let minimum_integer = self.minimum_integer()?;
        let increment = self.increment()?;
        let mode = self.rounding_mode.unwrap_or(RoundingMode::HalfExpand);
        let priority = self.rounding_priority.unwrap_or(RoundingPriority::Auto);
        let trailing_zeros = self.trailing_zero_display.unwrap_or(TrailingZeroDisplay::Auto);

        let has_significant = self.minimum_significant_digits.is_some() || self.maximum_significant_digits.is_some();
        let has_fraction = self.minimum_fraction_digits.is_some() || self.maximum_fraction_digits.is_some();
        let (mut need_significant, mut need_fraction) = (true, true);
        if priority == RoundingPriority::Auto {
            need_significant = has_significant;
            need_fraction = !need_significant && (has_fraction || !defaults.compact);
        }
        let mut significant = None;
        if need_significant {
            let min = number_option("minimumSignificantDigits", self.minimum_significant_digits, 1, 21)?.unwrap_or(1);
            let max =
                number_option("maximumSignificantDigits", self.maximum_significant_digits, min, 21)?.unwrap_or(21);
            significant = Some((min, max));
        }
        let mut fraction = None;
        if need_fraction {
            let min = number_option("minimumFractionDigits", self.minimum_fraction_digits, 0, 100)?;
            let max = number_option("maximumFractionDigits", self.maximum_fraction_digits, 0, 100)?;
            fraction = Some(match (min, max) {
                (None, None) => (defaults.minimum_fraction, defaults.maximum_fraction),
                (None, Some(max)) => (defaults.minimum_fraction.min(max), max),
                (Some(min), None) => (min, defaults.maximum_fraction.max(min)),
                (Some(min), Some(max)) if min <= max => (min, max),
                _ => return Err(out_of_range("maximumFractionDigits")),
            });
        }
        let mut resolved_priority = priority;
        if !need_significant && !need_fraction {
            // La notación compacta sin más opciones: dos cifras significativas si es menor que 100 y ningún decimal si es mayor.
            fraction = Some((0, 0));
            significant = Some((1, 2));
            resolved_priority = RoundingPriority::MorePrecision;
        }
        if increment != 1 {
            if significant.is_some() {
                return Err(Error::type_error("RoundingType is not fractionDigits"));
            }
            // La norma igualaría aquí el máximo por defecto al mínimo; V8 no, y exige escribir los dos.
            if fraction.is_some_and(|(min, max)| min != max) {
                return Err(out_of_range("maximumFractionDigits"));
            }
        }
        Ok(ResolvedDigits {
            minimum_integer,
            fraction,
            significant,
            increment,
            mode,
            priority: resolved_priority,
            trailing_zeros,
        })
    }
}
