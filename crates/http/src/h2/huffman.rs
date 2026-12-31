//! El código de Huffman de HPACK (RFC 7541, apéndice B).
//!
//! Es un código canónico: los de la misma longitud son números seguidos en el orden de los símbolos, y cada longitud empieza donde acaba la
//! anterior. Basta guardar cuántos bits ocupa cada símbolo; los códigos se deducen. `herramientas/http_huffman.mjs` comprueba con Node que
//! salen los mismos.

use std::sync::LazyLock;

/// Bits de cada byte y, al final, del símbolo de fin, que solo sirve de relleno.
#[rustfmt::skip]
const LENGTHS: [u8; 257] = [
    13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 28,
     6, 10, 10, 12, 13,  6,  8, 11, 10, 10,  8, 11,  8,  6,  6,  6,  5,  5,  5,  6,  6,  6,  6,  6,  6,  6,  7,  8, 15,  6, 12, 10,
    13,  6,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  7,  8,  7,  8, 13, 19, 13, 14,  6,
    15,  5,  6,  5,  6,  5,  6,  6,  6,  5,  7,  7,  6,  6,  6,  5,  6,  7,  6,  5,  5,  6,  7,  7,  7,  7,  7, 15, 11, 14, 13, 28,
    20, 22, 20, 20, 22, 22, 22, 23, 22, 23, 23, 23, 23, 23, 24, 23, 24, 24, 22, 23, 24, 23, 23, 23, 23, 21, 22, 23, 22, 23, 23, 24,
    22, 21, 20, 22, 22, 23, 23, 21, 23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21, 23, 22, 23, 23, 20, 22, 22, 22, 23, 22, 22, 23,
    26, 26, 20, 19, 22, 23, 22, 25, 26, 26, 26, 27, 27, 26, 24, 25, 19, 21, 26, 27, 27, 26, 27, 24, 21, 21, 26, 26, 28, 27, 27, 27,
    20, 24, 20, 21, 22, 21, 21, 23, 22, 22, 25, 25, 24, 24, 26, 23, 26, 27, 26, 26, 27, 27, 27, 27, 27, 28, 27, 27, 27, 27, 27, 26,
    30,
];

const MIN_BITS: usize = 5;
const MAX_BITS: usize = 30;
const END: u16 = 256;

struct Code {
    /// Código de cada símbolo, arrimado a la derecha.
    codes: [u32; 257],
    /// Símbolos ordenados por código.
    sorted: Vec<u16>,
    /// Por longitud: el primer código que ya no es de esa longitud ni más corto, arrimado a la izquierda en 32 bits, y lo que hay que sumar
    /// a un código para tener su posición en `sorted`.
    steps: [(u64, i64); MAX_BITS + 1],
}

static CODE: LazyLock<Code> = LazyLock::new(|| {
    let (mut codes, mut sorted, mut steps) = ([0; 257], Vec::with_capacity(257), [(0, 0); MAX_BITS + 1]);
    let mut next = 0u64;
    for (bits, step) in steps.iter_mut().enumerate().skip(1) {
        next <<= 1;
        let offset = sorted.len() as i64 - next as i64;
        for symbol in (0..257).filter(|&s| usize::from(LENGTHS[s]) == bits) {
            codes[symbol] = next as u32;
            sorted.push(symbol as u16);
            next += 1;
        }
        *step = (next << (32 - bits), offset);
    }
    Code { codes, sorted, steps }
});

/// Bytes que ocuparía un texto.
pub(super) fn encoded_len(text: &[u8]) -> usize {
    text.iter().map(|&b| usize::from(LENGTHS[usize::from(b)])).sum::<usize>().div_ceil(8)
}

pub(super) fn encode(text: &[u8], out: &mut Vec<u8>) {
    let (mut bits, mut count) = (0u64, 0u32);
    for &byte in text {
        let length = u32::from(LENGTHS[usize::from(byte)]);
        bits = bits << length | u64::from(CODE.codes[usize::from(byte)]);
        count += length;
        while count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    if count > 0 {
        // El último byte se completa con el principio del símbolo de fin, que son unos.
        out.push((bits << (8 - count)) as u8 | 0xff >> count);
    }
}

/// `None` si no es un texto bien codificado.
pub(super) fn decode(data: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let code = &*CODE;
    let (mut bits, mut count, mut input) = (0u64, 0u32, data.iter());
    loop {
        while count <= 56
            && let Some(&byte) = input.next()
        {
            bits |= u64::from(byte) << (56 - count);
            count += 8;
        }
        let window = bits >> 32;
        let found = (MIN_BITS..=MAX_BITS).find(|&length| window < code.steps[length].0);
        let Some(length) = found.filter(|&length| length as u32 <= count) else {
            // Lo que queda tiene que ser relleno: menos de un byte y todo unos.
            return (count < 8 && bits == !(u64::MAX >> count)).then_some(());
        };
        let index = (window >> (32 - length)) as i64 + code.steps[length].1;
        let symbol = code.sorted[index as usize];
        if symbol == END {
            return None;
        }
        out.push(symbol as u8);
        bits <<= length;
        count -= length as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(data: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        decode(data, &mut out).map(|()| out)
    }

    #[test]
    fn el_codigo_esta_completo() {
        // Desigualdad de Kraft con igualdad: ningún patrón de bits se queda sin símbolo. Una errata en la tabla casi siempre la rompe.
        let total: u64 = LENGTHS.iter().map(|&l| 1u64 << (30 - l)).sum();
        assert_eq!(total, 1 << 30);
        assert_eq!(
            (CODE.codes[usize::from(b'0')], CODE.codes[usize::from(b'~')], CODE.codes[256]),
            (0, 0x1ffd, 0x3fff_ffff)
        );
    }

    #[test]
    fn ida_y_vuelta() {
        let all: Vec<u8> = (0..=255).collect();
        let mut out = Vec::new();
        encode(&all, &mut out);
        assert_eq!((out.len(), decoded(&out)), (encoded_len(&all), Some(all)));
        faro_base::rng::check("huffman", 5000, |rng| {
            let n = rng.below(40);
            let text = rng.bytes(n);
            let mut out = Vec::new();
            encode(&text, &mut out);
            assert_eq!(decoded(&out), Some(text));
        });
    }

    #[test]
    fn relleno_incorrecto() {
        // «www.example.com», de la RFC 7541 C.4.1.
        let good = [0xf1, 0xe3, 0xc2, 0xe5, 0xf2, 0x3a, 0x6b, 0xa0, 0xab, 0x90, 0xf4, 0xff];
        assert_eq!(decoded(&good).as_deref(), Some(&b"www.example.com"[..]));
        assert_eq!(decoded(&[&good[..], &[0xff]].concat()), None, "un byte entero de relleno");
        assert_eq!(decoded(&[&good[..11], &[0xfe]].concat()), None, "relleno que no son unos");
        assert_eq!(decoded(&[0xff; 4]), None, "símbolo de fin");
        assert_eq!(decoded(&[0x07]).as_deref(), Some(&b"0"[..]));
        assert_eq!(decoded(&[0x00]), None, "un cero suelto no es relleno");
        assert_eq!(decoded(&[]).as_deref(), Some(&b""[..]));
    }
}
