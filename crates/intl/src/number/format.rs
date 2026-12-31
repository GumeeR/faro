//! `Intl.NumberFormat`: el formateador y los pasos que da un número hasta ser texto.
//!
//! Sigue a `NumberFormatterImpl` de ICU, porque los detalles se notan en el resultado: primero se decide la potencia de diez y se
//! redondea ([`NumberFormat::prepare`]), y después se escribe de fuera adentro: el nombre de la unidad, el signo y el símbolo, y las
//! cifras.

use super::decimal::Decimal;
use super::options::{
    CompactDisplay, CurrencyDisplay, CurrencySign, Notation, NumberFormatOptions, NumberStyle, ResolvedDigits,
    SignDisplay, UseGrouping,
};
use super::pattern::{Pattern, Symbol, symbols};
use crate::locale::{Digits, Extensions, LocaleData, Resolved, split};
use crate::parts::{Part, PartKind, Parts, Sink};
use crate::plural::{self, PluralCategory};
use crate::{Error, Locales, Width, check_keyword_option};

/// `Intl.NumberFormat`.
///
/// Crearlo cuesta varias veces más que usarlo: conviene guardarlo si se van a escribir muchos números.
///
/// ```
/// use faro_intl::{Locales, NumberFormat, NumberFormatOptions, NumberStyle};
/// let options = NumberFormatOptions {
///     style: Some(NumberStyle::Currency),
///     currency: Some("COP".to_string()),
///     ..Default::default()
/// };
/// let pesos = NumberFormat::new(&Locales::new(&["es-CO"])?, options)?;
/// assert_eq!(pesos.format(&1_234_567.0.into()), "$\u{a0}1.234.567");
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct NumberFormat {
    data: LocaleData,
    resolved: ResolvedNumberOptions,
    digits: Digits,
    symbols: Symbols,
    pattern: Pattern,
    /// Tamaño del primer grupo, del resto, y cuántas cifras tiene que haber delante del primero.
    grouping: (i32, i32, i32),
    compact: Option<Box<CompactTable>>,
    /// Lo que se escribe en lugar de `¤`.
    currency_text: String,
    /// El nombre de la unidad o de la moneda, alrededor de todo lo demás.
    outer: Option<Box<Outer>>,
    /// El que escribe los intervalos, si no es este.
    for_ranges: Option<Box<NumberFormat>>,
}

/// Las opciones que han quedado, para `resolvedOptions()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedNumberOptions {
    /// El idioma elegido.
    pub locale: String,
    /// El sistema de cifras.
    pub numbering_system: &'static str,
    /// El estilo.
    pub style: NumberStyle,
    /// El código de la moneda en mayúsculas, si el estilo es `currency`.
    pub currency: Option<String>,
    /// Cómo se nombra la moneda.
    pub currency_display: CurrencyDisplay,
    /// Cómo se escriben las deudas.
    pub currency_sign: CurrencySign,
    /// La unidad, si el estilo es `unit`.
    pub unit: Option<String>,
    /// Cómo se nombra la unidad.
    pub unit_display: Width,
    /// La notación.
    pub notation: Notation,
    /// El largo de la notación compacta.
    pub compact_display: CompactDisplay,
    /// Cuándo se separan los millares.
    pub use_grouping: UseGrouping,
    /// Cuándo se escribe el signo.
    pub sign_display: SignDisplay,
    /// Las cifras.
    pub digits: ResolvedDigits,
}

#[derive(Debug, Clone, Copy)]
struct Symbols {
    decimal: &'static str,
    group: &'static str,
    minus: &'static str,
    plus: &'static str,
    percent: &'static str,
    exponential: &'static str,
    infinity: &'static str,
    nan: &'static str,
    approximately: &'static str,
}

/// Para cada potencia de diez hasta 10^14, cuánto se divide el número y con qué patrón se escribe.
type CompactTable = [Option<CompactEntry>; 15];

#[derive(Debug, Clone, Copy)]
struct CompactEntry {
    /// Cuántas cifras quedan delante de la coma.
    digits: usize,
    other: &'static str,
    one: &'static str,
    /// Para el uno exacto: en francés, «mille» y no «1 mille».
    exact_one: &'static str,
}

