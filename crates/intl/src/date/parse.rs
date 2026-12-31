//! De texto a fecha: `Date.parse` de V8.
//!
//! La norma solo fija un formato, el de `toISOString`, y deja el resto a cada motor. La web está llena de fechas en otros, así que
//! todos los navegadores llevan un segundo lector muy tolerante, y las páginas dependen de sus manías. Este sigue las reglas del
//! de V8:
//!
//! - lo que va entre paréntesis se ignora, y las palabras desconocidas también, mientras no haya aparecido un número;
//! - un número seguido de `:` es parte de la hora; los demás son día, mes y año, y su orden se deduce del tamaño;
//! - de un mes solo cuentan las tres primeras letras.

use super::math::{make_date, make_day, make_time, time_clip};
use crate::TimeZone;

/// Lee una fecha escrita de cualquiera de las formas que entiende V8. `NaN` si no la entiende.
///
/// `zone` es la zona de quien la lee: vale para las fechas que no dicen la suya.
///
/// ```
/// use faro_intl::{TimeZone, parse_date};
/// let utc = TimeZone::utc();
/// assert_eq!(parse_date("2024-01-05", &utc), 1_704_412_800_000.0);
/// assert_eq!(parse_date("Fri, 05 January 2024 (viernes)", &utc), 1_704_412_800_000.0);
/// assert_eq!(parse_date("1/5/2024 2:30 PM GMT+2", &utc), 1_704_457_800_000.0);
/// assert!(parse_date("mañana", &utc).is_nan());
/// ```
pub fn parse_date(text: &str, zone: &TimeZone) -> f64 {
    let mut scanner = Scanner::new(text);
    let mut parts = Parts::default();
    match parts.read(&mut scanner) {
        Some(()) => parts.finish(zone).unwrap_or(f64::NAN),
        None => f64::NAN,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    /// Su valor y cuántas cifras tenía.
    Number(i32, usize),
    /// `:`, `-`, `+`, `.` o `)`.
    Symbol(char),
    Month(i32),
    /// Horas que se suman: 0 o 12.
    AmPm(i32),
    /// Horas al este de Greenwich, y cuántas letras tenía.
    ZoneName(i32, usize),
    /// La `T` que separa fecha y hora en el formato de la norma.
    TimeSeparator,
    Word,
    Space,
    Unknown,
    End,
}

impl Token {
    /// Un número escrito con exactamente estas cifras y entre estos límites.
    fn fixed(self, digits: usize, range: std::ops::RangeInclusive<i32>) -> Option<i32> {
        match self {
            Token::Number(n, length) if length == digits && range.contains(&n) => Some(n),
            _ => None,
        }
    }

    fn is_z(self) -> bool {
        self == Token::ZoneName(0, 1)
    }

    fn sign(self) -> Option<i32> {
        match self {
            Token::Symbol('+') => Some(1),
            Token::Symbol('-') => Some(-1),
            _ => None,
        }
    }
}

/// Las palabras que significan algo, con sus tres primeras letras.
const KEYWORDS: &[(&str, Token)] = &[
    ("jan", Token::Month(1)),
    ("feb", Token::Month(2)),
    ("mar", Token::Month(3)),
    ("apr", Token::Month(4)),
    ("may", Token::Month(5)),
    ("jun", Token::Month(6)),
    ("jul", Token::Month(7)),
    ("aug", Token::Month(8)),
    ("sep", Token::Month(9)),
    ("oct", Token::Month(10)),
    ("nov", Token::Month(11)),
    ("dec", Token::Month(12)),
    ("am", Token::AmPm(0)),
    ("pm", Token::AmPm(12)),
    ("ut", Token::ZoneName(0, 2)),
    ("utc", Token::ZoneName(0, 3)),
    ("z", Token::ZoneName(0, 1)),
    ("gmt", Token::ZoneName(0, 3)),
    ("cdt", Token::ZoneName(-5, 3)),
    ("cst", Token::ZoneName(-6, 3)),
    ("edt", Token::ZoneName(-4, 3)),
    ("est", Token::ZoneName(-5, 3)),
    ("mdt", Token::ZoneName(-6, 3)),
    ("mst", Token::ZoneName(-7, 3)),
    ("pdt", Token::ZoneName(-7, 3)),
    ("pst", Token::ZoneName(-8, 3)),
    ("t", Token::TimeSeparator),
];

fn keyword(word: &str) -> Token {
    let prefix: String = word.chars().take(3).map(|c| c.to_ascii_lowercase()).collect();
    match KEYWORDS.iter().find(|(k, _)| *k == prefix) {
        // Solo los meses pueden seguir: «December» vale, «gmtx» no.
        Some((_, token)) if word.chars().count() <= 3 || matches!(token, Token::Month(_)) => *token,
        _ => Token::Word,
    }
}

struct Scanner<'a> {
    rest: &'a str,
    /// El siguiente, ya leído.
    peeked: Token,
}

