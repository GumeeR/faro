//! La aritmética de fechas de ECMA-262, §21.4.1.
//!
//! Un instante es un `f64` con los milisegundos desde 1970 sin segundos intercalares, y `NaN` si la fecha no es válida. Los
//! días se cuentan con enteros: el calendario es el gregoriano hacia atrás sin límite, con año cero.

/// Milisegundos de un segundo.
pub const MS_PER_SECOND: f64 = 1000.0;
/// Milisegundos de un minuto.
pub const MS_PER_MINUTE: f64 = 60_000.0;
/// Milisegundos de una hora.
pub const MS_PER_HOUR: f64 = 3_600_000.0;
/// Milisegundos de un día.
pub const MS_PER_DAY: f64 = 86_400_000.0;

/// Lo más lejos de 1970 que llega un instante: cien millones de días.
const MAX_TIME: f64 = 8.64e15;

/// Las partes de un instante, sin mirar zona horaria: para la hora local, primero se le suma el desplazamiento.
///
/// ```
/// use faro_intl::DateFields;
/// let f = DateFields::from_time(951_782_399_999.0);
/// assert_eq!((f.year, f.month, f.day, f.weekday), (2000, 1, 28, 1)); // 28 de febrero de 2000, lunes
/// assert_eq!((f.hour, f.minute, f.second, f.millisecond), (23, 59, 59, 999));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateFields {
    /// Año astronómico: el 0 es el 1 a. C.
    pub year: i64,
    /// De 0 (enero) a 11.
    pub month: u8,
    /// De 1 a 31.
    pub day: u8,
    /// De 0 (domingo) a 6.
    pub weekday: u8,
    /// De 0 a 23.
    pub hour: u8,
    /// De 0 a 59.
    pub minute: u8,
    /// De 0 a 59.
    pub second: u8,
    /// De 0 a 999.
    pub millisecond: u16,
}

/// Día 0 de `month` (de 0 a 11) de `year`, contado desde 1970.
pub(crate) fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    // Con el año empezando en marzo, el 29 de febrero cae al final y los meses siguen una recta: 153 días cada 5 meses.
    let y = if month < 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let month_from_march = (month + 10) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

/// Año, mes (de 0 a 11) y día (desde 1) de un día contado desde 1970.
pub(crate) fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = (month_from_march + 2) % 12;
    let year = year_of_era + era * 400 + i64::from(month < 2);
    (year, month as u8, day as u8)
}

impl DateFields {
    /// Descompone un instante. Uno que no sea finito da el de 1970: quien llama ya habrá mirado si es `NaN`.
    pub fn from_time(time: f64) -> DateFields {
        let ms = time as i64;
        let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000) as u32);
        let (year, month, day) = civil_from_days(days);
        DateFields {
            year,
            month,
            day,
            weekday: (days + 4).rem_euclid(7) as u8,
            hour: (rest / 3_600_000) as u8,
            minute: (rest / 60_000 % 60) as u8,
            second: (rest / 1000 % 60) as u8,
            millisecond: (rest % 1000) as u16,
        }
    }
}

/// `Day(t)`: el día de un instante.
pub fn day(time: f64) -> f64 {
    (time / MS_PER_DAY).floor()
}

/// `TimeWithinDay(t)`: los milisegundos desde medianoche.
pub fn time_within_day(time: f64) -> f64 {
    time.rem_euclid(MS_PER_DAY)
}

/// `ToIntegerOrInfinity` para lo que ya se sabe finito.
fn integer(x: f64) -> f64 {
    x.trunc() + 0.0
}

/// `MakeTime`: horas, minutos, segundos y milisegundos a milisegundos, sin exigir que quepan en un día.
pub fn make_time(hour: f64, minute: f64, second: f64, ms: f64) -> f64 {
    if ![hour, minute, second, ms].iter().all(|x| x.is_finite()) {
        return f64::NAN;
    }
    integer(hour) * MS_PER_HOUR + integer(minute) * MS_PER_MINUTE + integer(second) * MS_PER_SECOND + integer(ms)
}

/// `MakeDay`: el día de un año, un mes (0 es enero; puede pasar de 11 o ser negativo) y un día del mes.
pub fn make_day(year: f64, month: f64, date: f64) -> f64 {
    if ![year, month, date].iter().all(|x| x.is_finite()) {
        return f64::NAN;
    }
    let (year, month) = (integer(year), integer(month));
    let whole_year = year + (month / 12.0).floor();
    // Mucho más allá de lo que cabe en una fecha. Aquí se corta para que los enteros no se desborden.
    if whole_year.abs() > 1e9 {
        return f64::NAN;
    }
    days_from_civil(whole_year as i64, month.rem_euclid(12.0) as i64, 1) as f64 + integer(date) - 1.0
}

/// `MakeDate`: junta un día y una hora.
pub fn make_date(day: f64, time: f64) -> f64 {
    let t = day * MS_PER_DAY + time;
    if t.is_finite() { t } else { f64::NAN }
}

/// `TimeClip`: `NaN` si se sale del intervalo de las fechas.
///
/// ```
/// assert_eq!(faro_intl::time_clip(8.64e15), 8.64e15);
/// assert!(faro_intl::time_clip(8.64e15 + 1.0).is_nan());
/// ```
pub fn time_clip(time: f64) -> f64 {
    if time.abs() <= MAX_TIME { integer(time) } else { f64::NAN }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta_en_todo_el_intervalo() {
        faro_base::rng::check("día → fecha → día", 20_000, |rng| {
            let days = rng.between(-100_000_000, 100_000_000);
            let (year, month, day) = civil_from_days(days);
            assert!(month < 12 && (1..=31).contains(&day), "{days}");
            assert_eq!(days_from_civil(year, i64::from(month), i64::from(day)), days);
            assert_eq!(make_day(year as f64, f64::from(month), f64::from(day)), days as f64);
        });
        assert_eq!(civil_from_days(-100_000_000), (-271_821, 3, 20));
        assert_eq!(civil_from_days(100_000_000), (275_760, 8, 13));
    }

    #[test]
    fn los_meses_y_los_dias_desbordan_como_dice_la_norma() {
        assert_eq!(make_day(2024.0, 14.0, 1.0), make_day(2025.0, 2.0, 1.0));
        assert_eq!(make_day(2024.0, -1.0, 31.0), make_day(2023.0, 11.0, 31.0));
        assert_eq!(make_day(2024.0, 2.0, 0.0), make_day(2024.0, 1.0, 29.0));
        assert_eq!(make_day(1970.9, 0.9, 1.9), 0.0);
        // Un año enorme se compensa con un mes enorme: la suma cabe.
        assert_eq!(make_day(1e8, -12.0 * (1e8 - 1970.0), 1.0), 0.0);
        assert!(make_day(f64::INFINITY, 0.0, 1.0).is_nan());
        assert!(make_day(1e300, 0.0, 1.0).is_nan());
        assert!(make_time(0.0, f64::NAN, 0.0, 0.0).is_nan());
        assert!(make_date(1e305, 1e305).is_nan());
        assert!(time_clip(f64::NAN).is_nan());
        assert!(time_clip(-0.0).is_sign_positive());
    }
}
