//! `Intl.DisplayNames`: «es-CO» es «español (Colombia)».

use crate::locale::{Extensions, LanguageTag, LocaleData, is_type_sequence, split};
use crate::text_enum::text_enum;
use crate::{Error, Locales, Width};

text_enum! {
    /// De qué son los códigos.
    pub enum DisplayNameType {
        /// `es-CO`.
        Language = "language",
        /// `CO`, `419`.
        Region = "region",
        /// `Latn`.
        Script = "script",
        /// `COP`.
        Currency = "currency",
        /// `gregory`.
        Calendar = "calendar",
        /// `year`, `weekday`.
        DateTimeField = "dateTimeField",
    }
}

text_enum! {
    /// Cómo se nombran las variedades de una lengua.
    pub enum LanguageDisplay {
        /// «inglés británico».
        Dialect = "dialect",
        /// «inglés (Reino Unido)».
        Standard = "standard",
    }
}

/// `Intl.DisplayNames`.
///
/// ```
/// use faro_intl::{DisplayNameType, DisplayNames, LanguageDisplay, Locales, Width};
/// let locales = Locales::new(&["es"])?;
/// let languages = DisplayNames::new(&locales, DisplayNameType::Language, Width::Long, LanguageDisplay::Dialect);
/// assert_eq!(languages.of("en-GB")?.as_deref(), Some("inglés británico"));
/// let regions = DisplayNames::new(&locales, DisplayNameType::Region, Width::Short, LanguageDisplay::Dialect);
/// assert_eq!(regions.of("US")?.as_deref(), Some("EE. UU."));
/// assert_eq!(regions.of("QU")?, None);
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct DisplayNames {
    locale: String,
    kind: DisplayNameType,
    style: Width,
    language_display: LanguageDisplay,
    data: LocaleData,
}

impl DisplayNames {
    /// En JavaScript el tipo es obligatorio, y lo demás es por defecto `long` y `dialect`.
    pub fn new(
        locales: &Locales,
        kind: DisplayNameType,
        style: Width,
        language_display: LanguageDisplay,
    ) -> DisplayNames {
        let locale = locales.resolve(Extensions::default());
        DisplayNames { locale: locale.tag, kind, style, language_display, data: locale.data }
    }

    /// El nombre, o `None` si no se conoce entero. Con `fallback: 'code'`, que es lo normal, JavaScript da en ese caso
    /// [`DisplayNames::of_or_code`].
    ///
    /// # Errors
    ///
    /// Un `RangeError` si el código está mal formado.
    pub fn of(&self, code: &str) -> Result<Option<String>, Error> {
        Ok(self.lookup(code)?.filter(|n| n.is_complete).map(|n| n.text))
    }

    /// El nombre, con los códigos que no se conozcan tal cual: «xx (Colombia)».
    ///
    /// # Errors
    ///
    /// Un `RangeError` si el código está mal formado.
    pub fn of_or_code(&self, code: &str) -> Result<String, Error> {
        Ok(self.lookup(code)?.map_or_else(|| code.to_string(), |n| n.text))
    }

