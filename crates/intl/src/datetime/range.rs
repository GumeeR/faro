//! Intervalos de fechas: «5–7 de enero de 2024». Es `DateIntervalFormat` de ICU.
//!
//! CLDR da, para cada esqueleto, un patrón según cuál sea el mayor campo en que difieren los extremos: si solo cambia el día, el
//! mes se escribe una vez. Donde no hay patrón se escriben los dos extremos enteros con un guion en medio.

use super::format::with_hour_letter;
use super::generator::{Generator, Request, join_with};
use super::options::HourCycle;
use super::skeleton::{DATE_MASK, Field, Token, tokens};
use super::writer::{Pattern, Writer};
use crate::date::DateFields;
use crate::locale::LocaleData;
use crate::parts::{Part, PartKind, PartSource, Parts, Sink};

/// El mayor campo en que difieren dos fechas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd)]
enum Difference {
    Era,
    Year,
    Month,
    Day,
    HalfDay,
    Hour,
    Minute,
    Second,
    Millisecond,
}

use Difference::{Day, Era, HalfDay, Hour, Millisecond, Minute, Month, Second, Year};

/// Lo que se hace para una diferencia.
#[derive(Debug, Clone)]
enum Plan {
    /// Los dos extremos comparten lo que no cambia: un patrón para el primero y otro para el segundo.
    Split(Pattern, Pattern),
    /// Los dos enteros, con este patrón.
    Whole(Pattern),
}

/// Los planes de un formateador.
#[derive(Debug, Clone)]
pub(super) struct Intervals {
    /// Uno por diferencia, de la era al minuto.
    plans: [Option<Plan>; 7],
    /// El patrón de una fecha sola, para cuando no hay plan.
    single: Pattern,
    /// El campo más pequeño que se escribe: lo que difiera por debajo no se ve.
    smallest: Difference,
    /// Si se escriben fecha y hora: la plantilla que las une y el patrón de cada una.
    date_and_time: Option<(&'static str, Pattern, Pattern)>,
    /// `{0} – {1}`.
    fallback: &'static str,
}

/// Prepara los planes.
struct Builder {
    data: LocaleData,
    generator: &'static Generator,
    clock: HourCycle,
    request: Request<'static>,
    /// Los patrones de intervalo encontrados, con los dos extremos juntos.
    shared: [Option<String>; 7],
    /// Los patrones de fecha con los que se escriben enteros los dos extremos.
    whole: [Option<String>; 7],
}

/// En qué se diferencian el esqueleto pedido y el que se ha encontrado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Match {
    Exact,
    /// Los mismos campos con otros anchos.
    Widths,
    /// Los mismos campos con otras letras: `z` por `v`, `K` por `h`.
    Letters,
}

impl Intervals {
    /// `skeleton` es el del patrón del formateador.
    pub fn new(data: LocaleData, skeleton: &str, clock: HourCycle, numbering: &str) -> Intervals {
        let [decimal, ..]: [&str; 2] = data.by_digits("symbols", numbering, "");
        let request = Request { match_hour_width: false, decimal };
        let mut builder = Builder {
            data,
            generator: Generator::of(data),
            clock,
            request,
            shared: [const { None }; 7],
            whole: [const { None }; 7],
        };
        let (date, time) = split_skeleton(&single_hour(skeleton));
        builder.plan(skeleton, &date, &time);
        let styles: [&str; 13] = data.fields("calendar", "styles");
        let (date, time) = (normalize(&date), normalize(&time));
        let date_and_time = (!date.is_empty() && !time.is_empty())
            .then(|| (styles[8], Pattern::parse(&builder.best(&date)), Pattern::parse(&builder.best(&time))));
        Intervals {
            single: Pattern::parse(&builder.best(skeleton)),
            smallest: smallest_field(skeleton),
            date_and_time,
            fallback: data.get("interval", "fallback"),
            plans: builder.finish(),
        }
    }

