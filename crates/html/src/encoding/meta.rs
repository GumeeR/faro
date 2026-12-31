//! Buscar `<meta charset>` antes de saber leer el documento.
//!
//! La norma define un analizador aparte para esto. Los navegadores usan el tokenizador de siempre, leyendo los bytes como si fueran windows-1252,
//! y así no se confunden con lo que hay dentro de un comentario o de un `<script>`.

use faro_dom::{Attr, Name, names};

use super::Encoding;
use crate::input::Input;
use crate::tokenizer::{DoctypeToken, RawText, Reaction, Sink, Tag, Tokenizer};

/// Hasta aquí se busca siempre. Más allá, solo mientras se siga en el `<head>`.
const ALWAYS: usize = 1024;

/// Buscador que recibe el documento a trozos.
#[derive(Debug, Default)]
pub(super) struct MetaScanner {
    input: Input,
    tokenizer: Tokenizer,
    taken: usize,
    finder: Finder,
}

/// Lo que se ha averiguado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Finding {
    /// Hay que seguir mirando.
    Unknown,
    /// Ninguna que valga.
    Missing,
    Declared(Encoding),
}

impl MetaScanner {
    pub fn push(&mut self, bytes: &[u8]) -> Finding {
        let (before, after) = bytes.split_at(ALWAYS.saturating_sub(self.taken).min(bytes.len()));
        self.taken += bytes.len();
        for part in [before, after] {
            if part.is_empty() || self.finder.finding != Finding::Unknown {
                continue;
            }
            // Para encontrar etiquetas basta con que los bytes ASCII sean ellos mismos.
            self.input.push(part.iter().map(|&b| char::from(b)).collect());
            self.tokenizer.run(&mut self.input, &mut self.finder);
            if self.taken >= ALWAYS && !self.finder.is_past_limit {
                self.finder.is_past_limit = true;
                self.finder.is_inside_tag = !self.input.rest().is_empty() || self.tokenizer.is_inside_token();
            }
        }
        self.finder.finding
    }
}

#[derive(Debug)]
struct Finder {
    finding: Finding,
    is_in_head: bool,
    /// Se han leído ya los primeros [`ALWAYS`] bytes, y en ese momento había una etiqueta a medias.
    is_past_limit: bool,
    is_inside_tag: bool,
}

impl Default for Finder {
    fn default() -> Finder {
        Finder { finding: Finding::Unknown, is_in_head: true, is_past_limit: false, is_inside_tag: false }
    }
}

impl Finder {
    /// Decide si una etiqueta que empieza ahora queda ya demasiado lejos.
    fn is_too_far(&mut self) -> bool {
        let started_before = std::mem::replace(&mut self.is_inside_tag, false);
        if self.is_past_limit && !started_before && !self.is_in_head && self.finding == Finding::Unknown {
            self.finding = Finding::Missing;
        }
        self.finding != Finding::Unknown
    }
}

impl Sink for Finder {
    fn start_tag(&mut self, name: Name, tag: &mut Tag) -> Reaction {
        if self.is_too_far() {
            return Reaction::Continue;
        }
        let raw = match name {
            names::META => {
                if let Some(encoding) = declared(&tag.attrs) {
                    self.finding = Finding::Declared(encoding);
                }
                None
            }
            names::TITLE | names::TEXTAREA => Some(RawText::RcData),
            names::SCRIPT => Some(RawText::Script),
            names::STYLE | names::IFRAME | names::XMP | names::NOEMBED | names::NOFRAMES => Some(RawText::RawText),
            names::PLAINTEXT => Some(RawText::PlainText),
            _ => None,
        };
        self.is_in_head &= may_be_in_head(&name) || matches!(name, names::HTML | names::HEAD);
        raw.map_or(Reaction::Continue, Reaction::Raw)
    }

    fn end_tag(&mut self, name: Name) -> Reaction {
        if !self.is_too_far() {
            self.is_in_head &= may_be_in_head(&name);
        }
        Reaction::Continue
    }

    fn text(&mut self, _: &str) {}
    fn null(&mut self) {}
    fn comment(&mut self, _: &str) {
        self.is_inside_tag = false;
    }
    fn instruction(&mut self, _: &str, _: &str) {
        self.is_inside_tag = false;
    }
    fn doctype(&mut self, _: DoctypeToken) {
        self.is_inside_tag = false;
    }
    fn allows_cdata(&self) -> bool {
        false
    }
    fn end_of_file(&mut self) {}
}

