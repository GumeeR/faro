//! Codificaciones de caracteres: de los bytes de la red al texto.
//!
//! Están todas las de la norma «Encoding» de WHATWG, que es lo que entienden los navegadores. Solo se decodifica: para escribir, la web usa
//! UTF-8.

mod labels;
mod meta;
mod multibyte;
mod page;
mod single_byte;
mod tables;

use std::fmt;

pub use page::{PageDecoder, decode_page};

/// Una codificación de la norma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(missing_docs)] // Los nombres son los de la norma y no hay nada que añadir.
pub enum Encoding {
    Utf8,
    Utf16Be,
    Utf16Le,
    Ibm866,
    Iso8859_2,
    Iso8859_3,
    Iso8859_4,
    Iso8859_5,
    Iso8859_6,
    Iso8859_7,
    Iso8859_8,
    Iso8859_8I,
    Iso8859_10,
    Iso8859_13,
    Iso8859_14,
    Iso8859_15,
    Iso8859_16,
    Koi8R,
    Koi8U,
    Macintosh,
    Windows874,
    Windows1250,
    Windows1251,
    Windows1252,
    Windows1253,
    Windows1254,
    Windows1255,
    Windows1256,
    Windows1257,
    Windows1258,
    MacCyrillic,
    Gbk,
    Gb18030,
    Big5,
    EucJp,
    Iso2022Jp,
    ShiftJis,
    EucKr,
    /// Las que se han retirado por peligrosas (`iso-2022-kr`, `hz-gb-2312`): todo el documento es un solo U+FFFD.
    Replacement,
    /// Cada byte alto es un carácter de uso privado. Servía para leer binarios con `XMLHttpRequest`.
    XUserDefined,
}