/// Los textos de antes y después del número, según el plural.
#[derive(Debug, Clone)]
struct Outer {
    kind: PartKind,
    other: (String, String),
    one: (String, String),
}

/// Un número ya redondeado y con todo decidido.
#[derive(Debug, Clone)]
pub(crate) struct Prepared {
    value: Decimal,
    minimum_fraction: i32,
    /// La potencia de diez que se escribe aparte, en letras o con una `E`.
    exponent: i32,
    /// El patrón compacto, si toca.
    pattern: Option<Pattern>,
    sign: Sign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    None,
    Minus,
    Plus,
}

impl Prepared {
    pub(crate) fn plural(&self, data: LocaleData) -> PluralCategory {
        plural::cardinal(data, &self.value, self.minimum_fraction, self.exponent)
    }

    /// La forma con la que concuerda el nombre de la unidad. ICU la decide antes de abreviar el número.
    pub(super) fn outer_plural(&self, data: LocaleData) -> PluralCategory {
        if self.pattern.is_none() {
            return self.plural(data);
        }
        let mut whole = self.value.clone();
        whole.shift(self.exponent);
        plural::cardinal(data, &whole, self.minimum_fraction, 0)
    }

    pub(crate) fn ordinal(&self, data: LocaleData) -> PluralCategory {
        plural::ordinal(data, &self.value, self.minimum_fraction, self.exponent)
    }

    pub(super) fn value(&self) -> &Decimal {
        &self.value
    }

    pub(super) fn exponent(&self) -> i32 {
        self.exponent
    }
}

/// Las unidades que admite ECMA-402.
const UNITS: [&str; 45] = [
    "acre",
    "bit",
    "byte",
    "celsius",
    "centimeter",
    "day",
    "degree",
    "fahrenheit",
    "fluid-ounce",
    "foot",
    "gallon",
    "gigabit",
    "gigabyte",
    "gram",
    "hectare",
    "hour",
    "inch",
    "kilobit",
    "kilobyte",
    "kilogram",
    "kilometer",
    "liter",
    "megabit",
    "megabyte",
    "meter",
    "microsecond",
    "mile",
    "mile-scandinavian",
    "milliliter",
    "millimeter",
    "millisecond",
    "minute",
    "month",
    "nanosecond",
    "ounce",
    "percent",
    "petabyte",
    "pound",
    "second",
    "stone",
    "terabit",
    "terabyte",
    "week",
    "yard",
    "year",
];

pub(super) fn is_sanctioned_unit(unit: &str) -> bool {
    let known = |u: &str| UNITS.contains(&u);
    known(unit) || unit.split_once("-per-").is_some_and(|(a, b)| known(a) && known(b))
}