    /// Los trozos, o `None` si los dos extremos se escriben igual y basta con uno.
    pub fn format(&self, writer: &Writer, start: f64, end: f64) -> Option<Vec<Part>> {
        let fields = [start, end].map(|t| DateFields::from_time(writer.zone.to_local(t)));
        let difference = difference(&fields[0], &fields[1])?;
        let mut out = Parts::new();
        let whole = |pattern: &Pattern, out: &mut Parts| {
            let (before, rest) = self.fallback.split_once("{0}").unwrap_or(("", self.fallback));
            let (middle, after) = rest.split_once("{1}").unwrap_or((rest, ""));
            out.push(PartKind::Literal, before);
            writer.write(pattern, start, &fields[0], out);
            out.push(PartKind::Literal, middle);
            writer.write(pattern, end, &fields[1], out);
            out.push(PartKind::Literal, after);
        };
        match self.plans.get(difference as usize).and_then(Option::as_ref) {
            Some(Plan::Split(first, second)) => {
                writer.write(first, start, &fields[0], &mut out);
                writer.write(second, end, &fields[1], &mut out);
            }
            Some(Plan::Whole(pattern)) => whole(pattern, &mut out),
            None if difference > self.smallest => return None,
            None => match &self.date_and_time {
                // El mismo día: la fecha se escribe una vez.
                Some((joiner, date, time)) if difference >= HalfDay => {
                    let (before, rest) = joiner.split_once("{1}").unwrap_or(("", joiner));
                    let (middle, after) = rest.split_once("{0}").unwrap_or((rest, ""));
                    out.push(PartKind::Literal, before);
                    writer.write(date, start, &fields[0], &mut out);
                    out.push(PartKind::Literal, middle);
                    whole(time, &mut out);
                    out.push(PartKind::Literal, after);
                }
                _ => whole(&self.single, &mut out),
            },
        }
        with_sources(out.into_raw())
    }
}

/// Reparte los trozos entre los extremos: es de uno todo lo que va del primer campo repetido al último. Sin ninguno repetido no
/// hay intervalo.
fn with_sources(mut parts: Vec<Part>) -> Option<Vec<Part>> {
    let mut spans: Option<[(usize, usize); 2]> = None;
    for i in 0..parts.len() {
        if parts[i].kind == PartKind::Literal {
            continue;
        }
        let Some(j) = (i + 1..parts.len()).find(|j| parts[*j].kind == parts[i].kind) else {
            continue;
        };
        let [first, second] = spans.get_or_insert([(i, i), (j, j)]);
        *first = (first.0.min(i), first.1.max(i));
        *second = (second.0.min(j), second.1.max(j));
    }
    let [first, second] = spans?;
    for (i, part) in parts.iter_mut().enumerate() {
        let within = |span: (usize, usize)| (span.0..=span.1).contains(&i);
        if within(first) {
            part.source = PartSource::Start;
        } else if within(second) {
            part.source = PartSource::End;
        }
    }
    Some(parts)
}

fn difference(a: &DateFields, b: &DateFields) -> Option<Difference> {
    let year = |f: &DateFields| if f.year > 0 { f.year } else { 1 - f.year };
    [
        (Era, (a.year > 0) != (b.year > 0)),
        (Year, year(a) != year(b)),
        (Month, a.month != b.month),
        (Day, a.day != b.day),
        (HalfDay, a.hour / 12 != b.hour / 12),
        (Hour, a.hour != b.hour),
        (Minute, a.minute != b.minute),
        (Second, a.second != b.second),
        (Millisecond, a.millisecond != b.millisecond),
    ]
    .into_iter()
    .find_map(|(field, differs)| differs.then_some(field))
}

