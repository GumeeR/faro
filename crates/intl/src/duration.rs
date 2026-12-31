//! `Intl.DurationFormat`: «1 h, 5 min y 3 s», «1:05:03».

use crate::locale::{Extensions, Resolved};
use crate::parts::{Part, PartKind};
use crate::text_enum::text_enum;
use crate::{
    Decimal, DigitOptions, Error, ListFormat, ListType, Locales, NumberFormat, NumberFormatOptions, NumberStyle,
    RoundingMode, SignDisplay, UseGrouping, Width, check_keyword_option,
};

text_enum! {
    /// El estilo general: la opción `style`.
    pub enum DurationStyle {
        /// «1 hora y 5 minutos».
        Long = "long",
        /// «1 h y 5 min».
        Short = "short",
        /// «1h 5min».
        Narrow = "narrow",
        /// «1:05:00».
        Digital = "digital",
    }
}

text_enum! {
    /// Las unidades, de mayor a menor. Así se llaman las opciones y los campos de una duración.
    pub enum DurationUnit {
        /// Años.
        Years = "years",
        /// Meses.
        Months = "months",
        /// Semanas.
        Weeks = "weeks",
        /// Días.
        Days = "days",
        /// Horas.
        Hours = "hours",
        /// Minutos.
        Minutes = "minutes",
        /// Segundos.
        Seconds = "seconds",
        /// Milisegundos.
        Milliseconds = "milliseconds",
        /// Microsegundos.
        Microseconds = "microseconds",
        /// Nanosegundos.
        Nanoseconds = "nanoseconds",
    }
}

text_enum! {
    /// Cómo se escribe una unidad.
    pub enum DurationUnitStyle {
        /// «5 horas».
        Long = "long",
        /// «5 h».
        Short = "short",
        /// «5h».
        Narrow = "narrow",
        /// Solo el número, separado de los demás por dos puntos o como decimales.
        Numeric = "numeric",
        /// Igual, con dos cifras al menos.
        TwoDigit = "2-digit",
    }
}

const UNITS: usize = DurationUnit::ALL.len();

impl DurationUnit {
    /// Cómo se llama en singular, que es como sale en `formatToParts`.
    pub fn singular(self) -> &'static str {
        self.as_str().trim_end_matches('s')
    }

    /// Lee la opción de estilo de esta unidad: ni los días se escriben solo con cifras, ni los milisegundos con dos.
    pub fn parse_style(self, text: &str) -> Option<DurationUnitStyle> {
        DurationUnitStyle::parse(text).filter(|style| match style {
            DurationUnitStyle::Numeric => self >= DurationUnit::Hours,
            DurationUnitStyle::TwoDigit => self.is_clock(),
            _ => true,
        })
    }

    /// Horas, minutos y segundos.
    fn is_clock(self) -> bool {
        (DurationUnit::Hours..=DurationUnit::Seconds).contains(&self)
    }

    fn is_below_second(self) -> bool {
        self > DurationUnit::Seconds
    }

    fn next(self) -> Option<DurationUnit> {
        DurationUnit::ALL.get(self as usize + 1).copied()
    }
}

impl PartialOrd for DurationUnit {
    fn partial_cmp(&self, other: &DurationUnit) -> Option<std::cmp::Ordering> {
        (*self as usize).partial_cmp(&(*other as usize))
    }
}

/// Lo que se ha decidido de una unidad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedDurationUnit {
    /// Cómo se escribe.
    pub style: DurationUnitStyle,
    /// Si se escribe aunque valga cero.
    pub is_always_shown: bool,
}

impl ResolvedDurationUnit {
    fn is_numeric(self) -> bool {
        matches!(self.style, DurationUnitStyle::Numeric | DurationUnitStyle::TwoDigit)
    }
}

