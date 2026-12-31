//! AES (FIPS 197) sin tablas: el cifrado como un circuito lógico sobre muchos bloques a la vez.
//!
//! La forma habitual de AES busca cada byte en una tabla de 256 entradas, y qué línea de la caché se toca revela el byte: con medir tiempos
//! se ha recuperado la clave entera desde otro proceso. Aquí no hay índices secretos. Los bits se reordenan en ocho *planos* ([`Planes`]):
//! el plano `k` reúne el bit `k` de todos los bytes. Sobre los planos, `SubBytes` es un circuito de puertas XOR y AND que actúa en
//! todos los bytes a la vez, y `ShiftRows` y `MixColumns` son desplazamientos.
//!
//! Una palabra de 64 bits lleva cuatro bloques ([`Planes`] son ocho palabras), y se procesan [`LANES`] grupos a la vez. Los pasos están
//! escritos para un grupo; el bucle que los repite en todos, con los planos de cada grupo contiguos en memoria, es justo lo que el
//! compilador sabe convertir en instrucciones vectoriales.
//!
//! Dentro de cada palabra hay cuatro bloques de 16 bytes. El bit del byte de la fila `r` y la columna `c` del bloque `b`
//! está en la posición `16·r + 4·c + b`. La disposición y los pasos de transposición siguen los de `aes_ct64` de BearSSL (Thomas Pornin).
//!
//! GCM y CTR usan AES como generador de una secuencia, también para descifrar. El descifrado de verdad, que solo piden CBC y el envoltorio de
//! claves, está en `inverse.rs`.

mod inverse;

/// Grupos de cuatro bloques que se procesan a la par.
const LANES: usize = 8;

/// Bloques que se cifran en cada llamada a [`Aes::encrypt_words`].
pub(crate) const PARALLEL: usize = 4 * LANES;

/// El plano `k` guarda el bit `k` de cada byte de cuatro bloques.
type Planes = [u64; 8];

/// Los planos de todos los grupos: `wide[k][lane]`.
type WidePlanes = [[u64; LANES]; 8];

/// Aplica `step` a los planos de cada grupo y suma la clave de vuelta.
///
/// La clave se copia antes de empezar: si el compilador sospecha que escribir en `wide` puede cambiarla, no usa vectores.
#[inline(always)]
fn round(wide: &mut WidePlanes, key: &Planes, step: impl Fn(&mut Planes)) {
    let key = *key;
    for lane in 0..LANES {
        let mut planes: Planes = std::array::from_fn(|k| wide[k][lane]);
        step(&mut planes);
        for k in 0..8 {
            wide[k][lane] = planes[k] ^ key[k];
        }
    }
}

/// Intercambia los bits que `low` elige en `b` con los que están `shift` posiciones más arriba en `a`.
#[inline(always)]
fn swap_bits(planes: &mut Planes, a: usize, b: usize, low: u64, shift: u32) {
    let (x, y) = (planes[a], planes[b]);
    planes[a] = (x & low) | ((y & low) << shift);
    planes[b] = ((x >> shift) & low) | (y & !low);
}

/// Transpone cada grupo de 8×8 bits: pasa de «una palabra lleva bytes» a «una palabra lleva un bit de muchos bytes». Es su propia inversa.
#[inline(always)]
fn transpose(planes: &mut Planes) {
    for a in [0, 2, 4, 6] {
        swap_bits(planes, a, a + 1, 0x5555_5555_5555_5555, 1);
    }
    for a in [0, 1, 4, 5] {
        swap_bits(planes, a, a + 2, 0x3333_3333_3333_3333, 2);
    }
    for a in [0, 1, 2, 3] {
        swap_bits(planes, a, a + 4, 0x0f0f_0f0f_0f0f_0f0f, 4);
    }
}

/// Separa los cuatro bytes de una palabra dejando un hueco de un byte entre ellos.
#[inline(always)]
fn spread(word: u32) -> u64 {
    let x = u64::from(word);
    let x = (x | (x << 16)) & 0x0000_ffff_0000_ffff;
    (x | (x << 8)) & 0x00ff_00ff_00ff_00ff
}

/// Lo contrario de [`spread`].
#[inline(always)]
fn gather(x: u64) -> u32 {
    let x = x & 0x00ff_00ff_00ff_00ff;
    let x = (x | (x >> 8)) & 0x0000_ffff_0000_ffff;
    (x | (x >> 16)) as u32
}