impl NumberFormat {
    /// Las unidades sueltas que admite: `Intl.supportedValuesOf('unit')`.
    pub fn units() -> &'static [&'static str] {
        &UNITS
    }

    /// Comprueba las opciones y prepara todo lo que no depende del número.
    ///
    /// # Errors
    ///
    /// Los `RangeError` y `TypeError` de ECMA-402, con el texto de V8.
    pub fn new(locales: &Locales, options: NumberFormatOptions) -> Result<NumberFormat, Error> {
        let numbering = options.numbering_system.as_deref();
        numbering.map_or(Ok(()), |system| check_keyword_option("numberingSystem", system))?;
        let lower = numbering.map(str::to_ascii_lowercase);
        let locale = locales.resolve(Extensions { numbering: Some(lower.as_deref()), ..Extensions::default() });
        NumberFormat::with_locale(locale, options)
    }

    /// Uno para `PluralRules`: igual, pero sin hacer caso de la extensión `-u-nu-`.
    pub(crate) fn for_plurals(locales: &Locales, options: NumberFormatOptions) -> Result<NumberFormat, Error> {
        NumberFormat::with_locale(locales.resolve(Extensions::default()), options)
    }

    pub(crate) fn with_locale(locale: Resolved, options: NumberFormatOptions) -> Result<NumberFormat, Error> {
        let resolved = resolve(&locale, options)?;
        let mut format = NumberFormat::build(&locale, resolved.clone(), false);
        // ICU se olvida de lo que va tras «por» en «porcentaje por litro», salvo en los intervalos.
        if resolved.unit.as_deref().is_some_and(|u| u.starts_with("percent-per-")) {
            format.for_ranges = Some(Box::new(NumberFormat::build(&locale, resolved, true)));
        }
        Ok(format)
    }

    fn build(locale: &Resolved, resolved: ResolvedNumberOptions, for_ranges: bool) -> NumberFormat {
        let data = locale.data;
        let numbering = locale.numbering;
        let style = resolved.style;
        let is_currency = style == NumberStyle::Currency;
        let by_name = is_currency && resolved.currency_display == CurrencyDisplay::Name;
        let is_compact = resolved.notation == Notation::Compact;

        let s: [&str; 11] = data.by_digits("symbols", numbering, "");
        let [decimal, group, minus, plus, percent, exponential, infinity, nan, approximately, money, money_group] = s;
        let mut symbols = Symbols { decimal, group, minus, plus, percent, exponential, infinity, nan, approximately };
        if is_currency {
            symbols.decimal = if money.is_empty() { decimal } else { money };
            symbols.group = if money_group.is_empty() { group } else { money_group };
        }

        let code = resolved.currency.as_deref().unwrap_or("");
        let currency: [&str; 5] = data.fields("currency", code);
        let currency_text = match resolved.currency_display {
            CurrencyDisplay::NarrowSymbol if !currency[1].is_empty() => currency[1],
            CurrencyDisplay::Symbol | CurrencyDisplay::NarrowSymbol | CurrencyDisplay::Name
                if !currency[0].is_empty() =>
            {
                currency[0]
            }
            _ => code,
        }
        .to_string();

        let [plain, percentage, money_pattern, accounting]: [&str; 4] = data.by_digits("patterns", numbering, "");
        // Un porcentaje compacto, o el que se pide como unidad y en letras, se escribe como las demás unidades.
        let percent_unit = resolved.unit.as_deref().is_some_and(|u| u.split("-per-").next() == Some("percent"));
        let unit = match style {
            NumberStyle::Percent if is_compact => Some("percent"),
            NumberStyle::Unit if percent_unit && !for_ranges && !is_compact && resolved.unit_display != Width::Long => {
                None
            }
            NumberStyle::Unit => resolved.unit.as_deref(),
            _ => None,
        };
        let mut pattern = match style {
            _ if unit.is_some() || by_name => plain,
            NumberStyle::Decimal => plain,
            NumberStyle::Percent | NumberStyle::Unit => percentage,
            NumberStyle::Currency if resolved.currency_sign == CurrencySign::Accounting => accounting,
            NumberStyle::Currency => money_pattern,
        };
        if is_currency {
            // Unas pocas monedas retiradas tienen patrón y separadores propios.
            let [own, own_decimal, own_group]: [&str; 3] = data.fields("currency-pattern", code);
            if !own.is_empty() {
                (symbols.decimal, symbols.group) = (own_decimal, own_group);
                pattern = own;
            }
        }
        let pattern = Pattern::parse(pattern);
        let outer = if by_name {
            Some(currency_name(data, currency, code))
        } else {
            unit.map(|u| {
                unit_name(data, u, if style == NumberStyle::Percent { Width::Short } else { resolved.unit_display })
            })
        };
        let minimum: i32 = data.get("number", "minimum-grouping").parse().unwrap_or(1);
        let (first, rest) = (i32::from(pattern.grouping.0), i32::from(pattern.grouping.1));
        let grouping = match resolved.use_grouping {
            UseGrouping::Never => (0, 0, 0),
            UseGrouping::Auto if !is_compact => (first, rest, minimum),
            UseGrouping::Always => (first, rest, 1),
            UseGrouping::Auto | UseGrouping::Min2 => (first, rest, minimum.max(2)),
        };
        let compact =
            is_compact.then(|| Box::new(compact_table(data, resolved.compact_display, is_currency && !by_name)));
        NumberFormat {
            data,
            digits: Digits::of(numbering),
            symbols,
            pattern,
            grouping,
            compact,
            currency_text,
            outer,
            for_ranges: None,
            resolved,
        }
    }

    /// El que hay que usar para un intervalo.
    pub(super) fn for_ranges(&self) -> &NumberFormat {
        self.for_ranges.as_deref().unwrap_or(self)
    }

    /// Las opciones que han quedado.
    pub fn resolved(&self) -> &ResolvedNumberOptions {
        &self.resolved
    }

    pub(crate) fn data(&self) -> LocaleData {
        self.data
    }

    /// El número en texto.
    pub fn format(&self, value: &Decimal) -> String {
        let mut out = String::with_capacity(32);
        self.write(&self.prepare(value), &mut out);
        out
    }

    /// El número en trozos.
    pub fn format_to_parts(&self, value: &Decimal) -> Vec<Part> {
        let mut out = Parts::new();
        self.write(&self.prepare(value), &mut out);
        out.finish()
    }

    /// Redondea y decide el exponente, el patrón y el signo.
    pub(crate) fn prepare(&self, value: &Decimal) -> Prepared {
        let mut value = value.clone();
        if self.resolved.style == NumberStyle::Percent {
            value.shift(2);
        }
        let finite = !value.is_nan() && !value.is_infinite();
        let (mut minimum_fraction, mut exponent) = (0, 0);
        if finite {
            (minimum_fraction, exponent) = self.round_with_exponent(&mut value);
        }
        let pattern = self.compact.as_deref().filter(|_| finite).and_then(|table| {
            let entry = table[(value.magnitude() + exponent).clamp(0, 14) as usize]?;
            let is_one = plural::cardinal(self.data, &value, minimum_fraction, 0) == PluralCategory::One;
            let exact = value.is_one();
            Some(Pattern::parse(match entry {
                CompactEntry { exact_one, .. } if exact && !exact_one.is_empty() => exact_one,
                CompactEntry { one, .. } if is_one && !one.is_empty() => one,
                CompactEntry { other, .. } => other,
            }))
        });
        let sign = match (self.resolved.sign_display, value.is_negative(), value.is_zero()) {
            (SignDisplay::Never, ..) | (SignDisplay::ExceptZero | SignDisplay::Negative, _, true) => Sign::None,
            (SignDisplay::ExceptZero, ..) if value.is_nan() => Sign::None,
            (_, true, _) => Sign::Minus,
            (SignDisplay::Always | SignDisplay::ExceptZero, false, _) => Sign::Plus,
            _ => Sign::None,
        };
        Prepared { value, minimum_fraction, exponent, pattern, sign }
    }

    /// La potencia de diez que se quita a un número con esta primera cifra.
    fn exponent_for(&self, magnitude: i32) -> i32 {
        match (self.resolved.notation, self.compact.as_deref()) {
            (Notation::Scientific, _) => magnitude,
            (Notation::Engineering, _) => magnitude.div_euclid(3) * 3,
            (_, Some(table)) => {
                let power = magnitude.clamp(0, 14);
                table[power as usize].map_or(0, |e| power + 1 - e.digits as i32)
            }
            _ => 0,
        }
    }

    /// Redondea, y devuelve los decimales mínimos y el exponente.
    fn round_with_exponent(&self, value: &mut Decimal) -> (i32, i32) {
        let digits = &self.resolved.digits;
        if value.is_zero() {
            return (digits.apply(value), 0);
        }
        let magnitude = value.magnitude();
        let exponent = self.exponent_for(magnitude);
        value.shift(-exponent);
        let minimum = digits.apply(value);
        if value.is_zero() || value.magnitude() == magnitude - exponent {
            return (minimum, exponent);
        }
        // 999,9 mil redondea a 1000 mil, que se escribe «1 M»: con el exponente nuevo hay que volver a redondear.
        let next = self.exponent_for(magnitude + 1);
        if next == exponent {
            return (minimum, exponent);
        }
        value.shift(exponent - next);
        (digits.apply(value), next)
    }

    pub(crate) fn write(&self, number: &Prepared, out: &mut impl Sink) {
        let form = self.outer.is_some().then(|| number.outer_plural(self.data));
        self.write_outer(form, false, out);
        self.write_affix(number, false, false, out);
        self.write_number(number, out);
        self.write_exponent(number, out);
        self.write_affix(number, true, false, out);
        self.write_outer(form, true, out);
    }

    /// El nombre de la unidad, antes o después de todo.
    pub(super) fn write_outer(&self, form: Option<PluralCategory>, after: bool, out: &mut impl Sink) {
        if let (Some(outer), Some(form)) = (&self.outer, form) {
            let text = if form == PluralCategory::One { &outer.one } else { &outer.other };
            out.push(outer.kind, if after { &text.1 } else { &text.0 });
        }
    }

    pub(super) fn has_outer(&self) -> bool {
        self.outer.is_some()
    }

    /// Lo que rodea a las cifras: signo, símbolo de la moneda, «mil»…
    ///
    /// `approximately` pone delante del signo el «~» de los intervalos que se quedan en un punto.
    pub(super) fn write_affix(&self, number: &Prepared, after: bool, approximately: bool, out: &mut impl Sink) {
        // Entre un código de moneda y las cifras siempre hay un espacio, aunque el patrón no lo ponga: «USD 5», pero «$5».
        let touches_digits = !number.value.is_nan() && !number.value.is_infinite() && self.digits.are_decimal();
        let last = self.write_bare_affix(number, after, approximately, touches_digits && after, out);
        if !after && touches_digits && last == Some(PartKind::Currency) {
            let edge = self.currency_text.chars().next_back();
            if edge.is_some_and(needs_space) {
                out.push(PartKind::Literal, CURRENCY_SPACE);
            }
        }
    }

    /// Escribe un afijo y dice de qué es lo último que ha escrito. `space_before` pone el espacio de las monedas si empieza por una.
    fn write_bare_affix(
        &self,
        number: &Prepared,
        after: bool,
        approximately: bool,
        space_before: bool,
        out: &mut impl Sink,
    ) -> Option<PartKind> {
        let pattern = number.pattern.as_ref().unwrap_or(&self.pattern);
        // El patrón de los negativos puede poner el signo en otro sitio («CHF-5») y entonces el más y el «~» van también ahí; o no
        // ponerlo, porque usa paréntesis.
        let negative = pattern.negative.filter(|(prefix, suffix)| {
            let has_sign = || symbols(prefix).chain(symbols(suffix)).any(|s| s == Symbol::Minus);
            number.sign == Sign::Minus || ((number.sign == Sign::Plus || approximately) && has_sign())
        });
        let (prefix, suffix) = negative.unwrap_or((pattern.prefix, pattern.suffix));
        let literal = if number.pattern.is_some() { PartKind::Compact } else { PartKind::Literal };
        let mut last = None;
        let mut put = |kind: PartKind, text: &str| {
            out.push(kind, text);
            last = Some(kind);
        };
        let put_sign = |put: &mut dyn FnMut(PartKind, &str)| {
            if approximately {
                put(PartKind::ApproximatelySign, self.symbols.approximately);
            }
            match number.sign {
                Sign::Minus => put(PartKind::MinusSign, self.symbols.minus),
                Sign::Plus => put(PartKind::PlusSign, self.symbols.plus),
                Sign::None => {}
            }
        };
        if !after && negative.is_none() {
            put_sign(&mut put);
        }
        for (i, piece) in symbols(if after { suffix } else { prefix }).enumerate() {
            match piece {
                Symbol::Text(text) => put(literal, text),
                Symbol::Minus => put_sign(&mut put),
                Symbol::Plus => put(PartKind::PlusSign, self.symbols.plus),
                Symbol::Percent => {
                    let is_unit = self.resolved.style == NumberStyle::Unit;
                    put(if is_unit { PartKind::Unit } else { PartKind::PercentSign }, self.symbols.percent);
                }
                Symbol::Currency => {
                    if space_before && i == 0 && self.currency_text.chars().next().is_some_and(needs_space) {
                        put(PartKind::Literal, CURRENCY_SPACE);
                    }
                    put(PartKind::Currency, &self.currency_text);
                }
            }
        }
        last
    }

    /// Los dos afijos sin el espacio de las monedas, que depende de lo que toquen.
    fn bare_affixes(&self, number: &Prepared) -> (String, String) {
        let (mut before, mut behind) = (String::new(), String::new());
        self.write_bare_affix(number, false, false, false, &mut before);
        self.write_bare_affix(number, true, false, false, &mut behind);
        (before, behind)
    }

    /// Cuántos caracteres ocupan los afijos. Un intervalo no repite los largos.
    pub(super) fn affix_length(&self, number: &Prepared) -> usize {
        let (before, behind) = self.bare_affixes(number);
        before.chars().count() + behind.chars().count()
    }

    /// Si dos números llevan alrededor lo mismo.
    pub(super) fn same_affixes(&self, a: &Prepared, b: &Prepared) -> bool {
        self.bare_affixes(a) == self.bare_affixes(b)
    }

    pub(super) fn write_number(&self, number: &Prepared, out: &mut impl Sink) {
        if number.value.is_nan() {
            return out.push(PartKind::Nan, self.symbols.nan);
        }
        if number.value.is_infinite() {
            return out.push(PartKind::Infinity, self.symbols.infinity);
        }
        // Un patrón sin sitio para las cifras: «mille».
        if number.pattern.is_some_and(|p| p.digits == 0) {
            return;
        }
        let value = &number.value;
        let top = value.magnitude().max(self.resolved.digits.minimum_integer as i32 - 1).max(0);
        let (first, rest, minimum) = self.grouping;
        let grouped = first > 0 && top - first + 1 >= minimum;
        for place in (0..=top).rev() {
            out.push_char(PartKind::Integer, self.digits.get(value.digit_at(place)));
            let from_first = place - first;
            if grouped && from_first >= 0 && from_first % rest == 0 {
                out.push(PartKind::Group, self.symbols.group);
            }
        }
        let places = number.minimum_fraction.max(-value.lowest_magnitude());
        if places > 0 {
            out.push(PartKind::Decimal, self.symbols.decimal);
            for place in 1..=places {
                out.push_char(PartKind::Fraction, self.digits.get(value.digit_at(-place)));
            }
        }
    }

    /// `E-7`.
    pub(super) fn write_exponent(&self, number: &Prepared, out: &mut impl Sink) {
        if !self.has_exponent(number) {
            return;
        }
        out.push(PartKind::ExponentSeparator, self.symbols.exponential);
        if number.exponent < 0 {
            out.push(PartKind::ExponentMinusSign, self.symbols.minus);
        }
        for digit in number.exponent.unsigned_abs().to_string().bytes() {
            out.push_char(PartKind::ExponentInteger, self.digits.get(digit - b'0'));
        }
    }

    /// Si las cifras llevan detrás una `E` y un exponente.
    pub(super) fn has_exponent(&self, number: &Prepared) -> bool {
        let scientific = matches!(self.resolved.notation, Notation::Scientific | Notation::Engineering);
        scientific && !number.value.is_nan() && !number.value.is_infinite()
    }
}

