//! `Intl.ListFormat`: «a, b y c».

use crate::locale::{Extensions, LocaleData, split};
use crate::parts::{Part, PartKind, Parts, Sink};
use crate::text_enum::text_enum;
use crate::{Locales, Width};

text_enum! {
    /// Qué relación hay entre los elementos.
    pub enum ListType {
        /// «y».
        Conjunction = "conjunction",
        /// «o».
        Disjunction = "disjunction",
        /// Partes de una medida: «5 libras, 12 onzas».
        Unit = "unit",
    }
}

/// `Intl.ListFormat`.
///
/// ```
/// use faro_intl::{ListFormat, ListType, Locales, Width};
/// let list = ListFormat::new(&Locales::new(&["es"])?, ListType::Conjunction, Width::Long);
/// assert_eq!(list.format(&["pan", "queso", "higos"]), "pan, queso e higos");
/// assert_eq!(list.format(&["Fernando", "Isabel"]), "Fernando e Isabel");
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct ListFormat {
    locale: String,
    kind: ListType,
    style: Width,
    data: LocaleData,
}

impl ListFormat {
    /// En JavaScript, por defecto, `conjunction` y `long`.
    pub fn new(locales: &Locales, kind: ListType, style: Width) -> ListFormat {
        let locale = locales.resolve(Extensions::default());
        ListFormat { locale: locale.tag, kind, style, data: locale.data }
    }

    /// La lista en texto.
    pub fn format<S: AsRef<str>>(&self, items: &[S]) -> String {
        let mut out = String::new();
        self.write(items, &mut out);
        out
    }

    /// La lista en trozos: `element` y `literal`.
    pub fn format_to_parts<S: AsRef<str>>(&self, items: &[S]) -> Vec<Part> {
        let mut out = Parts::new();
        self.write(items, &mut out);
        out.into_raw()
    }

    /// Lo que va delante de cada elemento, que solo depende de cuántos hay y de cómo empieza cada uno: basta con dar sus primeras letras.
    /// Es para quien guarda los textos de otra manera y prefiere no copiarlos.
    ///
    /// ```
    /// use faro_intl::{ListFormat, ListType, Locales, Width};
    /// let list = ListFormat::new(&Locales::new(&["es"])?, ListType::Disjunction, Width::Long);
    /// assert_eq!(list.separators(&["uno", "dos", "och"]).collect::<Vec<_>>(), ["", ", ", " u "]);
    /// # Ok::<(), faro_intl::Error>(())
    /// ```
    pub fn separators<'a, S: AsRef<str>>(&'a self, items: &'a [S]) -> impl Iterator<Item = &'static str> + 'a {
        let patterns: [&str; 4] = split(self.data.by_width("list", self.kind.as_str(), self.style));
        // Las plantillas son `{0}, {1}`: solo importa lo que ponen entre los dos.
        let [pair, start, middle, end] = patterns.map(|p| p.trim_start_matches("{0}").trim_end_matches("{1}"));
        let last = items.len().saturating_sub(1);
        items.iter().enumerate().map(move |(i, item)| match i {
            0 => "",
            _ if i == last => self.before(item.as_ref(), if last == 1 { pair } else { end }),
            1 => start,
            _ => middle,
        })
    }

    fn write<S: AsRef<str>>(&self, items: &[S], out: &mut impl Sink) {
        for (separator, item) in self.separators(items).zip(items) {
            out.push(PartKind::Literal, separator);
            out.push(PartKind::Element, item.as_ref());
        }
    }

    /// Cambia «y» por «e» y «o» por «u» delante de una palabra que empieza por el mismo sonido.
    fn before(&self, next: &str, separator: &'static str) -> &'static str {
        // El italiano usa siempre « e », así que basta con mirar la lengua.
        if !self.data.name().starts_with("es") {
            return separator;
        }
        match separator {
            " y " if sounds_like_i(next) => " e ",
            " o " if sounds_like_o(next) => " u ",
            _ => separator,
        }
    }

    /// El idioma elegido.
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// La relación.
    pub fn kind(&self) -> ListType {
        self.kind
    }

    /// El ancho.
    pub fn style(&self) -> Width {
        self.style
    }
}

/// Por dónde empieza una palabra, en minúsculas: las tres primeras letras.
fn beginning(word: &str) -> [u8; 3] {
    let mut bytes = word.bytes().map(|b| b.to_ascii_lowercase());
    std::array::from_fn(|_| bytes.next().unwrap_or(0))
}

/// «iglesia», «hijo», pero no «hielo» ni «hiato». ICU no mira las vocales con tilde.
fn sounds_like_i(word: &str) -> bool {
    matches!(beginning(word), [b'i', ..])
        || matches!(beginning(word), [b'h', b'i', next] if !matches!(next, b'a' | b'e'))
}

/// «oro», «hora», «8» y «11».
fn sounds_like_o(word: &str) -> bool {
    matches!(beginning(word), [b'o' | b'8', ..] | [b'h', b'o', _] | [b'1', b'1', 0 | b' '])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_espanol_evita_dos_vocales_iguales_seguidas() {
        assert!(["iglesia", "Hijo", "I", "hi"].iter().all(|w| sounds_like_i(w)));
        assert!(["hielo", "hiato", "yo", "ítem", ""].iter().all(|w| !sounds_like_i(w)));
        assert!(["oro", "Hora", "8", "80", "11", "11 000"].iter().all(|w| sounds_like_o(w)));
        assert!(["111", "11.000", "18", "h", ""].iter().all(|w| !sounds_like_o(w)));
    }
}
