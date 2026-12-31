//! De fecha a texto, con las formas fijas de `Date.prototype`.

use super::math::{DateFields, days_from_civil, make_date, time_within_day};
use crate::locale::Extensions;
use crate::tz::names::ZoneNames;
use crate::{Locales, TimeZone};
use std::fmt::Write;

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `toISOString`: `None` si la fecha no es válida, y entonces JavaScript lanza un `RangeError` («Invalid time value»).
///
/// ```
/// use faro_intl::to_iso_string;
/// assert_eq!(to_iso_string(0.0).as_deref(), Some("1970-01-01T00:00:00.000Z"));
/// assert_eq!(to_iso_string(-8.64e15).as_deref(), Some("-271821-04-20T00:00:00.000Z"));
/// assert_eq!(to_iso_string(f64::NAN), None);
/// ```
pub fn to_iso_string(time: f64) -> Option<String> {
    if !time.is_finite() {
        return None;
    }
    let f = DateFields::from_time(time);
    let mut out = String::with_capacity(27);
    let year = match f.year {
        0..=9999 => write!(out, "{:04}", f.year),
        year => write!(out, "{year:+07}"),
    };
    let rest = write!(
        out,
        "-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        f.month + 1,
        f.day,
        f.hour,
        f.minute,
        f.second,
        f.millisecond
    );
    debug_assert!(year.is_ok() && rest.is_ok(), "escribir en un `String` no falla");
    Some(out)
}

/// `toUTCString`: `Thu, 01 Jan 1970 00:00:00 GMT`.
pub fn to_utc_string(time: f64) -> String {
    if !time.is_finite() {
        return "Invalid Date".to_string();
    }
    let f = DateFields::from_time(time);
    let (day, month) = (DAYS[usize::from(f.weekday)], MONTHS[usize::from(f.month)]);
    format!("{day}, {:02} {month} {} {} GMT", f.day, year_text(f.year), clock(&f))
}

fn year_text(year: i64) -> String {
    format!("{}{:04}", if year < 0 { "-" } else { "" }, year.unsigned_abs())
}

fn clock(f: &DateFields) -> String {
    format!("{:02}:{:02}:{:02}", f.hour, f.minute, f.second)
}

/// Con qué instante decide V8 si el nombre de la zona es el de verano. Fuera del intervalo de los relojes de 32 bits usa la misma
/// fecha de un año entre 2008 y 2037 con el mismo calendario, así que `new Date(1959, 7, 1)` dice en Madrid «hora de verano».
fn equivalent_time(time: f64) -> f64 {
    if (0.0..=f64::from(i32::MAX) * 1000.0).contains(&time) {
        return time;
    }
    let f = DateFields::from_time(time);
    let new_year = days_from_civil(f.year, 0, 1);
    let is_leap = days_from_civil(f.year + 1, 0, 1) - new_year == 366;
    // El calendario se repite cada 28 años, y cada día de la semana en que puede empezar un año está a 12 del siguiente.
    let recent = if is_leap { 1956 } else { 1967 } + ((new_year + 4).rem_euclid(7) * 12) % 28;
    let year = 2008 + (recent + 3 * 28 - 2008) % 28;
    make_date(days_from_civil(year, i64::from(f.month), i64::from(f.day)) as f64, time_within_day(time))
}

/// `toString`, `toDateString` y `toTimeString`: hora local, en inglés, con el nombre de la zona en el idioma del navegador.
///
/// ```
/// use faro_intl::{DateText, Locales, TimeZone};
/// let zone = TimeZone::get("America/Bogota").expect("está en el sistema");
/// let text = DateText { zone: &zone, locales: &Locales::new(&["es-CO"])?, now: 1.7e12 };
/// assert_eq!(text.date_and_time(0.0), "Wed Dec 31 1969 19:00:00 GMT-0500 (hora estándar de Colombia)");
/// assert_eq!(text.date(0.0), "Wed Dec 31 1969");
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone, Copy)]
pub struct DateText<'a> {
    /// La zona del navegador.
    pub zone: &'a TimeZone,
    /// El idioma del navegador.
    pub locales: &'a Locales,
    /// El instante actual: el nombre es el que la zona tiene hoy.
    pub now: f64,
}

impl DateText<'_> {
    /// `toString`.
    pub fn date_and_time(&self, time: f64) -> String {
        self.with_fields(time, |f| format!("{} {}", self.date_part(f), self.time_part(f, time)))
    }

    /// `toDateString`.
    pub fn date(&self, time: f64) -> String {
        self.with_fields(time, |f| self.date_part(f))
    }

    /// `toTimeString`.
    pub fn time(&self, time: f64) -> String {
        self.with_fields(time, |f| self.time_part(f, time))
    }

    fn with_fields(&self, time: f64, write: impl Fn(&DateFields) -> String) -> String {
        if !time.is_finite() {
            return "Invalid Date".to_string();
        }
        write(&DateFields::from_time(self.zone.to_local(time)))
    }

    fn date_part(&self, f: &DateFields) -> String {
        let (day, month) = (DAYS[usize::from(f.weekday)], MONTHS[usize::from(f.month)]);
        format!("{day} {month} {:02} {}", f.day, year_text(f.year))
    }

    fn time_part(&self, f: &DateFields, time: f64) -> String {
        let state = self.zone.state(time);
        // Los segundos de las horas solares del siglo XIX no caben en este formato: se pierden.
        let minutes = state.offset.unsigned_abs() / 60;
        let sign = if state.offset < 0 { '-' } else { '+' };
        let data = self.locales.resolve(Extensions::default()).data;
        let name_state = self.zone.state(equivalent_time(time));
        let name = ZoneNames::new(data, "latn").long_name(self.zone, name_state, self.now);
        format!("{} GMT{sign}{:02}{:02} ({name})", clock(f), minutes / 60, minutes % 60)
    }
}
