//! En qué orden van las partes de una fecha y cómo se escribe cada una, según el idioma.

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::rc::Rc;

use faro_intl::{
    DateTimeFormat, DateTimeFormatOptions, LanguageTag, Locales, NumericWidth, Part, PartKind, TextOrNumericWidth,
};

use super::Kind;
use crate::languages::Languages;

/// Una parte que se puede cambiar por separado.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Unit {
    Day,
    /// En cifras, o con su nombre en los campos de meses.
    Month,
    Year,
    Week,
    Hour,
    Minute,
    Second,
    Milli,
    /// «a. m.» o «p. m.».
    Meridiem,
}

/// Un trozo de lo que se ve en el campo.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Piece {
    /// Algo que se escribe tal cual entre dos partes.
    Text(Rc<str>),
    /// Una parte.
    Unit(Unit),
}

/// Cómo se escribe un tipo de fecha.
#[derive(Debug)]
pub(crate) struct Pattern {
    pub kind: Kind,
    pub pieces: Vec<Piece>,
    /// Los nombres de los meses, si se escriben con letras.
    pub months: Vec<String>,
    /// Los de las dos mitades del día, si las horas van de doce en doce.
    pub halves: Vec<String>,
    /// Día, mes y año sin nada puesto.
    blanks: [&'static str; 3],
    /// Primera hora de la mañana con el reloj de doce: las doce o las cero.
    pub starts_at_zero: bool,
}

/// Lo que se ve en el día, el mes y el año vacíos.
fn blanks(language: &str) -> [&'static str; 3] {
    match language {
        "es" | "pt" => ["dd", "mm", "aaaa"],
        "fr" => ["jj", "mm", "aaaa"],
        "de" => ["tt", "mm", "jjjj"],
        "it" => ["gg", "mm", "aaaa"],
        _ => ["dd", "mm", "yyyy"],
    }
}

/// La palabra que va delante del número de la semana.
fn week_word(language: &str) -> &'static str {
    match language {
        "es" | "pt" => "Semana ",
        "fr" => "Semaine ",
        "de" => "Woche ",
        "it" => "Settimana ",
        _ => "Week ",
    }
}

impl Pattern {
    /// El de un idioma. `has_seconds` y `has_millis` añaden las partes que casi nunca se ven.
    pub fn new(tag: &str, kind: Kind, has_seconds: bool, has_millis: bool) -> Pattern {
        let tag = LanguageTag::parse(tag).ok();
        let language = tag.as_ref().map_or("en", LanguageTag::language).to_owned();
        let locales = tag.map_or_else(Locales::default, |tag| Locales::default().with_default(tag));
        let parts = |options: DateTimeFormatOptions, time: f64| -> Vec<Part> {
            let options = DateTimeFormatOptions { time_zone: Some("UTC".to_owned()), ..options };
            let format = DateTimeFormat::new(&locales, options).ok();
            format.and_then(|format| format.format_to_parts(time).ok()).unwrap_or_default()
        };
        let two = Some(NumericWidth::TwoDigit);
        let mut options = DateTimeFormatOptions::default();
        match kind {
            Kind::Date | Kind::DateTime => {
                options.day = two;
                options.month = Some(TextOrNumericWidth::TwoDigit);
                options.year = Some(NumericWidth::Numeric);
            }
            Kind::Month => {
                options.month = Some(TextOrNumericWidth::Long);
                options.year = Some(NumericWidth::Numeric);
            }
            Kind::Week | Kind::Time => {}
        }
        if kind.has_time() {
            (options.hour, options.minute) = (two, two);
            options.second = two.filter(|_| has_seconds || has_millis);
            options.fractional_second_digits = has_millis.then_some(3.0);
        }
        let mut pieces = Vec::new();
        if kind == Kind::Week {
            pieces = vec![
                Piece::Text(week_word(&language).into()),
                Piece::Unit(Unit::Week),
                Piece::Text(", ".into()),
                Piece::Unit(Unit::Year),
            ];
        } else {
            for part in parts(options.clone(), 0.0) {
                let unit = match part.kind {
                    PartKind::Day => Unit::Day,
                    PartKind::Month => Unit::Month,
                    PartKind::Year => Unit::Year,
                    PartKind::Hour => Unit::Hour,
                    PartKind::Minute => Unit::Minute,
                    PartKind::Second => Unit::Second,
                    PartKind::FractionalSecond => Unit::Milli,
                    PartKind::DayPeriod => Unit::Meridiem,
                    _ => {
                        pieces.push(Piece::Text(part.value.as_str().into()));
                        continue;
                    }
                };
                pieces.push(Piece::Unit(unit));
            }
        }
        const HOUR: f64 = 3_600_000.0;
        let find = |parts: Vec<Part>, kind: PartKind| parts.into_iter().find(|part| part.kind == kind).map(|p| p.value);
        let has_halves = pieces.contains(&Piece::Unit(Unit::Meridiem));
        let halves = if has_halves {
            let half = |hour: f64| find(parts(options.clone(), hour * HOUR), PartKind::DayPeriod).unwrap_or_default();
            vec![half(9.0), half(15.0)]
        } else {
            Vec::new()
        };
        let months = if kind == Kind::Month {
            let name = |month: i32| {
                // A mitad de cada mes: treinta días y medio por mes no se salen de él en un año.
                let time = (f64::from(month) * 30.5 + 14.0) * 24.0 * HOUR;
                find(parts(options.clone(), time), PartKind::Month).unwrap_or_default()
            };
            (0..12).map(name).collect()
        } else {
            Vec::new()
        };
        let midnight = if has_halves { find(parts(options, 0.0), PartKind::Hour) } else { None };
        Pattern {
            kind,
            pieces,
            months,
            halves,
            blanks: blanks(&language),
            starts_at_zero: midnight.is_some_and(|hour| hour.trim_start_matches('0').is_empty()),
        }
    }

