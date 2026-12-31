//! Lo que se sabe de una lengua o de un país sin que nadie lo diga: `Intl.Locale.prototype.maximize`, `getWeekInfo`, `getHourCycles`…
//!
//! Los datos están en `datos/lugares/lugares.txt`, y la cabecera de quien los escribe, `generar.mjs`, dice qué hay en cada sección.

use super::data::{place, split, world_section};
use super::tag::LanguageTag;

/// La lengua, la escritura y el país, los tres.
type Full<'a> = [&'a str; 3];

fn likely(key: &str) -> Option<Full<'static>> {
    let mut parts = place("likely", key)?.split('-');
    Some(std::array::from_fn(|_| parts.next().unwrap_or("")))
}

/// Une las partes que no estén vacías.
fn join(parts: Full) -> String {
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join("-")
}

/// Un texto que no esté vacío, u otro.
fn or<'a>(text: &'a str, other: &'a str) -> &'a str {
    if text.is_empty() { other } else { text }
}

/// Completa lo que falte, que viene vacío. Una lengua de la que no se sabe nada se queda como está.
fn maximize<'a>([language, script, region]: Full<'a>) -> Full<'a> {
    if let Some(exact) = likely(&join([language, script, region])) {
        return exact;
    }
    if language != "und" {
        let Some(base) = likely(language) else { return [language, script, region] };
        let special = match (script, region) {
            ("", region) if !region.is_empty() => likely(&join([language, "", region])),
            (script, "") if !script.is_empty() => likely(&join([language, script, ""])),
            _ => None,
        };
        let [_, usual_script, usual_region] = special.unwrap_or(base);
        return [language, or(script, usual_script), or(region, usual_region)];
    }
    let anyone = likely("und").unwrap_or_default();
    let by_script = likely(&join(["und", script, ""])).filter(|_| !script.is_empty());
    let [spoken, written, _] = likely(&join(["und", "", region])).unwrap_or(anyone);
    match by_script {
        Some([language, _, home]) if region.is_empty() || script != written => [language, script, or(region, home)],
        _ => [spoken, or(script, written), or(region, anyone[2])],
    }
}

/// Lo que dice el calendario de un país: qué día empieza la semana y cuáles son de descanso, con el lunes como 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekInfo {
    /// El primer día.
    pub first_day: u8,
    /// Los días de descanso.
    pub weekend: Vec<u8>,
}

/// Los días de la semana como los escribe la clave `fw`, desde el lunes.
const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

fn list(text: &'static str) -> Vec<String> {
    text.split(',').map(str::to_string).collect()
}

/// Lo que contesta ICU de una clave que está sin valor.
fn keyword_or_yes(value: &str) -> Vec<String> {
    vec![or(value, "yes").to_string()]
}

