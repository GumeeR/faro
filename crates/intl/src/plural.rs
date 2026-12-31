//! Formas del plural: `Intl.PluralRules` y lo que necesitan los demás para concordar («1 kilómetro», «2 kilómetros»).

use crate::locale::LocaleData;
use crate::text_enum::text_enum;
use crate::{
    CompactDisplay, Decimal, DigitOptions, Error, Locales, Notation, NumberFormat, NumberFormatOptions,
    ResolvedNumberOptions,
};

text_enum! {
    /// Una categoría del plural, con los nombres de CLDR.
    pub enum PluralCategory {
        /// La de cero. Ninguno de los idiomas que hay la usa.
        Zero = "zero",
        /// La del singular.
        One = "one",
        /// La de dos: en inglés, los ordinales `2nd`, `22nd`.
        Two = "two",
        /// La de unos pocos: en inglés, `3rd`, `23rd`.
        Few = "few",
        /// La de muchos: en español, un millón exacto («un millón **de** pesos»).
        Many = "many",
        /// Todas las demás.
        Other = "other",
    }
}

text_enum! {
    /// Qué se cuenta: la opción `type`.
    pub enum PluralType {
        /// Cantidades: uno, dos.
        Cardinal = "cardinal",
        /// Posiciones: primero, segundo.
        Ordinal = "ordinal",
    }
}

/// Lo que miran las reglas del plural de CLDR en un número ya redondeado.
///
/// ICU las evalúa con `f64`: la última cifra de un número de más de dieciséis es la de su valor binario, no la que se escribe.
#[derive(Debug, Clone, Copy)]
struct Operands {
    /// El número, si es entero: `n`. Si no, ninguna regla lo mira.
    n: Option<f64>,
    /// La parte entera: `i`. Como en ICU, de un número enorme solo cuentan las dieciocho cifras de la derecha.
    i: u64,
    /// Cuántos decimales se ven, contando los ceros: `v`.
    v: i32,
    /// La potencia de diez de la notación compacta: `e`.
    e: i32,
}

impl Operands {
    /// `minimum_fraction` son los decimales que se escriben como mínimo, y `exponent`, la potencia de diez que se escribe aparte.
    fn new(value: &Decimal, minimum_fraction: i32, exponent: i32) -> Option<Operands> {
        if value.is_nan() || value.is_infinite() {
            return None;
        }
        let mut whole = value.clone();
        whole.shift(exponent);
        Some(Operands {
            n: (whole.lowest_magnitude() >= 0).then(|| whole.to_f64().abs()),
            i: (0..18).rev().fold(0, |i, place| i * 10 + u64::from(whole.digit_at(place))) as f64 as u64,
            v: (minimum_fraction.max(-value.lowest_magnitude()) - exponent).max(0),
            e: exponent,
        })
    }
}

/// La forma del plural de un cardinal.
pub(crate) fn cardinal(data: LocaleData, value: &Decimal, minimum_fraction: i32, exponent: i32) -> PluralCategory {
    let Some(o) = Operands::new(value, minimum_fraction, exponent) else { return PluralCategory::Other };
    let rule = data.get("place", "plural");
    // ICU prueba las reglas por orden alfabético, y «many» va antes que «one»: se nota con exponentes negativos.
    if rule != "en" && ((o.e == 0 && o.i != 0 && o.i % 1_000_000 == 0 && o.v == 0) || !(0..=5).contains(&o.e)) {
        return PluralCategory::Many;
    }
    let is_one = match rule {
        "es" => o.n == Some(1.0),
        "fr" => o.i <= 1,
        _ => o.i == 1 && o.v == 0,
    };
    if is_one { PluralCategory::One } else { PluralCategory::Other }
}

/// La forma del plural de un ordinal.
pub(crate) fn ordinal(data: LocaleData, value: &Decimal, minimum_fraction: i32, exponent: i32) -> PluralCategory {
    use PluralCategory::{Few, Many, One, Other, Two};
    // Los ordinales solo miran `n`, y con decimales ninguna regla se cumple.
    let Some(n) = Operands::new(value, minimum_fraction, exponent).and_then(|o| o.n) else { return Other };
    match (data.name().get(..2).unwrap_or(""), (n % 10.0) as u8, (n % 100.0) as u8) {
        ("en", 1, rest) if rest != 11 => One,
        ("en", 2, rest) if rest != 12 => Two,
        ("en", 3, rest) if rest != 13 => Few,
        ("es", 1 | 3, rest) if rest != 11 => One,
        ("fr", ..) if n == 1.0 => One,
        ("it", ..) if [8.0, 11.0, 80.0, 800.0].contains(&n) => Many,
        _ => Other,
    }
}

