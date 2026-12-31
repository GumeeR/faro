//! Averiguar en qué codificación está una página y leerla según llega.

use super::meta::{Finding, MetaScanner, declared_in_xml};
use super::{Decoder, Encoding};

/// Convierte en texto los bytes de una página HTML a medida que llegan de la red.
///
/// La codificación sale, por este orden, de la marca de orden de bytes, de la cabecera `Content-Type`, del primer `<meta charset>` y de la
/// declaración `<?xml encoding?>`. Si no la dice nadie es windows-1252, que es lo que esperan las páginas antiguas. Chromium, además, intenta
/// adivinar por la frecuencia de los bytes las codificaciones heredadas; aquí no.
///
/// ```
/// use faro_html::encoding::{Encoding, PageDecoder};
///
/// let mut page = PageDecoder::new(None);
/// // Hasta que se sabe la codificación no sale nada.
/// assert_eq!(page.push(b"<meta charset=koi8-r"), "");
/// assert_eq!(page.push(b"><p>\xd0\xd2\xc9"), "<meta charset=koi8-r><p>при");
/// assert_eq!(page.encoding(), Encoding::Koi8R);
/// assert_eq!(page.finish(), "");
/// ```
#[derive(Debug)]
pub struct PageDecoder {
    http: Option<Encoding>,
    fallback: Encoding,
    /// Lo recibido hasta saber la codificación.
    waiting: Vec<u8>,
    /// Cuánto de eso ha visto ya el buscador.
    scanned: usize,
    scanner: MetaScanner,
    decoder: Option<Decoder>,
}

impl PageDecoder {
    /// `http` es la codificación del parámetro `charset` de la cabecera `Content-Type`, si lo lleva y [`Encoding::for_label`] la conoce.
    pub fn new(http: Option<Encoding>) -> PageDecoder {
        PageDecoder {
            http,
            fallback: Encoding::Windows1252,
            waiting: Vec::new(),
            scanned: 0,
            scanner: MetaScanner::default(),
            decoder: None,
        }
    }

    /// Cambia la que se usa cuando nadie dice nada. Un `<iframe>` del mismo origen hereda la de la página que lo contiene.
    #[must_use]
    pub fn with_fallback(mut self, fallback: Encoding) -> PageDecoder {
        self.fallback = fallback;
        self
    }

    /// Recibe más bytes y devuelve el texto que ya se puede leer.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.advance(bytes, false)
    }

    /// No hay más bytes. Devuelve lo que faltara.
    pub fn finish(&mut self) -> String {
        self.advance(&[], true)
    }

    /// La codificación de la página. Antes de saberla, la que se usaría si no apareciera ninguna declaración.
    pub fn encoding(&self) -> Encoding {
        self.decoder.as_ref().map_or(self.http.unwrap_or(self.fallback), Decoder::encoding)
    }

    fn advance(&mut self, bytes: &[u8], last: bool) -> String {
        if let Some(decoder) = &mut self.decoder {
            return decoder.decode(bytes, last);
        }
        self.waiting.extend_from_slice(bytes);
        let Some((encoding, bom)) = self.decide(last) else { return String::new() };
        let mut decoder = Decoder::new(encoding);
        let text = decoder.decode(&std::mem::take(&mut self.waiting)[bom..], last);
        self.decoder = Some(decoder);
        text
    }

    /// La codificación, si ya se puede saber, y lo que ocupa la marca de orden de bytes.
    fn decide(&mut self, last: bool) -> Option<(Encoding, usize)> {
        if let Some(found) = Encoding::for_bom(&self.waiting) {
            return Some(found);
        }
        if self.waiting.len() < 3 && !last {
            return None;
        }
        if let Some(http) = self.http {
            return Some((http, 0));
        }
        let finding = self.scanner.push(&self.waiting[self.scanned..]);
        self.scanned = self.waiting.len();
        match finding {
            Finding::Declared(encoding) => Some((encoding, 0)),
            Finding::Unknown if !last => None,
            _ => Some((declared_in_xml(&self.waiting).unwrap_or(self.fallback), 0)),
        }
    }
}

/// Lee de una vez los bytes de una página HTML. `http` es lo mismo que en [`PageDecoder::new`].
///
/// ```
/// use faro_html::encoding::{Encoding, decode_page};
///
/// assert_eq!(decode_page(b"\xef\xbb\xbfa", Some(Encoding::Big5)), ("a".to_owned(), Encoding::Utf8));
/// assert_eq!(decode_page(b"\x93a\x94", None), ("“a”".to_owned(), Encoding::Windows1252));
/// ```
pub fn decode_page(bytes: &[u8], http: Option<Encoding>) -> (String, Encoding) {
    let mut page = PageDecoder::new(http);
    let mut text = page.push(bytes);
    text.push_str(&page.finish());
    (text, page.encoding())
}
