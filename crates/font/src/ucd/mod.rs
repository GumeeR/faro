//! Las propiedades de Unicode que deciden cómo se compone un texto.
//!
//! Los caracteres se manejan como `u32` porque así llegan del texto y así los guardan las fuentes.

#[rustfmt::skip]
mod tables;

use std::fmt;

/// Escritura: latina, árabe, hiragana… Se nombra con su código ISO 15924.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Script([u8; 4]);

impl Script {
    /// Signos que usan todas: cifras, puntuación, espacios.
    pub const COMMON: Script = Script(*b"Zyyy");
    /// Marcas que toman la escritura de la letra a la que acompañan.
    pub const INHERITED: Script = Script(*b"Zinh");
    /// Caracteres sin asignar.
    pub const UNKNOWN: Script = Script(*b"Zzzz");
    /// Latina.
    pub const LATIN: Script = Script(*b"Latn");
    /// Árabe.
    pub const ARABIC: Script = Script(*b"Arab");
    /// Hebrea.
    pub const HEBREW: Script = Script(*b"Hebr");
    /// Caracteres chinos, también en japonés y coreano.
    pub const HAN: Script = Script(*b"Hani");
    /// Coreana.
    pub const HANGUL: Script = Script(*b"Hang");
    pub(crate) const SYRIAC: Script = Script(*b"Syrc");
    pub(crate) const MONGOLIAN: Script = Script(*b"Mong");
    pub(crate) const THAI: Script = Script(*b"Thai");
    pub(crate) const LAO: Script = Script(*b"Laoo");
    pub(crate) const KHMER: Script = Script(*b"Khmr");
    pub(crate) const MYANMAR: Script = Script(*b"Mymr");

    /// Por su código de cuatro letras: `Latn`, `Arab`…
    pub const fn new(code: &[u8; 4]) -> Script {
        Script(*code)
    }

    /// El código de cuatro letras.
    pub const fn code(self) -> [u8; 4] {
        self.0
    }

    /// Verdadero si no es de ninguna escritura en particular.
    pub fn is_generic(self) -> bool {
        matches!(self, Script::COMMON | Script::INHERITED | Script::UNKNOWN)
    }
}

impl fmt::Debug for Script {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.escape_ascii())
    }
}

/// Escritura a la que pertenece un carácter.
pub(crate) fn script(c: u32) -> Script {
    // El texto corriente se resuelve sin buscar.
    if c < 0xaa {
        let is_letter = u8::try_from(c).is_ok_and(|b| b.is_ascii_alphabetic());
        return if is_letter { Script::LATIN } else { Script::COMMON };
    }
    let next = tables::SCRIPTS.partition_point(|(first, _)| *first <= c);
    Script(*tables::SCRIPT_CODES[usize::from(tables::SCRIPTS[next - 1].1)])
}

/// Todas las escrituras que usan un carácter compartido, o `None` si solo es de la suya. Primero la preferida, que
/// puede ser `COMMON` o `INHERITED` cuando el carácter vale en cualquiera.
pub(crate) fn script_extensions(c: u32) -> Option<impl Iterator<Item = Script>> {
    let list = find(&tables::SCRIPT_EXTENSIONS, c, |r| (r.0, r.1))?.2;
    Some(list.iter().map(|i| Script(*tables::SCRIPT_CODES[usize::from(*i)])))
}

/// Las formas de presentación árabes, que son caracteres que representan otros ya dibujados de cierta manera.
pub(crate) mod arabic {
    /// Las letras que las tienen. Las formas son, por orden, la aislada, la final, la inicial y la media, y valen cero
    /// si no existen.
    pub(crate) fn forms() -> &'static [(u32, [u32; 4])] {
        &super::tables::ARABIC_FORMS
    }

    /// Las que son varias letras en una: cada parte, ya en la forma que le toca, y el resultado.
    pub(crate) fn ligatures() -> &'static [(&'static [u32], u32)] {
        &super::tables::ARABIC_LIGATURES
    }

    /// Las que son dos marcas en una.
    pub(crate) fn mark_ligatures() -> &'static [(&'static [u32], u32)] {
        &super::tables::ARABIC_MARK_LIGATURES
    }
}

