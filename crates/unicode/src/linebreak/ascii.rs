//! Los cortes entre dos caracteres ASCII que no son espacios.
//!
//! No siguen a Unicode, sino a lo que hacían los navegadores antes de que hubiera reglas, y del que dependen demasiadas páginas. Blink lo
//! tiene en una tabla de bits; aquí está escrita como lo que significa.

/// Si se puede cortar entre `a` y `b`. `before` es lo que precede a `a`.
///
/// Solo después de `-` y `?`, y antes de lo que abre un paréntesis.
pub(super) fn breaks(before: Option<char>, a: u8, b: u8) -> bool {
    match (a, b) {
        (_, 0..=b' ' | 0x7f) => false,
        // Un guion ante una cifra es un signo menos, salvo que vaya detrás de una letra u otra cifra: `ABCD-1234`.
        (b'-', b'0'..=b'9') => before.is_some_and(|c| c.is_ascii_alphanumeric()),
        (b'-', _) => !b"!$),./:;?]}".contains(&b),
        (b'?', _) => !b"!\"'),./:;?]}".contains(&b),
        _ => b"!\"#%&)*+,.:;=>\\]|}~".contains(&a) && b"(<[{".contains(&b),
    }
}

/// Lo que añade `word-break: break-all`.
pub(super) fn breaks_all(a: u8, b: u8) -> bool {
    let is_word = b.is_ascii_alphanumeric() || b"#&*+-=>@^_`|~".contains(&b);
    match a {
        0..=b' ' | 0x7f | b'"' | b'\'' | b'(' | b'?' | b'[' | b'{' => false,
        b'-' => b.is_ascii_digit(),
        b'$' | b'\\' => b == b'%',
        b'!' | b'%' => is_word || b"$%\\".contains(&b),
        b',' | b'.' | b':' | b';' => is_word,
        _ => is_word || b"$\\(<[{".contains(&b),
    }
}
