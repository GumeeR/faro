//! Escribe un instante según un patrón: la parte de `SimpleDateFormat` que se usa desde JavaScript.

use super::skeleton::{Field, Token, tokens, unquote};
use crate::date::{DateFields, civil_from_days, days_from_civil};
use crate::locale::{Digits, LocaleData};
use crate::parts::{PartKind, Sink};
use crate::tz::names::ZoneNames;
use crate::{TimeZone, TimeZoneStyle};
use std::sync::Arc;

/// Un patrón ya partido.
#[derive(Debug, Clone)]
pub(super) struct Pattern {
    pieces: Vec<Piece>,
    has_minute: bool,
    has_second: bool,
}

#[derive(Debug, Clone)]
enum Piece {
    Literal(String),
    Field(char, usize),
}

impl Pattern {
    pub fn parse(pattern: &str) -> Pattern {
        let pieces = tokens(pattern).map(|token| match token {
            Token::Literal(text) => Piece::Literal(spaces_as_v8(&unquote(text))),
            Token::Field(letter, length) => Piece::Field(letter, length),
        });
        let has = |wanted| tokens(pattern).any(|t| matches!(t, Token::Field(letter, _) if letter == wanted));
        Pattern { pieces: pieces.collect(), has_minute: has('m'), has_second: has('s') }
    }
}

/// V8 cambia el espacio fino que CLDR pone antes de «PM» por uno normal, porque rompía a quien leía estos textos con programas.
fn spaces_as_v8(text: &str) -> String {
    text.replace('\u{202f}', " ")
}

/// Los nombres y las cifras de un idioma, y la zona en la que se cuenta.
#[derive(Debug, Clone)]
pub(super) struct Writer {
    pub zone: Arc<TimeZone>,
    data: LocaleData,
    digits: Digits,
    zone_names: ZoneNames,
    months: [Names<12>; 2],
    days: [Names<7>; 2],
    /// Qué periodo es cada hora, y sus nombres. `None` si el idioma solo distingue antes y después de mediodía.
    periods: Option<Periods>,
}

