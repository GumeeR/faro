//! Grafemas: lo que una persona llama una letra (UAX 29 §3).
//!
//! `é` escrita como dos caracteres, una sílaba coreana en piezas, una bandera o una familia de emojis son un solo grafema. El cursor
//! avanza de grafema en grafema, y una línea no se corta por dentro de uno.

use crate::tables::{Conjunct, Grapheme, Segment};

/// Lo que hay que recordar del grafema en curso, además del último carácter, para saber si sigue.
#[derive(Clone, Copy)]
struct Context {
    /// Un emoji y, tras él, solo marcas: si ahora viene una unión y otro emoji, son uno (GB11).
    emoji: bool,
    /// Lo mismo, con la unión ya vista.
    joined_emoji: bool,
    /// Escrituras índicas: la marca que pide unir la consonante siguiente y, tras ella, solo otras marcas (GB9c). Desde Unicode 18 ya no
    /// hace falta que delante haya otra consonante.
    linker: bool,
    /// Un número impar de letras de bandera (GB12 y GB13).
    half_flag: bool,
}

impl Context {
    /// El contexto que más junta. Lo que aun con él se separa, se separa siempre.
    const STICKIEST: Context = Context { emoji: true, joined_emoji: true, linker: true, half_flag: true };

    fn starting_with(first: &Segment) -> Context {
        Context {
            emoji: first.is_pictographic,
            joined_emoji: false,
            linker: first.conjunct == Conjunct::Linker,
            half_flag: first.grapheme == Grapheme::RegionalIndicator,
        }
    }

    /// El contexto después de añadir `next` al mismo grafema.
    fn then(self, next: &Segment) -> Context {
        Context {
            emoji: next.is_pictographic || self.emoji && next.grapheme == Grapheme::Extend,
            joined_emoji: self.emoji && next.grapheme == Grapheme::Zwj,
            linker: next.conjunct == Conjunct::Linker || self.linker && next.conjunct == Conjunct::Extend,
            half_flag: next.grapheme == Grapheme::RegionalIndicator && !self.half_flag,
        }
    }

    /// Si `next` sigue en el grafema que acaba en `last` (reglas GB3 a GB999).
    fn continues(&self, last: &Segment, next: &Segment) -> bool {
        use Grapheme::{Control, Cr, Extend, L, Lf, Lv, Lvt, Prepend, RegionalIndicator, SpacingMark, T, V, Zwj};
        match (last.grapheme, next.grapheme) {
            (Cr, Lf) => true,
            (Control | Cr | Lf, _) | (_, Control | Cr | Lf) => false,
            (L, L | V | Lv | Lvt) | (Lv | V, V | T) | (Lvt | T, T) => true,
            (_, Extend | Zwj | SpacingMark) | (Prepend, _) => true,
            (RegionalIndicator, RegionalIndicator) => self.half_flag,
            (Zwj, _) if next.is_pictographic => self.joined_emoji,
            _ => next.conjunct == Conjunct::Consonant && self.linker,
        }
    }
}

/// Final del grafema que empieza en `at`.
///
/// ```
/// use faro_unicode::next_grapheme;
///
/// assert_eq!(next_grapheme("👨‍👩‍👧 a", 0), "👨‍👩‍👧".len());
/// assert_eq!(next_grapheme("a", 1), 1, "al final no hay más");
/// ```
///
/// # Panics
///
/// Si `at` no está entre dos caracteres de `text`.
pub fn next_grapheme(text: &str, at: usize) -> usize {
    let mut chars = text[at..].char_indices();
    let Some((_, first)) = chars.next() else { return at };
    let mut last = Segment::of(first);
    let mut context = Context::starting_with(last);
    for (offset, c) in chars {
        let next = Segment::of(c);
        if !context.continues(last, next) {
            return at + offset;
        }
        context = context.then(next);
        last = next;
    }
    text.len()
}

/// Principio del grafema que acaba en `at`.
///
/// ```
/// use faro_unicode::previous_grapheme;
///
/// let text = "sí 🇪🇸🇫🇷";
/// assert_eq!(&text[previous_grapheme(text, text.len())..], "🇫🇷");
/// ```
///
/// # Panics
///
/// Si `at` no está entre dos caracteres de `text`.
pub fn previous_grapheme(text: &str, at: usize) -> usize {
    // Hacia atrás no se sabe, por ejemplo, si una letra de bandera es la primera o la segunda. Se retrocede hasta una frontera que lo
    // sea pase lo que pase, y desde ahí se avanza.
    let mut start = at;
    let mut next: Option<&Segment> = None;
    for (offset, c) in text[..at].char_indices().rev() {
        let last = Segment::of(c);
        if next.is_some_and(|next| !Context::STICKIEST.continues(last, next)) {
            break;
        }
        start = offset;
        next = Some(last);
    }
    loop {
        let end = next_grapheme(&text[..at], start);
        if end >= at {
            return start;
        }
        start = end;
    }
}

/// Los grafemas de `text`.
///
/// ```
/// use faro_unicode::graphemes;
///
/// assert_eq!(graphemes("n\u{303}👍🏽!").collect::<Vec<_>>(), ["n\u{303}", "👍🏽", "!"]);
/// ```
pub fn graphemes(text: &str) -> impl Iterator<Item = &str> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at;
        at = next_grapheme(text, start);
        (at > start).then(|| &text[start..at])
    })
}