/// Las opciones de `Intl.DurationFormat`. Las de cada unidad dependen de las de la anterior, así que se dan en orden.
#[derive(Debug, Clone)]
pub struct DurationFormatOptions {
    /// Sistema de cifras.
    pub numbering_system: Option<String>,
    /// De 0 a 9. Sin él, los que haga falta.
    pub fractional_digits: Option<f64>,
    style: DurationStyle,
    units: Vec<ResolvedDurationUnit>,
}

impl DurationFormatOptions {
    /// Las de un estilo, a falta de las unidades.
    pub fn new(style: DurationStyle) -> DurationFormatOptions {
        DurationFormatOptions {
            numbering_system: None,
            fractional_digits: None,
            style,
            units: Vec::with_capacity(UNITS),
        }
    }

    /// La unidad que toca ahora, si queda alguna. Las que no se den serán las de siempre.
    pub fn next_unit(&self) -> Option<DurationUnit> {
        DurationUnit::ALL.get(self.units.len()).copied()
    }

    /// Las opciones de la unidad que toca: cómo se escribe y si se escribe aunque valga cero. Es `GetDurationUnitOptions` de ECMA-402.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no casan con las de la unidad anterior: detrás de unas horas en cifras no pueden ir unos minutos en letras.
    pub fn push_unit(&mut self, style: Option<DurationUnitStyle>, is_always_shown: Option<bool>) -> Result<(), Error> {
        let Some(unit) = self.next_unit() else { return Ok(()) };
        let previous = self.units.last().copied().filter(|previous| previous.is_numeric());
        let mut is_shown = true;
        let mut chosen = match (style, self.style) {
            (Some(style), _) => style,
            (None, DurationStyle::Digital) if unit >= DurationUnit::Hours => {
                is_shown = unit.is_clock();
                DurationUnitStyle::Numeric
            }
            (None, _) if previous.is_some() => {
                is_shown = unit.is_clock();
                DurationUnitStyle::Numeric
            }
            (None, base) => {
                is_shown = false;
                match base {
                    DurationStyle::Long => DurationUnitStyle::Long,
                    DurationStyle::Narrow => DurationUnitStyle::Narrow,
                    DurationStyle::Short | DurationStyle::Digital => DurationUnitStyle::Short,
                }
            }
        };
        // Lo menor que un segundo, en cifras, no se escribe aparte: son los decimales de lo anterior.
        let is_fraction = unit.is_below_second() && chosen == DurationUnitStyle::Numeric;
        let is_always_shown = is_always_shown.unwrap_or(is_shown && !is_fraction);
        let is_numeric = matches!(chosen, DurationUnitStyle::Numeric | DurationUnitStyle::TwoDigit);
        if (is_fraction && is_always_shown) || (previous.is_some() && !is_numeric) {
            return Err(Error::range("Invalid object : #<Object>"));
        }
        if previous.is_some() && matches!(unit, DurationUnit::Minutes | DurationUnit::Seconds) {
            chosen = DurationUnitStyle::TwoDigit;
        }
        self.units.push(ResolvedDurationUnit { style: chosen, is_always_shown });
        Ok(())
    }
}

/// Una duración: cuánto hay de cada unidad.
///
/// ```
/// use faro_intl::{Duration, DurationUnit};
/// let duration = Duration::parse("PT1H30.5S")?;
/// assert_eq!((duration.get(DurationUnit::Hours), duration.get(DurationUnit::Milliseconds)), (1.0, 500.0));
/// assert!(Duration::parse("1 hora").is_err());
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Duration([f64; UNITS]);

fn invalid(what: &str) -> Error {
    Error::range(format!("Temporal error: {what}"))
}

