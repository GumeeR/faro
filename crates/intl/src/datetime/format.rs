//! El objeto `Intl.DateTimeFormat`: decide el patrón y da formato a un instante.

use super::generator::{Generator, Request, join_with, joiner};
use super::options::{
    DateTimeFormatOptions, DateTimeStyle, DefaultFields, HourCycle, NumericWidth, ResolvedDateTimeOptions,
    TextOrNumericWidth, TextWidth,
};
use super::range::Intervals;
use super::skeleton::Skeleton;
use super::writer::{Pattern, Writer};
use crate::date::{DateFields, time_clip};
use crate::locale::{Extensions, LocaleData};
use crate::parts::{Part, Parts};
use crate::{Error, Locales, TimeZone, TimeZoneStyle, check_keyword_option};
use std::sync::OnceLock;

/// `Intl.DateTimeFormat`, y también lo que hay detrás de `Date.prototype.toLocaleString` y sus hermanas.
///
/// ```
/// use faro_intl::{DateTimeFormat, DateTimeFormatOptions, DateTimeStyle, Locales};
/// let options = DateTimeFormatOptions {
///     time_zone: Some("America/Bogota".to_string()),
///     date_style: Some(DateTimeStyle::Full),
///     time_style: Some(DateTimeStyle::Short),
///     ..Default::default()
/// };
/// let format = DateTimeFormat::new(&Locales::new(&["es-CO"])?, options)?;
/// assert_eq!(format.format(1_704_484_800_000.0)?, "viernes, 5 de enero de 2024, 3:00 p. m.");
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct DateTimeFormat {
    resolved: ResolvedDateTimeOptions,
    data: LocaleData,
    pattern_text: String,
    pattern: Pattern,
    writer: Writer,
    /// El reloj con el que se han elegido los patrones, se escriba o no la hora.
    clock: HourCycle,
    /// Lo que hace falta para los intervalos: solo se prepara si se piden.
    intervals: OnceLock<Box<Intervals>>,
}

impl DateTimeFormat {
    /// El constructor de JavaScript.
    ///
    /// # Errors
    ///
    /// Los `RangeError` y `TypeError` de ECMA-402, con el texto de V8.
    pub fn new(locales: &Locales, options: DateTimeFormatOptions) -> Result<DateTimeFormat, Error> {
        DateTimeFormat::with_defaults(locales, options, DefaultFields::Format)
    }