impl LanguageTag {
    /// Las tres partes, sin las que solo dicen que no se sabe. La lengua está siempre.
    fn parts(&self) -> Full<'_> {
        let known = |part: Option<&'_ str>, unknown: &str| part.filter(|p| *p != unknown).is_some();
        [
            self.language(),
            if known(self.script(), "Zzzz") { self.script().unwrap_or("") } else { "" },
            if known(self.region(), "ZZ") { self.region().unwrap_or("") } else { "" },
        ]
    }

    /// La etiqueta con la escritura y el país más probables, si no los dice: `es` es `es-Latn-ES`. Lo demás se conserva.
    ///
    /// ```
    /// use faro_intl::LanguageTag;
    /// assert_eq!(LanguageTag::parse("zh-TW")?.maximize().to_string(), "zh-Hant-TW");
    /// assert_eq!(LanguageTag::parse("zh-Hant-TW")?.minimize().to_string(), "zh-TW");
    /// # Ok::<(), faro_intl::Error>(())
    /// ```
    #[must_use]
    pub fn maximize(&self) -> LanguageTag {
        let parts = maximize(self.parts());
        if parts.contains(&"") { self.clone() } else { self.with_parts(parts) }
    }

    /// La etiqueta más corta de la que se deduce lo mismo.
    #[must_use]
    pub fn minimize(&self) -> LanguageTag {
        let full = maximize(self.parts());
        if full.contains(&"") {
            return self.clone();
        }
        let [language, script, region] = full;
        let shorter = [[language, "", ""], [language, "", region], [language, script, ""]];
        self.with_parts(shorter.into_iter().find(|parts| maximize(*parts) == full).unwrap_or(full))
    }

    /// El país que dice una clave, con lo que siga: `rg-dezzzz`, `sd-usca`.
    fn keyword_region(&self, key: &str) -> Option<String> {
        let value = self.keyword(key).filter(|value| value.len() > 2)?;
        let region = value.get(..2)?.to_ascii_uppercase();
        place("region", &region).is_some().then_some(region)
    }

    /// Lo que se sabe del país del que hay que mirar las costumbres: el de la clave `rg`, el de la etiqueta o el más probable.
    fn customs(&self) -> (String, [&'static str; 4]) {
        let region = self.keyword_region("rg").or_else(|| self.region().map(str::to_string));
        let region = region.unwrap_or_else(|| maximize(self.parts())[2].to_string());
        let known = place("region", &region).or_else(|| place("region", "001"));
        (region, split(known.unwrap_or("")))
    }

    /// Los calendarios que se usan allí, del más al menos corriente, o el que diga la etiqueta.
    pub fn calendars(&self) -> Vec<String> {
        self.keyword("ca").map_or_else(|| list(self.customs().1[3]), keyword_or_yes)
    }

    /// Las ordenaciones que tiene esa lengua, además de la corriente, o la que diga la etiqueta.
    pub fn collations(&self) -> Vec<String> {
        let known = || place("collation", self.language()).unwrap_or("emoji,eor");
        self.keyword("co").map_or_else(|| list(known()), keyword_or_yes)
    }

    /// Los relojes que se usan allí, o el que diga la etiqueta.
    pub fn hour_cycles(&self) -> Vec<String> {
        let known = || {
            let (region, customs) = self.customs();
            let special = place("hours", &format!("{}-{region}", self.language()));
            list(special.unwrap_or(customs[0]))
        };
        self.keyword("hc").map_or_else(known, keyword_or_yes)
    }

    /// Los sistemas de cifras de esa lengua, o el que diga la etiqueta.
    pub fn numbering_systems(&self) -> Vec<String> {
        let known = || {
            let language = self.language();
            let with = |part: Option<&str>| place("numbering", &format!("{language}-{}", part?));
            let usual = maximize([language, "", ""])[1];
            let is_other_script = self.script().is_some_and(|script| script != usual);
            let special = with(self.script()).or_else(|| with(self.region()).filter(|_| !is_other_script));
            let general = place("numbering", language).filter(|_| !is_other_script);
            list(special.or(general).unwrap_or("latn"))
        };
        self.keyword("nu").map_or_else(known, keyword_or_yes)
    }

    /// Las zonas horarias del país, en orden alfabético. `None` si la etiqueta no dice ninguno.
    pub fn time_zones(&self) -> Option<Vec<&'static str>> {
        let region = self.region()?;
        let is_there = |(_, value): &&(&str, &'static str)| split::<1>(value)[0] == region;
        let is_place = |name: &&str| name.contains('/') && !name.starts_with("Etc/");
        Some(world_section("zone").iter().filter(is_there).map(|(name, _)| *name).filter(is_place).collect())
    }

    /// Si se escribe de derecha a izquierda.
    pub fn is_right_to_left(&self) -> bool {
        place("direction", maximize(self.parts())[1]).is_some()
    }

    /// Cómo es la semana.
    pub fn week_info(&self) -> WeekInfo {
        // Aquí, si no hay país, cuenta también la provincia.
        let province = self.keyword_region("sd").filter(|_| self.region().is_none() && self.keyword("rg").is_none());
        let customs = province.and_then(|region| place("region", &region)).map(split);
        let [_, first_day, weekend, _] = customs.unwrap_or_else(|| self.customs().1);
        let chosen = self.keyword("fw").and_then(|day| DAYS.iter().position(|d| *d == day)).map(|at| at as u8 + 1);
        WeekInfo {
            first_day: chosen.or_else(|| first_day.parse().ok()).unwrap_or(1),
            weekend: weekend.split(',').filter_map(|day| day.parse().ok()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(text: &str) -> LanguageTag {
        LanguageTag::parse(text).expect("es válida")
    }

    /// Lo que contesta Node, con cada etiqueta seguida de la completa y la más corta.
    #[test]
    fn las_etiquetas_se_completan_y_se_acortan_como_en_v8() {
        let cases = "zh>zh-Hans-CN>zh zh-TW>zh-Hant-TW>zh-TW zh-Hant>zh-Hant-TW>zh-TW und-419>es-Latn-419>es-419 \
            und-CO>es-Latn-CO>es-CO und-Cyrl>ru-Cyrl-RU>ru sr-Latn-RS>sr-Latn-RS>sr-Latn sr-RS>sr-Cyrl-RS>sr xx>xx>xx \
            en-Shaw>en-Shaw-GB>en-Shaw ja-u-ca-japanese>ja-Jpan-JP-u-ca-japanese>ja-u-ca-japanese agq>agq-Latn-CM>agq \
            art>art>art ku-TR>ku-Latn-TR>ku az-IR>az-Arab-IR>az-IR es-Latn-419>es-Latn-419>es-419 und-Latn-US>en-Latn-US>en \
            es-Zzzz>es-Latn-ES>es es-ZZ>es-Latn-ES>es und>en-Latn-US>en xx-CO>xx-CO>xx-CO xx-Cyrl>xx-Cyrl>xx-Cyrl \
            es-Cyrl>es-Cyrl-ES>es-Cyrl agq-CO>agq-Latn-CO>agq-CO und-Cyrl-CO>ru-Cyrl-CO>ru-CO und-Hant-CN>yue-Hant-CN>yue-Hant-CN \
            en-Hant>en-Hant-US>en-Hant und-ZZ>en-Latn-US>en es-XX>es-Latn-XX>es-XX und-XA>en-Latn-XA>en-XA sr-ME>sr-Latn-ME>sr-ME \
            sr-Cyrl-ME>sr-Cyrl-ME>sr-Cyrl-ME uz-AF>uz-Arab-AF>uz-AF es-ES-valencia>es-Latn-ES-valencia>es-valencia \
            und-Aaaa>en-Aaaa-US>en-Aaaa es-Aaaa>es-Aaaa-ES>es-Aaaa und-Latn-CO>es-Latn-CO>es-CO";
        for case in cases.split_whitespace() {
            let [input, full, short] = case.split('>').collect::<Vec<_>>()[..] else { panic!("{case}") };
            assert_eq!(tag(input).maximize().to_string(), full, "{input}");
            assert_eq!(tag(input).minimize().to_string(), short, "{input}");
        }
    }

    #[test]
    fn las_costumbres_son_las_del_pais() {
        assert_eq!(tag("es-US").week_info(), WeekInfo { first_day: 7, weekend: vec![6, 7] });
        assert_eq!(tag("es").week_info().first_day, 1);
        assert_eq!(tag("es-u-fw-sun-rg-dezzzz").week_info().first_day, 7);
        assert_eq!(tag("es-US-u-rg-dezzzz").hour_cycles(), ["h23"]);
        assert_eq!((tag("fr-CA").hour_cycles(), tag("en-CA").hour_cycles()), (list("h23"), list("h12")));
        assert_eq!(tag("ar-EG").calendars(), ["gregory", "coptic", "islamic", "islamic-civil", "islamic-tbla"]);
        assert_eq!((tag("ar-EG").numbering_systems(), tag("ar").numbering_systems()), (list("arab"), list("latn")));
        assert_eq!(
            (tag("pa-Arab").numbering_systems(), tag("fa-Latn").numbering_systems()),
            (list("arabext"), list("latn"))
        );
        assert_eq!(tag("en-ZZ").week_info().first_day, 1, "no es lo mismo que no decirlo");
        assert_eq!(tag("es-CO").time_zones(), Some(vec!["America/Bogota"]));
        assert_eq!((tag("es").time_zones(), tag("es-419").time_zones()), (None, Some(Vec::new())));
        assert!(
            tag("en-Arab").is_right_to_left() && tag("he").is_right_to_left() && !tag("ar-Latn").is_right_to_left()
        );
    }
}
