//! De la lista de idiomas que pide una página al que se usa: `ResolveLocale` de ECMA-402.

use super::data::{LocaleData, world};
use super::digits::numbering_system;
use super::tag::LanguageTag;
use crate::Error;

/// Los idiomas que prefiere quien llama, ya comprobados. Es el primer argumento de todos los constructores.
///
/// ```
/// use faro_intl::Locales;
/// let locales = Locales::new(&["tlh", "es-CO"])?;
/// assert_eq!(locales.supported(), ["es-CO"]);
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct Locales {
    requested: Vec<LanguageTag>,
    default: Option<LanguageTag>,
}

/// Qué claves de `-u-` entiende un servicio, y qué piden las opciones para ellas.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Extensions<'a> {
    /// `nu`: `None` si el servicio no la usa.
    pub numbering: Option<Option<&'a str>>,
    /// `ca`.
    pub calendar: Option<Option<&'a str>>,
    /// `hc`. Aquí `Some(Some(""))` quiere decir que las opciones ya deciden el reloj y la extensión no cuenta.
    pub hour_cycle: Option<Option<&'a str>>,
    /// `kn`, con las opciones como «true» y «false».
    pub numeric: Option<Option<&'a str>>,
    /// `kf`.
    pub case_first: Option<Option<&'a str>>,
}

/// El resultado de la negociación.
#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    /// El idioma, con las claves de `-u-` que han servido.
    pub tag: String,
    pub data: LocaleData,
    /// Si no se ha pedido, porque no se tenía ninguno de los que se pedían.
    pub is_default: bool,
    pub numbering: &'static str,
    pub calendar: &'static str,
    /// El reloj de la extensión `-u-hc-`, si ha servido.
    pub hour_cycle: Option<&'static str>,
    pub numeric: bool,
    /// El valor de `kf`, si alguien lo ha dicho.
    pub case_first: Option<&'static str>,
}

impl Locales {
    /// Comprueba las etiquetas y las pone en forma canónica. Sin ninguna, vale el idioma por defecto.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si alguna no es válida, aunque otra anterior ya sirviera.
    pub fn new<S: AsRef<str>>(tags: &[S]) -> Result<Locales, Error> {
        let mut requested: Vec<LanguageTag> = Vec::new();
        for tag in tags {
            let tag = LanguageTag::parse(tag.as_ref())?;
            if !requested.contains(&tag) {
                requested.push(tag);
            }
        }
        Ok(Locales { requested, default: None })
    }

    /// Cambia el idioma por defecto, que si no es el inglés de Estados Unidos. Uno que no se tenga cuenta como inglés.
    #[must_use]
    pub fn with_default(mut self, tag: LanguageTag) -> Locales {
        self.default = Some(tag);
        self
    }

    /// Las etiquetas pedidas, sin repetir: `Intl.getCanonicalLocales`.
    pub fn canonical(&self) -> impl Iterator<Item = String> {
        self.requested.iter().map(ToString::to_string)
    }

    /// Las que se atienden sin recurrir al idioma por defecto: `supportedLocalesOf`.
    pub fn supported(&self) -> Vec<String> {
        self.requested.iter().filter(|t| best_match(t).is_some()).map(ToString::to_string).collect()
    }

    /// Los idiomas con datos propios.
    pub fn available() -> impl Iterator<Item = &'static str> {
        LocaleData::all().map(LocaleData::name)
    }

    pub(crate) fn resolve<'a>(&'a self, relevant: Extensions) -> Resolved {
        let matched = |t: &'a LanguageTag| best_match(t).map(|found| (Some(t), found));
        let requested = self.requested.iter().find_map(matched);
        let is_default = requested.is_none();
        let found = requested.or_else(|| self.default.as_ref().and_then(matched));
        let (tag, (name, data)) = found.unwrap_or((None, ("en-US".to_string(), LocaleData::english())));
        let keyword = |key: &str| tag.and_then(|t| t.keyword(key));
        // La extensión se menciona en el resultado solo si se admite y las opciones no piden otra cosa.
        let mut used = String::new();
        let mut choose = |key: &str, wanted: Option<Option<&str>>, find: &dyn Fn(&str) -> Option<&'static str>| {
            let option = wanted?;
            let from_tag = keyword(key).and_then(find);
            let from_option = option.and_then(find);
            let blocked = option == Some("");
            if let Some(value) = from_tag.filter(|v| !blocked && from_option.is_none_or(|o| o == *v)) {
                used.push_str(&if value == "true" { format!("-{key}") } else { format!("-{key}-{value}") });
            }
            from_option.or(from_tag.filter(|_| !blocked))
        };
        let calendar = choose("ca", relevant.calendar, &|v| (v == "gregory").then_some("gregory"));
        let cycles = ["h11", "h12", "h23", "h24"];
        let hour_cycle = choose("hc", relevant.hour_cycle, &|v| cycles.into_iter().find(|c| *c == v));
        let one_of = |values: &'static [&'static str], v: &str| values.iter().copied().find(|c| *c == v);
        let case_first = choose("kf", relevant.case_first, &|v| one_of(&["upper", "lower", "false"], v));
        let numeric =
            choose("kn", relevant.numeric, &|v| one_of(&["true", "false"], if v.is_empty() { "true" } else { v }));
        let numbering = choose("nu", relevant.numbering, &numbering_system);
        // Ningún servicio la usa, pero V8 la deja puesta.
        if tag.and_then(|t| t.keyword("va")) == Some("posix") {
            used.push_str("-va-posix");
        }
        let tag = if used.is_empty() { name } else { format!("{name}-u{used}") };
        Resolved {
            tag,
            data,
            is_default,
            numbering: numbering.unwrap_or("latn"),
            calendar: calendar.unwrap_or("gregory"),
            hour_cycle,
            numeric: numeric == Some("true"),
            case_first,
        }
    }
}

