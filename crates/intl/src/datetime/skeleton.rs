//! Patrones y esqueletos de fecha.
//!
//! Un **patrón** es lo que se escribe (`d 'de' MMMM 'de' y`): una letra repetida es un campo, y lo que va entre comillas es texto.
//! Un **esqueleto** dice solo qué campos hay y con qué ancho (`yMMMMd`). Esto reproduce `DateTimeMatcher` de ICU, porque la elección
//! del patrón depende de sus distancias exactas.

/// Los campos, en el orden de ICU, que es el del tamaño.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Field {
    Era,
    Year,
    Month,
    Weekday,
    Day,
    DayPeriod,
    Hour,
    Minute,
    Second,
    FractionalSecond,
    Zone,
}

pub(super) const FIELD_COUNT: usize = 11;

/// Los campos por debajo de este son de la fecha; los demás, de la hora.
pub(super) const DATE_MASK: u32 = (1 << Field::DayPeriod as u32) - 1;
pub(super) const TIME_MASK: u32 = (1 << FIELD_COUNT) - 1 - DATE_MASK;

impl Field {
    pub fn bit(self) -> u32 {
        1 << self as u32
    }

    /// El campo de una letra de patrón, si es de las que usamos.
    pub fn of(letter: char) -> Option<Field> {
        Some(match letter {
            'G' => Field::Era,
            'y' | 'Y' => Field::Year,
            'M' | 'L' => Field::Month,
            'E' | 'c' => Field::Weekday,
            'd' => Field::Day,
            'a' | 'b' | 'B' => Field::DayPeriod,
            'h' | 'H' | 'K' | 'k' => Field::Hour,
            'm' => Field::Minute,
            's' => Field::Second,
            'S' => Field::FractionalSecond,
            'v' | 'z' | 'O' => Field::Zone,
            _ => return None,
        })
    }
}

/// Un pedazo de patrón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Token<'a> {
    /// Una letra y cuántas veces se repite.
    Field(char, usize),
    /// Texto, con sus comillas.
    Literal(&'a str),
}

/// Parte un patrón.
pub(super) fn tokens(pattern: &str) -> impl Iterator<Item = Token<'_>> {
    let mut rest = pattern;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let length = if first.is_ascii_alphabetic() {
            rest.len() - rest.trim_start_matches(first).len()
        } else {
            let mut quoted = false;
            let is_end = |c: char| {
                quoted ^= c == '\'';
                !quoted && c.is_ascii_alphabetic()
            };
            rest.find(is_end).unwrap_or(rest.len())
        };
        let (text, after) = rest.split_at(length);
        rest = after;
        Some(if first.is_ascii_alphabetic() { Token::Field(first, length) } else { Token::Literal(text) })
    })
}

/// El texto de un literal, sin las comillas. Dos seguidas son una comilla de verdad.
pub(super) fn unquote(literal: &str) -> String {
    let mut out = String::with_capacity(literal.len());
    let mut chars = literal.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\'' {
            out.push(c);
        } else if chars.next_if_eq(&'\'').is_some() {
            out.push('\'');
        }
    }
    out
}

/// Las clases de ICU: cuanto más cerca dos números, más se parecen dos maneras de escribir un campo.
mod class {
    pub const NUMERIC: i32 = 0x100;
    pub const NARROW: i32 = -0x101;
    pub const SHORT: i32 = -0x103;
    pub const LONG: i32 = -0x104;
    pub const DELTA: i32 = 0x10;
}

/// Lo que cuesta que a un patrón le sobre un campo, y que le falte.
const EXTRA_FIELD: i32 = 0x10000;
const MISSING_FIELD: i32 = 0x1000;

/// La clase de un campo y el ancho más corto con el que se escribe igual (`EEE` y `E` son lo mismo).
fn classify(letter: char, length: usize) -> (i32, usize) {
    use class::{DELTA, LONG, NARROW, NUMERIC, SHORT};
    let text = |shift: i32, shortest: usize| match length {
        5.. => (NARROW + shift, 5),
        4 => (LONG + shift, 4),
        _ => (SHORT + shift, shortest),
    };
    let number = |shift: i32| (NUMERIC + shift + length as i32, 1);
    match letter {
        'G' | 'E' | 'a' => text(0, 1),
        'M' if length >= 3 => text(0, 3),
        'L' if length >= 3 => text(-DELTA, 3),
        'L' | 'K' | 'Y' => number(DELTA),
        'c' if length >= 3 => text(-2 * DELTA, 3),
        'c' => number(2 * DELTA),
        'b' => text(-DELTA, 1),
        'B' => text(-3 * DELTA, 1),
        'H' => number(10 * DELTA),
        'k' => number(11 * DELTA),
        // CLDR declara formatos con `ddd`, un ancho que nadie puede pedir. Nunca ganan a uno con `d`, ni cuando se pide `dd`.
        'd' if length >= 3 => number(DELTA),
        // Las zonas solo se distinguen en corto y largo.
        'v' => text(-2 * DELTA, 1),
        'O' => text(-DELTA, 1),
        'z' => text(0, 1),
        _ => number(0),
    }
}

/// Si un campo se escribe en cifras: `MM` sí, `MMM` no.
pub(super) fn is_numeric(letter: char, length: usize) -> bool {
    classify(letter, length).0 > 0
}

/// Qué campos se piden y cómo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Skeleton {
    /// La letra y el ancho de cada campo; un ancho cero es que no está.
    fields: [(char, usize); FIELD_COUNT],
    /// Lo mismo con los anchos equivalentes reducidos al menor.
    base: [(char, usize); FIELD_COUNT],
    classes: [i32; FIELD_COUNT],
    /// Si «a. m./p. m.» se ha añadido solo porque la hora es de doce.
    implied_day_period: bool,
}