/// Los esqueletos de la fecha y de la hora, con la hora y la zona como las espera CLDR.
fn split_skeleton(skeleton: &str) -> (String, String) {
    let (mut date, mut time) = (String::new(), String::new());
    for token in tokens(skeleton) {
        let Token::Field(letter, length) = token else { continue };
        let out = match Field::of(letter) {
            // ICU no prevé intervalos con el desplazamiento de la zona, y lo omite.
            None => continue,
            Some(_) if letter == 'O' => continue,
            Some(field) if field.bit() & DATE_MASK != 0 => &mut date,
            Some(_) => &mut time,
        };
        out.extend(std::iter::repeat_n(letter, length));
    }
    (date, time)
}

/// El mismo esqueleto con los anchos que no distinguen los intervalos: las cifras del mes, del día y de la hora dan igual.
fn normalize(skeleton: &str) -> String {
    let mut out = String::with_capacity(skeleton.len());
    for token in tokens(skeleton) {
        let Token::Field(letter, length) = token else { continue };
        let length = match letter {
            'M' if length < 3 => 1,
            'E' if length <= 3 => 1,
            'd' | 'h' | 'H' | 'k' | 'K' | 'm' | 'z' | 'v' => 1,
            _ => length,
        };
        out.extend(std::iter::repeat_n(letter, length));
    }
    out
}

/// Deja en una letra la hora y, si la hay, la parte del día. Es lo primero que hace ICU con un esqueleto de intervalo.
fn single_hour(skeleton: &str) -> String {
    let has_hour = skeleton.chars().any(|c| Field::of(c) == Some(Field::Hour));
    let mut out = String::with_capacity(skeleton.len());
    for token in tokens(skeleton) {
        let Token::Field(letter, length) = token else { continue };
        let length = match Field::of(letter) {
            Some(Field::Hour) => 1,
            // La más corta de todas se respeta.
            Some(Field::DayPeriod) if has_hour && length < 5 => 1,
            _ => length,
        };
        out.extend(std::iter::repeat_n(letter, length));
    }
    out
}

/// El tamaño de un campo de los que ICU compara con la diferencia. «De la tarde» no lo tiene: no cuenta como si se viera.
fn difference_of(letter: char) -> Option<Difference> {
    Some(match Field::of(letter)? {
        Field::DayPeriod if letter == 'B' => return None,
        Field::Era | Field::Zone => Era,
        Field::Year => Year,
        Field::Month => Month,
        Field::Weekday | Field::Day => Day,
        Field::DayPeriod => HalfDay,
        Field::Hour => Hour,
        Field::Minute => Minute,
        Field::Second => Second,
        Field::FractionalSecond => Millisecond,
    })
}

fn smallest_field(skeleton: &str) -> Difference {
    skeleton.chars().filter_map(difference_of).fold(Era, |a, b| if b > a { b } else { a })
}

impl Builder {
    fn best(&self, skeleton: &str) -> String {
        with_hour_letter(&self.generator.best_pattern(skeleton, self.request), self.clock)
    }

    fn finish(self) -> [Option<Plan>; 7] {
        let mut whole = self.whole;
        let mut i = 0;
        self.shared.map(|shared| {
            let whole = whole[i].take();
            i += 1;
            match shared {
                Some(text) => {
                    let text = with_hour_letter(&text, self.clock);
                    let (first, second) = text.split_at(second_half(&text));
                    Some(Plan::Split(Pattern::parse(first), Pattern::parse(second)))
                }
                None => whole.map(|text| Plan::Whole(Pattern::parse(&text))),
            }
        })
    }

