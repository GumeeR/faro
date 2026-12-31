//! Vocales escritas a trozos.
//!
//! En las escrituras de la India algunas vocales se parecen a otra con un signo añadido: `आ` es como `अ` más `ा`.
//! Escribirla así es un error que no se ve y que rompe las búsquedas, de modo que las normas mandan enseñarlo separando
//! el signo con un círculo de puntos. La lista de parejas es la de la especificación del compositor universal de
//! Microsoft.

use crate::Script;
use crate::shape::buffer::Buffer;

const CIRCLE: u32 = 0x25cc;

/// Mete un círculo entre cada vocal y el signo con el que parecería otra.
pub(super) fn separate(script: Script, buffer: &mut Buffer) {
    let Some(pairs) = pairs(script) else { return };
    buffer.begin_output();
    while buffer.idx < buffer.len() {
        let mut rest = buffer.info[buffer.idx..].iter().map(|info| info.code);
        let (first, second, third) = (rest.next(), rest.next(), rest.next());
        // `र्इ` se parece a `ई`: aquí el círculo va detrás de la segunda letra.
        let is_ra = script == Script::new(b"Deva") && (first, second, third) == (Some(0x930), Some(0x94d), Some(0x907));
        let is_pair = pairs
            .iter()
            .any(|(vowel, signs)| Some(*vowel) == first && second.is_some_and(|sign| signs.contains(&sign)));
        buffer.next_glyphs(if is_ra { 2 } else { 1 });
        if is_ra || is_pair {
            // El círculo toma los datos de la marca que va a llevar, salvo que empieza grafema.
            buffer.output_glyph(CIRCLE);
            if let Some(info) = buffer.last_written() {
                info.unicode.set_continuation(false);
            }
            buffer.next_glyph();
        }
    }
    buffer.end_output();
}

/// Las vocales de una escritura y los signos que no pueden llevar detrás.
#[rustfmt::skip]
fn pairs(script: Script) -> Option<&'static [(u32, &'static [u32])]> {
    Some(match &script.code() {
        b"Deva" => &[
            (0x905, &[0x93a, 0x93b, 0x93e, 0x945, 0x946, 0x949, 0x94a, 0x94b, 0x94c, 0x94f, 0x956, 0x957]),
            (0x906, &[0x93a, 0x945, 0x946, 0x947, 0x948]),
            (0x909, &[0x941]),
            (0x90f, &[0x945, 0x946, 0x947]),
        ],
        b"Beng" => &[(0x985, &[0x9be]), (0x98b, &[0x9c3]), (0x98c, &[0x9e2])],
        b"Guru" => &[(0xa05, &[0xa3e, 0xa48, 0xa4c]), (0xa72, &[0xa3f, 0xa40, 0xa47]), (0xa73, &[0xa41, 0xa42, 0xa4b])],
        b"Gujr" => &[(0xa85, &[0xabe, 0xac5, 0xac7, 0xac8, 0xac9, 0xacb, 0xacc]), (0xac5, &[0xabe])],
        b"Orya" => &[(0xb05, &[0xb3e]), (0xb0f, &[0xb57]), (0xb13, &[0xb57])],
        b"Taml" => &[(0xb85, &[0xbc2])],
        b"Telu" => &[(0xc12, &[0xc4c, 0xc55]), (0xc3f, &[0xc55]), (0xc46, &[0xc55]), (0xc4a, &[0xc55])],
        b"Knda" => &[(0xc89, &[0xcbe]), (0xc8b, &[0xcbe]), (0xc92, &[0xccc])],
        b"Mlym" => &[(0xd07, &[0xd57]), (0xd09, &[0xd57]), (0xd0e, &[0xd46]), (0xd12, &[0xd3e, 0xd57])],
        b"Sinh" => &[
            (0xd85, &[0xdcf, 0xdd0, 0xdd1]), (0xd8b, &[0xddf]), (0xd8d, &[0xdd8]), (0xd8f, &[0xddf]),
            (0xd91, &[0xdca, 0xdd9, 0xdda, 0xddc, 0xddd, 0xdde]), (0xd94, &[0xddf]),
        ],
        b"Brah" => &[(0x11005, &[0x11038]), (0x1100b, &[0x1103e]), (0x1100f, &[0x11042])],
        b"Khoj" => &[
            (0x11200, &[0x1122c, 0x11231, 0x11233]), (0x11206, &[0x1122c]), (0x1122c, &[0x11230, 0x11231]), (0x11240, &[0x1122e]),
        ],
        b"Sind" => &[(0x112b0, &[0x112e0, 0x112e5, 0x112e6, 0x112e7, 0x112e8])],
        b"Tirh" => &[(0x11481, &[0x114b0]), (0x1148b, &[0x114ba]), (0x1148d, &[0x114ba]), (0x114aa, &[0x114b5, 0x114b6])],
        b"Modi" => &[(0x11600, &[0x11639, 0x1163a]), (0x11601, &[0x11639, 0x1163a])],
        b"Takr" => &[(0x11680, &[0x116ad, 0x116b4, 0x116b5]), (0x11686, &[0x116b2])],
        _ => return None,
    })
}
