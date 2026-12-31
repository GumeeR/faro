//! El diccionario estático de Brotli y las transformaciones de sus palabras (RFC 7932, apéndices A y B).

/// Las palabras, por longitud y sin separación. Lo extrae `herramientas/brotli_diccionario.mjs`.
static WORDS: &[u8; 122_784] = include_bytes!("dictionary.bin");

const MIN_LEN: usize = 4;
const MAX_LEN: usize = 24;

/// Logaritmo del número de palabras de cada longitud, desde 4.
const INDEX_BITS: [u8; MAX_LEN - MIN_LEN + 1] =
    [10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5];

/// Dónde empiezan las de cada longitud.
const OFFSETS: [u32; MAX_LEN - MIN_LEN + 1] = {
    let mut offsets = [0; MAX_LEN - MIN_LEN + 1];
    let mut i = 1;
    while i < offsets.len() {
        offsets[i] = offsets[i - 1] + (((i - 1 + MIN_LEN) as u32) << INDEX_BITS[i - 1]);
        i += 1;
    }
    offsets
};

/// Lo que se le hace a la palabra antes de ponerle prefijo y sufijo.
#[derive(Clone, Copy)]
enum Change {
    Identity,
    /// Quita los primeros bytes.
    OmitFirst(u8),
    /// Quita los últimos bytes.
    OmitLast(u8),
    /// Pone en mayúscula la primera letra.
    UppercaseFirst,
    UppercaseAll,
}
use Change::{Identity, OmitFirst, OmitLast, UppercaseAll, UppercaseFirst};

/// Prefijo, cambio y sufijo, en el orden que fija la norma.
#[rustfmt::skip]
static TRANSFORMS: [(&[u8], Change, &[u8]); 121] = [
    (b"", Identity, b""),
    (b"", Identity, b" "),
    (b" ", Identity, b" "),
    (b"", OmitFirst(1), b""),
    (b"", UppercaseFirst, b" "),
    (b"", Identity, b" the "),
    (b" ", Identity, b""),
    (b"s ", Identity, b" "),
    (b"", Identity, b" of "),
    (b"", UppercaseFirst, b""),
    (b"", Identity, b" and "),
    (b"", OmitFirst(2), b""),
    (b"", OmitLast(1), b""),
    (b", ", Identity, b" "),
    (b"", Identity, b", "),
    (b" ", UppercaseFirst, b" "),
    (b"", Identity, b" in "),
    (b"", Identity, b" to "),
    (b"e ", Identity, b" "),
    (b"", Identity, b"\""),
    (b"", Identity, b"."),
    (b"", Identity, b"\">"),
    (b"", Identity, b"\n"),
    (b"", OmitLast(3), b""),
    (b"", Identity, b"]"),
    (b"", Identity, b" for "),
    (b"", OmitFirst(3), b""),
    (b"", OmitLast(2), b""),
    (b"", Identity, b" a "),
    (b"", Identity, b" that "),
    (b" ", UppercaseFirst, b""),
    (b"", Identity, b". "),
    (b".", Identity, b""),
    (b" ", Identity, b", "),
    (b"", OmitFirst(4), b""),
    (b"", Identity, b" with "),
    (b"", Identity, b"'"),
    (b"", Identity, b" from "),
    (b"", Identity, b" by "),
    (b"", OmitFirst(5), b""),
    (b"", OmitFirst(6), b""),
    (b" the ", Identity, b""),
    (b"", OmitLast(4), b""),
    (b"", Identity, b". The "),
    (b"", UppercaseAll, b""),
    (b"", Identity, b" on "),
    (b"", Identity, b" as "),
    (b"", Identity, b" is "),
    (b"", OmitLast(7), b""),
    (b"", OmitLast(1), b"ing "),
    (b"", Identity, b"\n\t"),
    (b"", Identity, b":"),
    (b" ", Identity, b". "),
    (b"", Identity, b"ed "),
    (b"", OmitFirst(9), b""),
    (b"", OmitFirst(7), b""),
    (b"", OmitLast(6), b""),
    (b"", Identity, b"("),
    (b"", UppercaseFirst, b", "),
    (b"", OmitLast(8), b""),
    (b"", Identity, b" at "),
    (b"", Identity, b"ly "),
    (b" the ", Identity, b" of "),
    (b"", OmitLast(5), b""),
    (b"", OmitLast(9), b""),
    (b" ", UppercaseFirst, b", "),
    (b"", UppercaseFirst, b"\""),
    (b".", Identity, b"("),
    (b"", UppercaseAll, b" "),
    (b"", UppercaseFirst, b"\">"),
    (b"", Identity, b"=\""),
    (b" ", Identity, b"."),
    (b".com/", Identity, b""),
    (b" the ", Identity, b" of the "),
    (b"", UppercaseFirst, b"'"),
    (b"", Identity, b". This "),
    (b"", Identity, b","),
    (b".", Identity, b" "),
    (b"", UppercaseFirst, b"("),
    (b"", UppercaseFirst, b"."),
    (b"", Identity, b" not "),
    (b" ", Identity, b"=\""),
    (b"", Identity, b"er "),
    (b" ", UppercaseAll, b" "),
    (b"", Identity, b"al "),
    (b" ", UppercaseAll, b""),
    (b"", Identity, b"='"),
    (b"", UppercaseAll, b"\""),
    (b"", UppercaseFirst, b". "),
    (b" ", Identity, b"("),
    (b"", Identity, b"ful "),
    (b" ", UppercaseFirst, b". "),
    (b"", Identity, b"ive "),
    (b"", Identity, b"less "),
    (b"", UppercaseAll, b"'"),
    (b"", Identity, b"est "),
    (b" ", UppercaseFirst, b"."),
    (b"", UppercaseAll, b"\">"),
    (b" ", Identity, b"='"),
    (b"", UppercaseFirst, b","),
    (b"", Identity, b"ize "),
    (b"", UppercaseAll, b"."),
    (b"\xc2\xa0", Identity, b""),
    (b" ", Identity, b","),
    (b"", UppercaseFirst, b"=\""),
    (b"", UppercaseAll, b"=\""),
    (b"", Identity, b"ous "),
    (b"", UppercaseAll, b", "),
    (b"", UppercaseFirst, b"='"),
    (b" ", UppercaseFirst, b","),
    (b" ", UppercaseAll, b"=\""),
    (b" ", UppercaseAll, b", "),
    (b"", UppercaseAll, b","),
    (b"", UppercaseAll, b"("),
    (b"", UppercaseAll, b". "),
    (b" ", UppercaseAll, b"."),
    (b"", UppercaseAll, b"='"),
    (b" ", UppercaseAll, b". "),
    (b" ", UppercaseFirst, b"=\""),
    (b" ", UppercaseAll, b"='"),
    (b" ", UppercaseFirst, b"='"),
];