fn is_space(c: char) -> bool {
    c.is_whitespace() && c != '\u{85}' || c == '\u{feff}'
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Scanner<'a> {
        // El lector de V8 usa el cero para señalar el final, así que un texto con un cero acaba ahí.
        let rest = text.split('\0').next().unwrap_or("");
        let mut scanner = Scanner { rest, peeked: Token::End };
        scanner.next();
        scanner
    }

    fn peek(&self) -> Token {
        self.peeked
    }

    fn next(&mut self) -> Token {
        let token = self.scan();
        std::mem::replace(&mut self.peeked, token)
    }

    fn skip(&mut self, symbol: char) -> bool {
        let found = self.peeked == Token::Symbol(symbol);
        if found {
            self.next();
        }
        found
    }

    fn take(&mut self, length: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(length);
        self.rest = rest;
        taken
    }

    fn scan(&mut self) -> Token {
        let Some(first) = self.rest.chars().next() else { return Token::End };
        if first.is_ascii_digit() {
            let length = self.rest.bytes().take_while(u8::is_ascii_digit).count();
            // Nueve cifras caben en un entero; las que sobran no cambian que el número sea demasiado grande.
            let significant = self.take(length).bytes().skip_while(|b| *b == b'0').take(9);
            return Token::Number(significant.fold(0, |n, b| n * 10 + i32::from(b - b'0')), length);
        }
        if ":-+.)".contains(first) {
            self.take(1);
            return Token::Symbol(first);
        }
        let in_word = |c: char| c >= 'A' && !is_space(c);
        if in_word(first) {
            let length = self.rest.find(|c| !in_word(c)).unwrap_or(self.rest.len());
            return keyword(self.take(length));
        }
        if first == '(' {
            let mut depth = 0;
            let end = self.rest.char_indices().find(|(_, c)| {
                depth += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                depth == 0
            });
            self.take(end.map_or(self.rest.len(), |(i, _)| i + 1));
            return Token::Unknown;
        }
        self.take(first.len_utf8());
        if is_space(first) { Token::Space } else { Token::Unknown }
    }
}

/// Lo que se va juntando mientras se lee.
#[derive(Default)]
struct Parts {
    day: Vec<i32>,
    named_month: Option<i32>,
    /// Si la fecha está en el formato de la norma: entonces el orden es fijo y el año, literal.
    is_iso: bool,
    time: Vec<i32>,
    /// Horas que añade `AM` o `PM`.
    hour_offset: Option<i32>,
    zone_sign: Option<i32>,
    zone_hour: Option<i32>,
    zone_minute: Option<i32>,
}

/// Milisegundos de una fracción de segundo escrita con cualquier número de cifras.
fn milliseconds(number: i32, digits: usize) -> i32 {
    match digits {
        1 => number * 100,
        2 => number * 10,
        _ => number / 10i32.pow(digits.min(9) as u32 - 3),
    }
}

impl Parts {
    fn add_day(&mut self, n: i32) -> Option<()> {
        (self.day.len() < 3).then(|| self.day.push(n))
    }

    fn add_time(&mut self, n: i32) -> Option<()> {
        (self.time.len() < 4).then(|| self.time.push(n))
    }

    /// Añade la última parte de la hora: después no se admiten más.
    fn finish_time(&mut self, n: i32) {
        self.time.push(n);
        self.time.resize(4, 0);
    }

    fn expects_time(&self, n: i32) -> bool {
        matches!((self.time.len(), n), (1 | 2, 0..=59) | (3, 0..=999))
    }

    fn set_zone(&mut self, hours: i32) {
        self.zone_sign = Some(if hours < 0 { -1 } else { 1 });
        self.zone_hour = Some(hours.abs());
        self.zone_minute = Some(0);
    }

