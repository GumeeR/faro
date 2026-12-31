//! Cómo se llama una zona en un idioma: `TimeZoneFormat`, `TimeZoneNames` y `TimeZoneGenericNames` de ICU.
//!
//! CLDR agrupa las zonas en **usos** («metazonas»): Bogotá usa «Colombia»; Madrid y París, «Europe_Central». Los nombres son de los
//! usos, y qué uso tenía cada zona depende de la fecha. Cuando no hay nombre, se recurre al del país o la ciudad, y en última
//! instancia al desplazamiento («GMT-5»).

use super::zone::{TimeZone, ZoneState, zone_record};
use crate::locale::{Digits, LocaleData, world, world_section};
use std::fmt::Write;

crate::text_enum::text_enum! {
    /// Con qué forma se escribe la zona horaria: la opción `timeZoneName`.
    pub enum TimeZoneStyle {
        /// «COT», «GMT-5».
        Short = "short",
        /// «hora estándar de Colombia».
        Long = "long",
        /// «GMT-5».
        ShortOffset = "shortOffset",
        /// «GMT-05:00».
        LongOffset = "longOffset",
        /// «PT»: sin decir si es verano.
        ShortGeneric = "shortGeneric",
        /// «hora del Pacífico».
        LongGeneric = "longGeneric",
    }
}

/// Los tres nombres de un uso, cada uno en largo y en corto.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Generic,
    Standard,
    Daylight,
}

/// Escribe nombres de zona en un idioma.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ZoneNames {
    pub data: LocaleData,
    /// La región del idioma: en Canadá, la «hora central» es la de Winnipeg y no la de Chicago.
    pub region: &'static str,
    pub digits: Digits,
}

/// Cuánto se mira a los lados para decidir si una zona usa el horario de verano por esas fechas.
const DST_CHECK_RANGE: f64 = 184.0 * 86_400_000.0;

impl ZoneNames {
    pub fn new(data: LocaleData, numbering: &str) -> ZoneNames {
        ZoneNames { data, region: data.get("place", "region"), digits: Digits::of(numbering) }
    }

    /// El nombre en un instante.
    pub fn format(self, out: &mut String, zone: &TimeZone, time: f64, style: TimeZoneStyle) {
        let state = zone.state(time);
        let long = matches!(style, TimeZoneStyle::Long | TimeZoneStyle::LongOffset | TimeZoneStyle::LongGeneric);
        let name = match style {
            TimeZoneStyle::Long | TimeZoneStyle::Short => {
                let kind = if state.is_dst { Kind::Daylight } else { Kind::Standard };
                self.specific(zone.names_id(), time, kind, long)
            }
            TimeZoneStyle::LongGeneric | TimeZoneStyle::ShortGeneric => self.generic(zone, state, time, long),
            TimeZoneStyle::LongOffset | TimeZoneStyle::ShortOffset => None,
        };
        match name {
            Some(name) => out.push_str(&name),
            None => self.offset(out, state.offset, long),
        }
    }

    /// El nombre largo para `Date.prototype.toString`: el que tiene ahora la zona, aunque la fecha sea de otra época.
    pub fn long_name(self, zone: &TimeZone, state: ZoneState, now: f64) -> String {
        let kind = if state.is_dst { Kind::Daylight } else { Kind::Standard };
        self.specific(zone.names_id(), now, kind, true).unwrap_or_else(|| {
            let mut out = String::new();
            self.offset(&mut out, state.offset, true);
            out
        })
    }

    fn specific(self, id: &str, time: f64, kind: Kind, long: bool) -> Option<String> {
        self.name_in("zone", id, kind, long).or_else(|| self.name_in("metazone", metazone(id, time)?, kind, long))
    }