/// Con etiquetas que ya se han leído. Las repetidas sobran, pero no molestan.
///
/// ```
/// use faro_intl::{LanguageTag, Locales};
/// assert_eq!(Locales::from(vec![LanguageTag::parse("de-ch")?]).chosen(), "de-CH");
/// # Ok::<(), faro_intl::Error>(())
/// ```
impl From<Vec<LanguageTag>> for Locales {
    fn from(requested: Vec<LanguageTag>) -> Locales {
        Locales { requested, default: None }
    }
}

/// El idioma con datos que mejor sirve a una etiqueta, y con qué nombre se anuncia.
fn best_match(tag: &LanguageTag) -> Option<(String, LocaleData)> {
    let language = tag.language();
    // Ninguna variante regional de las que hay se escribe con más de un alfabeto. Con una escritura en la etiqueta no coincide
    // ninguna, y la norma va quitando partes por la derecha hasta quedarse con la lengua: `es-Latn-CO` es `es`.
    let region = tag.region().filter(|_| tag.script().is_none());
    if let Some(region) = region {
        let name = format!("{language}-{region}");
        // De las variantes menores no se guardan datos: usan los de la más parecida, pero conservan su nombre.
        if let Some(data) = LocaleData::find(&name).or_else(|| LocaleData::find(world("nearest-locale", &name)?)) {
            return Some((name, data));
        }
    }
    LocaleData::find(language).map(|data| (data.name().to_string(), data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(tags: &[&str], relevant: Extensions) -> (String, &'static str, &'static str) {
        let r = Locales::new(tags).expect("etiquetas válidas").resolve(relevant);
        (r.tag, r.data.name(), r.numbering)
    }

    #[test]
    fn se_elige_el_primero_que_se_tiene() {
        let none = Extensions::default();
        assert_eq!(resolve(&["es-CO"], none).0, "es-CO");
        assert_eq!(resolve(&["es-Latn-CO"], none).0, "es");
        assert_eq!(resolve(&["ja", "zh-Hant", "pt-BR"], none).0, "pt-BR");
        assert_eq!(resolve(&["es-JP"], none).0, "es");
        assert_eq!(resolve(&["en-BE"], none), ("en-BE".into(), "en-150", "latn"));
        assert_eq!(resolve(&["ja"], none), ("en-US".into(), "en", "latn"));
        assert_eq!(resolve(&[], none).0, "en-US");
    }

    #[test]
    fn la_extension_sirve_si_se_admite_y_la_opcion_no_la_contradice() {
        let nu = |option| Extensions { numbering: Some(option), ..Extensions::default() };
        assert_eq!(resolve(&["es-u-nu-arab"], nu(None)), ("es-u-nu-arab".into(), "es", "arab"));
        assert_eq!(resolve(&["es-u-nu-arab"], nu(Some("arab"))), ("es-u-nu-arab".into(), "es", "arab"));
        assert_eq!(resolve(&["es-u-nu-arab"], nu(Some("deva"))), ("es".into(), "es", "deva"));
        assert_eq!(resolve(&["es-u-nu-arab"], nu(Some("nada"))), ("es-u-nu-arab".into(), "es", "arab"));
        assert_eq!(resolve(&["es-u-nu-roman"], nu(None)), ("es".into(), "es", "latn"));
        assert_eq!(resolve(&["es-u-nu-arab"], Extensions::default()), ("es".into(), "es", "latn"));
    }
}