    fn read(&mut self, scanner: &mut Scanner) -> Option<()> {
        // Primero se intenta el formato de la norma. Si se tuerce, el otro lector sigue desde ahí con lo ya leído.
        let mut token = self.read_iso(scanner)?;
        let mut has_number = !self.day.is_empty();
        while token != Token::End {
            match token {
                Token::Number(n, _) => {
                    has_number = true;
                    self.legacy_number(scanner, n)?;
                }
                Token::AmPm(offset) if !self.time.is_empty() => self.hour_offset = Some(offset),
                Token::Month(month) => {
                    self.named_month = Some(month);
                    scanner.skip('-');
                }
                Token::ZoneName(hours, _) if has_number => self.set_zone(hours),
                Token::Word | Token::AmPm(_) | Token::ZoneName(..) | Token::TimeSeparator => {
                    // Palabras sueltas, solo antes del primer número y sin tocarlo.
                    if has_number || matches!(scanner.peek(), Token::Number(..)) {
                        return None;
                    }
                }
                Token::Symbol('+' | '-') if self.is_utc() || !self.time.is_empty() => {
                    has_number = true;
                    self.zone_sign = token.sign();
                    self.legacy_offset(scanner)?;
                }
                Token::Symbol('+' | '-' | ')') if has_number => return None,
                _ => {}
            }
            token = scanner.next();
        }
        Some(())
    }

    fn is_utc(&self) -> bool {
        self.zone_hour == Some(0) && self.zone_minute == Some(0)
    }

    fn legacy_number(&mut self, scanner: &mut Scanner, n: i32) -> Option<()> {
        if scanner.skip(':') {
            if scanner.skip(':') {
                // `12::` son las doce en punto.
                if !self.time.is_empty() {
                    return None;
                }
                self.add_time(n)?;
                self.add_time(0)?;
            } else {
                self.add_time(n)?;
                scanner.skip('.');
            }
        } else if scanner.skip('.') && self.expects_time(n) {
            self.add_time(n)?;
            let Token::Number(fraction, digits) = scanner.next() else { return None };
            self.finish_time(milliseconds(fraction, digits));
        } else if self.zone_hour.is_some() && self.zone_minute.is_none() && (0..=59).contains(&n) {
            self.zone_minute = Some(n);
        } else if self.expects_time(n) {
            self.finish_time(n);
            let next = scanner.peek();
            if !matches!(next, Token::End | Token::Space) && !next.is_z() && next.sign().is_none() {
                return None;
            }
        } else {
            self.add_day(n)?;
            scanner.skip('-');
        }
        Some(())
    }

    /// Lo que sigue a un signo después de una hora o de `GMT`: `+2`, `+02`, `+0200` o `+02:00`.
    fn legacy_offset(&mut self, scanner: &mut Scanner) -> Option<()> {
        let (n, digits) = match scanner.peek() {
            Token::Number(n, digits) => {
                scanner.next();
                (n, digits)
            }
            _ => (0, 0),
        };
        if scanner.peek() == Token::Symbol(':') {
            self.zone_hour = Some(n);
            self.zone_minute = None;
        } else {
            let (hour, minute) = match digits {
                1 | 2 => (n, 0),
                3 | 4 => (n / 100, n % 100),
                _ => return None,
            };
            self.zone_hour = Some(hour);
            self.zone_minute = Some(minute);
        }
        Some(())
    }

    /// El formato de la norma: `[±aa]aaaa[-MM[-DD]][THH:mm[:ss[.sss]][Z|±HH:mm]]`.
    ///
    /// Devuelve la primera pieza que no encaja, para que siga el otro lector, o `End` si encaja todo. `None` es un error sin
    /// remedio: lo que lleva `T` detrás de una fecha de la norma no se lee de otra manera.
    fn read_iso(&mut self, scanner: &mut Scanner) -> Option<Token> {
        if let Some(sign) = scanner.peek().sign() {
            let sign_token = scanner.next();
            let Some(year) = scanner.peek().fixed(6, 0..=999_999) else { return Some(sign_token) };
            scanner.next();
            if sign < 0 && year == 0 {
                return Some(sign_token);
            }
            self.day.push(sign * year);
        } else if let Some(year) = scanner.peek().fixed(4, 0..=9999) {
            scanner.next();
            self.day.push(year);
        } else {
            return Some(scanner.next());
        }
        for range in [1..=12, 1..=31] {
            if !scanner.skip('-') {
                break;
            }
            let Some(n) = scanner.peek().fixed(2, range) else { return Some(scanner.next()) };
            scanner.next();
            self.day.push(n);
        }
        if scanner.peek() == Token::TimeSeparator {
            scanner.next();
            self.read_iso_time(scanner)?;
        } else if scanner.peek() != Token::End {
            return Some(scanner.next());
        } else {
            // Una fecha sin hora es UTC; con hora y sin zona, local. Así lo dice la norma.
            self.set_zone(0);
        }
        self.is_iso = true;
        Some(Token::End)
    }