    /// Un nombre de la tabla de zonas o de la de usos.
    fn name_in(self, section: &str, key: &str, kind: Kind, long: bool) -> Option<String> {
        let fields: [&str; 6] = self.data.fields(section, key);
        let index = kind as usize;
        if !long {
            return Some(fields[3 + index]).filter(|n| !n.is_empty()).map(str::to_string);
        }
        // «hora __de Chile|estándar |de verano »: lo que va entre los guiones bajos cambia de un nombre a otro.
        let mut parts = fields[0].split('_');
        let name = match (parts.next(), parts.next(), parts.next()) {
            (Some(before), Some(generic), Some(after)) => {
                format!("{before}{}{after}", if kind == Kind::Generic { generic } else { fields[index] })
            }
            _ => fields[index].to_string(),
        };
        (!name.is_empty()).then_some(name)
    }

    fn generic(self, zone: &TimeZone, state: ZoneState, time: f64, long: bool) -> Option<String> {
        let id = zone.names_id();
        self.name_in("zone", id, Kind::Generic, long)
            .or_else(|| self.generic_from_metazone(zone, state, time, long))
            .or_else(|| self.location(id))
    }

    fn generic_from_metazone(self, zone: &TimeZone, state: ZoneState, time: f64, long: bool) -> Option<String> {
        let id = zone.names_id();
        let metazone = metazone(id, time)?;
        let generic = self.name_in("metazone", metazone, Kind::Generic, long);
        if !state.is_dst && !zone.uses_daylight_near(time) {
            // Donde no se cambia la hora, «hora estándar» dice más que «hora».
            if let Some(standard) = self.specific(id, time, Kind::Standard, long) {
                // Algunos idiomas llaman igual a las dos: entonces puede hacer falta aclarar el lugar.
                if generic.as_ref().is_none_or(|g| g.to_lowercase() != standard.to_lowercase()) {
                    return Some(standard);
                }
            }
        }
        let generic = generic?;
        let golden_id = golden_zone(metazone, self.region)?;
        if golden_id == id {
            return Some(generic);
        }
        // Si la zona que representa al uso tiene ahora otra hora, el nombre a secas engañaría.
        let golden = TimeZone::get(golden_id)?;
        let local = time + f64::from(state.offset) * 1000.0;
        if golden.last_state_at(local) == state {
            return Some(generic);
        }
        let pattern = self.data.get("zone-pattern", "fallbackFormat");
        Some(pattern.replace("{0}", &self.partial_location(id, metazone)).replace("{1}", &generic))
    }

    /// «hora de Colombia»: el país, si solo tiene una zona o esta es la principal; si no, la ciudad.
    fn location(self, id: &str) -> Option<String> {
        let country = country(id)?;
        let is_primary = match world("primary-zone", country) {
            Some(primary) => primary == id,
            None => zones_of(country).count() == 1,
        };
        let place = if is_primary { self.region_name(country) } else { self.city(id)? };
        Some(self.data.get("zone-pattern", "regionFormat").replace("{0}", &place))
    }

    fn partial_location(self, id: &str, metazone: &str) -> String {
        if let Some(country) = country(id)
            && golden_zone(metazone, country) == Some(id)
        {
            return self.region_name(country);
        }
        self.city(id).unwrap_or_else(|| id.to_string())
    }

    fn region_name(self, country: &str) -> String {
        let name = self.data.get("region", country);
        if name.is_empty() { country.to_string() } else { name.to_string() }
    }

    fn city(self, id: &str) -> Option<String> {
        let name = self.data.get("city", id);
        if !name.is_empty() {
            return Some(name.to_string());
        }
        let (_, city) = id.rsplit_once('/').filter(|_| !id.starts_with("Etc/"))?;
        Some(city.replace('_', " "))
    }