impl Skeleton {
    /// El de un patrón, o el de otro esqueleto escrito.
    pub fn of(pattern: &str) -> Skeleton {
        let mut out = Skeleton::default();
        for token in tokens(pattern) {
            if let Token::Field(letter, length) = token
                && let Some(field) = Field::of(letter)
            {
                out.set(field, letter, length);
            }
        }
        // Minutos y milésimas sin segundos no tiene sentido.
        if out.has(Field::Minute) && out.has(Field::FractionalSecond) && !out.has(Field::Second) {
            out.set(Field::Second, 's', 1);
        }
        if out.has(Field::Hour) {
            match out.letter(Field::Hour) {
                'h' | 'K' if !out.has(Field::DayPeriod) => {
                    out.set(Field::DayPeriod, 'a', 1);
                    out.implied_day_period = true;
                }
                'H' | 'k' => out.clear(Field::DayPeriod),
                _ => {}
            }
        }
        out
    }

    fn set(&mut self, field: Field, letter: char, length: usize) {
        let (class, shortest) = classify(letter, length);
        let i = field as usize;
        self.fields[i] = (letter, length);
        self.base[i] = (letter, shortest);
        self.classes[i] = class;
    }

    fn clear(&mut self, field: Field) {
        let i = field as usize;
        (self.fields[i], self.base[i], self.classes[i]) = Default::default();
    }

    pub fn has(&self, field: Field) -> bool {
        self.fields[field as usize].1 > 0
    }

    pub fn letter(&self, field: Field) -> char {
        self.fields[field as usize].0
    }

    pub fn length(&self, field: Field) -> usize {
        self.fields[field as usize].1
    }

    /// Si ese campo se pide en cifras.
    pub fn is_numeric(&self, field: Field) -> bool {
        self.classes[field as usize] > 0
    }

    pub fn mask(&self) -> u32 {
        (0..FIELD_COUNT).filter(|i| self.fields[*i].1 > 0).map(|i| 1 << i).sum()
    }

    pub fn same_base(&self, other: &Skeleton) -> bool {
        self.base == other.base
    }

    pub fn same_fields(&self, other: &Skeleton) -> bool {
        self.fields == other.fields
    }

    /// En qué cajón guarda ICU un patrón: su primera letra, las mayúsculas antes. Sus empates se deshacen en ese orden.
    pub fn drawer(&self) -> char {
        self.base.iter().find(|(_, length)| *length > 0).map_or('\0', |(letter, _)| *letter)
    }

    /// Cuánto se aleja `other` de lo que se pide, mirando solo los campos de `mask`; y cuáles de ellos no tiene.
    pub fn distance(&self, other: &Skeleton, mask: u32) -> Distance {
        let mut out = Distance { total: 0, missing: 0, extra: 0 };
        for i in 0..FIELD_COUNT {
            let bit = 1 << i;
            let mine = if mask & bit == 0 { 0 } else { self.classes[i] };
            let theirs = other.classes[i];
            if mine == theirs {
                continue;
            }
            if mine == 0 {
                out.total += EXTRA_FIELD;
                out.extra |= bit;
            } else if theirs == 0 {
                out.total += MISSING_FIELD;
                out.missing |= bit;
            } else {
                out.total += (mine - theirs).abs();
            }
        }
        out
    }

    /// Escrito: `yMMMMd`.
    pub fn text(&self) -> String {
        let mut out = String::with_capacity(16);
        for (i, &(letter, length)) in self.fields.iter().enumerate() {
            if !(self.implied_day_period && i == Field::DayPeriod as usize) {
                out.extend(std::iter::repeat_n(letter, length));
            }
        }
        out
    }
}

/// Lo que separa dos esqueletos. Los campos son bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Distance {
    pub total: i32,
    pub missing: u32,
    pub extra: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_patron_se_parte_en_campos_y_texto() {
        let parts: Vec<Token> = tokens("d 'de' MMMM, ''yy 'x").collect();
        assert_eq!(
            parts,
            [
                Token::Field('d', 1),
                Token::Literal(" 'de' "),
                Token::Field('M', 4),
                Token::Literal(", ''"),
                Token::Field('y', 2),
                Token::Literal(" 'x"),
            ]
        );
        assert_eq!(unquote("''o''' x'"), "'o' x");
    }

    #[test]
    fn el_esqueleto_ordena_los_campos_y_arregla_la_hora() {
        assert_eq!(Skeleton::of("EEEE, d 'de' MMMM 'de' y").text(), "yMMMMEEEEd");
        assert_eq!(Skeleton::of("h:mm a").text(), "ahmm");
        let twelve = Skeleton::of("h:mm");
        assert!(twelve.has(Field::DayPeriod) && twelve.text() == "hmm");
        assert!(!Skeleton::of("H:mm B").has(Field::DayPeriod));
        assert_eq!(Skeleton::of("m:SSS").text(), "msSSS");
    }

    #[test]
    fn la_distancia_cuenta_lo_que_falta_y_lo_que_sobra() {
        let wanted = Skeleton::of("yMMMMd");
        assert_eq!(wanted.distance(&Skeleton::of("yMMMd"), u32::MAX).total, 1);
        let other = wanted.distance(&Skeleton::of("MMMEd"), u32::MAX);
        assert_eq!((other.missing, other.extra), (Field::Year.bit(), Field::Weekday.bit()));
    }
}
