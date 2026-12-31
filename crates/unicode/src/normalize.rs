//! Formas normales (UAX 15).
//!
//! La misma letra se puede escribir de varias maneras: `é` es un carácter o una `e` seguida de una tilde. Normalizar es elegir una. Las
//! formas D separan todo lo separable; las C, además, vuelven a unir lo que se pueda; las que llevan K también igualan variantes de
//! aspecto, como `ﬁ` y `fi`.

use crate::tables::{COMPOSITIONS, DECOMPOSITIONS, Normalization, pooled};

/// Las cuatro formas normales.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    /// Canónica y compuesta: `é` es un carácter. Es la que usa la web.
    Nfc,
    /// Canónica y descompuesta: `é` son dos.
    Nfd,
    /// De compatibilidad y compuesta.
    Nfkc,
    /// De compatibilidad y descompuesta.
    Nfkd,
}

/// Forma NFC de `text`.
///
/// ```
/// assert_eq!(faro_unicode::nfc("cafe\u{301}"), "café");
/// ```
pub fn nfc(text: &str) -> String {
    normalize(text, Form::Nfc)
}

/// Forma NFD de `text`.
pub fn nfd(text: &str) -> String {
    normalize(text, Form::Nfd)
}

/// Forma NFKC de `text`.
///
/// ```
/// assert_eq!(faro_unicode::nfkc("ﬁn ①"), "fin 1");
/// ```
pub fn nfkc(text: &str) -> String {
    normalize(text, Form::Nfkc)
}

/// Forma NFKD de `text`.
pub fn nfkd(text: &str) -> String {
    normalize(text, Form::Nfkd)
}

/// La forma normal que se pida.
pub fn normalize(text: &str, form: Form) -> String {
    let mut out = String::with_capacity(text.len());
    // Un carácter inerte ni cambia ni se junta con el anterior. Lo que hay entre dos se resuelve aparte, y ahí entra también el
    // primero, porque a él sí se le puede unir lo siguiente.
    let (mut done, mut previous) = (0, 0);
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        if form.is_inert(c) {
            previous = at;
            continue;
        }
        let end = chars.find(|&(_, c)| form.is_inert(c)).map_or(text.len(), |(at, _)| at);
        out.push_str(&text[done..previous]);
        form.rewrite(&text[previous..end], &mut out);
        (done, previous) = (end, end);
    }
    out.push_str(&text[done..]);
    out
}

/// Si `text` ya está en esa forma.
pub fn is_normalized(text: &str, form: Form) -> bool {
    text.chars().all(|c| form.is_inert(c)) || normalize(text, form) == text
}

impl Form {
    #[inline]
    fn is_inert(self, c: char) -> bool {
        // Por debajo de U+00A0 no hay nada que normalizar.
        if c < '\u{a0}' {
            return true;
        }
        let data = Normalization::of(c);
        match self {
            Form::Nfc => data.nfc_inert,
            Form::Nfkc => data.nfkc_inert,
            Form::Nfd => data.canonical == 0 && data.combining == 0 && !hangul::is_syllable(c),
            Form::Nfkd => data.compatible == 0 && data.combining == 0 && !hangul::is_syllable(c),
        }
    }

    fn rewrite(self, text: &str, out: &mut String) {
        let compatible = matches!(self, Form::Nfkc | Form::Nfkd);
        let mut buffer = Vec::with_capacity(text.len());
        for c in text.chars() {
            decompose(c, compatible, |c| buffer.push((c, Normalization::of(c).combining)));
        }
        // Las marcas que van seguidas se ordenan por clase, sin mover las que tienen la misma.
        for marks in buffer.split_mut(|&(_, class)| class == 0) {
            marks.sort_by_key(|&(_, class)| class);
        }
        if matches!(self, Form::Nfc | Form::Nfkc) {
            compose(&mut buffer);
        }
        out.extend(buffer.iter().map(|&(c, _)| c));
    }
}

