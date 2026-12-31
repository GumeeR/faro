//! Las piezas de sintaxis que comparten casi todas las cabeceras: símbolos, listas, parámetros y textos entre comillas (RFC 9110 §5.6).

/// Carácter de un símbolo: nombres de cabecera, métodos, directivas.
pub(crate) fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// Si es un símbolo: no vacío y sin espacios ni separadores.
pub(crate) fn is_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(is_token_byte)
}

/// Un número escrito solo con cifras. `parse` admitiría también `+5`, y que otro no lo admita es como empiezan los malentendidos.
pub(crate) fn digits(text: &str) -> Option<u64> {
    text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse().ok())?
}

/// Quita los espacios y tabuladores de los extremos. No es `trim`, que quitaría también espacios de Unicode que aquí son datos.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t'])
}

/// Los elementos no vacíos de una lista separada por comas. Las comas entre comillas no separan.
pub(crate) fn list(text: &str) -> impl Iterator<Item = &str> {
    split_unquoted(text, ',').map(trim).filter(|item| !item.is_empty())
}

/// Los parámetros de `valor; a=1; b="dos"`, sin lo que va antes del primer `;`. Los nombres se comparan sin mayúsculas; quien no lleva
/// `=` tiene el valor vacío.
pub(crate) fn parameters(text: &str) -> impl Iterator<Item = (&str, String)> {
    split_unquoted(text, ';').skip(1).filter_map(|part| {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let name = trim(name);
        (!name.is_empty()).then(|| (name, unquote(trim(value))))
    })
}

fn split_unquoted(text: &str, separator: char) -> impl Iterator<Item = &str> {
    let (mut in_quotes, mut escaped) = (false, false);
    text.split(move |c| {
        if escaped {
            escaped = false;
        } else if in_quotes && c == '\\' {
            escaped = true;
        } else if c == '"' {
            in_quotes = !in_quotes;
        }
        c == separator && !in_quotes
    })
}

/// El contenido de un texto entre comillas, con sus escapes deshechos. Si no lleva comillas, el mismo texto. Si no las cierra, lo que haya.
pub(crate) fn unquote(text: &str) -> String {
    let Some(inner) = text.strip_prefix('"') else { return text.to_owned() };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => out.extend(chars.next()),
            _ => out.push(c),
        }
    }
    out
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 con relleno, como lo piden `Authorization` y `Sec-WebSocket-Key`.
pub(crate) fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let bytes = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let bits = u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]);
        for i in 0..4 {
            let digit = BASE64[(bits >> (18 - 6 * i)) as usize & 63] as char;
            out.push(if i <= chunk.len() { digit } else { '=' });
        }
    }
    out
}

/// Base64 «indulgente» de WHATWG: admite espacios en medio y que falte el relleno. Es el de `data:` y `atob`.
pub(crate) fn base64_decode(text: &[u8]) -> Option<Vec<u8>> {
    let mut clean: Vec<u8> =
        text.iter().copied().filter(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')).collect();
    if clean.len().is_multiple_of(4) {
        for _ in 0..2 {
            if clean.last() == Some(&b'=') {
                clean.pop();
            }
        }
    }
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3 + 2);
    for group in clean.chunks(4) {
        let mut bits = 0u32;
        for &b in group {
            let digit = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            bits = bits << 6 | u32::from(digit);
        }
        bits <<= 6 * (4 - group.len());
        out.extend_from_slice(&bits.to_be_bytes()[1..group.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listas_y_parametros_con_comillas() {
        assert_eq!(list(r#" a , "b,c" ,, d="e\",f" "#).collect::<Vec<_>>(), ["a", r#""b,c""#, r#"d="e\",f""#]);
        let pairs: Vec<_> = parameters(r#"text/html; Charset="utf-8" ; x ; y=a;b=";" ; =3"#).collect();
        let expected = [("Charset", "utf-8"), ("x", ""), ("y", "a"), ("b", ";")].map(|(k, v)| (k, v.to_owned()));
        assert_eq!(pairs, expected);
        assert_eq!(unquote(r#""a\"b\\c"#), r#"a"b\c"#);
    }

    #[test]
    fn base64_de_la_rfc_4648() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64_encode(plain.as_bytes()), coded);
            assert_eq!(base64_decode(coded.as_bytes()).as_deref(), Some(plain.as_bytes()));
        }
        assert_eq!(base64_decode(b" Z m\n8 ").as_deref(), Some(&b"fo"[..]));
        for bad in ["Z", "Zg=", "Zg===", "Z=g=", "Zm9v=", "a-b_"] {
            assert_eq!(base64_decode(bad.as_bytes()), None, "{bad}");
        }
    }
}
