//! El servidor de una dirección: dominio, IPv4, IPv6 o texto opaco.

use std::fmt;

use crate::parser::ParseError;
use crate::{percent, punycode};

/// Servidor de una dirección.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Host {
    /// Nombre de dominio, en minúsculas y en ASCII (`xn--…` si hace falta).
    Domain(String),
    /// Dirección IPv4.
    Ipv4(u32),
    /// Dirección IPv6.
    Ipv6([u16; 8]),
    /// El de un esquema que no es especial: no se interpreta.
    Opaque(String),
    /// Vacío, como en `file:///a`.
    Empty,
}

/// Caracteres que no puede llevar ningún servidor.
fn is_forbidden(c: char) -> bool {
    matches!(
        c,
        '\0' | '\t' | '\n' | '\r' | ' ' | '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'
    )
}

impl Host {
    pub(crate) fn parse(input: &str, special: bool) -> Result<Host, ParseError> {
        if let Some(inner) = input.strip_prefix('[') {
            return inner.strip_suffix(']').and_then(parse_ipv6).map(Host::Ipv6).ok_or(ParseError::InvalidIpv6);
        }
        if input.is_empty() {
            return Ok(Host::Empty);
        }
        if !special {
            if input.contains(is_forbidden) {
                return Err(ParseError::InvalidHost);
            }
            return Ok(Host::Opaque(percent::encode(input, percent::is_c0_control)));
        }
        let domain = domain_to_ascii(&percent::decode_lossy(input)).ok_or(ParseError::InvalidHost)?;
        if domain.is_empty() || domain.contains(|c| is_forbidden(c) || c < ' ' || matches!(c, '%' | '\u{7f}')) {
            return Err(ParseError::InvalidHost);
        }
        if ends_in_number(&domain) {
            return parse_ipv4(&domain).map(Host::Ipv4).ok_or(ParseError::InvalidIpv4);
        }
        Ok(Host::Domain(domain))
    }

    /// El dominio, si lo es.
    pub fn domain(&self) -> Option<&str> {
        if let Host::Domain(domain) = self { Some(domain) } else { None }
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Host::Domain(text) | Host::Opaque(text) => f.write_str(text),
            Host::Empty => Ok(()),
            Host::Ipv4(ip) => {
                let [a, b, c, d] = ip.to_be_bytes();
                write!(f, "{a}.{b}.{c}.{d}")
            }
            Host::Ipv6(parts) => {
                // Se abrevia la racha más larga de ceros, y la primera si hay empate; una sola no se abrevia.
                let (mut best, mut run) = (0..0, 0..0);
                for (i, &part) in parts.iter().enumerate() {
                    run = if part == 0 { run.start..i + 1 } else { i + 1..i + 1 };
                    if run.len() > best.len().max(1) {
                        best = run.clone();
                    }
                }
                f.write_str("[")?;
                let mut i = 0;
                while i < 8 {
                    if best.contains(&i) {
                        f.write_str(if i == 0 { "::" } else { ":" })?;
                        i = best.end;
                        continue;
                    }
                    write!(f, "{:x}", parts[i])?;
                    if i < 7 {
                        f.write_str(":")?;
                    }
                    i += 1;
                }
                f.write_str("]")
            }
        }
    }
}

/// Bytes de un dominio con letras que no son ASCII.
const MAX_DOMAIN: usize = 16 * 1024;

/// Nombre tal como viaja por la red (UTS 46): en minúsculas, normalizado y con las etiquetas no ASCII en Punycode.
fn domain_to_ascii(domain: &str) -> Option<String> {
    // Si ya es ASCII, los navegadores no comprueban las etiquetas `xn--`: `http://xn--a/` es válida para todos ellos.
    if domain.is_ascii() {
        return Some(domain.to_ascii_lowercase());
    }
    // El trabajo de Punycode crece con el cuadrado de la longitud. Un dominio de verdad no pasa de 253 bytes; el tope es el de Node.
    if domain.len() > MAX_DOMAIN {
        return None;
    }
    let mapped = map_domain(domain)?;
    // Cada etiqueta, como se escribe y como viaja.
    let labels = mapped.split('.').map(|label| {
        if let Some(code) = label.strip_prefix("xn--") {
            // Una etiqueta que ya viene en Punycode tiene que ser la que saldría de codificar su propio contenido.
            let text = punycode::decode(code).filter(|t| !t.is_ascii() && is_valid_label(t))?;
            (map_domain(&text)? == text && punycode::encode(&text)? == code).then(|| (text, label.to_owned()))
        } else if label.is_ascii() {
            Some((label.to_owned(), label.to_owned()))
        } else {
            let code = is_valid_label(label).then(|| punycode::encode(label)).flatten()?;
            Some((label.to_owned(), format!("xn--{code}")))
        }
    });
    let (texts, encoded): (Vec<_>, Vec<_>) = labels.collect::<Option<Vec<_>>>()?.into_iter().unzip();
    (!is_bidi(&texts) || texts.iter().all(|label| follows_bidi_rule(label))).then(|| encoded.join("."))
}

