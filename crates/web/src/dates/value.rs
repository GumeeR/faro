//! El texto y el número de cada tipo de fecha (HTML §2.3.5 y §4.10.5.1.7).

use faro_intl::{DateFields, MS_PER_DAY, day, make_day};

/// Qué se elige en un campo.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Kind {
    /// Un día.
    Date,
    /// Una hora.
    Time,
    /// Un día y una hora.
    DateTime,
    /// Un mes.
    Month,
    /// Una semana.
    Week,
}

/// El último instante que admite `Date`: el 13 de septiembre de 275760.
const LAST: f64 = 8.64e15;
/// El lunes de la primera semana de 1970.
pub(super) const FIRST_WEEK: f64 = -3.0 * MS_PER_DAY;

impl Kind {
    /// El de un `<input>` de ese tipo.
    pub fn of(input_type: &str) -> Option<Kind> {
        Some(match input_type {
            "date" => Kind::Date,
            "time" => Kind::Time,
            "datetime-local" => Kind::DateTime,
            "month" => Kind::Month,
            "week" => Kind::Week,
            _ => return None,
        })
    }

    /// Y al revés.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Date => "date",
            Kind::Time => "time",
            Kind::DateTime => "datetime-local",
            Kind::Month => "month",
            Kind::Week => "week",
        }
    }

    pub fn has_date(self) -> bool {
        self != Kind::Time
    }

    pub fn has_time(self) -> bool {
        matches!(self, Kind::Time | Kind::DateTime)
    }

    /// Lo que vale un paso de `step`: segundos, días, meses o semanas.
    pub fn scale(self) -> f64 {
        match self {
            Kind::Date => MS_PER_DAY,
            Kind::Time | Kind::DateTime => 1000.0,
            Kind::Month => 1.0,
            Kind::Week => 7.0 * MS_PER_DAY,
        }
    }

    /// El paso cuando no se dice.
    pub fn default_step(self) -> f64 {
        if self.has_time() { 60_000.0 } else { self.scale() }
    }

    /// Desde dónde se cuentan los pasos.
    pub fn default_base(self) -> f64 {
        if self == Kind::Week { FIRST_WEEK } else { 0.0 }
    }

    /// Los valores extremos que se pueden escribir.
    pub fn bounds(self) -> (f64, f64) {
        match self {
            Kind::Date | Kind::DateTime => (moment(1, 1, 1), LAST),
            Kind::Time => (0.0, MS_PER_DAY - 1.0),
            Kind::Month => (months(1, 1), months(275_760, 9)),
            Kind::Week => (monday(1, 1), monday(275_760, 37)),
        }
    }
}

/// Las doce de la noche de un día. El mes empieza en uno.
fn moment(year: i64, month: i64, day: i64) -> f64 {
    make_day(year as f64, month as f64 - 1.0, day as f64) * MS_PER_DAY
}

fn months(year: i64, month: i64) -> f64 {
    ((year - 1970) * 12 + month - 1) as f64
}

/// El lunes de una semana ISO: la primera del año es la que tiene el 4 de enero.
fn monday(year: i64, week: i64) -> f64 {
    let fourth = day(moment(year, 1, 4));
    // El 1 de enero de 1970 fue jueves.
    let weekday = (fourth + 3.0).rem_euclid(7.0);
    (fourth - weekday + 7.0 * (week - 1) as f64) * MS_PER_DAY
}

/// El año y la semana ISO de un instante.
pub(super) fn week_of(time: f64) -> (i64, i64) {
    let year = DateFields::from_time(time).year;
    // Los primeros días de enero pueden ser de la última semana del año anterior, y los últimos de diciembre, de la primera del siguiente.
    let year = (year - 1..=year + 1).rev().find(|y| monday(*y, 1) <= time).unwrap_or(year);
    (year, ((time - monday(year, 1)) / (7.0 * MS_PER_DAY)).floor() as i64 + 1)
}

pub(super) fn weeks_in(year: i64) -> i64 {
    ((monday(year + 1, 1) - monday(year, 1)) / (7.0 * MS_PER_DAY)).round() as i64
}

pub(super) fn days_in(year: i64, month: i64) -> i64 {
    ((moment(year, month + 1, 1) - moment(year, month, 1)) / MS_PER_DAY).round() as i64
}

/// Los valores de las partes de una fecha, tal como se escriben. Las que no son de su tipo se quedan a cero.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) struct Fields {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub week: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    pub milli: i64,
}

impl Fields {
    /// El número de esas partes. `None` si no es una fecha: el 31 de febrero, o una que se sale de los límites.
    pub fn number(&self, kind: Kind) -> Option<f64> {
        let is_time = (0..24).contains(&self.hour)
            && (0..60).contains(&self.minute)
            && (0..60).contains(&self.second)
            && (0..1000).contains(&self.milli);
        let is_year = (1..=275_760).contains(&self.year);
        let time = || (((self.hour * 60 + self.minute) * 60 + self.second) * 1000 + self.milli) as f64;
        let date = || {
            let is_month = is_year && (1..=12).contains(&self.month);
            let is_day = is_month && (1..=days_in(self.year, self.month)).contains(&self.day);
            is_day.then(|| moment(self.year, self.month, self.day))
        };
        let number = match kind {
            Kind::Date => date()?,
            Kind::Time if is_time => time(),
            Kind::DateTime if is_time => date()? + time(),
            Kind::Month if is_year && (1..=12).contains(&self.month) => months(self.year, self.month),
            Kind::Week if is_year && (1..=weeks_in(self.year)).contains(&self.week) => monday(self.year, self.week),
            _ => return None,
        };
        let (first, last) = kind.bounds();
        (first..=last).contains(&number).then_some(number)
    }

