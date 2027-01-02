//! Los idiomas que se piden a las webs.

use std::sync::Arc;

use faro_intl::LanguageTag;

/// Donde se habla el español de América: entre el de cada país y el de todos va `es-419`.
const AMERICAN: [&str; 22] = [
    "AR", "BO", "BR", "BZ", "CL", "CO", "CR", "CU", "DO", "EC", "GT", "HN", "MX", "NI", "PA", "PE", "PR", "PY", "SV",
    "US", "UY", "VE",
];

/// Los idiomas en los que la persona quiere las webs, del que prefiere al que menos. Es lo que dicen `navigator.languages` y la cabecera `Accept-Language`, y el
/// primero es el de `Intl` y el de los campos de fecha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Languages(Arc<[String]>);

impl Default for Languages {
    /// El español de España.
    fn default() -> Languages {
        Languages(["es-ES", "es", "en"].map(str::to_owned).into())
    }
}

impl Languages {
    /// Los de alguien que tiene el equipo en ese idioma: ese, y los que lo contienen. Nada más, aunque entienda otros: cuantos más se digan, más fácil es
    /// reconocer a una persona entre las demás. Si no es un idioma, los de siempre.
    ///
    /// ```
    /// use faro_web::Languages;
    ///
    /// let languages = Languages::of("es-CO");
    /// assert_eq!(languages.all(), ["es-CO", "es-419", "es"]);
    /// assert_eq!(languages.header(), "es-CO,es-419;q=0.9,es;q=0.8");
    /// ```
    pub fn of(system: &str) -> Languages {
        let Ok(tag) = LanguageTag::parse(system) else { return Languages::default() };
        let (language, region) = (tag.language(), tag.region());
        // Las webs no conocen las escrituras del chino: lo que entienden es dónde se usa cada una.
        let region = match (language, tag.script(), region) {
            ("zh", Some("Hant"), Some("HK" | "MO")) => Some("HK"),
            ("zh", Some("Hant"), _) => Some("TW"),
            ("zh", Some("Hans"), _) => Some("CN"),
            _ => region,
        };
        let script = tag.script().filter(|_| language != "zh");
        let broad = script.map(|script| format!("{language}-{script}"));
        let wide = broad.as_deref().unwrap_or(language);
        let mut all = Vec::new();
        if let Some(region) = region {
            all.push(format!("{wide}-{region}"));
            if language == "es" && AMERICAN.contains(&region) {
                all.push("es-419".to_owned());
            }
        }
        all.extend(broad.clone());
        all.push(language.to_owned());
        Languages(all.into())
    }

    /// Todos, en orden. Nunca está vacío.
    pub fn all(&self) -> &[String] {
        &self.0
    }

    /// El que prefiere.
    pub fn first(&self) -> &str {
        &self.0[0]
    }

    /// Lo que va en `Accept-Language`.
    pub fn header(&self) -> String {
        let weigh = |(at, tag): (usize, &String)| match at {
            0 => tag.clone(),
            _ => format!("{tag};q=0.{}", 10 - at.min(9)),
        };
        self.0.iter().enumerate().map(weigh).collect::<Vec<_>>().join(",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_de_cada_equipo() {
        for (system, wanted) in [
            ("es-CO", "es-CO es-419 es"),
            ("es-ES", "es-ES es"),
            ("es-419", "es-419 es"),
            ("es", "es"),
            ("en-US", "en-US en"),
            ("en-CO", "en-CO en"),
            ("pt-BR", "pt-BR pt"),
            ("zh-Hans-CN", "zh-CN zh"),
            ("zh-Hans-SG", "zh-CN zh"),
            ("zh-Hant-TW", "zh-TW zh"),
            ("zh-Hant-HK", "zh-HK zh"),
            ("sr-Latn-RS", "sr-Latn-RS sr-Latn sr"),
            ("ca-ES-valencia", "ca-ES ca"),
            ("ES_co", "es-ES es en"),
            ("", "es-ES es en"),
            ("no es un idioma", "es-ES es en"),
        ] {
            assert_eq!(Languages::of(system).all().join(" "), wanted, "{system}");
        }
    }

    #[test]
    fn la_cabecera_es_la_de_chromium() {
        for (system, wanted) in [("en-US", "en-US,en;q=0.9"), ("es-MX", "es-MX,es-419;q=0.9,es;q=0.8"), ("fr", "fr")] {
            assert_eq!(Languages::of(system).header(), wanted);
        }
        assert_eq!(Languages::default().header(), "es-ES,es;q=0.9,en;q=0.8");
    }
}
