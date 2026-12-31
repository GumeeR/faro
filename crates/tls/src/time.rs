use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// Un instante, en segundos desde el 1 de enero de 1970 (UTC). Sale de los certificados y se compara con el reloj de quien llama.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnixTime(pub i64);

const DAY: i64 = 86_400;

const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

impl UnixTime {
    /// La hora del sistema.
    pub fn now() -> UnixTime {
        // Un reloj anterior a 1970 está mal puesto: con 0, todos los certificados parecerán no válidos todavía, que es lo prudente.
        UnixTime(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64))
    }

    /// Una fecha del calendario gregoriano. `None` si no existe.
    pub(crate) fn from_civil(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Option<UnixTime> {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days_in_month = match month {
            2 => 28 + i64::from(leap),
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        if !(1..=days_in_month).contains(&day)
            || !(0..24).contains(&hour)
            || !(0..60).contains(&minute)
            || !(0..60).contains(&second)
        {
            return None;
        }
        // El año empieza en marzo: así el día que sobra en los bisiestos cae al final (algoritmo de Howard Hinnant).
        let year = year - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let days = era * 146_097 + day_of_era - 719_468;
        Some(UnixTime(days * DAY + hour * 3600 + minute * 60 + second))
    }

    /// Año, mes y día.
    fn civil(self) -> (i64, i64, i64) {
        let days = self.0.div_euclid(DAY) + 719_468;
        let era = days.div_euclid(146_097);
        let day_of_era = days.rem_euclid(146_097);
        let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = (shifted_month + 2) % 12 + 1;
        (year_of_era + era * 400 + i64::from(month <= 2), month, day)
    }
}

/// «3 de marzo de 2026, 12:05 UTC».
impl fmt::Display for UnixTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.civil();
        let second = self.0.rem_euclid(DAY);
        let month = MONTHS[month as usize - 1];
        write!(f, "{day} de {month} de {year}, {:02}:{:02} UTC", second / 3600, second / 60 % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fechas_de_ida_y_vuelta() {
        assert_eq!(UnixTime::from_civil(1970, 1, 1, 0, 0, 0), Some(UnixTime(0)));
        assert_eq!(UnixTime::from_civil(2000, 2, 29, 12, 0, 0), Some(UnixTime(951_825_600)));
        assert_eq!(UnixTime::from_civil(2038, 1, 19, 3, 14, 7), Some(UnixTime(i64::from(i32::MAX))));
        assert_eq!(UnixTime(951_825_600).to_string(), "29 de febrero de 2000, 12:00 UTC");
        for day in (-800_000..3_000_000).step_by(17) {
            let time = UnixTime(day * DAY);
            let (y, m, d) = time.civil();
            assert_eq!(UnixTime::from_civil(y, m, d, 0, 0, 0), Some(time), "{y}-{m}-{d}");
        }
    }

    #[test]
    fn fechas_imposibles() {
        for (y, m, d, h, min, s) in [
            (2023, 2, 29, 0, 0, 0),
            (1900, 2, 29, 0, 0, 0),
            (2024, 13, 1, 0, 0, 0),
            (2024, 0, 1, 0, 0, 0),
            (2024, 4, 31, 0, 0, 0),
            (2024, 1, 0, 0, 0, 0),
            (2024, 1, 1, 24, 0, 0),
            (2024, 1, 1, 0, 60, 0),
            (2024, 1, 1, 0, 0, 60),
        ] {
            assert_eq!(UnixTime::from_civil(y, m, d, h, min, s), None);
        }
    }
}