/// Escribe en `out` la palabra número `id` de las de longitud `len`, ya transformada. `None` si no existe.
pub(crate) fn word(len: usize, id: usize, out: &mut Vec<u8>) -> Option<()> {
    let row = len.checked_sub(MIN_LEN)?;
    let bits = *INDEX_BITS.get(row)?;
    let (prefix, change, suffix) = TRANSFORMS.get(id >> bits)?;
    let start = OFFSETS[row] as usize + (id & ((1 << bits) - 1)) * len;
    let word = &WORDS[start..start + len];
    out.clear();
    out.extend_from_slice(prefix);
    let from = out.len();
    out.extend_from_slice(match *change {
        OmitFirst(n) => &word[len.min(n.into())..],
        OmitLast(n) => &word[..len.saturating_sub(n.into())],
        _ => word,
    });
    match change {
        UppercaseFirst => {
            uppercase(&mut out[from..]);
        }
        UppercaseAll => {
            let mut at = from;
            while at < out.len() {
                at += uppercase(&mut out[at..]);
            }
        }
        _ => {}
    }
    out.extend_from_slice(suffix);
    Some(())
}

/// Pone en mayúscula el carácter con el que empieza y dice cuánto ocupa. La norma lo aproxima a ojo para lo que no es ASCII: en los de dos
/// bytes cambia un bit, que acierta con el latín, el griego y el cirílico, y en los de tres hace algo que solo importa reproducir igual.
fn uppercase(p: &mut [u8]) -> usize {
    match p {
        [c, ..] if *c < 0xc0 => {
            c.make_ascii_uppercase();
            1
        }
        [c, rest @ ..] if *c < 0xe0 => {
            if let [second, ..] = rest {
                *second ^= 32;
            }
            2
        }
        [_, rest @ ..] => {
            if let [_, third, ..] = rest {
                *third ^= 5;
            }
            3
        }
        [] => 1,
    }
}