impl Duration {
    /// Con lo que hay de cada unidad, de años a nanosegundos.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si algo no es entero, si se mezclan signos o si es más larga de lo que admite la norma.
    pub fn new(values: [f64; UNITS]) -> Result<Duration, Error> {
        DurationUnit::ALL.iter().zip(values).try_for_each(|(unit, value)| Duration::check_field(*unit, value))?;
        for (unit, name) in [(DurationUnit::Microseconds, "μs"), (DurationUnit::Nanoseconds, "ns")] {
            if values[unit as usize].abs() >= 2_f64.powi(127) {
                return Err(invalid(&format!("{name} out of range")));
            }
        }
        let has_both_signs = values.iter().any(|v| *v > 0.0) && values.iter().any(|v| *v < 0.0);
        let is_too_big = values[..3].iter().any(|v| v.abs() >= 4_294_967_296.0);
        // Un valor de más de 2^100 nanosegundos ya se pasa por sí solo, y así la suma no se desborda.
        let is_huge = values.iter().any(|v| v.abs() > (1_u128 << 100) as f64);
        const LENGTHS: [i128; 7] =
            [86_400_000_000_000, 3_600_000_000_000, 60_000_000_000, 1_000_000_000, 1_000_000, 1000, 1];
        let total = || {
            values[3..]
                .iter()
                .zip(LENGTHS)
                .fold(0_i128, |sum, (v, l)| sum.saturating_add((*v as i128).saturating_mul(l)))
        };
        if has_both_signs || is_too_big || is_huge || total().unsigned_abs() >= (1_u128 << 53) * 1_000_000_000 {
            return Err(invalid("Duration was not valid."));
        }
        // Un cero negativo se escribiría con su signo.
        Ok(Duration(values.map(|v| v + 0.0)))
    }

    /// Comprueba lo que hay de una sola unidad, sin mirar las demás.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no es entero o es enorme.
    pub fn check_field(unit: DurationUnit, value: f64) -> Result<(), Error> {
        if !value.is_finite() || value.fract() != 0.0 {
            return Err(invalid("Expected finite integer."));
        }
        // Hasta los milisegundos, V8 los guarda en 64 bits.
        if unit <= DurationUnit::Milliseconds && value.abs() >= 2_f64.powi(63) {
            return Err(invalid("Duration field out of range."));
        }
        Ok(())
    }

    /// Lee una duración de ISO 8601: `P1Y2M10DT2H30M`. Solo la última parte de la hora puede llevar decimales.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no lo es, o si no es válida.
    pub fn parse(text: &str) -> Result<Duration, Error> {
        let (sign, body) = match text.as_bytes() {
            [b'-', ..] => (-1.0, &text[1..]),
            [b'+', ..] => (1.0, &text[1..]),
            _ => (1.0, text),
        };
        let mut reader = Reader { rest: body };
        if !reader.take(['P', 'p']) {
            return Err(reader.unexpected("Invalid duration designator."));
        }
        if reader.rest.is_empty() {
            return Err(ended());
        }
        let mut values = [0.0; UNITS];
        reader.fields("date", b"YMWD", &mut values[..4])?;
        if reader.take(['T', 't']) {
            if !reader.rest.starts_with(|c: char| c.is_ascii_digit()) {
                return Err(invalid("Invalid time duration designator."));
            }
            if let Some((unit, billionths)) = reader.fields("time", b"HMS", &mut values[4..7])? {
                // Los decimales de una hora son minutos, segundos y lo que siga.
                let mut rest = u64::from(billionths) * [3600, 60, 1][unit];
                for (at, length) in [(5, 60_000_000_000), (6, 1_000_000_000), (7, 1_000_000), (8, 1000), (9, 1)] {
                    if at > unit + 4 {
                        values[at] = (rest / length) as f64;
                        rest %= length;
                    }
                }
            }
        }
        if !reader.rest.is_empty() {
            return Err(invalid("Unexpected character found after parsing was completed."));
        }
        Duration::new(values.map(|v| v * sign))
    }

    /// Cuánto hay de una unidad.
    pub fn get(&self, unit: DurationUnit) -> f64 {
        self.0[unit as usize]
    }

    fn is_negative(&self) -> bool {
        self.0.iter().any(|v| *v < 0.0)
    }

