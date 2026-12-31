//! Las marcas que siguen al patrón.

use std::fmt;

/// Marcas de una expresión regular: `dgimsuvy`.
///
/// ```
/// use faro_regex::Flags;
///
/// let flags = Flags::parse("gi").unwrap();
/// assert!(flags.global && flags.ignore_case && !flags.multiline);
/// assert_eq!(flags.to_string(), "gi");
/// assert_eq!(Flags::parse("gg"), None);
/// assert_eq!(Flags::parse("uv"), None, "son incompatibles");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Flags {
    /// `d`: JavaScript quiere las posiciones de los grupos. Aquí se dan siempre.
    pub has_indices: bool,
    /// `g`: buscar todas. Es cosa de quien llama.
    pub global: bool,
    /// `i`: sin distinguir mayúsculas.
    pub ignore_case: bool,
    /// `m`: `^` y `$` valen en cada línea.
    pub multiline: bool,
    /// `s`: el punto acepta también los saltos de línea.
    pub dot_all: bool,
    /// `u`: caracteres enteros en vez de unidades UTF-16, y sintaxis estricta.
    pub unicode: bool,
    /// `v`: como `u`, con conjuntos de caracteres y de cadenas.
    pub unicode_sets: bool,
    /// `y`: solo donde empieza la búsqueda.
    pub sticky: bool,
}

impl Flags {
    /// Las marcas de un texto, o `None` si alguna no existe, se repite o es incompatible con otra.
    pub fn parse(text: &str) -> Option<Flags> {
        let mut flags = Flags::default();
        for c in text.chars() {
            let flag = match c {
                'd' => &mut flags.has_indices,
                'g' => &mut flags.global,
                'i' => &mut flags.ignore_case,
                'm' => &mut flags.multiline,
                's' => &mut flags.dot_all,
                'u' => &mut flags.unicode,
                'v' => &mut flags.unicode_sets,
                'y' => &mut flags.sticky,
                _ => return None,
            };
            if std::mem::replace(flag, true) {
                return None;
            }
        }
        (!(flags.unicode && flags.unicode_sets)).then_some(flags)
    }

    /// Si se trabaja con caracteres enteros: con `u` o con `v`.
    pub(crate) fn is_unicode(self) -> bool {
        self.unicode || self.unicode_sets
    }
}

impl fmt::Display for Flags {
    /// En orden alfabético, como la propiedad `flags` de JavaScript.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let all = [
            (self.has_indices, "d"),
            (self.global, "g"),
            (self.ignore_case, "i"),
            (self.multiline, "m"),
            (self.dot_all, "s"),
            (self.unicode, "u"),
            (self.unicode_sets, "v"),
            (self.sticky, "y"),
        ];
        all.iter().filter(|(is_set, _)| *is_set).try_for_each(|(_, letter)| f.write_str(letter))
    }
}