/// Un bloque son cuatro palabras, una por columna, con la fila 0 en el byte bajo.
#[inline(always)]
fn to_planes(blocks: &[[u32; 4]; 4]) -> Planes {
    let mut planes = [0; 8];
    for (i, block) in blocks.iter().enumerate() {
        planes[i] = spread(block[0]) | (spread(block[2]) << 8);
        planes[i + 4] = spread(block[1]) | (spread(block[3]) << 8);
    }
    transpose(&mut planes);
    planes
}

#[inline(always)]
fn from_planes(mut planes: Planes) -> [[u32; 4]; 4] {
    transpose(&mut planes);
    std::array::from_fn(|i| {
        let (even, odd) = (planes[i], planes[i + 4]);
        [gather(even), gather(odd), gather(even >> 8), gather(odd >> 8)]
    })
}

/// La caja S como circuito: 32 AND y 83 XOR (Boyar y Peralta, «A depth-16 circuit for the AES S-box»).
///
/// La caja S es la inversa en GF(2⁸) seguida de una transformación afín. El circuito descompone GF(2⁸) en GF(2⁴) y este en GF(2²), donde
/// invertir cuesta muy poco. Los nombres son los del artículo; allí el bit 0 es el alto.
#[inline(always)]
fn sub_bytes(q: &mut Planes) {
    let [x7, x6, x5, x4, x3, x2, x1, x0] = *q;

    // Transformación lineal de entrada: cambia de base.
    let y14 = x3 ^ x5;
    let y13 = x0 ^ x6;
    let y9 = x0 ^ x3;
    let y8 = x0 ^ x5;
    let t0 = x1 ^ x2;
    let y1 = t0 ^ x7;
    let y4 = y1 ^ x3;
    let y12 = y13 ^ y14;
    let y2 = y1 ^ x0;
    let y5 = y1 ^ x6;
    let y3 = y5 ^ y8;
    let t1 = x4 ^ y12;
    let y15 = t1 ^ x5;
    let y20 = t1 ^ x1;
    let y6 = y15 ^ x7;
    let y10 = y15 ^ t0;
    let y11 = y20 ^ y9;
    let y7 = x7 ^ y11;
    let y17 = y10 ^ y11;
    let y19 = y10 ^ y8;
    let y16 = t0 ^ y11;
    let y21 = y13 ^ y16;
    let y18 = x0 ^ y16;

    // Parte no lineal: la inversa.
    let t2 = y12 & y15;
    let t3 = y3 & y6;
    let t4 = t3 ^ t2;
    let t5 = y4 & x7;
    let t6 = t5 ^ t2;
    let t7 = y13 & y16;
    let t8 = y5 & y1;
    let t9 = t8 ^ t7;
    let t10 = y2 & y7;
    let t11 = t10 ^ t7;
    let t12 = y9 & y11;
    let t13 = y14 & y17;
    let t14 = t13 ^ t12;
    let t15 = y8 & y10;
    let t16 = t15 ^ t12;
    let t17 = t4 ^ t14;
    let t18 = t6 ^ t16;
    let t19 = t9 ^ t14;
    let t20 = t11 ^ t16;
    let t21 = t17 ^ y20;
    let t22 = t18 ^ y19;
    let t23 = t19 ^ y21;
    let t24 = t20 ^ y18;
    let t25 = t21 ^ t22;
    let t26 = t21 & t23;
    let t27 = t24 ^ t26;
    let t28 = t25 & t27;
    let t29 = t28 ^ t22;
    let t30 = t23 ^ t24;
    let t31 = t22 ^ t26;
    let t32 = t31 & t30;
    let t33 = t32 ^ t24;
    let t34 = t23 ^ t33;
    let t35 = t27 ^ t33;
    let t36 = t24 & t35;
    let t37 = t36 ^ t34;
    let t38 = t27 ^ t36;
    let t39 = t29 & t38;
    let t40 = t25 ^ t39;
    let t41 = t40 ^ t37;
    let t42 = t29 ^ t33;
    let t43 = t29 ^ t40;
    let t44 = t33 ^ t37;
    let t45 = t42 ^ t41;
    let z0 = t44 & y15;
    let z1 = t37 & y6;
    let z2 = t33 & x7;
    let z3 = t43 & y16;
    let z4 = t40 & y1;
    let z5 = t29 & y7;
    let z6 = t42 & y11;
    let z7 = t45 & y17;
    let z8 = t41 & y10;
    let z9 = t44 & y12;
    let z10 = t37 & y3;
    let z11 = t33 & y4;
    let z12 = t43 & y13;
    let z13 = t40 & y5;
    let z14 = t29 & y2;
    let z15 = t42 & y9;
    let z16 = t45 & y14;
    let z17 = t41 & y8;

    // Transformación lineal de salida: vuelve a la base normal y aplica la parte afín.
    let t46 = z15 ^ z16;
    let t47 = z10 ^ z11;
    let t48 = z5 ^ z13;
    let t49 = z9 ^ z10;
    let t50 = z2 ^ z12;
    let t51 = z2 ^ z5;
    let t52 = z7 ^ z8;
    let t53 = z0 ^ z3;
    let t54 = z6 ^ z7;
    let t55 = z16 ^ z17;
    let t56 = z12 ^ t48;
    let t57 = t50 ^ t53;
    let t58 = z4 ^ t46;
    let t59 = z3 ^ t54;
    let t60 = t46 ^ t57;
    let t61 = z14 ^ t57;
    let t62 = t52 ^ t58;
    let t63 = t49 ^ t58;
    let t64 = z4 ^ t59;
    let t65 = t61 ^ t62;
    let t66 = z1 ^ t63;
    let s0 = t59 ^ t63;
    let s6 = t56 ^ !t62;
    let s7 = t48 ^ !t60;
    let t67 = t64 ^ t65;
    let s3 = t53 ^ t66;
    let s4 = t51 ^ t66;
    let s5 = t47 ^ t65;
    let s1 = t64 ^ !s3;
    let s2 = t55 ^ !t67;
    *q = [s7, s6, s5, s4, s3, s2, s1, s0];
}