    /// Lo que hay de una unidad contando como decimales las menores que ella, sin redondear nada.
    fn with_fraction(&self, unit: DurationUnit) -> Decimal {
        let total = self.0[unit as usize..].iter().fold(0_i128, |sum, v| sum * 1000 + *v as i128);
        let places = 3 * (UNITS - 1 - unit as usize);
        let digits = format!("{:0width$}", total.unsigned_abs(), width = places + 1);
        let (whole, fraction) = digits.split_at(digits.len() - places);
        Decimal::parse(&format!("{}{whole}.{fraction}", if total < 0 { "-" } else { "" }))
    }
}

fn ended() -> Error {
    invalid("Parsing ended abruptly.")
}

/// Lo que queda por leer de una duración escrita.
struct Reader<'a> {
    rest: &'a str,
}

impl<'a> Reader<'a> {
    fn take(&mut self, letters: [char; 2]) -> bool {
        let rest = self.rest.strip_prefix(letters);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn unexpected(&self, message: &str) -> Error {
        if self.rest.is_empty() { ended() } else { invalid(message) }
    }

    fn digits(&mut self) -> &'a str {
        let end = self.rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(self.rest.len());
        let (digits, rest) = self.rest.split_at(end);
        self.rest = rest;
        digits
    }

    /// Lee números seguidos de una letra, que tienen que ir en orden y sin repetirse. Si el último lleva decimales, da de cuál son y
    /// cuántas milmillonésimas.
    fn fields(&mut self, name: &str, letters: &[u8], values: &mut [f64]) -> Result<Option<(usize, u32)>, Error> {
        let mut from = 0;
        while self.rest.starts_with(|c: char| c.is_ascii_digit()) {
            let whole = self.digits();
            let has_fraction = name == "time" && self.take(['.', ',']);
            let fraction = if has_fraction { self.digits() } else { "" };
            if has_fraction && fraction.is_empty() {
                return Err(invalid("Invalid character while parsing fraction part value."));
            }
            let letter = self.rest.bytes().next().ok_or_else(ended)?.to_ascii_uppercase();
            let at = letters.iter().position(|l| *l == letter).ok_or_else(ended)?;
            self.rest = &self.rest[1..];
            if at < from {
                return Err(invalid(&format!("Invalid {name} duration part order.")));
            }
            if fraction.len() > 9 {
                return Err(invalid("Fractional time exceeds nine digits."));
            }
            // Años, meses y semanas caben en 32 bits; lo demás, en 64.
            let limit = if name == "date" && at < 3 { 2_f64.powi(32) } else { 2_f64.powi(63) };
            let value = whole.parse().unwrap_or(f64::INFINITY);
            if value >= limit {
                return Err(invalid("Provided Duration field value exceeds supported range."));
            }
            values[at] = value;
            if has_fraction {
                return Ok(Some((at, format!("{fraction:0<9}").parse().unwrap_or(0))));
            }
            from = at + 1;
        }
        Ok(None)
    }
}

/// Un trozo de una duración.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurationPart {
    /// Qué es.
    pub kind: PartKind,
    /// El texto.
    pub value: String,
    /// De qué unidad es. Lo que separa una de otra no es de ninguna.
    pub unit: Option<DurationUnit>,
}

impl DurationPart {
    fn separator() -> DurationPart {
        DurationPart { kind: PartKind::Literal, value: ":".to_string(), unit: None }
    }
}

/// `Intl.DurationFormat`.
///
/// ```
/// use faro_intl::{Duration, DurationFormat, DurationFormatOptions, DurationStyle, Locales};
/// let duration = Duration::parse("PT1H5M")?;
/// let locales = Locales::new(&["es"])?;
/// let format = |style| DurationFormat::new(&locales, DurationFormatOptions::new(style));
/// assert_eq!(format(DurationStyle::Long)?.format(&duration), "1 hora y 5 minutos");
/// assert_eq!(format(DurationStyle::Digital)?.format(&duration), "1:05:00");
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct DurationFormat {
    locale: Resolved,
    style: DurationStyle,
    units: Vec<ResolvedDurationUnit>,
    fractional_digits: Option<u8>,
    list: ListFormat,
}