/// Tipo de una marca, es decir, de un carácter que se combina con el anterior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    /// Encima, debajo o dentro de la letra.
    Nonspacing,
    /// Alrededor de la letra.
    Enclosing,
    /// Al lado, ocupando su propio sitio.
    Spacing,
}

pub(crate) fn mark(c: u32) -> Option<Mark> {
    if c < 0x300 {
        return None;
    }
    Some(match find(&tables::MARKS, c, |r| (r.0, r.1))?.2 {
        0 => Mark::Nonspacing,
        1 => Mark::Enclosing,
        _ => Mark::Spacing,
    })
}

/// Cifras decimales de cualquier escritura.
pub(crate) fn is_digit(c: u32) -> bool {
    if c < 0x80 { (0x30..=0x39).contains(&c) } else { contains(&tables::DIGITS, c) }
}

/// Clase de combinación: dice en qué orden se guardan varias marcas seguidas. Cero si no se reordena.
pub(crate) fn combining_class(c: u32) -> u8 {
    if c < 0x300 { 0 } else { find(&tables::COMBINING_CLASSES, c, |r| (r.0, r.1)).map_or(0, |r| r.2) }
}

/// Cómo se une una letra cursiva con sus vecinas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Joining {
    /// No se une.
    None,
    /// Solo con la de su derecha, como el álef.
    Right,
    /// Solo con la de su izquierda.
    Left,
    /// Con las dos.
    Dual,
    /// Une a las demás sin cambiar ella, como el alargador U+0640.
    Causing,
    /// Invisible para las uniones: las marcas.
    Transparent,
    /// Álaf siríaco, que tiene tres formas finales.
    Alaph,
    /// Dálat y ris siríacos, que cambian la forma del álaf que va detrás.
    DalathRish,
}

pub(crate) fn joining(c: u32) -> Joining {
    match find(&tables::JOINING, c, |r| (r.0, r.1)).map(|r| r.2) {
        Some(b'R') => Joining::Right,
        Some(b'L') => Joining::Left,
        Some(b'D') => Joining::Dual,
        Some(b'C') => Joining::Causing,
        Some(b'A') => Joining::Alaph,
        Some(b'H') => Joining::DalathRish,
        Some(_) => Joining::Transparent,
        None if matches!(mark(c), Some(Mark::Nonspacing | Mark::Enclosing)) => Joining::Transparent,
        None => Joining::None,
    }
}

/// El signo que lo sustituye en un tramo de derecha a izquierda: `(` por `)`.
pub(crate) fn mirror(c: u32) -> Option<u32> {
    tables::MIRRORS.binary_search_by_key(&c, |r| r.0).ok().map(|i| tables::MIRRORS[i].1)
}

/// El signo que cierra lo que abre `c`: el paréntesis derecho del izquierdo.
pub(crate) fn closing_bracket(c: u32) -> Option<u32> {
    tables::BRACKETS.binary_search_by_key(&c, |(open, _)| *open).ok().map(|i| tables::BRACKETS[i].1)
}

/// Un paréntesis, una comilla o cualquier otro signo que encierra algo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Delimiter {
    /// Verdadero si es el que cierra.
    pub closes: bool,
    /// Verdadero si está pensado para escribirse entre letras chinas y ocupa lo mismo que una.
    pub is_wide: bool,
}

pub(crate) fn delimiter(c: u32) -> Option<Delimiter> {
    let kind = find(&tables::DELIMITERS, c, |r| (r.0, r.1))?.2;
    Some(Delimiter { closes: kind & 1 != 0, is_wide: kind & 2 != 0 })
}