    /// «GMT-05:00» o, en corto, «GMT-5».
    pub fn offset(self, out: &mut String, seconds: i32, long: bool) {
        let (before, after) = self.data.get("zone-pattern", "gmtFormat").split_once("{0}").unwrap_or(("GMT", ""));
        let formats = self.data.get("zone-pattern", "hourFormat");
        let (positive, negative) = formats.split_once(';').unwrap_or(("+HH:mm", "-HH:mm"));
        let pattern = if seconds < 0 { negative } else { positive };
        let sign = &pattern[..pattern.find('H').unwrap_or(0)];
        let separator = pattern.trim_start_matches(sign).trim_matches(['H', 'm']);
        let total = seconds.unsigned_abs();
        let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
        let mut digits = String::new();
        let written = if long { write!(digits, "{hours:02}") } else { write!(digits, "{hours}") };
        debug_assert!(written.is_ok(), "escribir en un `String` no falla");
        for (value, needed) in [(minutes, long || minutes + seconds > 0), (seconds, seconds > 0)] {
            if needed {
                digits.push_str(separator);
                digits.push(char::from(b'0' + (value / 10) as u8));
                digits.push(char::from(b'0' + (value % 10) as u8));
            }
        }
        out.push_str(before);
        out.push_str(sign);
        self.digits.push_str(out, &digits);
        out.push_str(after);
    }
}

/// El uso horario de una zona en un instante.
fn metazone(id: &str, time: f64) -> Option<&'static str> {
    // CLDR empieza a contar en 1970 y acaba el último minuto de 9999.
    const END: f64 = 253_402_300_740_000.0;
    if !(0.0..END).contains(&time) {
        return None;
    }
    let minutes = (time / 60_000.0).floor();
    zone_record(id)?.split('|').skip(1).find_map(|usage| {
        let mut parts = usage.split(',');
        let name = parts.next()?;
        let mut limit = || parts.next().and_then(|t| t.parse::<f64>().ok());
        let (from, to) = (limit(), limit());
        (from.is_none_or(|f| minutes >= f) && to.is_none_or(|t| minutes < t)).then_some(name)
    })
}

/// El país de una zona, si es de uno.
fn country(id: &str) -> Option<&'static str> {
    zone_record(id)?.split('|').next().filter(|c| *c != "001")
}

fn zones_of(country: &str) -> impl Iterator<Item = (&'static str, &'static str)> {
    world_section("zone").iter().copied().filter(move |(_, record)| record.split('|').next() == Some(country))
}

/// La zona que representa a un uso en una región.
fn golden_zone(metazone: &str, region: &str) -> Option<&'static str> {
    let whole_world = world("metazone", metazone);
    match world("metazone", &format!("{metazone}/{region}")) {
        Some("-") => whole_world,
        Some(id) => Some(id),
        None => {
            // Si en la región lo usa una sola zona, es ella.
            let uses = |record: &str| record.split('|').skip(1).any(|u| u.split(',').next() == Some(metazone));
            let mut users = zones_of(region).filter(|(_, record)| uses(record));
            match (users.next(), users.next()) {
                (Some((id, _)), None) => Some(id),
                _ => whole_world,
            }
        }
    }
}

impl TimeZone {
    /// Lo que rige a una hora local. Si se repite, la segunda vez, que es como la lee ICU.
    fn last_state_at(&self, local: f64) -> ZoneState {
        let first = self.to_utc(local);
        let again = self.next_transition(first).map(|change| (change, local - f64::from(self.offset_ms(change))));
        self.state(again.filter(|(change, time)| time >= change).map_or(first, |(_, time)| time))
    }

    /// Si por esas fechas hay horario de verano, aunque ese día no lo haya.
    fn uses_daylight_near(&self, time: f64) -> bool {
        let at = (time / 1000.0).floor() as i64;
        let previous = self.history().previous_change(at);
        let next = self.history().next_change(at);
        let near = |change: i64| (change as f64 * 1000.0 - time).abs() < DST_CHECK_RANGE;
        // Antes del último cambio, y después del siguiente.
        previous.is_some_and(|t| near(t) && self.history().at(t - 1).is_dst)
            || next.is_some_and(|t| near(t) && self.history().at(t).is_dst)
    }
}
