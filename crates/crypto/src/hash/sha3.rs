//! SHA-3 y SHAKE (FIPS 202). Aquí solo los usa ML-KEM.
//!
//! No siguen el molde de SHA-2, sino el de una esponja: se absorben los datos en un estado de 1600 bits, mezclándolo cada `rate` bytes, y
//! después se exprime tanta salida como haga falta.

/// `ROTATIONS[x + 5y]`: cuánto gira cada carril en el paso ρ.
const ROTATIONS: [u32; 25] =
    [0, 1, 62, 28, 27, 36, 44, 6, 55, 20, 3, 10, 43, 25, 39, 41, 45, 15, 21, 8, 18, 2, 61, 56, 14];

/// Las constantes del paso ι, que rompen la simetría entre vueltas.
const ROUND_CONSTANTS: [u64; 24] = round_constants();

/// Salen de un registro de desplazamiento de 8 bits: en la vuelta `i`, su bit `j` va a la posición `2^j - 1`.
const fn round_constants() -> [u64; 24] {
    let (mut out, mut register, mut round) = ([0; 24], 1_u8, 0);
    while round < 24 {
        let mut j = 0;
        while j < 7 {
            out[round] |= ((register & 1) as u64) << ((1_u32 << j) - 1);
            register = (register << 1) ^ if register & 0x80 != 0 { 0x71 } else { 0 };
            j += 1;
        }
        round += 1;
    }
    out
}

fn permute(a: &mut [u64; 25]) {
    for constant in ROUND_CONSTANTS {
        // θ: cada columna se mezcla con la paridad de sus dos vecinas.
        let parity: [u64; 5] = std::array::from_fn(|x| a[x] ^ a[x + 5] ^ a[x + 10] ^ a[x + 15] ^ a[x + 20]);
        for (i, lane) in a.iter_mut().enumerate() {
            *lane ^= parity[(i + 4) % 5] ^ parity[(i + 1) % 5].rotate_left(1);
        }
        // ρ y π: cada carril gira y cambia de sitio.
        let mut b = [0; 25];
        for x in 0..5 {
            for y in 0..5 {
                b[y + 5 * ((2 * x + 3 * y) % 5)] = a[x + 5 * y].rotate_left(ROTATIONS[x + 5 * y]);
            }
        }
        // χ: el único paso que no es lineal.
        for (row, b) in a.as_chunks_mut::<5>().0.iter_mut().zip(b.as_chunks::<5>().0) {
            for x in 0..5 {
                row[x] = b[x] ^ (!b[(x + 1) % 5] & b[(x + 2) % 5]);
            }
        }
        a[0] ^= constant;
    }
}

/// Una esponja. Primero se absorbe todo y después se exprime; no se puede volver atrás.
#[derive(Clone)]
pub(crate) struct Sponge {
    state: [u64; 25],
    rate: usize,
    position: usize,
    suffix: u8,
    squeezing: bool,
}

impl Sponge {
    fn new(rate: usize, suffix: u8) -> Sponge {
        Sponge { state: [0; 25], rate, position: 0, suffix, squeezing: false }
    }

    pub(crate) fn shake128() -> Sponge {
        Sponge::new(168, 0x1f)
    }

    pub(crate) fn shake256() -> Sponge {
        Sponge::new(136, 0x1f)
    }

    fn xor_byte(&mut self, at: usize, byte: u8) {
        self.state[at / 8] ^= u64::from(byte) << (8 * (at % 8));
    }

    pub(crate) fn absorb(mut self, data: &[u8]) -> Sponge {
        debug_assert!(!self.squeezing);
        for byte in data {
            self.xor_byte(self.position, *byte);
            self.position += 1;
            if self.position == self.rate {
                permute(&mut self.state);
                self.position = 0;
            }
        }
        self
    }

    pub(crate) fn squeeze(&mut self, out: &mut [u8]) {
        if !self.squeezing {
            self.xor_byte(self.position, self.suffix);
            self.xor_byte(self.rate - 1, 0x80);
            permute(&mut self.state);
            (self.position, self.squeezing) = (0, true);
        }
        for byte in out {
            if self.position == self.rate {
                permute(&mut self.state);
                self.position = 0;
            }
            *byte = (self.state[self.position / 8] >> (8 * (self.position % 8))) as u8;
            self.position += 1;
        }
    }
}

fn fixed<const N: usize>(parts: &[&[u8]]) -> [u8; N] {
    let mut sponge = parts.iter().fold(Sponge::new(200 - 2 * N, 0x06), |sponge, part| sponge.absorb(part));
    let mut out = [0; N];
    sponge.squeeze(&mut out);
    out
}

/// SHA3-256 de las partes, una detrás de otra.
pub(crate) fn sha3_256(parts: &[&[u8]]) -> [u8; 32] {
    fixed(parts)
}

/// SHA3-512 de las partes, una detrás de otra.
pub(crate) fn sha3_512(parts: &[&[u8]]) -> [u8; 64] {
    fixed(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::hex;

    #[test]
    fn vectores_de_fips_202() {
        assert_eq!(
            sha3_256(&[b"a", b"bc"])[..],
            hex("3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532")
        );
        assert_eq!(
            sha3_512(&[b"abc"])[..],
            hex("b751850b1a57168a5693cd924b6b096e08f621827444f70d884f5d0240d2712e\
                 10e116e9192af3c91a7ec57647e3934057340b4cf408d5a56592f8274eec53f0")
        );
        let mut out = [0; 32];
        Sponge::shake128().squeeze(&mut out);
        assert_eq!(out[..], hex("7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26"));
        Sponge::shake256().squeeze(&mut out);
        assert_eq!(out[..], hex("46b9dd2b0ba88d13233b3feb743eeb243fcd52ea62b81b82b50c27646ed5762f"));
    }
}