/// Sílabas coreanas: se componen con una cuenta, así que no están en las tablas.
pub(crate) mod hangul {
    pub const L: u32 = 0x1100;
    pub const V: u32 = 0x1161;
    /// Un código antes de la primera consonante final, porque el cero significa «sin final».
    pub const T: u32 = 0x11a7;
    pub const S: u32 = 0xac00;
    pub const L_COUNT: u32 = 19;
    pub const V_COUNT: u32 = 21;
    pub const T_COUNT: u32 = 28;
    pub const S_COUNT: u32 = L_COUNT * V_COUNT * T_COUNT;
}

/// Un paso de la descomposición canónica: el carácter base y, casi siempre, una marca.
pub(crate) fn decompose(c: u32) -> Option<(u32, Option<u32>)> {
    use hangul::{L, S, S_COUNT, T, T_COUNT, V, V_COUNT};
    if c < 0xc0 {
        return None;
    }
    if let Some(s) = c.checked_sub(S).filter(|s| *s < S_COUNT) {
        return Some(match s % T_COUNT {
            0 => (L + s / (V_COUNT * T_COUNT), Some(V + s % (V_COUNT * T_COUNT) / T_COUNT)),
            t => (c - t, Some(T + t)),
        });
    }
    let i = tables::DECOMPOSITIONS.binary_search_by_key(&c, |r| r.0).ok()?;
    let (_, first, second) = tables::DECOMPOSITIONS[i];
    Some((first, (second != 0).then_some(second)))
}

/// El carácter que equivale a otros dos seguidos: `e` y `´` dan `é`.
pub(crate) fn compose(a: u32, b: u32) -> Option<u32> {
    use hangul::{L, L_COUNT, S, S_COUNT, T, T_COUNT, V, V_COUNT};
    if let (Some(l), Some(v)) = (a.checked_sub(L).filter(|l| *l < L_COUNT), b.checked_sub(V).filter(|v| *v < V_COUNT)) {
        return Some(S + (l * V_COUNT + v) * T_COUNT);
    }
    if let (Some(s), Some(t)) =
        (a.checked_sub(S).filter(|s| *s < S_COUNT), b.checked_sub(T).filter(|t| (1..T_COUNT).contains(t)))
        && s % T_COUNT == 0
    {
        return Some(a + t);
    }
    let i = tables::COMPOSITIONS.binary_search_by_key(&(a, b), |r| (r.0, r.1)).ok()?;
    Some(tables::COMPOSITIONS[i].2)
}

/// Caracteres que no se dibujan aunque la fuente no los tenga. Son los de Unicode menos los rellenos coreanos, que
/// los navegadores tratan como letras vacías con su ancho.
pub(crate) fn is_default_ignorable(c: u32) -> bool {
    match c {
        0..=0xac => false,
        0xad | 0x34f | 0x61c | 0x17b4 | 0x17b5 | 0x180b..=0x180f | 0xfeff => true,
        0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x206f | 0xfe00..=0xfe0f | 0xfff0..=0xfff8 => true,
        0x1d173..=0x1d17a | 0xe0000..=0xe0fff => true,
        _ => false,
    }
}

/// Selectores que eligen una variante del carácter anterior.
pub(crate) fn is_variation_selector(c: u32) -> bool {
    matches!(c, 0x180b..=0x180d | 0x180f | 0xfe00..=0xfe0f | 0xe0100..=0xe01ef)
}

/// Espacios de la categoría Zs.
pub(crate) fn is_space(c: u32) -> bool {
    matches!(c, 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000)
}

/// Verdadero si el carácter puede ser un emoji. Incluye las cifras, que lo son en `1️⃣`.
pub(crate) fn is_emoji(c: u32) -> bool {
    contains(&tables::EMOJI, c)
}

/// Verdadero si es un emoji en color mientras no lleve detrás U+FE0E.
pub(crate) fn is_emoji_presentation(c: u32) -> bool {
    c >= 0x231a && contains(&tables::EMOJI_PRESENTATION, c)
}

/// Verdadero si puede ir unido a otros con U+200D en una secuencia.
pub(crate) fn is_pictographic(c: u32) -> bool {
    c >= 0xa9 && contains(&tables::PICTOGRAPHIC, c)
}