    /// Las partes de un número, que tiene que estar dentro de los límites de su tipo.
    pub fn of(kind: Kind, number: f64) -> Fields {
        if kind == Kind::Month {
            let number = number as i64;
            return Fields {
                year: 1970 + number.div_euclid(12),
                month: number.rem_euclid(12) + 1,
                ..Fields::default()
            };
        }
        if kind == Kind::Week {
            let (year, week) = week_of(number);
            return Fields { year, week, ..Fields::default() };
        }
        let all = DateFields::from_time(number);
        Fields {
            year: all.year,
            month: i64::from(all.month) + 1,
            day: i64::from(all.day),
            week: 0,
            hour: i64::from(all.hour),
            minute: i64::from(all.minute),
            second: i64::from(all.second),
            milli: i64::from(all.millisecond),
        }
    }
}

/// Lee un texto poco a poco. No admite espacios, ni signos, ni una cifra de menos.
struct Reader<'a>(&'a str);

impl Reader<'_> {
    fn digits(&mut self, least: usize, most: usize) -> Option<i64> {
        let count = self.0.bytes().take_while(u8::is_ascii_digit).count();
        if !(least..=most).contains(&count) {
            return None;
        }
        let (own, rest) = self.0.split_at(count);
        self.0 = rest;
        own.parse().ok()
    }

    fn skip(&mut self, text: &str) -> Option<()> {
        self.0 = self.0.strip_prefix(text)?;
        Some(())
    }

    fn month(&mut self, out: &mut Fields) -> Option<()> {
        out.year = self.digits(4, 18)?;
        self.skip("-")?;
        out.month = self.digits(2, 2)?;
        Some(())
    }

    fn date(&mut self, out: &mut Fields) -> Option<()> {
        self.month(out)?;
        self.skip("-")?;
        out.day = self.digits(2, 2)?;
        Some(())
    }

    fn time(&mut self, out: &mut Fields) -> Option<()> {
        out.hour = self.digits(2, 2)?;
        self.skip(":")?;
        out.minute = self.digits(2, 2)?;
        if self.skip(":").is_none() {
            return Some(());
        }
        out.second = self.digits(2, 2)?;
        if self.skip(".").is_some() {
            let before = self.0.len();
            let read = self.digits(1, 3)?;
            out.milli = read * [100, 10, 1][before - self.0.len() - 1];
        }
        Some(())
    }
}

/// El número de un texto. `None` si no es un valor de ese tipo.
pub(crate) fn parse(kind: Kind, text: &str) -> Option<f64> {
    let mut reader = Reader(text);
    let mut out = Fields::default();
    match kind {
        Kind::Date => reader.date(&mut out)?,
        Kind::Time => reader.time(&mut out)?,
        Kind::Month => reader.month(&mut out)?,
        Kind::Week => {
            out.year = reader.digits(4, 18)?;
            reader.skip("-W")?;
            out.week = reader.digits(2, 2)?;
        }
        Kind::DateTime => {
            reader.date(&mut out)?;
            reader.skip("T").or_else(|| reader.skip(" "))?;
            reader.time(&mut out)?;
        }
    }
    reader.0.is_empty().then(|| out.number(kind)).flatten()
}

/// Cómo queda un texto al ponerlo en un campo: vacío si no vale. Solo `datetime-local` lo reescribe a su manera.
pub(crate) fn clean(kind: Kind, text: String) -> String {
    match parse(kind, &text) {
        Some(number) if kind == Kind::DateTime => write(kind, number).unwrap_or_default(),
        Some(_) => text,
        None => String::new(),
    }
}

/// El texto de un número, con los segundos y las milésimas solo si no son cero. `None` si se sale de los límites.
pub(crate) fn write(kind: Kind, number: f64) -> Option<String> {
    let number = match kind {
        // Una hora da la vuelta al llegar a la medianoche.
        Kind::Time => number.floor().rem_euclid(MS_PER_DAY),
        Kind::Month => number.round(),
        _ => number.floor(),
    };
    let (first, last) = kind.bounds();
    // Vale cualquier instante de la última semana, no solo su lunes.
    let last = if kind == Kind::Week { last + 7.0 * MS_PER_DAY - 1.0 } else { last };
    if !(first..=last).contains(&number) {
        return None;
    }
    let f = Fields::of(kind, number);
    let mut out = if kind.has_date() { format!("{:04}", f.year) } else { String::new() };
    match kind {
        Kind::Week => out += &format!("-W{:02}", f.week),
        Kind::Month => out += &format!("-{:02}", f.month),
        Kind::Date => out += &format!("-{:02}-{:02}", f.month, f.day),
        Kind::DateTime => out += &format!("-{:02}-{:02}T", f.month, f.day),
        Kind::Time => {}
    }
    if kind.has_time() {
        out += &format!("{:02}:{:02}", f.hour, f.minute);
        if f.second > 0 || f.milli > 0 {
            out += &format!(":{:02}", f.second);
        }
        if f.milli > 0 {
            let millis = format!(".{:03}", f.milli);
            // `datetime-local` escribe lo más corto que diga lo mismo.
            out += if kind == Kind::DateTime { millis.trim_end_matches('0') } else { &millis };
        }
    }
    Some(out)
}
