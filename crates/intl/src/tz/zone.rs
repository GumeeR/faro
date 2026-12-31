//! Una zona horaria con nombre: de instantes a hora local y al revés.

use super::tzif::ZoneHistory;
use crate::Error;
use crate::locale::{world, world_section};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// Dónde guardan las zonas los sistemas Unix.
const FOLDER: &str = "/usr/share/zoneinfo";

/// Un archivo de zona ocupa unos pocos KB. Uno mucho mayor no es una zona.
const MAX_FILE: u64 = 256 * 1024;

/// Una zona horaria. Se piden por nombre con [`TimeZone::get`], que las guarda: clonar el `Arc` no cuesta nada.
///
/// ```
/// use faro_intl::TimeZone;
/// let bogota = TimeZone::get("america/bogota").expect("está en el sistema");
/// assert_eq!(bogota.id(), "America/Bogota");
/// // Colombia solo ha tenido horario de verano una vez, desde mayo de 1992 hasta principios de 1993.
/// assert_eq!(bogota.offset_ms(720_000_000_000.0), -4 * 3_600_000);
/// assert_eq!(bogota.offset_ms(1_700_000_000_000.0), -5 * 3_600_000);
/// ```
#[derive(Debug)]
pub struct TimeZone {
    id: String,
    /// Con qué nombre se buscan los suyos en los datos de idiomas, si no es el mismo.
    names_id: Option<&'static str>,
    history: ZoneHistory,
}

/// Lo que se está usando en un instante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ZoneState {
    /// Segundos al este de Greenwich.
    pub offset: i32,
    pub is_dst: bool,
}

fn seconds(ms: f64) -> i64 {
    (ms / 1000.0).floor() as i64
}

impl TimeZone {
    /// La zona con ese nombre: uno de la IANA sin distinguir mayúsculas (`Europe/Madrid`, `US/Pacific`) o un desplazamiento
    /// (`+05:30`, `-05`). `None` si no se conoce.
    pub fn get(name: &str) -> Option<Arc<TimeZone>> {
        if let Some(minutes) = parse_offset(name) {
            return Some(Arc::new(TimeZone::fixed(minutes)));
        }
        static OPEN: LazyLock<Mutex<HashMap<&'static str, Arc<TimeZone>>>> = LazyLock::new(Mutex::default);
        let id = canonical_name(name)?;
        let mut open = OPEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(zone) = open.get(id) {
            return Some(zone.clone());
        }
        let zone = match id {
            // V8 llama «UTC» a las dos, pero la segunda conserva sus nombres: «hora del meridiano de Greenwich».
            "Etc/UTC" | "Etc/GMT" => {
                TimeZone { id: "UTC".to_string(), names_id: Some(id), history: ZoneHistory::fixed(0) }
            }
            _ => TimeZone { id: id.to_string(), names_id: None, history: load(id)? },
        };
        let zone = Arc::new(zone);
        open.insert(id, zone.clone());
        Some(zone)
    }

    /// Como [`TimeZone::get`], con el error de la opción `timeZone`.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no se conoce.
    pub fn required(name: &str) -> Result<Arc<TimeZone>, Error> {
        TimeZone::get(name).ok_or_else(|| Error::range(format!("Invalid time zone specified: {name}")))
    }

    /// La del equipo: la de la variable `TZ` o la que diga `/etc/localtime`. Si no se sabe, UTC.
    ///
    /// Se mira cada vez: quien la use a menudo debe guardarla, y volver a pedirla si la persona viaja.
    pub fn system() -> Arc<TimeZone> {
        let from_variable = || {
            let value = std::env::var("TZ").ok()?;
            let name = value.trim_start_matches(':');
            TimeZone::get(name.rsplit_once("zoneinfo/").map_or(name, |(_, n)| n))
        };
        let from_link = || {
            let target = std::fs::canonicalize("/etc/localtime").ok()?;
            // En macOS el enlace pasa por una carpeta con la versión: lo que importa es lo que sigue a `zoneinfo/`.
            let (_, name) = target.to_str()?.rsplit_once("zoneinfo/")?;
            TimeZone::get(name)
        };
        let from_copy = || {
            let history = ZoneHistory::parse(&read_limited("/etc/localtime")?)?;
            // Sin enlace no hay nombre. La hora será la buena, y se anuncia como desconocida.
            Some(Arc::new(TimeZone { id: "Etc/Unknown".to_string(), names_id: None, history }))
        };
        from_variable().or_else(from_link).or_else(from_copy).unwrap_or_else(TimeZone::utc)
    }