/// Lo que separa un código de moneda de las cifras.
const CURRENCY_SPACE: &str = "\u{a0}";

/// Lo que no es un símbolo (`$`, `€`) ni un espacio necesita separarse de las cifras.
fn needs_space(c: char) -> bool {
    let is_symbol =
        matches!(c, '$' | '¢'..='¥' | '\u{58f}' | '\u{60b}' | '\u{9f2}' | '\u{9f3}' | '\u{e3f}' | '\u{17db}')
            || ('\u{20a0}'..='\u{20cf}').contains(&c);
    !is_symbol && !c.is_whitespace()
}

/// Comprueba las opciones: `SetNumberFormatUnitOptions` y lo que sigue.
fn resolve(locale: &Resolved, options: NumberFormatOptions) -> Result<ResolvedNumberOptions, Error> {
    let style = options.style.unwrap_or(NumberStyle::Decimal);
    options.check_currency()?;
    options.check_unit()?;
    let digits = options.resolve_digits()?;
    let currency = options.currency.map(|code| code.to_ascii_uppercase());
    let notation = options.notation.unwrap_or(Notation::Standard);
    let compact = notation == Notation::Compact;
    // Si nunca hay signo, los paréntesis contables no pueden salir, y V8 se olvida de que se pidieron.
    let currency_sign = options
        .currency_sign
        .filter(|_| options.sign_display != Some(SignDisplay::Never))
        .unwrap_or(CurrencySign::Standard);
    let default_grouping = if compact { UseGrouping::Min2 } else { UseGrouping::Auto };
    Ok(ResolvedNumberOptions {
        locale: locale.tag.clone(),
        numbering_system: locale.numbering,
        style,
        currency: currency.filter(|_| style == NumberStyle::Currency),
        currency_display: options.currency_display.unwrap_or(CurrencyDisplay::Symbol),
        currency_sign,
        unit: options.unit.filter(|_| style == NumberStyle::Unit),
        unit_display: options.unit_display.unwrap_or(Width::Short),
        notation,
        compact_display: options.compact_display.unwrap_or(CompactDisplay::Short),
        use_grouping: options.use_grouping.unwrap_or(default_grouping),
        sign_display: options.sign_display.unwrap_or(SignDisplay::Auto),
        digits,
    })
}

