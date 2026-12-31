//! Etiquetas de cuatro letras: así llama OpenType a sus tablas, escrituras, idiomas, características y ejes.

use std::fmt;

/// Cuatro caracteres ASCII: `glyf`, `liga`, `wght`…
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Tag(u32);

impl Tag {
    /// A partir de sus cuatro bytes: `Tag::new(b"liga")`.
    pub const fn new(bytes: &[u8; 4]) -> Tag {
        Tag(u32::from_be_bytes(*bytes))
    }

    /// Lee una etiqueta como las escribe CSS en `font-feature-settings`: exactamente cuatro caracteres ASCII
    /// imprimibles.
    ///
    /// ```
    /// use faro_font::Tag;
    /// assert_eq!(Tag::parse("smcp"), Some(Tag::new(b"smcp")));
    /// assert_eq!(Tag::parse("small"), None);
    /// ```
    pub fn parse(text: &str) -> Option<Tag> {
        let bytes: &[u8; 4] = text.as_bytes().try_into().ok()?;
        bytes.iter().all(|b| (0x20..=0x7e).contains(b)).then(|| Tag::new(bytes))
    }

    /// Como el entero que hay en el archivo.
    pub const fn from_u32(value: u32) -> Tag {
        Tag(value)
    }

    /// El entero que hay en el archivo.
    pub const fn to_u32(self) -> u32 {
        self.0
    }

    /// La última letra, que en las escrituras de la India es el número de la norma que sigue la fuente: `dev2`.
    pub(crate) const fn last_letter(self) -> u8 {
        self.0 as u8
    }
}

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0.to_be_bytes() {
            write!(f, "{}", byte.escape_ascii())?;
        }
        Ok(())
    }
}

impl fmt::Debug for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "«{self}»")
    }
}