    fn plan(&mut self, skeleton: &str, date: &str, time: &str) {
        let found = self.plan_from_locale(&normalize(date), &normalize(time));
        if time.is_empty() || (!found && !date.is_empty()) {
            return;
        }
        // Si cambia algo que el patrón no enseña, hay que añadirlo: «15:00» de hoy a mañana necesita la fecha.
        let mut wider = if date.is_empty() { format!("yMd{time}") } else { skeleton.to_string() };
        for (field, letter) in [(Day, 'd'), (Month, 'M'), (Year, 'y'), (Era, 'G')] {
            if date.contains(letter) {
                continue;
            }
            if !wider.contains(letter) {
                wider.insert(0, letter);
            }
            self.whole[field as usize] = Some(self.best(&wider));
        }
        if date.is_empty() {
            return;
        }
        // Y donde solo cambia la hora, la fecha va delante una vez.
        let styles: [&str; 13] = self.data.fields("calendar", "styles");
        let date = self.best(date);
        for field in [HalfDay, Hour, Minute] {
            if let Some(text) = &mut self.shared[field as usize] {
                *text = join_with(styles[8], &date, text);
            }
        }
    }

    /// Busca los patrones de intervalo del idioma para la hora o, si no la hay, para la fecha. Falso si no los tiene con esos campos.
    fn plan_from_locale(&mut self, date: &str, time: &str) -> bool {
        let wanted = if time.is_empty() { date } else { time };
        let Some((found, how)) = self.closest(wanted) else {
            return false;
        };
        if !time.is_empty() {
            for field in [Minute, Hour, HalfDay] {
                self.share(field, wanted, found, how);
            }
            return true;
        }
        self.share_wider(Day, wanted, found, how);
        // Para «enero – febrero» sirve lo que se declara para el mes con otros campos; y desde ahí se añade el año y la era.
        let (mut wanted, mut found) = (wanted.to_string(), found.to_string());
        let mut is_wider = false;
        for (field, letter) in [(Month, 'M'), (Year, 'y'), (Era, 'G')] {
            is_wider |= self.share_wider(field, &wanted, &found, how) && field == Month;
            if is_wider {
                wanted.insert(0, letter);
                found.insert(0, letter);
            }
        }
        true
    }

    /// Apunta el patrón de `found` para una diferencia, con los anchos de `wanted`.
    fn share(&mut self, field: Difference, wanted: &str, found: &str, how: Match) -> bool {
        let mut pattern = self.interval(found, field);
        if pattern.is_none() && field == HalfDay && smallest_field(found) >= HalfDay {
            // En los relojes de 24 horas, pasar de la mañana a la tarde es solo cambiar de hora.
            pattern = self.interval(found, Hour);
        }
        let Some(pattern) = pattern else {
            return false;
        };
        self.shared[field as usize] = Some(widen(&pattern, wanted, found, how));
        true
    }

    /// Como [`Builder::share`], pero si no hay patrón prueba con el esqueleto que además lleva ese campo. Cierto si así lo hay.
    fn share_wider(&mut self, field: Difference, wanted: &str, found: &str, how: Match) -> bool {
        if self.share(field, wanted, found, how) || field > smallest_field(found) {
            return false;
        }
        let letter = ['G', 'y', 'M', 'd'][field as usize];
        let (wanted, found) = (format!("{letter}{wanted}"), format!("{letter}{found}"));
        if self.interval(&found, field).is_none()
            && how == Match::Exact
            && let Some((closest, how)) = self.closest(&found)
        {
            return self.share(field, &wanted, closest, how);
        }
        self.share(field, &wanted, &found, how)
    }

    /// El patrón declarado para un esqueleto y una diferencia.
    fn interval(&self, skeleton: &str, field: Difference) -> Option<String> {
        // Los campos van en el orden G, y, M, d, B, a, h, H, m.
        let positions: &[usize] = match field {
            Era => &[0],
            Year => &[1],
            Month => &[2],
            Day => &[3],
            HalfDay => &[4, 5],
            Hour => &[6, 7],
            Minute => &[8],
            Second | Millisecond => return None,
        };
        let fields: [&str; 9] = self.data.fields("interval", skeleton);
        let i = positions.iter().copied().find(|i| !fields[*i].is_empty())?;
        // `=` repite el último que se ha escrito.
        let text = fields[..=i].iter().rev().find(|f| !matches!(**f, "" | "="))?;
        // Y `P~medio~resto` es `P medio P resto`: casi todos repiten el mismo formato a los dos lados del guion.
        let mut parts = text.split('~');
        let (start, middle, rest) = (parts.next()?, parts.next(), parts.next().unwrap_or(""));
        Some(middle.map_or_else(|| start.to_string(), |middle| format!("{start}{middle}{start}{rest}")))
    }