impl DurationFormat {
    /// Comprueba las opciones.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si el sistema de cifras está mal escrito o los decimales no son de 0 a 9.
    pub fn new(locales: &Locales, mut options: DurationFormatOptions) -> Result<DurationFormat, Error> {
        let numbering = options.numbering_system.take();
        numbering.as_deref().map_or(Ok(()), |system| check_keyword_option("numberingSystem", system))?;
        while options.next_unit().is_some() {
            options.push_unit(None, None)?;
        }
        let fractional_digits = match options.fractional_digits {
            None => None,
            Some(n) if (0.0..=9.0).contains(&n) => Some(n as u8),
            Some(_) => return Err(Error::range("fractionalDigits value is out of range.")),
        };
        let lower = numbering.map(|system| system.to_ascii_lowercase());
        let width = match options.style {
            DurationStyle::Long => Width::Long,
            DurationStyle::Short | DurationStyle::Digital => Width::Short,
            DurationStyle::Narrow => Width::Narrow,
        };
        Ok(DurationFormat {
            locale: locales.resolve(Extensions { numbering: Some(lower.as_deref()), ..Extensions::default() }),
            style: options.style,
            units: options.units,
            fractional_digits,
            list: ListFormat::new(locales, ListType::Unit, width),
        })
    }

    /// La duración en texto. Una que no tenga nada que escribir da un texto vacío.
    pub fn format(&self, duration: &Duration) -> String {
        self.format_to_parts(duration).into_iter().map(|part| part.value).collect()
    }

    /// La duración en trozos.
    pub fn format_to_parts(&self, duration: &Duration) -> Vec<DurationPart> {
        let groups = self.groups(duration);
        let texts: Vec<String> = groups.iter().map(|group| group.iter().map(|p| p.value.as_str()).collect()).collect();
        let mut out = Vec::new();
        for (separator, group) in self.list.separators(&texts).zip(groups) {
            if !separator.is_empty() {
                out.push(DurationPart { kind: PartKind::Literal, value: separator.to_string(), unit: None });
            }
            out.extend(group);
        }
        out
    }

    /// Los elementos de la lista: uno por unidad, y las que van en cifras todas juntas.
    fn groups(&self, duration: &Duration) -> Vec<Vec<DurationPart>> {
        let mut out: Vec<Vec<DurationPart>> = Vec::new();
        // El signo solo se escribe una vez, en lo primero.
        let mut sign = Sign { is_negative: duration.is_negative(), is_pending: true };
        for (unit, options) in DurationUnit::ALL.iter().copied().zip(&self.units) {
            if options.is_numeric() {
                let clock = self.clock(duration, unit, &mut sign);
                let first = clock.first().and_then(|part| part.unit);
                match out.last_mut() {
                    // V8 pone los dos puntos también detrás de unas letras: «1 h:03». La norma haría de las cifras otro elemento.
                    Some(last) if first == Some(DurationUnit::Seconds) || first.is_some_and(|first| first != unit) => {
                        last.push(DurationPart::separator());
                        last.extend(clock);
                    }
                    _ if first.is_some() => out.push(clock),
                    _ => {}
                }
                break;
            }
            let absorbs_rest =
                unit.next().is_some_and(|next| next.is_below_second() && self.units[next as usize].is_numeric());
            let value = if absorbs_rest { duration.with_fraction(unit) } else { Decimal::from(duration.get(unit)) };
            if options.is_always_shown || !value.is_zero() {
                let width = Width::parse(options.style.as_str()).unwrap_or(Width::Short);
                let format = NumberFormatOptions {
                    style: Some(NumberStyle::Unit),
                    unit: Some(unit.singular().to_string()),
                    unit_display: Some(width),
                    digits: if absorbs_rest { self.fraction() } else { DigitOptions::default() },
                    ..NumberFormatOptions::default()
                };
                out.push(self.number(value, format, unit, &mut sign));
            }
            if absorbs_rest {
                break;
            }
        }
        out
    }