/// La fila `r` gira `r` columnas a la izquierda: 4·r bits dentro de su grupo de 16.
#[inline(always)]
fn shift_rows(planes: &mut Planes) {
    for x in planes {
        let part = |mask: u64| *x & mask;
        *x = part(0x0000_0000_0000_ffff)
            | (part(0x0000_0000_fff0_0000) >> 4)
            | (part(0x0000_0000_000f_0000) << 12)
            | (part(0x0000_ff00_0000_0000) >> 8)
            | (part(0x0000_00ff_0000_0000) << 8)
            | (part(0xf000_0000_0000_0000) >> 12)
            | (part(0x0fff_0000_0000_0000) << 4);
    }
}

/// Cada byte pasa a ser `2·a₀ + 3·a₁ + a₂ + a₃`, con `aᵢ` el de `i` filas más abajo.
///
/// Se calcula como `2·(a₀ + a₁) + a₁ + (a₂ + a₃)`. Bajar una fila es girar 16 bits, y multiplicar por 2 en GF(2⁸) es pasar cada plano al
/// siguiente y sumar el que sale por arriba a los planos 0, 1, 3 y 4, que son los bits del polinomio `x⁸ + x⁴ + x³ + x + 1`.
#[inline(always)]
fn mix_columns(planes: &mut Planes) {
    let next = planes.map(|x| x.rotate_right(16));
    let sum: Planes = std::array::from_fn(|k| planes[k] ^ next[k]);
    let carry = sum[7];
    for k in 0..8 {
        let mut doubled = if k == 0 { carry } else { sum[k - 1] };
        if matches!(k, 1 | 3 | 4) {
            doubled ^= carry;
        }
        planes[k] = doubled ^ next[k] ^ sum[k].rotate_right(32);
    }
}

/// Una clave de AES expandida, ya en planos.
pub(crate) struct Aes {
    /// 11 claves de vuelta con 128 bits, 13 con 192 y 15 con 256.
    round_keys: Vec<Planes>,
}

impl Aes {
    /// `key` mide 16, 24 o 32 bytes.
    pub(crate) fn new(key: &[u8]) -> Aes {
        debug_assert!(matches!(key.len(), 16 | 24 | 32));
        let nk = key.len() / 4;
        let mut words: Vec<u32> = key.as_chunks().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
        let mut rcon = 1_u32;
        for i in nk..4 * (nk + 7) {
            let mut word = words[i - 1];
            if i % nk == 0 {
                word = sub_word(word.rotate_right(8)) ^ rcon;
                // Duplicar en GF(2⁸). `rcon` es público.
                rcon = (rcon << 1) ^ if rcon & 0x80 != 0 { 0x11b } else { 0 };
            } else if nk == 8 && i % nk == 4 {
                word = sub_word(word);
            }
            words.push(words[i - nk] ^ word);
        }
        Aes { round_keys: words.as_chunks().0.iter().map(|w| to_planes(&[*w; 4])).collect() }
    }