    /// Las partes que se pueden cambiar, en orden.
    pub fn units(&self) -> impl DoubleEndedIterator<Item = Unit> + '_ {
        self.pieces.iter().filter_map(|piece| match piece {
            Piece::Unit(unit) => Some(*unit),
            Piece::Text(_) => None,
        })
    }

    /// Lo que se ve en una parte vacía.
    pub fn blank(&self, unit: Unit) -> String {
        let dashes = |list: &[String]| "-".repeat(list.iter().map(|name| name.chars().count()).max().unwrap_or(2));
        let has_day = matches!(self.kind, Kind::Date | Kind::DateTime);
        match unit {
            Unit::Day => self.blanks[0].to_owned(),
            Unit::Month if has_day => self.blanks[1].to_owned(),
            Unit::Month => dashes(&self.months),
            Unit::Year if has_day => self.blanks[2].to_owned(),
            Unit::Year => "----".to_owned(),
            Unit::Milli => "---".to_owned(),
            Unit::Meridiem => dashes(&self.halves),
            Unit::Week | Unit::Hour | Unit::Minute | Unit::Second => "--".to_owned(),
        }
    }

    /// Lo que se ve en una parte con un valor.
    pub fn text(&self, unit: Unit, value: i64) -> String {
        let name = |list: &[String], at: i64| usize::try_from(at).ok().and_then(|at| list.get(at)).cloned();
        match unit {
            Unit::Month if !self.months.is_empty() => name(&self.months, value - 1).unwrap_or_default(),
            Unit::Meridiem => name(&self.halves, value).unwrap_or_default(),
            Unit::Year => format!("{value:04}"),
            Unit::Milli => format!("{value:03}"),
            _ => format!("{value:02}"),
        }
    }
}

/// Los que ya se han usado: prepararlos cuesta más que usarlos.
#[derive(Default, Debug)]
pub(crate) struct Patterns {
    languages: Languages,
    known: RefCell<HashMap<(Kind, bool, bool), Rc<Pattern>>>,
}

impl Patterns {
    pub fn new(languages: Languages) -> Patterns {
        Patterns { languages, known: RefCell::default() }
    }

    pub fn get(&self, kind: Kind, has_seconds: bool, has_millis: bool) -> Rc<Pattern> {
        let mut known = self.known.borrow_mut();
        let new = || Rc::new(Pattern::new(self.languages.first(), kind, has_seconds, has_millis));
        known.entry((kind, has_seconds, has_millis)).or_insert_with(new).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(tag: &str, kind: Kind, has_seconds: bool) -> String {
        let pattern = Pattern::new(tag, kind, has_seconds, false);
        let piece = |piece: &Piece| match piece {
            Piece::Text(text) => text.to_string(),
            Piece::Unit(unit) => pattern.blank(*unit),
        };
        pattern.pieces.iter().map(piece).collect()
    }

    #[test]
    fn cada_idioma_ordena_las_partes_a_su_manera() {
        let dates = ["es-ES", "en-US", "en-GB", "de", "fr", "it", "pt-BR"].map(|tag| shown(tag, Kind::Date, false));
        let wanted = ["dd/mm/aaaa", "mm/dd/yyyy", "dd/mm/yyyy", "tt.mm.jjjj", "jj/mm/aaaa", "gg/mm/aaaa", "dd/mm/aaaa"];
        assert_eq!(dates, wanted);
        assert_eq!(shown("es-ES", Kind::Time, false), "--:--");
        assert_eq!(shown("es-ES", Kind::Time, true), "--:--:--");
        assert_eq!(shown("en-US", Kind::Time, false).replace('\u{202f}', " "), "--:-- --");
        assert_eq!(shown("es-ES", Kind::DateTime, false), "dd/mm/aaaa, --:--");
        assert_eq!(shown("es-ES", Kind::Month, false), "---------- de ----");
        assert_eq!(shown("es-ES", Kind::Week, false), "Semana --, ----");
    }

    #[test]
    fn los_meses_y_las_mitades_del_dia_tienen_nombre() {
        let months = Pattern::new("es-ES", Kind::Month, false, false);
        assert_eq!((months.text(Unit::Month, 1), months.text(Unit::Month, 12)), ("enero".into(), "diciembre".into()));
        assert_eq!(months.months.iter().collect::<faro_base::hash::HashSet<_>>().len(), 12);
        let time = Pattern::new("en-US", Kind::Time, false, false);
        assert_eq!((time.halves.join(" ").as_str(), time.starts_at_zero), ("AM PM", false));
        assert_eq!(Pattern::new("es-ES", Kind::Time, false, false).halves.len(), 0);
    }
}