fn may_be_in_head(name: &Name) -> bool {
    matches!(
        *name,
        names::SCRIPT
            | names::NOSCRIPT
            | names::STYLE
            | names::LINK
            | names::META
            | names::OBJECT
            | names::TITLE
            | names::BASE
    )
}

/// La codificación que declara un `<meta>`, en `charset` o en `content` si `http-equiv` es `content-type`.
fn declared(attrs: &[Attr]) -> Option<Encoding> {
    let is_pragma = attrs
        .iter()
        .any(|attr| *attr.local_name() == names::HTTP_EQUIV && attr.value().eq_ignore_ascii_case("content-type"));
    let charset = attrs.iter().find(|attr| *attr.local_name() == names::CHARSET && !attr.value().is_empty());
    let label = charset.map(Attr::value).or_else(|| {
        let content = attrs.iter().find(|attr| *attr.local_name() == names::CONTENT).filter(|_| is_pragma)?;
        charset_in(content.value())
    });
    match Encoding::for_label(label?)? {
        Encoding::XUserDefined => Some(Encoding::Windows1252),
        encoding => Some(readable_as_ascii(encoding)),
    }
}

/// Si se ha podido leer la declaración como ASCII, el documento no puede ser UTF-16.
fn readable_as_ascii(encoding: Encoding) -> Encoding {
    if matches!(encoding, Encoding::Utf16Le | Encoding::Utf16Be) { Encoding::Utf8 } else { encoding }
}

/// La codificación que declara `<?xml version="1.0" encoding="…"?>`. En HTML esa línea no significa nada, pero hay páginas que solo la dicen ahí.
pub(super) fn declared_in_xml(bytes: &[u8]) -> Option<Encoding> {
    const KEY: &[u8] = b"encoding";
    let is_space = |b: &u8| *b <= b' ';
    let trim = |bytes: &[u8]| -> usize { bytes.iter().position(|b| !is_space(b)).unwrap_or(bytes.len()) };
    let declaration =
        bytes.strip_prefix(b"<?xml")?.split_inclusive(|&b| b == b'>').next().filter(|text| text.ends_with(b">"))?;
    let after = &declaration[declaration.windows(KEY.len()).position(|window| window == KEY)? + KEY.len()..];
    let value = after[trim(after)..].strip_prefix(b"=")?;
    let (&quote, value) = value[trim(value)..].split_first().filter(|(quote, _)| matches!(quote, b'"' | b'\''))?;
    let label = &value[..value.iter().position(|&b| b == quote)?];
    if label.iter().any(is_space) {
        return None;
    }
    Encoding::for_label(std::str::from_utf8(label).ok()?).map(readable_as_ascii)
}

/// El valor de `charset=…` dentro de un `Content-Type`.
pub(super) fn charset_in(content: &str) -> Option<&str> {
    const KEY: &str = "charset";
    let is_space = |c: char| c <= ' ';
    let mut rest = content;
    loop {
        let at = rest.as_bytes().windows(KEY.len()).position(|window| window.eq_ignore_ascii_case(KEY.as_bytes()))?;
        rest = rest[at + KEY.len()..].trim_start_matches(is_space);
        let Some(value) = rest.strip_prefix('=') else { continue };
        let value = value.trim_start_matches(is_space);
        let label = match value.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            Some(quote) => value[1..].split_once(quote).map(|(label, _)| label)?,
            None => value.split(|c| is_space(c) || matches!(c, '"' | '\'' | ';')).next().unwrap_or_default(),
        };
        return (!label.is_empty()).then_some(label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charset_dentro_de_un_content_type() {
        for (content, expected) in [
            ("text/html; charset=utf-8", Some("utf-8")),
            ("text/html; CharSet = 'koi8-r' ; x", Some("koi8-r")),
            ("charset charset=a;b", Some("a")),
            ("charset=\"a b\"c", Some("a b")),
            ("charset=\"a", None),
            ("charset=", None),
            ("ñ charset=x\"y", Some("x")),
            ("charsetcharset=x", Some("x")),
            ("text/html", None),
        ] {
            assert_eq!(charset_in(content), expected, "{content}");
        }
    }
}
