//! Qué patrón usa un idioma para unos campos: `DateTimePatternGenerator` de ICU.
//!
//! CLDR trae un patrón para las combinaciones corrientes. Se elige el más parecido a lo que se pide, se le ajustan los anchos y, si
//! no cubre todos los campos, se juntan varios.

use super::skeleton::{DATE_MASK, Distance, Field, Skeleton, TIME_MASK, Token, is_numeric, tokens};
use crate::Width;
use crate::locale::LocaleData;
use std::sync::OnceLock;

/// Los patrones de un idioma.
#[derive(Debug)]
pub(super) struct Generator {
    data: LocaleData,
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    skeleton: Skeleton,
    pattern: &'static str,
    /// Si el idioma lo declara para ese esqueleto. Los demás salen de los formatos completos, y ceden ante cualquiera.
    is_declared: bool,
}

/// Los campos sueltos: con ellos siempre se puede escribir algo.
const SINGLE_FIELDS: [&str; 11] = ["G", "y", "M", "E", "d", "a", "H", "m", "s", "S", "v"];

/// Cómo llama CLDR a los campos cuando los añade a un patrón que no los tiene, y a sus nombres.
const APPEND_NAMES: [(&str, &str); 11] = [
    ("Era", "era"),
    ("Year", "year"),
    ("Month", "month"),
    ("Day-Of-Week", "weekday"),
    ("Day", "day"),
    ("DayPeriod", "dayperiod"),
    ("Hour", "hour"),
    ("Minute", "minute"),
    ("Second", "second"),
    ("FractionalSecond", ""),
    ("Timezone", "zone"),
];

/// Los ajustes que piden quienes usan el generador.
#[derive(Debug, Clone, Copy)]
pub(super) struct Request<'a> {
    /// Si el ancho de la hora es el que se pide; si no, el que prefiera el idioma.
    pub match_hour_width: bool,
    /// La coma o el punto antes de las milésimas.
    pub decimal: &'a str,
}

impl Generator {
    /// El de un idioma. Prepararlo cuesta, así que se hace una vez.
    pub fn of(data: LocaleData) -> &'static Generator {
        static ALL: [OnceLock<Generator>; LocaleData::COUNT] = [const { OnceLock::new() }; LocaleData::COUNT];
        ALL[data.index()].get_or_init(|| Generator::build(data))
    }

    fn build(data: LocaleData) -> Generator {
        let mut out = Generator { data, entries: Vec::with_capacity(128) };
        for field in SINGLE_FIELDS {
            out.add_derived(field);
        }
        // De largo a corto, y de cada largo la fecha y luego la hora.
        let styles: [&str; 8] = data.fields("calendar", "styles");
        for i in 0..4 {
            out.add_derived(styles[4 + i]);
            out.add_derived(styles[i]);
        }
        for (skeleton, pattern) in data.entries("available") {
            out.add_declared(skeleton, pattern);
        }
        // ICU los recorre por cajones, y dentro de cada uno en el orden en que llegaron.
        out.entries.sort_by_key(|e| e.skeleton.drawer());
        out
    }

    /// Añade un patrón que hace de esqueleto de sí mismo, si no hay ya uno para los mismos campos.
    fn add_derived(&mut self, pattern: &'static str) {
        let skeleton = Skeleton::of(pattern);
        if !self.entries.iter().any(|e| e.skeleton.same_base(&skeleton)) {
            self.entries.push(Entry { skeleton, pattern, is_declared: false });
        }
    }

    fn add_declared(&mut self, skeleton: &str, pattern: &'static str) {
        let skeleton = Skeleton::of(skeleton);
        match self.entries.iter_mut().find(|e| e.skeleton.same_fields(&skeleton)) {
            Some(entry) if entry.is_declared => {}
            Some(entry) => *entry = Entry { skeleton, pattern, is_declared: true },
            None => self.entries.push(Entry { skeleton, pattern, is_declared: true }),
        }
    }

    /// El patrón para un esqueleto.
    pub fn best_pattern(&self, skeleton: &str, request: Request) -> String {
        let wanted = Skeleton::of(skeleton);
        let (best, distance) = self.closest(&wanted, u32::MAX);
        if distance.missing == 0 && distance.extra == 0 {
            return adjust(best.pattern, &wanted, best, request, false);
        }
        let mask = wanted.mask();
        let date = self.assemble(&wanted, mask & DATE_MASK, request);
        let time = self.assemble(&wanted, mask & TIME_MASK, request);
        match (date.is_empty(), time.is_empty()) {
            (_, true) => date,
            (true, _) => time,
            _ => self.join(&wanted, &date, &time),
        }
    }

    /// La fecha y la hora juntas: «5 de enero, 15:07». La unión depende de cómo se escriba el mes.
    pub fn join(&self, wanted: &Skeleton, date: &str, time: &str) -> String {
        let style = match wanted.length(Field::Month) {
            4 if wanted.has(Field::Weekday) => 0,
            4 => 1,
            3 => 2,
            _ => 3,
        };
        join_with(joiner(self.data, style), date, time)
    }

    /// El patrón más parecido. En los empates gana el que deja sin cubrir los campos más pequeños.
    fn closest(&self, wanted: &Skeleton, mask: u32) -> (&Entry, Distance) {
        let mut entries = self.entries.iter().map(|e| (e, wanted.distance(&e.skeleton, mask)));
        let first = entries.next().expect("los campos sueltos están siempre");
        entries.fold(first, |best, next| {
            let (new, old) = (next.1, best.1);
            let wins = new.total < old.total || (new.total == old.total && new.missing > old.missing);
            if wins { next } else { best }
        })
    }

    /// Cubre los campos de `needed` con los patrones que haga falta.
    fn assemble(&self, wanted: &Skeleton, needed: u32, request: Request) -> String {
        if needed == 0 {
            return String::new();
        }
        let (best, distance) = self.closest(wanted, needed);
        let mut out = adjust(best.pattern, wanted, best, request, false);
        let mut missing = distance.missing;
        let fraction = Field::FractionalSecond.bit();
        let seconds = Field::Second.bit() | fraction;
        if missing & seconds == fraction && needed & seconds == seconds {
            // Las milésimas no se añaden al final: van pegadas a los segundos.
            out = adjust(&out, wanted, best, request, true);
            missing &= !fraction;
        }
        if missing == 0 {
            return out;
        }
        // Se añade un patrón más, y si aún así falta algo se queda sin escribir: ICU tampoco pasa de aquí.
        let (best, distance) = self.closest(wanted, missing);
        let found = missing & !distance.missing;
        if found == 0 {
            return out;
        }
        self.append(&out, &adjust(best.pattern, wanted, best, request, false), found.ilog2() as usize)
    }

    /// «2024 (día: 5)».
    fn append(&self, base: &str, added: &str, field: usize) -> String {
        let (item, name) = APPEND_NAMES[field];
        let pattern = match self.data.get("append", item) {
            "" => "{0} \u{251c}{2}: {1}\u{2524}",
            pattern => pattern,
        };
        let name = match self.data.by_width("field", name, Width::Long) {
            // Las milésimas no tienen nombre en CLDR, y así las llama ICU.
            "" => "F14",
            name => name,
        };
        pattern.replace("{2}", &format!("'{name}'")).replace("{0}", base).replace("{1}", added)
    }
}