    /// UTC.
    pub fn utc() -> Arc<TimeZone> {
        TimeZone::get("UTC").expect("UTC no depende de ningún archivo")
    }

    fn fixed(minutes: i32) -> TimeZone {
        let sign = if minutes < 0 { '-' } else { '+' };
        let id = format!("{sign}{:02}:{:02}", minutes.abs() / 60, minutes.abs() % 60);
        TimeZone { id, names_id: (minutes == 0).then_some("Etc/GMT"), history: ZoneHistory::fixed(minutes * 60) }
    }

    /// El nombre que da `resolvedOptions().timeZone`. Como en V8, es el de CLDR: `Asia/Calcutta` y no `Asia/Kolkata`.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Las que enumera `Intl.supportedValuesOf('timeZone')`: las de un lugar, en orden alfabético.
    pub fn available() -> impl Iterator<Item = &'static str> {
        let zones = world_section("zone").iter().map(|(name, _)| *name);
        zones.filter(|name| name.contains('/') && !name.starts_with("Etc/"))
    }

    pub(crate) fn state(&self, time: f64) -> ZoneState {
        let offset = self.history.at(seconds(time));
        ZoneState { offset: offset.seconds, is_dst: offset.is_dst }
    }

    /// Milisegundos que hay que sumar a un instante para tener la hora local.
    pub fn offset_ms(&self, time: f64) -> i32 {
        self.state(time).offset * 1000
    }

    /// Si en ese instante rige el horario de verano.
    pub fn is_daylight(&self, time: f64) -> bool {
        self.state(time).is_dst
    }

    /// `LocalTime(t)`: la hora local de un instante, como si fuera UTC.
    pub fn to_local(&self, time: f64) -> f64 {
        time + f64::from(self.offset_ms(time))
    }

    /// `UTC(t)`: el instante de una hora local.
    ///
    /// Una hora que se repite, al atrasar los relojes, es la primera de las dos. Una que no existe, al adelantarlos, se lee con
    /// el desplazamiento de antes del cambio, y sale una hora más tarde.
    ///
    /// ```
    /// use faro_intl::{TimeZone, make_date, make_day, make_time};
    /// let madrid = TimeZone::get("Europe/Madrid").expect("está en el sistema");
    /// let local = |month, day, hour| make_date(make_day(2024.0, month, day), make_time(hour, 30.0, 0.0, 0.0));
    /// assert_eq!(madrid.to_utc(local(9.0, 27.0, 2.0)), local(9.0, 27.0, 0.0)); // las 2:30 de verano
    /// assert_eq!(madrid.to_utc(local(2.0, 31.0, 2.0)), local(2.0, 31.0, 1.0)); // son las 3:30
    /// ```
    pub fn to_utc(&self, local: f64) -> f64 {
        if !local.is_finite() {
            return f64::NAN;
        }
        // Ningún desplazamiento pasa de un día y ninguna zona cambia dos veces en dos: el de antes y el de después de un posible
        // cambio son los de un día antes y un día después.
        const DAY: f64 = 86_400_000.0;
        let before = f64::from(self.offset_ms(local - DAY));
        let after = f64::from(self.offset_ms(local + DAY));
        if before == after {
            // Puede haber habido un cambio de ida y vuelta, o uno justo en medio que no afecte: se comprueba.
            let time = local - before;
            return if f64::from(self.offset_ms(time)) == before { time } else { self.search(local) };
        }
        for offset in [before, after] {
            let time = local - offset;
            if f64::from(self.offset_ms(time)) == offset {
                return time;
            }
        }
        self.search(local)
    }

    /// El caso raro, con varios cambios cerca: se recorren uno a uno.
    fn search(&self, local: f64) -> f64 {
        const DAY: f64 = 86_400_000.0;
        let mut start = local - 2.0 * DAY;
        loop {
            let offset = f64::from(self.offset_ms(start));
            let end = self.next_transition(start).unwrap_or(f64::INFINITY);
            // Si la hora cae después de este tramo y antes del siguiente, no existe: vale el desplazamiento de este.
            let next_offset = if end.is_finite() { f64::from(self.offset_ms(end)) } else { offset };
            if local - offset < end || local < end + next_offset {
                return local - offset;
            }
            start = end;
        }
    }

    /// El primer cambio de hora posterior a un instante.
    pub fn next_transition(&self, time: f64) -> Option<f64> {
        let mut at = seconds(time);
        // Algunos cambios solo dicen que ya no es horario de verano, sin mover el reloj.
        for _ in 0..1000 {
            let next = self.history.next_change(at)?;
            if self.history.at(next).seconds != self.history.at(next - 1).seconds {
                return Some(next as f64 * 1000.0);
            }
            at = next;
        }
        None
    }

    pub(crate) fn names_id(&self) -> &str {
        self.names_id.unwrap_or(&self.id)
    }

    pub(super) fn history(&self) -> &ZoneHistory {
        &self.history
    }
}