    /// El de `toLocaleString`, `toLocaleDateString` y `toLocaleTimeString`, que se distinguen en lo que escriben si nadie pide
    /// nada.
    ///
    /// ```
    /// use faro_intl::{DateTimeFormat, DateTimeFormatOptions, DefaultFields, Locales};
    /// let options = DateTimeFormatOptions { time_zone: Some("UTC".to_string()), ..Default::default() };
    /// let format = DateTimeFormat::with_defaults(&Locales::new(&["es"])?, options, DefaultFields::DateAndTime)?;
    /// assert_eq!(format.format(0.0)?, "1/1/1970, 0:00:00");
    /// # Ok::<(), faro_intl::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Los mismos que [`DateTimeFormat::new`].
    pub fn with_defaults(
        locales: &Locales,
        options: DateTimeFormatOptions,
        defaults: DefaultFields,
    ) -> Result<DateTimeFormat, Error> {
        for (name, value) in [("calendar", &options.calendar), ("numberingSystem", &options.numbering_system)] {
            value.as_deref().map_or(Ok(()), |value| check_keyword_option(name, value))?;
        }
        let lower = |text: &Option<String>| text.as_deref().map(str::to_ascii_lowercase);
        let (calendar, numbering) = (lower(&options.calendar), lower(&options.numbering_system));
        let cycle = if options.hour12.is_some() { Some("") } else { options.hour_cycle.map(HourCycle::as_str) };
        let locale = locales.resolve(Extensions {
            calendar: Some(calendar.as_deref()),
            numbering: Some(numbering.as_deref()),
            hour_cycle: Some(cycle),
            ..Extensions::default()
        });
        let data = locale.data;
        let zone = match &options.time_zone {
            None => TimeZone::system(),
            Some(name) => TimeZone::required(name)?,
        };
        options.check_fractional_second_digits()?;
        let digits = options.fractional_second_digits.map_or(0, |n| n as usize);

        let usual = if data.get("place", "clock") == "h" { HourCycle::H12 } else { HourCycle::H23 };
        let clock = match options.hour12 {
            Some(true) => HourCycle::H12,
            Some(false) => HourCycle::H23,
            None => locale.hour_cycle.and_then(HourCycle::parse).unwrap_or(usual),
        };
        let (date_style, time_style) = (options.date_style, options.time_style);
        let [decimal, ..]: [&str; 2] = data.by_digits("symbols", locale.numbering, "");
        let request = Request { match_hour_width: true, decimal };
        let writes_hour;
        let pattern_text = if date_style.is_some() || time_style.is_some() {
            let forbidden = match defaults {
                _ if asks_for_fields(&options) => Some("option"),
                DefaultFields::Date if time_style.is_some() => Some("timeStyle"),
                DefaultFields::Time if date_style.is_some() => Some("dateStyle"),
                _ => None,
            };
            if let Some(option) = forbidden {
                return Err(Error::type_error(format!("Invalid option : {option}")));
            }
            writes_hour = time_style.is_some();
            style_pattern(data, date_style, time_style, clock, request)
        } else {
            let skeleton = skeleton_for(&options, digits, clock, defaults);
            writes_hour = skeleton.contains(clock.letter());
            // Si la hora no se pide, sino que la añade el método, V8 no llega a cambiar la medianoche: `h11` sale como `h12`.
            let written = match clock.is_12_hour() {
                _ if options.hour.is_some() => clock,
                true => HourCycle::H12,
                false => HourCycle::H23,
            };
            with_hour_letter(&Generator::of(data).best_pattern(&skeleton, request), written)
        };
        let resolved = ResolvedDateTimeOptions {
            locale: locale.tag,
            calendar: locale.calendar,
            numbering_system: locale.numbering,
            time_zone: zone.id().to_string(),
            hour_cycle: writes_hour.then_some(clock),
            date_style,
            time_style,
            ..fields_of(&pattern_text, date_style.is_some() || time_style.is_some())
        };
        Ok(DateTimeFormat {
            data,
            pattern: Pattern::parse(&pattern_text),
            pattern_text,
            writer: Writer::new(data, locale.numbering, zone),
            clock,
            intervals: OnceLock::new(),
            resolved,
        })
    }

    /// Las opciones que han quedado.
    pub fn resolved(&self) -> &ResolvedDateTimeOptions {
        &self.resolved
    }

    /// El instante en texto.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no es una fecha válida.
    pub fn format(&self, time: f64) -> Result<String, Error> {
        let time = valid(time)?;
        let mut out = String::with_capacity(48);
        self.writer.write(&self.pattern, time, &self.local(time), &mut out);
        Ok(out)
    }

    /// El instante en trozos.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no es una fecha válida.
    pub fn format_to_parts(&self, time: f64) -> Result<Vec<Part>, Error> {
        let time = valid(time)?;
        let mut out = Parts::new();
        self.writer.write(&self.pattern, time, &self.local(time), &mut out);
        Ok(out.into_raw())
    }

    /// `formatRange`. Si los dos extremos se escriben igual, sale uno solo.
    ///
    /// ```
    /// use faro_intl::{DateTimeFormat, DateTimeFormatOptions, DateTimeStyle, Locales, MS_PER_DAY};
    /// let options = DateTimeFormatOptions {
    ///     time_zone: Some("UTC".to_string()),
    ///     date_style: Some(DateTimeStyle::Long),
    ///     ..Default::default()
    /// };
    /// let format = DateTimeFormat::new(&Locales::new(&["es-CO"])?, options)?;
    /// assert_eq!(format.format_range(0.0, 4.0 * MS_PER_DAY)?, "1–5 de enero de 1970");
    /// # Ok::<(), faro_intl::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Un `RangeError` si alguno no es una fecha válida.
    pub fn format_range(&self, start: f64, end: f64) -> Result<String, Error> {
        Ok(self.format_range_to_parts(start, end)?.into_iter().map(|p| p.value).collect())
    }

    /// `formatRangeToParts`.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si alguno no es una fecha válida.
    pub fn format_range_to_parts(&self, start: f64, end: f64) -> Result<Vec<Part>, Error> {
        let (start, end) = (valid(start)?, valid(end)?);
        let intervals = self.intervals.get_or_init(|| {
            let skeleton = Skeleton::of(&self.pattern_text).text();
            Box::new(Intervals::new(self.data, &skeleton, self.clock, self.resolved.numbering_system))
        });
        match intervals.format(&self.writer, start, end) {
            Some(parts) => Ok(parts),
            None => self.format_to_parts(start),
        }
    }