/// Si el nombre tiene algo que se escriba de derecha a izquierda. Entonces la regla Bidi obliga a todas sus etiquetas.
pub(crate) fn is_bidi(texts: &[String]) -> bool {
    use faro_unicode::BidiClass::{ArabicLetter, ArabicNumber, Right};
    texts
        .iter()
        .flat_map(|t| t.chars())
        .any(|c| matches!(faro_unicode::bidi_class(c), Right | ArabicLetter | ArabicNumber))
}

/// Regla Bidi (RFC 5893 §2): una etiqueta va entera en un sentido y empieza y acaba por letras de ese sentido o por cifras, para que al
/// verla junto a las demás nada cambie de sitio.
pub(crate) fn follows_bidi_rule(label: &str) -> bool {
    use faro_unicode::BidiClass::{
        ArabicLetter, ArabicNumber, BoundaryNeutral, CommonSeparator, EuropeanNumber, EuropeanSeparator,
        EuropeanTerminator, Left, NonspacingMark, OtherNeutral, Right,
    };
    let classes: Vec<_> = label.chars().map(faro_unicode::bidi_class).collect();
    let Some(first) = classes.first() else { return true };
    let is_right_to_left = match first {
        Left => false,
        Right | ArabicLetter => true,
        _ => return false,
    };
    let last = classes.iter().rev().find(|&&class| class != NonspacingMark);
    let has = |class| classes.contains(&class);
    let is_common = |class| {
        matches!(
            class,
            EuropeanNumber
                | EuropeanSeparator
                | CommonSeparator
                | EuropeanTerminator
                | OtherNeutral
                | BoundaryNeutral
                | NonspacingMark
        )
    };
    if is_right_to_left {
        classes.iter().all(|&class| is_common(class) || matches!(class, Right | ArabicLetter | ArabicNumber))
            && matches!(last, Some(Right | ArabicLetter | EuropeanNumber | ArabicNumber))
            && !(has(EuropeanNumber) && has(ArabicNumber))
    } else {
        classes.iter().all(|&class| is_common(class) || class == Left) && matches!(last, Some(Left | EuropeanNumber))
    }
}

/// Paso de sustitución de UTS 46: compatibilidad, minúsculas y fuera lo invisible. `None` si hay algo prohibido.
pub(crate) fn map_domain(domain: &str) -> Option<String> {
    if domain.chars().any(hides_a_dot) {
        return None;
    }
    let visible: String = domain.chars().filter(|&c| !is_ignored(c)).map(plain_shape).collect();
    let folded = fold_case(&faro_unicode::nfkc(&visible));
    let mapped = faro_unicode::nfc(&folded).replace('\u{3002}', ".");
    (!mapped.chars().any(is_disallowed)).then_some(mapped)
}

/// Los que al igualar compatibilidad darían un punto donde no se ve ninguno que separe etiquetas: `…`, `⒈`, `︒`. El punto ancho y los dos
/// chinos sí valen.
fn hides_a_dot(c: char) -> bool {
    !c.is_ascii()
        && !matches!(c, '．' | '。' | '｡')
        && faro_unicode::nfkc(c.encode_utf8(&mut [0; 4])).contains(['.', '。'])
}