/// Verdadero si se le puede poner detrás un tono de piel.
pub(crate) fn is_emoji_modifier_base(c: u32) -> bool {
    c >= 0x261d && contains(&tables::EMOJI_MODIFIER_BASES, c)
}

/// Los cinco tonos de piel.
pub(crate) fn is_emoji_modifier(c: u32) -> bool {
    matches!(c, 0x1f3fb..=0x1f3ff)
}

/// Letras que por parejas forman una bandera.
pub(crate) fn is_regional_indicator(c: u32) -> bool {
    matches!(c, 0x1f1e6..=0x1f1ff)
}

fn contains(ranges: &[(u32, u32)], c: u32) -> bool {
    find(ranges, c, |r| *r).is_some()
}

/// El tramo que contiene a `c` en una lista ordenada.
fn find<T>(ranges: &[T], c: u32, bounds: impl Fn(&T) -> (u32, u32)) -> Option<&T> {
    let next = ranges.partition_point(|r| bounds(r).0 <= c);
    ranges.get(next.checked_sub(1)?).filter(|r| c <= bounds(r).1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escrituras() {
        let codes = ['a', 'ñ', 'ª', '×', '1', 'я', 'א', 'ع', '漢', 'の', '한', '\u{301}', '\u{378}']
            .map(|c| script(c.into()).code());
        let expected = [
            b"Latn", b"Latn", b"Latn", b"Zyyy", b"Zyyy", b"Cyrl", b"Hebr", b"Arab", b"Hani", b"Hira", b"Hang", b"Zinh",
            b"Zzzz",
        ];
        assert_eq!(codes, expected.map(|c| *c));
        let shared: Vec<_> = script_extensions(0x30fc).unwrap().collect();
        assert_eq!(
            shared,
            [Script::new(b"Hira"), Script::new(b"Kana")],
            "el alargador vocálico japonés es de los dos silabarios"
        );
        assert!(script_extensions('a'.into()).is_none());
        // Hasta el último carácter tiene respuesta.
        assert_eq!(script(0x10_ffff), Script::UNKNOWN);
    }

    #[test]
    fn componer_deshace_descomponer() {
        let mut checked = 0;
        for c in (0..0x11_0000).filter_map(char::from_u32).map(u32::from) {
            if let Some((a, Some(b))) = decompose(c)
                && let Some(back) = compose(a, b)
            {
                assert_eq!(back, c, "U+{c:04X}");
                checked += 1;
            }
        }
        assert_eq!(checked, tables::COMPOSITIONS.len() as u32 + hangul::S_COUNT);
        assert_eq!(decompose('각'.into()), Some(('가'.into(), Some(0x11a8))));
        assert_eq!(decompose(0x212b), Some((0xc5, None)), "el signo de ángstrom es otra manera de escribir Å");
        assert_eq!(compose(0x0915, 0x093c), None, "excluida de la composición");
    }

    #[test]
    fn uniones_y_emoji() {
        assert_eq!(joining('ب'.into()), Joining::Dual);
        assert_eq!(joining('ا'.into()), Joining::Right);
        assert_eq!(joining(0x64e), Joining::Transparent);
        assert_eq!((joining(0x200d), joining(0x200c)), (Joining::Causing, Joining::None));
        assert_eq!((joining(0x710), joining(0x715)), (Joining::Alaph, Joining::DalathRish));
        assert!(
            is_emoji_presentation(0x1f600)
                && !is_emoji_presentation(0x2764)
                && is_emoji(0x2764)
                && is_emoji('1'.into())
        );
        assert!(is_pictographic(0x2764) && !is_pictographic('1'.into()));
        assert_eq!((mirror('('.into()), mirror('a'.into())), (Some(')'.into()), None));
        assert_eq!((mark(0x301), mark(0x903), mark('a'.into())), (Some(Mark::Nonspacing), Some(Mark::Spacing), None));
        assert_eq!((combining_class(0x301), combining_class(0x5b0), combining_class('a'.into())), (230, 10, 0));
    }
}