    fn local(&self, time: f64) -> DateFields {
        DateFields::from_time(self.writer.zone.to_local(time))
    }
}

fn valid(time: f64) -> Result<f64, Error> {
    let time = time_clip(time);
    if time.is_nan() { Err(Error::range("Invalid time value")) } else { Ok(time) }
}

/// Si se pide algún campo suelto, que no se puede mezclar con los estilos.
fn asks_for_fields(o: &DateTimeFormatOptions) -> bool {
    has_date_field(o) || has_time_field(o) || o.era.is_some() || o.time_zone_name.is_some()
}

fn has_date_field(o: &DateTimeFormatOptions) -> bool {
    o.weekday.is_some() || o.year.is_some() || o.month.is_some() || o.day.is_some()
}

fn has_time_field(o: &DateTimeFormatOptions) -> bool {
    let digits = [o.hour, o.minute, o.second];
    o.day_period.is_some() || o.fractional_second_digits.is_some() || digits.iter().any(Option::is_some)
}

/// Cuántas letras tiene en un patrón cada manera de escribir el mes, de más a menos.
const MONTH_WIDTHS: [(usize, TextOrNumericWidth); 5] = [
    (5, TextOrNumericWidth::Narrow),
    (4, TextOrNumericWidth::Long),
    (3, TextOrNumericWidth::Short),
    (2, TextOrNumericWidth::TwoDigit),
    (1, TextOrNumericWidth::Numeric),
];

/// Lo que se pide, en letras de patrón. Si no se pide nada, lo que toque por defecto.
fn skeleton_for(o: &DateTimeFormatOptions, fraction: usize, clock: HourCycle, defaults: DefaultFields) -> String {
    let (date, time) = (has_date_field(o), has_time_field(o));
    let numeric = Some(NumericWidth::Numeric);
    let (add_date, add_time) = match defaults {
        DefaultFields::Format => (!date && !time, false),
        DefaultFields::DateAndTime => (!date && !time, !date && !time),
        DefaultFields::Date => (!date, false),
        DefaultFields::Time => (false, !time),
    };
    let pick = |value: Option<NumericWidth>, add: bool| if add { numeric } else { value };
    let month = if add_date { Some(TextOrNumericWidth::Numeric) } else { o.month };

    let mut out = String::with_capacity(16);
    let mut put = |letter: char, length: usize| out.extend(std::iter::repeat_n(letter, length));
    let text = |width: Option<TextWidth>, short: usize| match width {
        Some(TextWidth::Narrow) => 5,
        Some(TextWidth::Long) => 4,
        Some(TextWidth::Short) => short,
        None => 0,
    };
    let digits = |width: Option<NumericWidth>| match width {
        Some(NumericWidth::TwoDigit) => 2,
        Some(NumericWidth::Numeric) => 1,
        None => 0,
    };
    put('E', text(o.weekday, 3));
    put('G', text(o.era, 3));
    put('y', digits(pick(o.year, add_date)));
    put('M', month.and_then(|m| MONTH_WIDTHS.iter().find(|(_, w)| *w == m)).map_or(0, |(n, _)| *n));
    put('d', digits(pick(o.day, add_date)));
    put('B', text(o.day_period, 1));
    put(clock.letter(), digits(pick(o.hour, add_time)));
    put('m', digits(pick(o.minute, add_time)));
    put('s', digits(pick(o.second, add_time)));
    put('S', fraction);
    match o.time_zone_name {
        Some(TimeZoneStyle::Long) => put('z', 4),
        Some(TimeZoneStyle::Short) => put('z', 1),
        Some(TimeZoneStyle::LongOffset) => put('O', 4),
        Some(TimeZoneStyle::ShortOffset) => put('O', 1),
        Some(TimeZoneStyle::LongGeneric) => put('v', 4),
        Some(TimeZoneStyle::ShortGeneric) => put('v', 1),
        None => {}
    }
    out
}