/// Iguala mayúsculas y minúsculas carácter a carácter. `str::to_lowercase` aplicaría la sigma final, que aquí no toca.
///
/// En casi todas las letras es pasarlas a minúsculas. En unas pocas no, y entonces dos navegadores irían a servidores distintos.
fn fold_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            // El cheroqui se iguala a las mayúsculas, que son las que hubo primero.
            '\u{ab70}'..='\u{abbf}' | '\u{13f8}'..='\u{13fd}' => out.extend(c.to_uppercase()),
            '\u{13a0}'..='\u{13f5}' => out.push(c),
            // Variantes de letras cirílicas, y las griegas con una iota debajo: hay que volver a las letras corrientes.
            '\u{1c80}'..='\u{1c8a}' | '\u{1f80}'..='\u{1fff}' => {
                out.extend(c.to_uppercase().flat_map(char::to_lowercase));
            }
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// Las letras que hay que cambiar antes de normalizar, porque después ya no se distinguirían o estarían en otro sitio.
fn plain_shape(c: char) -> char {
    match c {
        // Sigmas que solo son finales por su dibujo. La de verdad, `ς`, se respeta.
        'ϲ' | 'Ϲ' | '\u{1d6d3}' | '\u{1d70d}' | '\u{1d747}' | '\u{1d781}' | '\u{1d7bb}' => 'σ',
        // La iota que se escribe debajo de otra letra.
        '\u{345}' => 'ι',
        _ => c,
    }
}

/// Los que no se ven y no cuentan. Entre ellos, los rellenos del coreano y dos vocales mudas del jemer.
fn is_ignored(c: char) -> bool {
    matches!(c, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' | '\u{17b4}' | '\u{17b5}' | '\u{ad}' | '\u{34f}' | '\u{180b}'..='\u{180d}' | '\u{180f}' | '\u{200b}' | '\u{2060}' | '\u{2064}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0100}'..='\u{e01ef}')
}

fn is_disallowed(c: char) -> bool {
    use faro_unicode::Category::{
        Control, Format, LineSeparator, ParagraphSeparator, PrivateUse, SpaceSeparator, Surrogate, Unassigned,
    };
    // Signos que describen cómo se dibuja un ideograma, el hueco de un objeto y el que sustituye a los bytes que no son UTF-8.
    if matches!(c, '\u{2ff0}'..='\u{2fff}' | '\u{31ef}' | '\u{fffc}' | '\u{fffd}') {
        return true;
    }
    // Los dos caracteres de unión sí valen, según el contexto.
    !c.is_ascii()
        && !matches!(c, '\u{200c}' | '\u{200d}')
        && matches!(
            faro_unicode::general_category(c),
            Control
                | Format
                | LineSeparator
                | ParagraphSeparator
                | PrivateUse
                | SpaceSeparator
                | Surrogate
                | Unassigned
        )
}

/// Una etiqueta no puede empezar por una marca que se combine con la anterior, y los caracteres de unión, que no se ven,
/// solo se admiten donde cambian de verdad la escritura (RFC 5892, apéndice A).
pub(crate) fn is_valid_label(label: &str) -> bool {
    let joiners_are_visible = label.char_indices().all(|(at, c)| match c {
        '\u{200c}' => {
            follows_virama(&label[..at]) || separates_joined_letters(&label[..at], &label[at + c.len_utf8()..])
        }
        '\u{200d}' => follows_virama(&label[..at]),
        _ => true,
    });
    label.chars().next().is_some_and(|c| !faro_unicode::general_category(c).is_mark()) && joiners_are_visible
}

/// Si lo último es la marca con la que las escrituras índicas quitan la vocal a una consonante.
fn follows_virama(before: &str) -> bool {
    const VIRAMA: u8 = 9;
    before.chars().next_back().is_some_and(|c| faro_unicode::combining_class(c) == VIRAMA)
}

/// Si las letras de los dos lados se unirían de no haber nada entre ellas, como en árabe.
fn separates_joined_letters(before: &str, after: &str) -> bool {
    use faro_unicode::JoiningType::{Dual, Left, Right, Transparent};
    let is_letter = |&kind: &faro_unicode::JoiningType| kind != Transparent;
    let before = before.chars().rev().map(faro_unicode::joining_type).find(is_letter);
    let after = after.chars().map(faro_unicode::joining_type).find(is_letter);
    matches!(before, Some(Left | Dual)) && matches!(after, Some(Right | Dual))
}