/// La forma del plural de un intervalo: «0-1 **días**», pero en francés «0–1 **jour**».
pub(crate) fn range(data: LocaleData, start: PluralCategory, end: PluralCategory) -> PluralCategory {
    use PluralCategory::{One, Other};
    match (data.name().get(..2).unwrap_or(""), start, end) {
        ("fr" | "pt", One, One) | ("de" | "it", Other, One) => One,
        _ => Other,
    }
}

/// Las opciones de `Intl.PluralRules`.
#[derive(Debug, Clone, Default)]
pub struct PluralRulesOptions {
    /// `cardinal` si falta.
    pub kind: Option<PluralType>,
    /// `standard` si falta. Con `compact`, 1 200 000 es «1,2 M», y concuerda como tal.
    pub notation: Option<Notation>,
    /// `short` si falta.
    pub compact_display: Option<CompactDisplay>,
    /// Cómo se va a escribir el número: «1» y «1,0» pueden no concordar igual.
    pub digits: DigitOptions,
}

impl PluralRulesOptions {
    /// Comprueba las opciones de cifras, como [`NumberFormatOptions::check_digits`].
    ///
    /// # Errors
    ///
    /// Los `RangeError` y `TypeError` de la norma.
    pub fn check_digits(&self) -> Result<(), Error> {
        self.clone().into_numbers().check_digits()
    }

    fn into_numbers(self) -> NumberFormatOptions {
        NumberFormatOptions {
            notation: self.notation,
            compact_display: self.compact_display,
            digits: self.digits,
            ..NumberFormatOptions::default()
        }
    }
}

/// `Intl.PluralRules`.
///
/// ```
/// use faro_intl::{Locales, PluralCategory, PluralRules, PluralRulesOptions, PluralType};
/// let english = Locales::new(&["en"])?;
/// let options = PluralRulesOptions { kind: Some(PluralType::Ordinal), ..Default::default() };
/// let ordinals = PluralRules::new(&english, options)?;
/// assert_eq!(ordinals.select(&22.0.into()), PluralCategory::Two);
/// assert_eq!(ordinals.select(&12.0.into()), PluralCategory::Other);
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct PluralRules {
    kind: PluralType,
    /// Quien redondea: la regla se aplica a lo que se escribiría.
    numbers: NumberFormat,
}

impl PluralRules {
    /// Comprueba las opciones.
    ///
    /// # Errors
    ///
    /// Los `RangeError` y `TypeError` de la norma para las opciones de cifras.
    pub fn new(locales: &Locales, options: PluralRulesOptions) -> Result<PluralRules, Error> {
        let kind = options.kind.unwrap_or(PluralType::Cardinal);
        Ok(PluralRules { kind, numbers: NumberFormat::for_plurals(locales, options.into_numbers())? })
    }

    /// La categoría de un número.
    pub fn select(&self, value: &Decimal) -> PluralCategory {
        let rounded = self.numbers.prepare(value);
        match self.kind {
            PluralType::Cardinal => rounded.plural(self.numbers.data()),
            PluralType::Ordinal => rounded.ordinal(self.numbers.data()),
        }
    }

    /// La categoría de un intervalo.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si alguno de los extremos es `NaN`.
    pub fn select_range(&self, start: &Decimal, end: &Decimal) -> Result<PluralCategory, Error> {
        for (name, value) in [("startRange", start), ("endRange", end)] {
            if value.is_nan() {
                return Err(Error::range(format!("Invalid {name} : NaN")));
            }
        }
        // CLDR no distingue los intervalos de ordinales de los de cardinales.
        Ok(range(self.numbers.data(), self.select(start), self.select(end)))
    }

    /// Las categorías que puede dar, en el orden de la norma.
    pub fn categories(&self) -> Vec<PluralCategory> {
        use PluralCategory::{Few, Many, One, Other, Two};
        let data = self.numbers.data();
        match (self.kind, data.name().get(..2).unwrap_or("")) {
            (PluralType::Cardinal, "en" | "de") => vec![One, Other],
            (PluralType::Cardinal, _) => vec![One, Many, Other],
            (PluralType::Ordinal, "en") => vec![One, Two, Few, Other],
            (PluralType::Ordinal, "es" | "fr") => vec![One, Other],
            (PluralType::Ordinal, "it") => vec![Many, Other],
            (PluralType::Ordinal, _) => vec![Other],
        }
    }

    /// El idioma elegido.
    pub fn locale(&self) -> &str {
        &self.numbers.resolved().locale
    }

    /// Lo que se cuenta.
    pub fn kind(&self) -> PluralType {
        self.kind
    }

    /// La notación y las cifras con las que se decide.
    pub fn numbers(&self) -> &ResolvedNumberOptions {
        self.numbers.resolved()
    }
}