/// El patrón de `dateStyle` y `timeStyle`.
fn style_pattern(
    data: LocaleData,
    date: Option<DateTimeStyle>,
    time: Option<DateTimeStyle>,
    clock: HourCycle,
    request: Request,
) -> String {
    let styles: [&str; 8] = data.fields("calendar", "styles");
    let date = date.map(|s| s as usize);
    let time = time.map(|s| styles[s as usize]);
    let pattern = match (date, time) {
        (Some(d), Some(t)) => join_with(joiner(data, d), styles[4 + d], t),
        (Some(d), None) => return styles[4 + d].to_string(),
        (None, t) => t.unwrap_or_default().to_string(),
    };
    if pattern == with_hour_letter(&pattern, clock) {
        return pattern;
    }
    // Pedir un reloj distinto del habitual cambia más que una letra: quita o pone «p. m.». Se busca otro patrón con los campos de
    // este.
    let skeleton: String = Skeleton::of(&pattern)
        .text()
        .chars()
        .filter(|c| !matches!(c, 'a' | 'b' | 'B'))
        .map(|c| if matches!(c, 'h' | 'H' | 'K' | 'k') { clock.letter() } else { c })
        .collect();
    with_hour_letter(&Generator::of(data).best_pattern(&skeleton, request), clock)
}

/// Pone la letra del reloj donde el patrón lleve la de cualquier otro.
pub(super) fn with_hour_letter(pattern: &str, clock: HourCycle) -> String {
    let mut out = String::with_capacity(pattern.len() + 1);
    let (mut quoted, mut last) = (false, '\0');
    for c in pattern.chars() {
        quoted ^= c == '\'';
        if !quoted && matches!(c, 'h' | 'H' | 'K' | 'k') {
            // Un día pegado a la hora se leería como un número de cuatro cifras.
            if last == 'd' {
                out.push(' ');
            }
            out.push(clock.letter());
        } else {
            out.push(c);
        }
        last = c;
    }
    out
}

/// Los campos que anuncia `resolvedOptions`. V8 busca las letras en el patrón sin mirar si van entre comillas, y por eso en español
/// un «enero de 2024» dice que también lleva el día: la `d` es la de «de».
fn fields_of(pattern: &str, has_style: bool) -> ResolvedDateTimeOptions {
    fn find<T: Copy>(pattern: &str, candidates: &[(&str, T)]) -> Option<T> {
        candidates.iter().find(|(letters, _)| pattern.contains(letters)).map(|(_, value)| *value)
    }
    let mut out = ResolvedDateTimeOptions {
        locale: String::new(),
        calendar: "",
        numbering_system: "",
        time_zone: String::new(),
        hour_cycle: None,
        weekday: None,
        era: None,
        year: None,
        month: None,
        day: None,
        day_period: None,
        hour: None,
        minute: None,
        second: None,
        fractional_second_digits: None,
        time_zone_name: None,
        date_style: None,
        time_style: None,
    };
    if has_style {
        return out;
    }
    let number = |two: &str, one: &str| find(pattern, &[(two, NumericWidth::TwoDigit), (one, NumericWidth::Numeric)]);
    let text = |letter: &str| {
        let widths = [(5, TextWidth::Narrow), (4, TextWidth::Long), (3, TextWidth::Short)];
        widths.into_iter().find(|(n, _)| pattern.contains(&letter.repeat(*n))).map(|(_, w)| w)
    };
    out.weekday = text("E").or_else(|| text("c"));
    out.era = text("G").or_else(|| find(pattern, &[("G", TextWidth::Short)]));
    out.year = number("yy", "y");
    out.month = ["M", "L"]
        .into_iter()
        .find_map(|m| MONTH_WIDTHS.iter().find(|(n, _)| pattern.contains(&m.repeat(*n))).map(|(_, width)| *width));
    out.day = number("dd", "d");
    out.day_period = text("B").or_else(|| find(pattern, &[("B", TextWidth::Short)]));
    out.hour = number("HH", "H").or(number("hh", "h")).or(number("kk", "k")).or(number("KK", "K"));
    out.minute = number("mm", "m");
    out.second = number("ss", "s");
    let fraction = pattern.chars().filter(|c| *c == 'S').count().min(3);
    out.fractional_second_digits = (fraction > 0).then_some(fraction as u8);
    out.time_zone_name = find(
        pattern,
        &[
            ("zzzz", TimeZoneStyle::Long),
            ("z", TimeZoneStyle::Short),
            ("OOOO", TimeZoneStyle::LongOffset),
            ("O", TimeZoneStyle::ShortOffset),
            ("vvvv", TimeZoneStyle::LongGeneric),
            ("v", TimeZoneStyle::ShortGeneric),
        ],
    );
    out
}