    /// El esqueleto más parecido de los que tienen intervalos, si es que lleva los mismos campos.
    fn closest(&self, wanted: &str) -> Option<(&'static str, Match)> {
        // CLDR solo declara la hora con `h` y `H` y la zona con `v`.
        let common: String = wanted
            .chars()
            .filter(|c| !matches!(c, 'a' | 'b'))
            .map(|c| match c {
                'z' => 'v',
                'k' => 'H',
                'K' => 'h',
                c => c,
            })
            .collect();
        let widths = widths_of(&common);
        let entries = self.data.entries("interval").into_iter().filter(|(k, v)| *k != "fallback" && !v.is_empty());
        let (distance, same_fields, found) = entries
            .map(|(key, _)| {
                let (distance, same_fields) = interval_distance(&widths, &widths_of(key));
                (distance, same_fields, key)
            })
            .min_by_key(|(distance, ..)| *distance)?;
        let how = match distance {
            _ if common != wanted => Match::Letters,
            0 => Match::Exact,
            _ => Match::Widths,
        };
        same_fields.then_some((found, how))
    }
}

/// Cuántas veces aparece cada letra.
type LetterCounts = [i32; 128];

fn widths_of(skeleton: &str) -> LetterCounts {
    let mut out = [0; 128];
    for b in skeleton.bytes().filter(u8::is_ascii) {
        out[usize::from(b)] += 1;
    }
    out
}

/// Cuánto se parecen dos esqueletos de intervalo, y si llevan los mismos campos.
fn interval_distance(wanted: &LetterCounts, other: &LetterCounts) -> (i32, bool) {
    let mut total = 0;
    let mut same_fields = true;
    for (letter, (&a, &b)) in wanted.iter().zip(other).enumerate() {
        if a == b {
        } else if a == 0 || b == 0 {
            same_fields = false;
            total += 0x1000;
        } else if letter == usize::from(b'M') && (a <= 2) != (b <= 2) {
            total += 0x100;
        } else {
            total += (a - b).abs();
        }
    }
    (total, same_fields)
}

/// Da a un patrón de intervalo los anchos y las letras que se piden.
fn widen(pattern: &str, wanted: &str, found: &str, how: Match) -> String {
    if how == Match::Exact {
        return pattern.to_string();
    }
    let (wanted_widths, found_widths) = (widths_of(wanted), widths_of(found));
    let mut out = String::with_capacity(pattern.len() + 8);
    for token in tokens(pattern) {
        match token {
            Token::Literal(text) => out.push_str(text),
            Token::Field(letter, length) => {
                let key = if letter == 'L' { 'M' } else { letter } as usize;
                let (theirs, ours) =
                    (found_widths[key].max(i32::from(letter == 'a')) as usize, wanted_widths[key] as usize);
                let new = match letter {
                    'v' if how == Match::Letters && wanted.contains('z') => 'z',
                    c => c,
                };
                out.extend(std::iter::repeat_n(new, if theirs == length && ours > theirs { ours } else { length }));
            }
        }
    }
    out
}

/// Dónde empieza el segundo extremo: en el primer campo que se repite.
fn second_half(pattern: &str) -> usize {
    let mut seen = Vec::new();
    let mut at = 0;
    for token in tokens(pattern) {
        match token {
            Token::Literal(text) => at += text.len(),
            Token::Field(letter, _) if seen.contains(&letter) => return at,
            Token::Field(letter, length) => {
                seen.push(letter);
                at += length;
            }
        }
    }
    at
}
