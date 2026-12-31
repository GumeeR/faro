//! Tablas fijas de la norma: longitudes, contadores y contextos.

/// Valor base y bits extra de las longitudes de inserción (RFC 7932, sección 5).
pub(super) const INSERT: [(u32, u8); 24] = [
    (0, 0),
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 1),
    (8, 1),
    (10, 2),
    (14, 2),
    (18, 3),
    (26, 3),
    (34, 4),
    (50, 4),
    (66, 5),
    (98, 5),
    (130, 6),
    (194, 7),
    (322, 8),
    (578, 9),
    (1090, 10),
    (2114, 12),
    (6210, 14),
    (22594, 24),
];

/// Lo mismo para las longitudes de copia.
pub(super) const COPY: [(u32, u8); 24] = [
    (2, 0),
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 1),
    (12, 1),
    (14, 2),
    (18, 2),
    (22, 3),
    (30, 3),
    (38, 4),
    (54, 4),
    (70, 5),
    (102, 5),
    (134, 6),
    (198, 7),
    (326, 8),
    (582, 9),
    (1094, 10),
    (2118, 24),
];

/// Con qué código de inserción y de copia empieza cada grupo de 64 símbolos de orden.
pub(super) const COMMAND_CELLS: [(u8, u8); 11] =
    [(0, 0), (0, 8), (0, 0), (0, 8), (8, 0), (8, 8), (0, 16), (16, 0), (8, 16), (16, 8), (16, 16)];

/// Duración de los bloques (sección 6).
pub(super) const BLOCK_COUNT: [(u32, u8); 26] = [
    (1, 2),
    (5, 2),
    (9, 2),
    (13, 2),
    (17, 3),
    (25, 3),
    (33, 3),
    (41, 3),
    (49, 4),
    (65, 4),
    (81, 4),
    (97, 4),
    (113, 5),
    (145, 5),
    (177, 5),
    (209, 5),
    (241, 6),
    (305, 6),
    (369, 7),
    (497, 8),
    (753, 9),
    (1265, 10),
    (2289, 11),
    (4337, 12),
    (8433, 13),
    (16625, 24),
];

/// Distancia de los códigos cortos: cuál de las cuatro últimas y cuánto se le suma (sección 4).
pub(super) const SHORT_DISTANCES: [(u8, i8); 16] = [
    (0, 0),
    (1, 0),
    (2, 0),
    (3, 0),
    (0, -1),
    (0, 1),
    (0, -2),
    (0, 2),
    (0, -3),
    (0, 3),
    (1, -1),
    (1, 1),
    (1, -2),
    (1, 2),
    (1, -3),
    (1, 3),
];

/// En qué orden van las longitudes del código que describe a otro código.
pub(super) const CODE_LENGTH_ORDER: [usize; 18] = [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// Bits gastados y valor del código fijo con el que se escriben esas longitudes, según los cuatro bits siguientes.
pub(super) const CODE_LENGTH_CODE: [(u8, u8); 16] = [
    (2, 0),
    (2, 4),
    (2, 3),
    (3, 2),
    (2, 0),
    (2, 4),
    (2, 3),
    (4, 1),
    (2, 0),
    (2, 4),
    (2, 3),
    (3, 2),
    (2, 0),
    (2, 4),
    (2, 3),
    (4, 5),
];

/// Contexto de un literal: `LUT[modo][0][último byte] | LUT[modo][1][penúltimo]` (sección 7.1). Contrastado con el descompresor de
/// referencia, pareja a pareja, con `herramientas/brotli_diccionario.mjs contextos`.
pub(super) static CONTEXT_LUT: [[[u8; 256]; 2]; 4] = {
    let mut t = [[[0u8; 256]; 2]; 4];
    let mut i = 0;
    while i < 256 {
        let b = i as u8;
        t[0][0][i] = b & 63;
        t[1][0][i] = b >> 2;
        (t[2][0][i], t[2][1][i]) = utf8_context(b);
        let magnitude = signed_magnitude(b);
        (t[3][0][i], t[3][1][i]) = (magnitude << 3, magnitude);
        i += 1;
    }
    t
};

/// En el modo UTF-8, el último byte da el contexto fino y el penúltimo solo su clase.
const fn utf8_context(b: u8) -> (u8, u8) {
    let last = match b {
        b'\t' | b'\n' | b'\r' => 4,
        b' ' => 8,
        b'"' | b'\'' => 16,
        b'%' => 20,
        b'(' | b'<' | b'[' | b'{' => 24,
        b')' | b'>' | b']' | b'}' => 28,
        b',' | b':' | b';' => 32,
        b'.' => 36,
        b'=' => 40,
        b'0'..=b'9' => 44,
        b'A' | b'E' | b'I' | b'O' | b'U' => 48,
        b'A'..=b'Z' => 52,
        b'a' | b'e' | b'i' | b'o' | b'u' => 56,
        b'a'..=b'z' => 60,
        b'!'..=b'~' => 12,
        128..=191 => b & 1,
        192..=255 => 2 + (b & 1),
        _ => 0,
    };
    let before = match b {
        b'a'..=b'z' => 3,
        b'0'..=b'9' | b'A'..=b'Z' | 224..=255 => 2,
        b'!'..=b'~' => 1,
        _ => 0,
    };
    (last, before)
}

/// En el modo con signo, cuánto se aleja de cero el byte visto como `i8`, en ocho escalones.
const fn signed_magnitude(b: u8) -> u8 {
    match b {
        0 => 0,
        1..=15 => 1,
        16..=63 => 2,
        64..=127 => 3,
        128..=191 => 4,
        192..=239 => 5,
        240..=254 => 6,
        255 => 7,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contextos_como_en_el_descompresor_de_referencia() {
        // CRC de las cuatro tablas tal como las enseña `brotli_diccionario.mjs contextos`, en orden de modo y de penúltimo o último byte.
        let sums: Vec<u32> = CONTEXT_LUT.iter().flatten().map(|t| crate::crc32(t)).collect();
        assert_eq!(
            sums,
            [0x5236_7e4c, 0x0d96_8558, 0x2566_a3e1, 0x0d96_8558, 0x8e91_efb7, 0xd01a_32f4, 0x0f9f_a928, 0x0dd7_a0d6,]
        );
    }
}