    fn lookup(&self, code: &str) -> Result<Option<Name>, Error> {
        let well_formed = match self.kind {
            DisplayNameType::Language => return self.language(code).map(Some),
            DisplayNameType::Region => {
                let (letters, digits) = (u8::is_ascii_alphabetic, u8::is_ascii_digit);
                (code.len() == 2 && code.bytes().all(|b| letters(&b)))
                    || (code.len() == 3 && code.bytes().all(|b| digits(&b)))
            }
            // V8 deja pasar el vacío.
            DisplayNameType::Script => matches!(code.len(), 0 | 4) && code.bytes().all(|b| b.is_ascii_alphabetic()),
            DisplayNameType::Currency => code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic()),
            DisplayNameType::Calendar => is_type_sequence(code),
            DisplayNameType::DateTimeField => FIELDS.iter().any(|(name, _)| *name == code),
        };
        if !well_formed {
            return Err(invalid_argument());
        }
        let name = match self.kind {
            DisplayNameType::Region => {
                // De un país que ya no existe se da siempre el nombre largo del que lo sucede.
                match FORMER_COUNTRIES.iter().find(|(old, _)| *old == code) {
                    Some((_, new)) => self.data.get("region", new),
                    None => self.region(code),
                }
            }
            DisplayNameType::Script => self.data.get("script", code),
            DisplayNameType::Currency => self.currency(&code.to_ascii_uppercase()),
            DisplayNameType::Calendar => self.data.get("calendar-name", code),
            DisplayNameType::DateTimeField | DisplayNameType::Language => {
                let field = FIELDS.iter().find(|(name, _)| *name == code).map_or("", |(_, field)| field);
                self.data.by_width("field", field, self.style)
            }
        };
        Ok((!name.is_empty()).then(|| Name { text: name.to_string(), is_complete: true }))
    }

    fn region(&self, code: &str) -> &'static str {
        let short = if self.style == Width::Long { "" } else { self.data.get("region-short", code) };
        if short.is_empty() { self.data.get("region", code) } else { short }
    }

    fn currency(&self, code: &str) -> &'static str {
        let [_, _, name, other, one] = split(self.data.get("currency", code));
        [name, one, other].into_iter().find(|n| !n.is_empty()).unwrap_or("")
    }

    fn language_name(&self, code: &str) -> &'static str {
        let short = if self.style == Width::Long { "" } else { self.data.get("language-short", code) };
        if short.is_empty() { self.data.get("language", code) } else { short }
    }

    /// Una lengua con su escritura, su región y sus variantes: «chino (tradicional, Taiwán)».
    fn language(&self, code: &str) -> Result<Name, Error> {
        let tag = LanguageTag::parse(code).map_err(|_| invalid_argument())?;
        // Solo la lengua: ni extensiones ni uso privado.
        if code.split('-').any(|part| part.len() == 1) {
            return Err(invalid_argument());
        }
        let language = tag.language();
        let (mut script, mut region) = (tag.script(), tag.region());
        let mut name = "";
        if self.language_display == LanguageDisplay::Dialect {
            // Algunas combinaciones tienen nombre propio.
            let key: String = [Some(language), script, region].into_iter().flatten().collect::<Vec<_>>().join("-");
            name = self.language_name(&key);
            if !name.is_empty() {
                (script, region) = (None, None);
            }
        }
        let mut is_complete = true;
        let mut or_code = |name: &'static str, code: &str| {
            is_complete &= !name.is_empty();
            if name.is_empty() { code.to_string() } else { name.to_string() }
        };
        let mut text = match (name, language) {
            // ICU llama así a la lengua desconocida, y no lo da por nombre.
            ("", "und") => or_code("", "root"),
            ("", _) => or_code(self.language_name(language), language),
            (name, _) => name.to_string(),
        };
        // «posix» se escribe como variante aunque la forma canónica la pase a una extensión.
        let variants: Vec<&str> = tag.variants().chain(tag.keyword("va")).collect();
        let details = [
            script.map(|s| or_code(self.data.get("script", s), s)),
            region.map(|r| or_code(self.region(r), r)),
            match variants[..] {
                [] => None,
                [one] => Some(or_code(self.data.get("variant", one), &one.to_ascii_uppercase())),
                // Con varias, ICU busca el nombre de todas juntas, que nadie tiene.
                _ => Some(or_code("", &variants.join("_").to_ascii_uppercase())),
            },
        ];
        let details: Vec<String> = details.into_iter().flatten().collect();
        if !details.is_empty() {
            let separator = self.data.get("name-pattern", "separator").trim_matches(['{', '}', '0', '1']);
            // Los paréntesis de dentro pasan a corchetes: «chino (RAE de Hong Kong [China])».
            let details = details.join(separator).replace('(', "[").replace(')', "]");
            text = self.data.get("name-pattern", "pattern").replace("{0}", &text).replace("{1}", &details);
        }
        Ok(Name { text, is_complete })
    }

    /// El idioma elegido.
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// De qué son los códigos.
    pub fn kind(&self) -> DisplayNameType {
        self.kind
    }

    /// El ancho.
    pub fn style(&self) -> Width {
        self.style
    }

    /// Cómo se nombran las variedades. Solo cuenta para las lenguas.
    pub fn language_display(&self) -> LanguageDisplay {
        self.language_display
    }
}

struct Name {
    text: String,
    /// Falso si alguna parte es un código sin nombre.
    is_complete: bool,
}

/// Los campos de fecha de ECMA-402 y cómo los llama CLDR.
const FIELDS: [(&str, &str); 12] = [
    ("era", "era"),
    ("year", "year"),
    ("quarter", "quarter"),
    ("month", "month"),
    ("weekOfYear", "week"),
    ("weekday", "weekday"),
    ("day", "day"),
    ("dayPeriod", "dayperiod"),
    ("hour", "hour"),
    ("minute", "minute"),
    ("second", "second"),
    ("timeZoneName", "zone"),
];

/// Los países que ya no existen y con cuál los nombra ICU. Son menos que los que se cambian al poner una etiqueta en forma canónica.
const FORMER_COUNTRIES: [(&str, &str); 16] = [
    ("AN", "CW"),
    ("BU", "MM"),
    ("CS", "RS"),
    ("DD", "DE"),
    ("DY", "BJ"),
    ("FX", "FR"),
    ("HV", "BF"),
    ("NH", "VU"),
    ("RH", "ZW"),
    ("SU", "RU"),
    ("TP", "TL"),
    ("UK", "GB"),
    ("VD", "VN"),
    ("YD", "YE"),
    ("YU", "RS"),
    ("ZR", "CD"),
];

fn invalid_argument() -> Error {
    Error::range("invalid_argument")
}