/// Un nombre cuyo último trozo es un número solo puede ser una dirección IPv4.
fn ends_in_number(domain: &str) -> bool {
    let last = domain.strip_suffix('.').unwrap_or(domain).rsplit('.').next().unwrap_or("");
    !last.is_empty() && (last.bytes().all(|b| b.is_ascii_digit()) || parse_ipv4_number(last).is_some())
}

/// Número en base 10, 8 (`017`) o 16 (`0xf`). Lo que pasa de 32 bits satura: es imposible igualmente.
fn parse_ipv4_number(text: &str) -> Option<u64> {
    let (digits, radix) = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        (hex, 16)
    } else if text.len() >= 2 && text.starts_with('0') {
        (&text[1..], 8)
    } else {
        (text, 10)
    };
    if text.is_empty() {
        return None;
    }
    digits.chars().try_fold(0u64, |n, c| Some(n.saturating_mul(radix.into()).saturating_add(c.to_digit(radix)?.into())))
}

fn parse_ipv4(domain: &str) -> Option<u32> {
    let parts: Vec<&str> = domain.strip_suffix('.').unwrap_or(domain).split('.').collect();
    if parts.len() > 4 {
        return None;
    }
    let numbers = parts.iter().map(|p| parse_ipv4_number(p)).collect::<Option<Vec<_>>>()?;
    let (&last, first) = numbers.split_last()?;
    // El último número rellena todos los bytes que falten: `127.1` es `127.0.0.1`.
    if first.iter().any(|&n| n > 255) || last >= 256u64.pow(5 - numbers.len() as u32) {
        return None;
    }
    let high = first.iter().enumerate().map(|(i, &n)| n << (24 - 8 * i)).sum::<u64>();
    u32::try_from(high + last).ok()
}

fn parse_ipv6(text: &str) -> Option<[u16; 8]> {
    let mut out = [0u16; 8];
    let bytes = text.as_bytes();
    let (mut i, mut piece, mut compress) = (0, 0, None);
    if bytes.first() == Some(&b':') {
        if bytes.get(1) != Some(&b':') {
            return None;
        }
        i = 2;
        piece = 1;
        compress = Some(1);
    }
    while i < bytes.len() {
        if piece == 8 {
            return None;
        }
        if bytes[i] == b':' {
            if compress.is_some() {
                return None;
            }
            i += 1;
            piece += 1;
            compress = Some(piece);
            continue;
        }
        let (start, mut value) = (i, 0u32);
        while i < bytes.len() && i - start < 4 && bytes[i].is_ascii_hexdigit() {
            value = value * 16 + (bytes[i] as char).to_digit(16)?;
            i += 1;
        }
        if bytes.get(i) == Some(&b'.') {
            if i == start || piece > 6 {
                return None;
            }
            let ip = parse_embedded_ipv4(&text[start..])?;
            out[piece] = (ip >> 16) as u16;
            out[piece + 1] = ip as u16;
            piece += 2;
            i = bytes.len();
            break;
        }
        if bytes.get(i) == Some(&b':') {
            i += 1;
            if i == bytes.len() {
                return None;
            }
        } else if i < bytes.len() {
            return None;
        }
        out[piece] = value as u16;
        piece += 1;
    }
    debug_assert_eq!(i, bytes.len());
    match compress {
        Some(start) => {
            // Lo que va detrás de `::` se arrima al final.
            let tail = piece - start;
            out.copy_within(start..piece, 8 - tail);
            out[start..8 - tail].fill(0);
            Some(out)
        }
        None => (piece == 8).then_some(out),
    }
}

/// La IPv4 de `::ffff:1.2.3.4`: cuatro números decimales sin ceros delante.
fn parse_embedded_ipv4(text: &str) -> Option<u32> {
    let mut parts = text.split('.');
    let mut ip = 0u32;
    for _ in 0..4 {
        let part = parts.next()?;
        let canonical = part.bytes().all(|b| b.is_ascii_digit()) && (part.len() == 1 || !part.starts_with('0'));
        ip = ip << 8 | u32::from(part.parse::<u8>().ok().filter(|_| canonical)?);
    }
    parts.next().is_none().then_some(ip)
}