    /// Horas, minutos y segundos en cifras a partir de una unidad: `FormatNumericUnits`.
    fn clock(&self, duration: &Duration, first: DurationUnit, sign: &mut Sign) -> Vec<DurationPart> {
        use DurationUnit::{Hours, Minutes, Seconds};
        let value = |unit| match unit {
            Seconds => duration.with_fraction(Seconds),
            _ => Decimal::from(duration.get(unit)),
        };
        let is_shown = |unit| unit >= first && (self.units[unit as usize].is_always_shown || !value(unit).is_zero());
        // Unos minutos entre unas horas y unos segundos no se pueden saltar.
        let has_minutes = is_shown(Minutes) || (first <= Minutes && is_shown(Hours) && is_shown(Seconds));
        let mut out: Vec<DurationPart> = Vec::new();
        for (unit, is_shown) in [(Hours, is_shown(Hours)), (Minutes, has_minutes), (Seconds, is_shown(Seconds))] {
            if !is_shown {
                continue;
            }
            if !out.is_empty() {
                out.push(DurationPart::separator());
            }
            let mut digits = if unit == Seconds { self.fraction() } else { DigitOptions::default() };
            if self.units[unit as usize].style == DurationUnitStyle::TwoDigit {
                digits.minimum_integer_digits = Some(2.0);
            }
            let format = NumberFormatOptions {
                use_grouping: Some(UseGrouping::Never),
                digits,
                ..NumberFormatOptions::default()
            };
            out.extend(self.number(value(unit), format, unit, sign));
        }
        out
    }

    /// Los decimales de una unidad que se lleva las que siguen.
    fn fraction(&self) -> DigitOptions {
        let digits = self.fractional_digits.map(f64::from);
        DigitOptions {
            minimum_fraction_digits: Some(digits.unwrap_or(0.0)),
            maximum_fraction_digits: Some(digits.unwrap_or(9.0)),
            rounding_mode: Some(RoundingMode::Trunc),
            ..DigitOptions::default()
        }
    }

    fn number(
        &self,
        mut value: Decimal,
        mut options: NumberFormatOptions,
        unit: DurationUnit,
        sign: &mut Sign,
    ) -> Vec<DurationPart> {
        if !std::mem::take(&mut sign.is_pending) {
            options.sign_display = Some(SignDisplay::Never);
        } else if sign.is_negative && value.is_zero() {
            value = Decimal::from(-0.0);
        }
        let format =
            NumberFormat::with_locale(self.locale.clone(), options).expect("las opciones son siempre correctas");
        let parts = format.format_to_parts(&value).into_iter();
        parts.map(|Part { kind, value, .. }| DurationPart { kind, value, unit: Some(unit) }).collect()
    }

    /// El idioma elegido.
    pub fn locale(&self) -> &str {
        &self.locale.tag
    }

    /// El sistema de cifras.
    pub fn numbering_system(&self) -> &'static str {
        self.locale.numbering
    }

    /// El estilo general.
    pub fn style(&self) -> DurationStyle {
        self.style
    }

    /// Lo que ha quedado de cada unidad, de mayor a menor.
    pub fn units(&self) -> impl Iterator<Item = (DurationUnit, ResolvedDurationUnit)> {
        DurationUnit::ALL.iter().copied().zip(self.units.iter().copied())
    }

    /// Cuántos decimales se escriben, si se ha dicho.
    pub fn fractional_digits(&self) -> Option<u8> {
        self.fractional_digits
    }
}

/// El signo de toda la duración.
struct Sign {
    is_negative: bool,
    is_pending: bool,
}