impl Encoding {
    /// La codificación a la que se refiere una etiqueta como `latin1`, `UTF-8` o `x-sjis`. No distingue mayúsculas ni espacios alrededor.
    ///
    /// ```
    /// use faro_html::encoding::Encoding;
    ///
    /// assert_eq!(Encoding::for_label(" Latin1 "), Some(Encoding::Windows1252));
    /// assert_eq!(Encoding::for_label("utf-9"), None);
    /// ```
    pub fn for_label(label: &str) -> Option<Encoding> {
        let label = label.trim_matches(|c| matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')).to_ascii_lowercase();
        let found = labels::LABELS.binary_search_by(|(known, _)| (*known).cmp(&label)).ok()?;
        Some(labels::LABELS[found].1)
    }

    /// La que indica la marca de orden de bytes por la que empiezan los datos, y cuántos bytes ocupa.
    pub fn for_bom(bytes: &[u8]) -> Option<(Encoding, usize)> {
        match bytes {
            [0xef, 0xbb, 0xbf, ..] => Some((Encoding::Utf8, 3)),
            [0xfe, 0xff, ..] => Some((Encoding::Utf16Be, 2)),
            [0xff, 0xfe, ..] => Some((Encoding::Utf16Le, 2)),
            _ => None,
        }
    }

    /// El nombre que da `document.characterSet`.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf16Be => "UTF-16BE",
            Encoding::Utf16Le => "UTF-16LE",
            Encoding::Ibm866 => "IBM866",
            Encoding::Iso8859_2 => "ISO-8859-2",
            Encoding::Iso8859_3 => "ISO-8859-3",
            Encoding::Iso8859_4 => "ISO-8859-4",
            Encoding::Iso8859_5 => "ISO-8859-5",
            Encoding::Iso8859_6 => "ISO-8859-6",
            Encoding::Iso8859_7 => "ISO-8859-7",
            Encoding::Iso8859_8 => "ISO-8859-8",
            Encoding::Iso8859_8I => "ISO-8859-8-I",
            Encoding::Iso8859_10 => "ISO-8859-10",
            Encoding::Iso8859_13 => "ISO-8859-13",
            Encoding::Iso8859_14 => "ISO-8859-14",
            Encoding::Iso8859_15 => "ISO-8859-15",
            Encoding::Iso8859_16 => "ISO-8859-16",
            Encoding::Koi8R => "KOI8-R",
            Encoding::Koi8U => "KOI8-U",
            Encoding::Macintosh => "macintosh",
            Encoding::Windows874 => "windows-874",
            Encoding::Windows1250 => "windows-1250",
            Encoding::Windows1251 => "windows-1251",
            Encoding::Windows1252 => "windows-1252",
            Encoding::Windows1253 => "windows-1253",
            Encoding::Windows1254 => "windows-1254",
            Encoding::Windows1255 => "windows-1255",
            Encoding::Windows1256 => "windows-1256",
            Encoding::Windows1257 => "windows-1257",
            Encoding::Windows1258 => "windows-1258",
            Encoding::MacCyrillic => "x-mac-cyrillic",
            Encoding::Gbk => "GBK",
            Encoding::Gb18030 => "gb18030",
            Encoding::Big5 => "Big5",
            Encoding::EucJp => "EUC-JP",
            Encoding::Iso2022Jp => "ISO-2022-JP",
            Encoding::ShiftJis => "Shift_JIS",
            Encoding::EucKr => "EUC-KR",
            Encoding::Replacement => "replacement",
            Encoding::XUserDefined => "x-user-defined",
        }
    }

    /// Decodifica unos datos completos. Lo que no se entiende se cambia por U+FFFD. No mira si hay marca de orden de bytes.
    ///
    /// ```
    /// use faro_html::encoding::Encoding;
    ///
    /// assert_eq!(Encoding::ShiftJis.decode(b"\x93\xfa\x96{"), "日本");
    /// ```
    pub fn decode(self, bytes: &[u8]) -> String {
        Decoder::new(self).decode(bytes, true)
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Decodificador de datos que llegan a trozos, partidos por cualquier sitio.
#[derive(Debug, Clone)]
pub struct Decoder {
    encoding: Encoding,
    /// Los últimos bytes del trozo anterior, si no bastaban para un carácter. Nunca son más de tres.
    pending: Vec<u8>,
    /// Solo para ISO-2022-JP, la única que no se puede leer sin recordar lo anterior.
    jis: multibyte::JisState,
    had_errors: bool,
    /// Solo para `replacement`: ya ha dado su único carácter.
    is_exhausted: bool,
}

/// Lo que hay al principio de unos bytes.
enum Unit {
    /// Un carácter y lo que ocupa.
    Char(char, usize),
    /// Dos caracteres para una sola secuencia. Solo pasa en Big5.
    Pair([char; 2], usize),
    /// Nada que mostrar, como una secuencia de escape.
    Skip(usize),
    /// Bytes sin sentido, que se cambian por U+FFFD.
    Bad(usize),
    /// Una secuencia que podría continuar.
    Short,
}

impl Decoder {
    /// Empieza a decodificar.
    pub fn new(encoding: Encoding) -> Decoder {
        let jis = multibyte::JisState::default();
        Decoder { encoding, pending: Vec::new(), jis, had_errors: false, is_exhausted: false }
    }

    /// La codificación de los datos.
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Si ha aparecido algún error hasta ahora. `new TextDecoder(…, { fatal: true })` se niega a seguir en ese caso.
    pub fn had_errors(&self) -> bool {
        self.had_errors
    }

    /// Decodifica un trozo más. Con `last`, lo que quede a medias al final es un error.
    ///
    /// ```
    /// use faro_html::encoding::{Decoder, Encoding};
    ///
    /// let mut decoder = Decoder::new(Encoding::Utf8);
    /// assert_eq!(decoder.decode(b"a\xe2\x82", false), "a");
    /// assert_eq!(decoder.decode(b"\xac\xe2", true), "€\u{fffd}");
    /// assert!(decoder.had_errors());
    /// ```
    pub fn decode(&mut self, bytes: &[u8], last: bool) -> String {
        let joined;
        let bytes = if self.pending.is_empty() {
            bytes
        } else {
            joined = [&*std::mem::take(&mut self.pending), bytes].concat();
            &joined
        };
        let mut out = String::with_capacity(bytes.len());
        let used = match self.encoding {
            Encoding::Utf8 => self.utf8(bytes, last, &mut out),
            Encoding::Replacement => {
                if !bytes.is_empty() && !self.is_exhausted {
                    (self.is_exhausted, self.had_errors) = (true, true);
                    out.push('\u{fffd}');
                }
                bytes.len()
            }
            Encoding::XUserDefined => {
                let high = |b: u8| char::from_u32(0xf700 + u32::from(b)).unwrap_or('\u{fffd}');
                out.extend(bytes.iter().map(|&b| if b < 0x80 { char::from(b) } else { high(b) }));
                bytes.len()
            }
            Encoding::Utf16Be => self.units(bytes, last, &mut out, |_, b| utf16(b, u16::from_be_bytes)),
            Encoding::Utf16Le => self.units(bytes, last, &mut out, |_, b| utf16(b, u16::from_le_bytes)),
            Encoding::Gbk | Encoding::Gb18030 => self.units(bytes, last, &mut out, |_, b| multibyte::gb18030(b)),
            Encoding::Big5 => self.units(bytes, last, &mut out, |_, b| multibyte::big5(b)),
            Encoding::EucJp => self.units(bytes, last, &mut out, |_, b| multibyte::euc_jp(b)),
            Encoding::ShiftJis => self.units(bytes, last, &mut out, |_, b| multibyte::shift_jis(b)),
            Encoding::EucKr => self.units(bytes, last, &mut out, |_, b| multibyte::euc_kr(b)),
            Encoding::Iso2022Jp => self.units(bytes, last, &mut out, |this, b| this.jis.next(b, last)),
            _ => {
                let table = single_byte::table(self.encoding);
                for &b in bytes {
                    out.push(if b < 0x80 {
                        char::from(b)
                    } else {
                        // Los huecos de la tabla son ceros.
                        let c = char::from_u32(u32::from(table[usize::from(b - 0x80)])).filter(|&c| c != '\0');
                        self.had_errors |= c.is_none();
                        c.unwrap_or('\u{fffd}')
                    });
                }
                bytes.len()
            }
        };
        self.pending.extend_from_slice(&bytes[used..]);
        out
    }

    /// UTF-8. Cada secuencia truncada o imposible da un solo U+FFFD, y el byte que la rompe se vuelve a leer: es justo lo que hace Rust.
    fn utf8(&mut self, bytes: &[u8], last: bool, out: &mut String) -> usize {
        let mut at = 0;
        for chunk in bytes.utf8_chunks() {
            out.push_str(chunk.valid());
            at += chunk.valid().len();
            let bad = chunk.invalid();
            if bad.is_empty() {
                continue;
            }
            let is_cut =
                at + bad.len() == bytes.len() && std::str::from_utf8(bad).is_err_and(|e| e.error_len().is_none());
            if is_cut && !last {
                return at;
            }
            self.had_errors = true;
            out.push('\u{fffd}');
            at += bad.len();
        }
        at
    }

    /// Las que se leen carácter a carácter.
    fn units(&mut self, bytes: &[u8], last: bool, out: &mut String, next: impl Fn(&mut Self, &[u8]) -> Unit) -> usize {
        let mut at = 0;
        while at < bytes.len() {
            at += match next(self, &bytes[at..]) {
                Unit::Char(c, n) => {
                    out.push(c);
                    n
                }
                Unit::Pair(pair, n) => {
                    out.extend(pair);
                    n
                }
                Unit::Skip(n) => n,
                Unit::Short if !last => return at,
                bad => {
                    self.had_errors = true;
                    out.push('\u{fffd}');
                    if let Unit::Bad(n) = bad { n } else { bytes.len() - at }
                }
            };
        }
        at
    }
}

fn utf16(bytes: &[u8], join: fn([u8; 2]) -> u16) -> Unit {
    let &[a, b, ref rest @ ..] = bytes else { return Unit::Short };
    let first = join([a, b]);
    match (first, rest) {
        (0xd800..=0xdbff, &[c, d, ..]) => match char::decode_utf16([first, join([c, d])]).next() {
            Some(Ok(c)) => Unit::Char(c, 4),
            _ => Unit::Bad(2),
        },
        (0xd800..=0xdbff, _) => Unit::Short,
        _ => char::from_u32(u32::from(first)).map_or(Unit::Bad(2), |c| Unit::Char(c, 2)),
    }
}