/// Pasa a `push` la descomposición completa de `c`.
pub(crate) fn decompose(c: char, compatible: bool, mut push: impl FnMut(char)) {
    if hangul::is_syllable(c) {
        return hangul::decompose(c, push);
    }
    let data = Normalization::of(c);
    match if compatible { data.compatible } else { data.canonical } {
        0 => push(c),
        at => pooled(&DECOMPOSITIONS, at).for_each(push),
    }
}

/// Une cada marca con la letra a la que acompaña, si juntas son un carácter y nada se interpone (UAX 15, D117).
fn compose(buffer: &mut Vec<(char, u8)>) {
    let mut starter: Option<usize> = None;
    let mut length = 0;
    for i in 0..buffer.len() {
        let (c, class) = buffer[i];
        if let Some(at) = starter {
            // Entre las dos solo puede haber marcas de clase menor: la última que ha quedado es la mayor.
            let blocked = length > at + 1 && (buffer[length - 1].1 == 0 || buffer[length - 1].1 >= class);
            if !blocked && let Some(joined) = compose_pair(buffer[at].0, c) {
                buffer[at].0 = joined;
                continue;
            }
        }
        if class == 0 {
            starter = Some(length);
        }
        buffer[length] = (c, class);
        length += 1;
    }
    buffer.truncate(length);
}

/// El carácter que forman dos, si lo hay.
pub fn compose_pair(first: char, second: char) -> Option<char> {
    hangul::compose(first, second).or_else(|| {
        let key = (u32::from(first), u32::from(second));
        let at = COMPOSITIONS.binary_search_by_key(&key, |&(a, b, _)| (a, b)).ok()?;
        char::from_u32(COMPOSITIONS[at].2)
    })
}

/// Las 11 172 sílabas coreanas se calculan: son todas las combinaciones de consonante inicial, vocal y consonante final, en orden.
mod hangul {
    const SYLLABLES: u32 = 0xac00;
    const LEADING: u32 = 0x1100;
    const VOWELS: u32 = 0x1161;
    /// Uno antes de la primera: el cero es no tener consonante final.
    const TRAILING: u32 = 0x11a7;
    const LEADING_COUNT: u32 = 19;
    const VOWEL_COUNT: u32 = 21;
    const TRAILING_COUNT: u32 = 28;
    const SYLLABLE_COUNT: u32 = LEADING_COUNT * VOWEL_COUNT * TRAILING_COUNT;

    #[inline]
    pub(super) fn is_syllable(c: char) -> bool {
        u32::from(c).wrapping_sub(SYLLABLES) < SYLLABLE_COUNT
    }

    fn character(code: u32) -> char {
        char::from_u32(code).expect("los códigos coreanos son válidos")
    }

    pub(super) fn decompose(c: char, mut push: impl FnMut(char)) {
        let index = u32::from(c) - SYLLABLES;
        push(character(LEADING + index / (VOWEL_COUNT * TRAILING_COUNT)));
        push(character(VOWELS + index / TRAILING_COUNT % VOWEL_COUNT));
        if !index.is_multiple_of(TRAILING_COUNT) {
            push(character(TRAILING + index % TRAILING_COUNT));
        }
    }

    pub(super) fn compose(first: char, second: char) -> Option<char> {
        let (a, b) = (u32::from(first), u32::from(second));
        let (leading, vowel, trailing) = (a.wrapping_sub(LEADING), b.wrapping_sub(VOWELS), b.wrapping_sub(TRAILING));
        if leading < LEADING_COUNT && vowel < VOWEL_COUNT {
            return Some(character(SYLLABLES + (leading * VOWEL_COUNT + vowel) * TRAILING_COUNT));
        }
        let lacks_trailing = is_syllable(first) && (a - SYLLABLES).is_multiple_of(TRAILING_COUNT);
        (lacks_trailing && (1..TRAILING_COUNT).contains(&trailing)).then(|| character(a + trailing))
    }
}
