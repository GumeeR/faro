//! La regla que cierra un archivo TZif: lo que vale después del último cambio que trae escrito.
//!
//! Es el formato de la variable `TZ` de POSIX con las extensiones de la RFC 9636: `CET-1CEST,M3.5.0,M10.5.0/3`.

use crate::date::civil_from_days;
use crate::date::days_from_civil;

const DAY: i64 = 86_400;

/// Un desplazamiento y si es horario de verano.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Offset {
    /// Segundos al este de Greenwich.
    pub seconds: i32,
    pub is_dst: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PosixRule {
    standard: Offset,
    daylight: Option<Daylight>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Daylight {
    offset: Offset,
    start: Change,
    end: Change,
}

/// Qué día del año cambia la hora, y a qué hora local (en segundos; puede ser negativa o pasar de un día).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change {
    day: DayRule,
    time: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DayRule {
    /// `Jn`: día del año de 1 a 365, sin contar nunca el 29 de febrero.
    Julian(i64),
    /// `n`: día del año desde 0, contándolo.
    Ordinal(i64),
    /// `Mm.w.d`: el día `weekday` número `week` del mes. La semana 5 es la última.
    Weekday { month: i64, week: i64, weekday: i64 },
}

impl PosixRule {
    /// Si no cambia nunca de hora y es esa, pasa a llamarla de verano.
    pub fn rename_as_daylight(&mut self, seconds: i32) {
        if self.daylight.is_none() && self.standard.seconds == seconds {
            self.standard.is_dst = true;
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn eat(&mut self, byte: u8) -> bool {
        let found = self.0.first() == Some(&byte);
        if found {
            self.0 = &self.0[1..];
        }
        found
    }

    /// Un número de hasta tres cifras entre los dos extremos.
    fn number(&mut self, min: i64, max: i64) -> Option<i64> {
        let digits = self.0.iter().take(3).take_while(|b| b.is_ascii_digit()).count();
        let (number, rest) = self.0.split_at(digits);
        self.0 = rest;
        let value = number.iter().fold(0, |n, b| n * 10 + i64::from(b - b'0'));
        (digits > 0 && (min..=max).contains(&value)).then_some(value)
    }

    /// La abreviatura no sirve para nada: los nombres salen de los datos de idiomas. Basta con saltarla.
    fn skip_name(&mut self) -> Option<()> {
        let length = if self.eat(b'<') {
            self.0.iter().position(|b| *b == b'>')? + 1
        } else {
            self.0.iter().take_while(|b| b.is_ascii_alphabetic()).count()
        };
        self.0 = &self.0[length..];
        (length > 0).then_some(())
    }

    /// `[+-]hh[:mm[:ss]]` en segundos.
    fn time(&mut self, max_hours: i64) -> Option<i64> {
        let negative = self.eat(b'-');
        if !negative {
            self.eat(b'+');
        }
        let mut seconds = self.number(0, max_hours)? * 3600;
        for unit in [60, 1] {
            if !self.eat(b':') {
                break;
            }
            seconds += self.number(0, 59)? * unit;
        }
        Some(if negative { -seconds } else { seconds })
    }

    fn change(&mut self) -> Option<Change> {
        if !self.eat(b',') {
            return None;
        }
        let day = if self.eat(b'J') {
            DayRule::Julian(self.number(1, 365)?)
        } else if self.eat(b'M') {
            let month = self.number(1, 12)?;
            let week = self.eat(b'.').then(|| self.number(1, 5))??;
            let weekday = self.eat(b'.').then(|| self.number(0, 6))??;
            DayRule::Weekday { month, week, weekday }
        } else {
            DayRule::Ordinal(self.number(0, 365)?)
        };
        let time = if self.eat(b'/') { self.time(167)? } else { 2 * 3600 };
        Some(Change { day, time })
    }
}

impl Change {
    /// El instante del cambio en segundos de hora local (la de antes del cambio).
    fn local_seconds(self, year: i64) -> i64 {
        let january = days_from_civil(year, 0, 1);
        let day = match self.day {
            DayRule::Ordinal(n) => january + n,
            DayRule::Julian(n) => {
                let leap = days_from_civil(year, 2, 1) - january == 60;
                january + n - 1 + i64::from(leap && n >= 60)
            }
            DayRule::Weekday { month, week, weekday } => {
                let first = days_from_civil(year, month - 1, 1);
                let next = if month == 12 { days_from_civil(year + 1, 0, 1) } else { days_from_civil(year, month, 1) };
                let day = first + (weekday - (first + 4)).rem_euclid(7) + (week - 1) * 7;
                if day >= next { day - 7 } else { day }
            }
        };
        day * DAY + self.time
    }
}

impl PosixRule {
    /// `None` si el texto no es una regla.
    pub fn parse(text: &[u8]) -> Option<PosixRule> {
        let mut reader = Reader(text);
        reader.skip_name()?;
        // POSIX cuenta al revés: positivo es al oeste.
        let standard = Offset { seconds: -reader.time(24)? as i32, is_dst: false };
        if reader.0.is_empty() {
            return Some(PosixRule { standard, daylight: None });
        }
        reader.skip_name()?;
        let seconds = match reader.0.first() {
            Some(b',') | None => standard.seconds + 3600,
            _ => -reader.time(24)? as i32,
        };
        let daylight =
            Daylight { offset: Offset { seconds, is_dst: true }, start: reader.change()?, end: reader.change()? };
        reader.0.is_empty().then_some(PosixRule { standard, daylight: Some(daylight) })
    }

    /// Lo que vale en un instante, en segundos desde 1970.
    pub fn at(&self, time: i64) -> Offset {
        let Some(daylight) = &self.daylight else { return self.standard };
        let (year, ..) = civil_from_days((time + i64::from(self.standard.seconds)).div_euclid(DAY));
        // Un cambio puede caer en el año de al lado, así que se mira el último que haya pasado entre los de tres años.
        let mut last = (i64::MIN, self.standard);
        for y in year - 1..=year + 1 {
            let start = daylight.start.local_seconds(y) - i64::from(self.standard.seconds);
            let end = daylight.end.local_seconds(y) - i64::from(daylight.offset.seconds);
            for change in [(start, daylight.offset), (end, self.standard)] {
                if change.0 <= time && change.0 >= last.0 {
                    last = change;
                }
            }
        }
        last.1
    }

    /// El primer cambio después de un instante, si los hay.
    pub fn next_change(&self, time: i64) -> Option<i64> {
        let daylight = self.daylight.as_ref()?;
        let (year, ..) = civil_from_days(time.div_euclid(DAY));
        (year - 1..=year + 2)
            .flat_map(|y| {
                [
                    daylight.start.local_seconds(y) - i64::from(self.standard.seconds),
                    daylight.end.local_seconds(y) - i64::from(daylight.offset.seconds),
                ]
            })
            .filter(|t| *t > time)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offset(rule: &str, time: i64) -> (i32, bool) {
        let o = PosixRule::parse(rule.as_bytes()).unwrap_or_else(|| panic!("no es válida: {rule}")).at(time);
        (o.seconds, o.is_dst)
    }

    #[test]
    fn el_cambio_ocurre_en_su_segundo() {
        // Madrid, 31 de marzo y 27 de octubre de 2024 a la 1:00 UTC.
        let madrid = "CET-1CEST,M3.5.0,M10.5.0/3";
        assert_eq!(offset(madrid, 1_711_846_799), (3600, false));
        assert_eq!(offset(madrid, 1_711_846_800), (7200, true));
        assert_eq!(offset(madrid, 1_729_990_799), (7200, true));
        assert_eq!(offset(madrid, 1_729_990_800), (3600, false));
        // Santiago: el verano cruza el año, y el cambio es a las 24.
        let santiago = "<-04>4<-03>,M9.1.6/24,M4.1.6/24";
        assert_eq!(offset(santiago, 1_704_067_200), (-10_800, true));
        assert_eq!(offset(santiago, 1_720_000_000), (-14_400, false));
        assert_eq!(offset("<+1030>-10:30<+11>-11,M10.1.0,M4.1.0", 1_704_067_200), (39_600, true));
        assert_eq!(offset("<-05>5", 0), (-18_000, false));
        // Verano todo el año.
        assert_eq!(offset("XXX3EDT4,0/0,J365/23", 1_720_000_000), (-14_400, true));
        assert_eq!(offset("XXX3EDT4,0/0,J365/23", 1_704_067_200), (-14_400, true));
    }

    #[test]
    fn lo_que_no_es_una_regla_se_rechaza() {
        for bad in [
            "",
            "CET",
            "CET-1CEST",
            "CET-1CEST,M3.5.0",
            "CET-1CEST,M13.5.0,M1.1.1",
            "CET-99",
            "<+01",
            "CET-1CEST,M3.5.0,M10.5.0/3x",
            "CET-1CEST,M3,M4",
            "A1B2,J0,J1",
        ] {
            assert_eq!(PosixRule::parse(bad.as_bytes()), None, "{bad}");
        }
    }
}