    fn read_iso_time(&mut self, scanner: &mut Scanner) -> Option<()> {
        let hour = scanner.next().fixed(2, 0..=24)?;
        // Las 24:00 existen, pero no las 24:01.
        let limit = |max| if hour == 24 { 0 } else { max };
        self.time.push(hour);
        if !scanner.skip(':') {
            return None;
        }
        self.time.push(scanner.next().fixed(2, 0..=limit(59))?);
        if scanner.skip(':') {
            self.time.push(scanner.next().fixed(2, 0..=limit(59))?);
            if scanner.skip('.') {
                match scanner.next() {
                    Token::Number(n, digits) if n <= limit(i32::MAX) => self.time.push(milliseconds(n, digits)),
                    _ => return None,
                }
            }
        }
        if scanner.peek().is_z() {
            scanner.next();
            self.set_zone(0);
        } else if let Some(sign) = scanner.peek().sign() {
            scanner.next();
            let token = scanner.next();
            let (hour, minute) = match token.fixed(4, 0..=2359) {
                Some(n) => (n / 100, n % 100),
                None => {
                    let hour = token.fixed(2, 0..=23)?;
                    scanner.skip(':').then_some(())?;
                    (hour, scanner.next().fixed(2, 0..=59)?)
                }
            };
            (minute < 60).then_some(())?;
            (self.zone_sign, self.zone_hour, self.zone_minute) = (Some(sign), Some(hour), Some(minute));
        }
        (scanner.peek() == Token::End).then_some(())
    }

    fn finish(mut self, zone: &TimeZone) -> Option<f64> {
        let (year, month, day) = self.date()?;
        self.time.resize(4, 0);
        let [mut hour, minute, second, ms] = self.time[..] else { return None };
        if let Some(offset) = self.hour_offset {
            if !(0..=12).contains(&hour) {
                return None;
            }
            hour = hour % 12 + offset;
        }
        let in_range = hour <= 23 && minute <= 59 && second <= 59 && ms <= 999;
        if !in_range && (hour, minute, second, ms) != (24, 0, 0, 0) {
            return None;
        }
        let date = make_date(
            make_day(f64::from(year), f64::from(month - 1), f64::from(day)),
            make_time(f64::from(hour), f64::from(minute), f64::from(second), f64::from(ms)),
        );
        let time = match self.zone_sign {
            Some(sign) => {
                // V8 cuenta los segundos en 32 bits sin signo y rechaza los que no caben en 31, pero solo después de dar la vuelta.
                let hours = self.zone_hour.unwrap_or(0).wrapping_mul(3600);
                let seconds = hours.wrapping_add(self.zone_minute.unwrap_or(0).wrapping_mul(60));
                if seconds < 0 {
                    return None;
                }
                date - f64::from(sign) * f64::from(seconds) * 1000.0
            }
            None => zone.to_utc(date),
        };
        Some(time_clip(time))
    }

    /// Año, mes (desde 1) y día, adivinando cuál es cuál si la fecha no es de la norma.
    fn date(&self) -> Option<(i32, i32, i32)> {
        let is_day = |n: i32| (1..=31).contains(&n);
        let count = self.day.len();
        if count == 0 {
            return None;
        }
        // Lo que falta es 1: «May 5» es el 5 de mayo de 2001.
        let at = |i: usize| self.day.get(i).copied().unwrap_or(1);
        let (mut year, month, day) = match self.named_month {
            None if self.is_iso || !is_day(at(0)) => (at(0), at(1), at(2)),
            None => (at(2), at(0), at(1)),
            Some(month) if !is_day(at(0)) => (at(0), month, at(1)),
            Some(month) => (at(1), month, at(0)),
        };
        if !self.is_iso {
            year += match year {
                0..=49 => 2000,
                50..=99 => 1900,
                _ => 0,
            };
        }
        ((1..=12).contains(&month) && is_day(day)).then_some((year, month, day))
    }
}