/// `±hh`, `±hhmm` o `±hh:mm`, en minutos. También con el signo menos de imprenta.
fn parse_offset(name: &str) -> Option<i32> {
    let (sign, rest) = match name.chars().next()? {
        '+' => (1, &name[1..]),
        '-' => (-1, &name[1..]),
        minus @ '\u{2212}' => (-1, &name[minus.len_utf8()..]),
        _ => return None,
    };
    let digits: Vec<i32> = match rest.as_bytes() {
        [a, b] => vec![*a, *b, b'0', b'0'],
        [a, b, c, d] | [a, b, b':', c, d] => vec![*a, *b, *c, *d],
        _ => return None,
    }
    .into_iter()
    .map(|b| b.is_ascii_digit().then(|| i32::from(b - b'0')))
    .collect::<Option<_>>()?;
    let (hours, minutes) = (digits[0] * 10 + digits[1], digits[2] * 10 + digits[3]);
    (hours < 24 && minutes < 60).then_some(sign * (hours * 60 + minutes))
}

/// El nombre de CLDR para uno de la IANA, escrito como sea.
fn canonical_name(name: &str) -> Option<&'static str> {
    static NAMES: LazyLock<HashMap<String, &'static str>> = LazyLock::new(|| {
        let zones = world_section("zone").iter().map(|(name, _)| (*name, *name));
        let aliases = world_section("zone-alias").iter().copied();
        zones.chain(aliases).map(|(name, id)| (name.to_ascii_lowercase(), id)).collect()
    });
    let name = name.to_ascii_lowercase();
    // V8 toma estos nombres por UTC antes de preguntar a ICU, que los tiene por Greenwich.
    if ["gmt", "gmt0", "gmt+0", "gmt-0", "etc/gmt"].contains(&name.as_str()) {
        return Some("Etc/UTC");
    }
    NAMES.get(&name).copied()
}

/// Lee el archivo de una zona. Hay sistemas que no traen los nombres antiguos, que son los que usa CLDR: se prueba con todos.
fn load(id: &str) -> Option<ZoneHistory> {
    let aliases = world_section("zone-alias").iter().filter(|(_, to)| *to == id).map(|(name, _)| *name);
    let names = std::iter::once(id).chain(aliases);
    let mut history =
        names.into_iter().find_map(|name| ZoneHistory::parse(&read_limited(&format!("{FOLDER}/{name}"))?))?;
    if let Some(time) = world("permanent-daylight", id).and_then(|t| t.parse().ok()) {
        history.keep_daylight_from(time);
    }
    Some(history)
}

fn read_limited(path: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_FILE).read_to_end(&mut data).ok()?;
    Some(data)
}

/// La región de una zona (`CO`) y los usos horarios por los que ha pasado.
pub(super) fn zone_record(id: &str) -> Option<&'static str> {
    world("zone", id)
}
