//! Escapes `%XX` y los conjuntos de caracteres que hay que escapar en cada parte de una dirección.

use std::fmt::Write;

/// Controles y todo lo que no es ASCII: el mínimo que se escapa siempre.
pub fn is_c0_control(c: char) -> bool {
    !(' '..='~').contains(&c)
}

/// Lo que se escapa en el fragmento.
pub fn is_fragment(c: char) -> bool {
    is_c0_control(c) || matches!(c, ' ' | '"' | '<' | '>' | '`')
}

/// Lo que se escapa en la consulta.
pub fn is_query(c: char) -> bool {
    is_c0_control(c) || matches!(c, ' ' | '"' | '#' | '<' | '>')
}

/// Lo que se escapa en la consulta de los esquemas especiales.
pub fn is_special_query(c: char) -> bool {
    is_query(c) || c == '\''
}

/// Lo que se escapa en la ruta.
pub fn is_path(c: char) -> bool {
    is_query(c) || matches!(c, '?' | '^' | '`' | '{' | '}')
}

/// Lo que se escapa en el usuario y la contraseña.
pub fn is_userinfo(c: char) -> bool {
    is_path(c) || matches!(c, '/' | ':' | ';' | '=' | '@' | '[' | '\\' | ']' | '|')
}

/// Lo que se escapa en un componente suelto, como hace `encodeURIComponent`.
pub fn is_component(c: char) -> bool {
    is_userinfo(c) || matches!(c, '$' | '%' | '&' | '+' | ',')
}

/// Lo que se escapa en `application/x-www-form-urlencoded`, además de cambiar los espacios por `+`.
pub fn is_form(c: char) -> bool {
    is_component(c) || matches!(c, '!' | '\'' | '(' | ')' | '~')
}

/// Añade un carácter a `out`, escapando sus bytes UTF-8 si pertenece al conjunto.
pub(crate) fn push(out: &mut String, c: char, set: impl Fn(char) -> bool) {
    if set(c) {
        for byte in c.encode_utf8(&mut [0; 4]).bytes() {
            let _ = write!(out, "%{byte:02X}");
        }
    } else {
        out.push(c);
    }
}

/// Escapa los caracteres de un conjunto.
pub fn encode(text: &str, set: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    text.chars().for_each(|c| push(&mut out, c, &set));
    out
}

/// Deshace los escapes. Un `%` que no va seguido de dos cifras hexadecimales se queda como está.
pub fn decode(bytes: &[u8]) -> Vec<u8> {
    let hex = |b: Option<&u8>| b.and_then(|&b| (b as char).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (hex(bytes.get(i + 1)), hex(bytes.get(i + 2)))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// Deshace los escapes y lee el resultado como UTF-8, sustituyendo lo incorrecto.
pub fn decode_lossy(text: &str) -> String {
    String::from_utf8_lossy(&decode(text.as_bytes())).into_owned()
}