/// La plantilla que une fecha y hora para un estilo de fecha, de 0 (completa) a 3 (corta).
pub(super) fn joiner(data: LocaleData, date_style: usize) -> &'static str {
    let at_time: [&str; 4] = data.fields("calendar", "at-time");
    let styles: [&str; 13] = data.fields("calendar", "styles");
    if at_time[date_style].is_empty() { styles[9 + date_style] } else { at_time[date_style] }
}

pub(super) fn join_with(joiner: &str, date: &str, time: &str) -> String {
    // Los patrones llevan comillas y no llaves: se pueden sustituir uno tras otro.
    joiner.replace("{1}", date).replace("{0}", time)
}

/// Da a un patrón los anchos que se piden: `adjustFieldTypes`.
fn adjust(pattern: &str, wanted: &Skeleton, found: &Entry, request: Request, add_fraction: bool) -> String {
    let mut out = String::with_capacity(pattern.len() + 8);
    for token in tokens(pattern) {
        let (letter, length) = match token {
            Token::Literal(text) => {
                out.push_str(text);
                continue;
            }
            Token::Field(letter, length) => (letter, length),
        };
        let mut put = |letter: char, length: usize| out.extend(std::iter::repeat_n(letter, length));
        let Some(field) = Field::of(letter) else {
            put(letter, length);
            continue;
        };
        if add_fraction && field == Field::Second {
            put(letter, length);
            out.push_str(request.decimal);
            out.extend(std::iter::repeat_n('S', wanted.length(Field::FractionalSecond)));
            continue;
        }
        if !wanted.has(field) {
            put(letter, length);
            continue;
        }
        let wanted_letter = wanted.letter(field);
        let wanted_length = match wanted.length(field) {
            1 | 2 if wanted_letter == 'E' => 3,
            n => n,
        };
        // El idioma sabe mejor que la petición cuántas cifras llevan los minutos, o que en su «MMM» el mes va en cifras.
        let follows_locale = match field {
            Field::Hour => !request.match_hour_width,
            Field::Minute | Field::Second => true,
            _ => false,
        };
        let as_declared = found.is_declared
            && wanted_letter != 'c'
            && (found.skeleton.length(field) == wanted_length
                || is_numeric(letter, length) != wanted.is_numeric(field));
        let keeps_length = follows_locale || as_declared;
        let new_letter = match field {
            Field::Hour | Field::Month | Field::Weekday | Field::Year => letter,
            _ => wanted_letter,
        };
        put(new_letter, if keeps_length { length } else { wanted_length });
    }
    out
}