    /// Cifra [`PARALLEL`] bloques.
    pub(crate) fn encrypt_words(&self, blocks: &[[u32; 4]; PARALLEL]) -> [[u32; 4]; PARALLEL] {
        let mut state = [[0; LANES]; 8];
        for (lane, group) in blocks.as_chunks().0.iter().enumerate() {
            for (plane, word) in state.iter_mut().zip(to_planes(group)) {
                plane[lane] = word;
            }
        }
        let last = self.round_keys.len() - 1;
        round(&mut state, &self.round_keys[0], |_| ());
        for key in &self.round_keys[1..last] {
            round(&mut state, key, |x| {
                sub_bytes(x);
                shift_rows(x);
                mix_columns(x);
            });
        }
        round(&mut state, &self.round_keys[last], |x| {
            sub_bytes(x);
            shift_rows(x);
        });
        let mut out = [[0; 4]; PARALLEL];
        for (lane, group) in out.as_chunks_mut().0.iter_mut().enumerate() {
            *group = from_planes(std::array::from_fn(|k| state[k][lane]));
        }
        out
    }

    /// Cifra un bloque. Es bastante más rápido que una tanda, y lo único que se puede hacer cuando cada bloque depende del anterior.
    pub(crate) fn encrypt_block(&self, block: [u32; 4]) -> [u32; 4] {
        let mut x = to_planes(&[block; 4]);
        let last = self.round_keys.len() - 1;
        add(&mut x, &self.round_keys[0]);
        for (i, key) in self.round_keys.iter().enumerate().skip(1) {
            sub_bytes(&mut x);
            shift_rows(&mut x);
            if i < last {
                mix_columns(&mut x);
            }
            add(&mut x, key);
        }
        from_planes(x)[0]
    }
}

#[inline(always)]
fn add(planes: &mut Planes, key: &Planes) {
    planes.iter_mut().zip(key).for_each(|(x, k)| *x ^= k);
}

/// La caja S sobre los cuatro bytes de una palabra. La clave es secreta, así que aquí tampoco hay tabla.
fn sub_word(word: u32) -> u32 {
    let mut planes = to_planes(&[[word; 4]; 4]);
    sub_bytes(&mut planes);
    from_planes(planes)[0][0]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::hex;

    /// La definición de FIPS 197, con ramas y sin prisa: la inversa en GF(2⁸) y la transformación afín.
    fn s_box(x: u8) -> u8 {
        let multiply = |mut a: u8, mut b: u8| {
            let mut product = 0;
            while b != 0 {
                product ^= if b & 1 == 1 { a } else { 0 };
                a = (a << 1) ^ if a & 0x80 != 0 { 0x1b } else { 0 };
                b >>= 1;
            }
            product
        };
        let inverse = (0..=255).find(|y| multiply(x, *y) == 1).unwrap_or(0);
        (0..5).fold(0x63, |acc, n| acc ^ inverse.rotate_left(n))
    }

    #[test]
    fn el_circuito_da_la_caja_s_en_los_256_casos() {
        for x in 0..=255_u8 {
            let word = u32::from_le_bytes([x, x.wrapping_add(1), !x, 0]);
            let expected = u32::from_le_bytes([s_box(x), s_box(x.wrapping_add(1)), s_box(!x), s_box(0)]);
            assert_eq!(sub_word(word), expected, "S({x:#x})");
        }
    }

    #[test]
    fn vectores_de_fips_197() {
        let words = |bytes: &[u8]| -> [u32; 4] {
            std::array::from_fn(|i| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()))
        };
        for (key, expected) in [
            ("000102030405060708090a0b0c0d0e0f", "69c4e0d86a7b0430d8cdb78070b4c55a"),
            ("000102030405060708090a0b0c0d0e0f1011121314151617", "dda97ca4864cdfe06eaf70a0ec0d7191"),
            ("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f", "8ea2b7ca516745bfeafc49904b496089"),
        ] {
            let aes = Aes::new(&hex(key));
            // Cada carril lleva un bloque distinto para que ninguno pueda pisar a otro sin que se note.
            let mut blocks = [[0; 4]; PARALLEL];
            blocks[PARALLEL - 2] = words(&hex("00112233445566778899aabbccddeeff"));
            let out = aes.encrypt_words(&blocks);
            assert_eq!(out[PARALLEL - 2], words(&hex(expected)));
            assert_eq!(out[0], out[PARALLEL - 1]);
            assert_ne!(out[0], out[PARALLEL - 2]);
            assert_eq!(aes.encrypt_block(blocks[PARALLEL - 2]), out[PARALLEL - 2]);
            assert_eq!(aes.decrypt_words(&out), blocks);
        }
    }
}
