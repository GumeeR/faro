//! Fechas de HTTP y de las cookies. El tiempo se mide en segundos desde 1970, con signo.

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Días entre el 1 de enero de 1970 y una fecha del calendario gregoriano. El año empieza en marzo para que el 29 de febrero sea el
/// último día: así la longitud de los meses anteriores no depende de si es bisiesto.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

/// Lo contrario: año, mes y día.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let month = (shifted + 2) % 12 + 1;
    (year_of_era + era * 400 + i64::from(month <= 2), month, day_of_year - (153 * shifted + 2) / 5 + 1)
}

/// `Sun, 06 Nov 1994 08:49:37 GMT`.
pub fn format(time: i64) -> String {
    let (days, seconds) = (time.div_euclid(86_400), time.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    let (weekday, month) = (DAYS[(days + 4).rem_euclid(7) as usize], MONTHS[month as usize - 1]);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    format!("{weekday}, {day:02} {month} {year:04} {hours:02}:{minutes:02}:{seconds:02} GMT")
}

/// Lee una fecha como Chromium lee las de las cookies: una versión del algoritmo de la RFC 6265bis (§5.1.1) aún más tolerante, que entiende
/// los tres formatos de HTTP y casi cualquier variante que se vea por ahí. Busca los trozos que parecen una hora, un día, un mes y un año, y
/// pasa por alto los que sobran.
pub fn parse(text: &str) -> Option<i64> {
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    let is_delimiter = |b: &u8| matches!(b, 0x09 | 0x20..=0x2f | 0x3b..=0x40 | 0x5b..=0x60 | 0x7b..=0x7e);
    for token in text.as_bytes().split(|b| is_delimiter(b)).filter(|t| !t.is_empty()) {
        let is_number = token.iter().all(u8::is_ascii_digit);
        if !token[0].is_ascii_digit() {
            month = month.or_else(|| parse_month(token));
        } else if token.contains(&b':') {
            time = time.or_else(|| parse_time(token));
        } else if is_number && day.is_none() && token.len() <= 2 {
            day = Some(number(token));
        } else if is_number && year.is_none() && token.len() <= 5 {
            year = Some(match number(token) {
                short @ 70..=99 => short + 1900,
                short @ 0..=69 => short + 2000,
                full => full,
            });
        }
    }
    let ((h, m, s), day, month, year) = (time?, day?, month?, year?);
    // Antes de 1601, donde empieza el calendario de Chromium, solo importa que ya ha pasado.
    let real_day = year < 1601 || civil_from_days(days_from_civil(year, month, day)) == (year, month, day);
    (real_day && h < 24 && m < 60 && s < 60).then(|| days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + s)
}

/// El valor de unas pocas cifras.
fn number(token: &[u8]) -> i64 {
    token.iter().fold(0, |n, b| n * 10 + i64::from(b - b'0'))
}

/// `8:49:37`, con una o dos cifras en cada parte.
fn parse_time(token: &[u8]) -> Option<(i64, i64, i64)> {
    let mut parts = token.splitn(3, |&b| b == b':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    let is_short = |part: &[u8]| matches!(part.len(), 1 | 2) && part.iter().all(u8::is_ascii_digit);
    [h, m, s].into_iter().all(is_short).then(|| (number(h), number(m), number(s)))
}

fn parse_month(token: &[u8]) -> Option<i64> {
    let start = token.get(..3)?;
    let index = MONTHS.iter().position(|m| m.as_bytes().eq_ignore_ascii_case(start))?;
    Some(index as i64 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_tres_formatos_de_http() {
        for text in [
            "Sun, 06 Nov 1994 08:49:37 GMT",
            "Sunday, 06-Nov-94 08:49:37 GMT",
            "Sun Nov  6 08:49:37 1994",
            "6-nOvember-1994 8:49:37",
        ] {
            assert_eq!(parse(text), Some(784_111_777), "{text}");
        }
        assert_eq!(format(784_111_777), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(format(-1), "Wed, 31 Dec 1969 23:59:59 GMT");
    }

    #[test]
    fn fechas_imposibles() {
        for text in [
            "",
            "0",
            "-1",
            "Sun, 31 Feb 2021 00:00:00 GMT",
            "Sun, 06 Nov 1994",
            "Sun, 06 Nov 1994 24:00:00",
            "Sun, 06 Nov 1994 08:49:37pm",
            "Sun, 06th Nov 1994 08:49:37",
            "Sun, 00 Nov 1994 08:49:37",
            "Sun, 06 Nov 199456 08:49:37",
            "Sun, 06 Nov 1994 123:49:37",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn ida_y_vuelta_durante_nueve_mil_anos() {
        faro_base::rng::check("fechas", 20_000, |rng| {
            let time = rng.between(-11_644_473_600, 253_402_300_799);
            assert_eq!(parse(&format(time)), Some(time));
        });
    }
}