/// Un patrón con hueco (`{0} km`) partido en lo de antes y lo de después.
fn around(pattern: &str) -> (String, String) {
    let (before, after) = pattern.split_once("{0}").unwrap_or(("", pattern));
    (before.to_string(), after.to_string())
}

fn currency_name(data: LocaleData, currency: [&str; 5], code: &str) -> Box<Outer> {
    let [_, _, name, other, one] = currency;
    let pattern: [&str; 2] = data.fields("number", "currency-unit");
    let with = |pattern: &str, name: &str| around(&pattern.replace("{1}", name));
    fn first_of(names: [&str; 4]) -> &str {
        names.into_iter().find(|n| !n.is_empty()).unwrap_or("")
    }
    let one_pattern = if pattern[1].is_empty() { pattern[0] } else { pattern[1] };
    Box::new(Outer {
        kind: PartKind::Currency,
        other: with(pattern[0], first_of([other, name, code, ""])),
        one: with(one_pattern, first_of([one, other, name, code])),
    })
}

fn unit_name(data: LocaleData, unit: &str, width: Width) -> Box<Outer> {
    let fields = |unit: &str| split::<3>(data.by_width("unit", unit, width));
    let whole = fields(unit);
    let (mut other, mut one) = (whole[1].to_string(), whole[2].to_string());
    if let (Some((numerator, denominator)), "") = (unit.split_once("-per-"), whole[1]) {
        // Una combinación que CLDR no trae hecha: «litros por día».
        let ([_, many, single], [per, below_many, below_one]) = (fields(numerator), fields(denominator));
        let pattern = if per.is_empty() {
            let below = if below_one.is_empty() { below_many } else { below_one };
            data.by_width("unit", "per", width).replace("{1}", below.replace("{0}", "").trim())
        } else {
            per.to_string()
        };
        other = pattern.replace("{0}", many);
        one = if single.is_empty() { String::new() } else { pattern.replace("{0}", single) };
    }
    if one.is_empty() {
        one.clone_from(&other);
    }
    Box::new(Outer { kind: PartKind::Unit, other: around(&other), one: around(&one) })
}

fn compact_table(data: LocaleData, display: CompactDisplay, currency: bool) -> CompactTable {
    let kind = if currency { "currency" } else { "decimal" };
    let read = |width: &str| data.get("compact", &format!("{width}/{kind}"));
    // Con dinero no hay forma larga, y en algunos idiomas tampoco sin él.
    let mut text = if display == CompactDisplay::Long { read("long") } else { "" };
    if text.is_empty() {
        text = read("short");
    }
    let mut out: CompactTable = [None; 15];
    let mut current = None;
    for (slot, patterns) in out.iter_mut().skip(3).zip(text.split(';')) {
        if patterns == "=" {
            // Lo mismo que el anterior con una cifra más.
            if let Some(CompactEntry { digits, .. }) = &mut current {
                *digits += 1;
            }
        } else {
            let [other, one, exact_one] = split(patterns);
            let digits = other.bytes().filter(|b| *b == b'0').count();
            // Un patrón que es solo «0» quiere decir que ahí no se abrevia.
            current = (digits > 0 && other != "0").then_some(CompactEntry { digits, other, one, exact_one });
        }
        *slot = current;
    }
    out
}
