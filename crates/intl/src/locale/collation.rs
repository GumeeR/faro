//! Lo que las opciones y la etiqueta deciden de `Intl.Collator`. Comparar no se compara aquí: lo hace `faro-unicode`.

use super::negotiate::{Extensions, Locales};
use crate::text_enum::text_enum;

text_enum! {
    /// Qué va antes a igualdad de letras: la opción `caseFirst`.
    pub enum CaseFirst {
        /// Las mayúsculas.
        Upper = "upper",
        /// Las minúsculas.
        Lower = "lower",
        /// Lo corriente en el idioma, que en todos los que hay son las minúsculas.
        False = "false",
    }
}

/// El idioma con el que se compara y lo que dice de cómo hacerlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collation {
    /// El idioma elegido, con las claves de `-u-` que han servido.
    pub locale: String,
    /// Si la `ñ` es una letra aparte.
    pub is_spanish: bool,
    /// Si las cifras seguidas se comparan como un número.
    pub numeric: bool,
    /// Qué va antes.
    pub case_first: CaseFirst,
}

impl Locales {
    /// Elige el idioma en que se va a comparar. Lo que no digan las opciones puede decirlo la etiqueta: `es-u-kn-kf-upper`.
    ///
    /// ```
    /// use faro_intl::{CaseFirst, Locales};
    /// let collation = Locales::new(&["de-CH-u-kn-kf-upper"])?.collation(None, Some(CaseFirst::Lower));
    /// assert_eq!(collation.locale, "de-u-kn");
    /// assert!(collation.numeric && !collation.is_spanish && collation.case_first == CaseFirst::Lower);
    /// # Ok::<(), faro_intl::Error>(())
    /// ```
    pub fn collation(&self, numeric: Option<bool>, case_first: Option<CaseFirst>) -> Collation {
        let numeric = numeric.map(|on| if on { "true" } else { "false" });
        let relevant = Extensions {
            numeric: Some(numeric),
            case_first: Some(case_first.map(CaseFirst::as_str)),
            ..Extensions::default()
        };
        let found = self.resolve(relevant);
        let (name, keywords) = found.tag.split_once("-u-").unwrap_or((&found.tag, ""));
        // ICU guarda sus ordenaciones por lengua, y solo anuncia el país de estas tres. El idioma del anfitrión no lo mira.
        let language = name.split('-').next().unwrap_or(name);
        let name = if found.is_default || ["en-US", "fr-CA", "de-AT"].contains(&name) { name } else { language };
        let separator = if keywords.is_empty() { "" } else { "-u-" };
        Collation {
            is_spanish: language == "es",
            locale: format!("{name}{separator}{keywords}"),
            numeric: found.numeric,
            case_first: found.case_first.and_then(CaseFirst::parse).unwrap_or(CaseFirst::False),
        }
    }

    /// El idioma que usa un servicio al que no le importa ninguna clave de `-u-`, como `Intl.Segmenter`.
    pub fn chosen(&self) -> String {
        self.resolve(Extensions::default()).tag
    }
}