/// Nombres en los tres anchos de CLDR: completo, abreviado y de una letra.
type Names<const N: usize> = [[&'static str; N]; 3];

#[derive(Debug, Clone)]
struct Periods {
    by_hour: &'static [u8],
    has_noon: bool,
    names: Names<9>,
}

const NOON: usize = 0;

/// Las tres maneras de escribir un nombre, por el número de letras del patrón.
const WIDTHS: [&str; 3] = ["wide", "abbreviated", "narrow"];

fn width_index(length: usize) -> usize {
    match length {
        4 => 0,
        5 => 2,
        _ => 1,
    }
}

impl Writer {
    pub fn new(data: LocaleData, numbering: &str, zone: Arc<TimeZone>) -> Writer {
        let uses = ["format", "stand-alone"];
        let [by_hour, noon]: [&str; 2] = data.fields("calendar", "day-periods");
        Writer {
            zone,
            data,
            digits: Digits::of(numbering),
            zone_names: ZoneNames::new(data, numbering),
            months: uses.map(|u| names(data, &format!("month/{u}"))),
            days: uses.map(|u| names(data, &format!("day/{u}"))),
            periods: (by_hour.len() == 24).then(|| Periods {
                by_hour: by_hour.as_bytes(),
                has_noon: !noon.is_empty(),
                names: names(data, "period/format"),
            }),
        }
    }

    /// Escribe el instante `time`, cuyos campos locales son `fields`.
    pub fn write(&self, pattern: &Pattern, time: f64, fields: &DateFields, out: &mut impl Sink) {
        for piece in &pattern.pieces {
            match piece {
                Piece::Literal(text) => out.push(PartKind::Literal, text),
                Piece::Field(letter, length) => self.write_field(pattern, *letter, *length, time, fields, out),
            }
        }
    }

    fn write_field(
        &self,
        pattern: &Pattern,
        letter: char,
        length: usize,
        time: f64,
        f: &DateFields,
        out: &mut impl Sink,
    ) {
        let Some(field) = Field::of(letter) else {
            return;
        };
        let twelve = f.hour % 12;
        match field {
            Field::Era => {
                let eras: [&str; 2] = self.data.fields("calendar", &format!("era/{}", WIDTHS[width_index(length)]));
                out.push(PartKind::Era, eras[usize::from(f.year > 0)]);
            }
            Field::Year if letter == 'Y' => {
                let year = self.week_year(f);
                let sign = if year < 0 { "-" } else { "" };
                out.push(PartKind::Year, sign);
                let year = year.unsigned_abs() as u32;
                self.number(PartKind::Year, if length == 2 { year % 100 } else { year }, length, out);
            }
            Field::Year => {
                // El año antes del 1 es el 1 a. C.
                let year = if f.year > 0 { f.year } else { 1 - f.year } as u32;
                self.number(PartKind::Year, if length == 2 { year % 100 } else { year }, length, out);
            }
            Field::Month if length < 3 => self.number(PartKind::Month, u32::from(f.month) + 1, length, out),
            Field::Month => {
                let names = &self.months[usize::from(letter == 'L')][width_index(length)];
                out.push(PartKind::Month, names[usize::from(f.month)]);
            }
            Field::Weekday => {
                let names = &self.days[usize::from(letter == 'c')][width_index(length)];
                out.push(PartKind::Weekday, names[usize::from(f.weekday)]);
            }
            Field::Day => self.number(PartKind::Day, u32::from(f.day), length, out),
            Field::DayPeriod => out.push(PartKind::DayPeriod, &spaces_as_v8(self.period(pattern, letter, length, f))),
            Field::Hour => {
                let hour = match letter {
                    'K' => twelve,
                    'h' if twelve == 0 => 12,
                    'h' => twelve,
                    'k' if f.hour == 0 => 24,
                    _ => f.hour,
                };
                self.number(PartKind::Hour, u32::from(hour), length, out);
            }
            Field::Minute => self.number(PartKind::Minute, u32::from(f.minute), length, out),
            Field::Second => self.number(PartKind::Second, u32::from(f.second), length, out),
            Field::FractionalSecond => {
                let shown = length.min(3);
                let value = u32::from(f.millisecond) / 10_u32.pow(3 - shown as u32);
                self.number(PartKind::FractionalSecond, value, shown, out);
            }
            Field::Zone => {
                let style = match (letter, length) {
                    ('z', 4) => TimeZoneStyle::Long,
                    ('z', _) => TimeZoneStyle::Short,
                    ('O', 4) => TimeZoneStyle::LongOffset,
                    ('O', _) => TimeZoneStyle::ShortOffset,
                    (_, 4) => TimeZoneStyle::LongGeneric,
                    _ => TimeZoneStyle::ShortGeneric,
                };
                let mut name = String::with_capacity(32);
                self.zone_names.format(&mut name, &self.zone, time, style);
                out.push(PartKind::TimeZoneName, &spaces_as_v8(&name));
            }
        }
    }

    /// Un número con ceros delante hasta `length` cifras.
    fn number(&self, kind: PartKind, value: u32, length: usize, out: &mut impl Sink) {
        let mut text = [0_u8; 64];
        let mut start = text.len();
        let mut rest = value;
        let mut written = 0;
        while rest > 0 || written < length.max(1) {
            let digit = self.digits.get((rest % 10) as u8);
            start -= digit.len_utf8();
            digit.encode_utf8(&mut text[start..]);
            rest /= 10;
            written += 1;
        }
        // Son caracteres enteros, escritos de atrás adelante.
        out.push(kind, std::str::from_utf8(&text[start..]).unwrap_or_default());
    }

    /// El año al que pertenece la semana de una fecha. CLDR lo usa —seguramente sin querer— en algún patrón con era.
    fn week_year(&self, f: &DateFields) -> i64 {
        let [first_day, minimum]: [&str; 2] = self.data.fields("place", "week");
        // CLDR numera los días desde el domingo, que es el 1.
        let first_day = first_day.parse().map_or(0, |d: i64| d - 1);
        let minimum: i64 = minimum.parse().unwrap_or(1);
        // La semana es del año en el que tiene al menos `minimum` días.
        let since_start = (i64::from(f.weekday) - first_day).rem_euclid(7);
        let today = days_from_civil(f.year, i64::from(f.month), i64::from(f.day));
        let decisive = today - since_start + 7 - minimum;
        civil_from_days(decisive).0
    }

    /// «p. m.», o «de la tarde» con la letra `B`.
    fn period(&self, pattern: &Pattern, letter: char, length: usize, f: &DateFields) -> &'static str {
        let width = width_index(length);
        if letter == 'B'
            && let Some(periods) = &self.periods
        {
            let names = &periods.names[width];
            let by_hour = names[usize::from(periods.by_hour[usize::from(f.hour)] - b'0')];
            // El mediodía tiene nombre, salvo que se vea que son las 12:30.
            let shows_past = pattern.has_minute && f.minute != 0 || pattern.has_second && f.second != 0;
            let is_noon = f.hour == 12 && periods.has_noon && !shows_past && !names[NOON].is_empty();
            let found = if is_noon { names[NOON] } else { by_hour };
            if !found.is_empty() {
                return found;
            }
        }
        let names: [&str; 2] = self.data.fields("calendar", ["ampm/wide", "ampm/abbreviated", "ampm/narrow"][width]);
        names[usize::from(f.hour >= 12)]
    }
}

/// Los nombres en los tres anchos. Los que falten en uno son los del anterior.
fn names<const N: usize>(data: LocaleData, prefix: &str) -> Names<N> {
    let mut out = WIDTHS.map(|w| data.fields::<N>("calendar", &format!("{prefix}/{w}")));
    for i in 0..N {
        for (width, fallback) in [(0, 1), (1, 0), (2, 1)] {
            if out[width][i].is_empty() {
                out[width][i] = out[fallback][i];
            }
        }
    }
    out
}
