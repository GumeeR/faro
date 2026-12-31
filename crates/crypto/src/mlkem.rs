//! ML-KEM-768 (FIPS 203), el intercambio de claves que resiste a un ordenador cuántico.
//!
//! TLS lo usa junto a X25519 (`X25519MLKEM768`): quien quiera leer la conversación tendrá que romper los dos. Se basa en retículos: la
//! clave pública es `t = A·s + e`, con `s` y `e` pequeños, y sin conocer `s` el error `e` hace que despejar sea intratable.
//!
//! Los elementos son polinomios de 256 coeficientes módulo 3329, y se multiplican con una transformada parecida a la de Fourier (NTT). Lo
//! que toca secretos no divide ni ramifica: dividir tarda distinto según los números, y así se rompieron varias implementaciones.

use crate::hash::sha3::{Sponge, sha3_256, sha3_512};
use crate::{CryptoError, ct};

/// Bytes de la clave pública (de encapsulado).
pub const PUBLIC_KEY_LEN: usize = 1184;
/// Bytes de lo que devuelve quien encapsula.
pub const CIPHERTEXT_LEN: usize = 1088;
/// Bytes del secreto compartido.
pub const SHARED_LEN: usize = 32;

const N: usize = 256;
const K: usize = 3;
const Q: u32 = 3329;
/// Bytes de tres polinomios con coeficientes de 12 bits.
const VECTOR_LEN: usize = 384 * K;
/// Bits por coeficiente al comprimir `u` y `v`.
const DU: usize = 10;
const DV: usize = 4;

/// 256 coeficientes, siempre reducidos.
type Poly = [u16; N];
type Vector = [Poly; K];

/// `17^bitrev(i) mod q`: las raíces de la unidad en el orden en que las recorre la transformada.
const ZETAS: [u16; 128] = zetas(false);
/// `17^(2·bitrev(i) + 1)`: el módulo de cada pareja de coeficientes tras la transformada.
const GAMMAS: [u16; 128] = zetas(true);

const fn zetas(odd: bool) -> [u16; 128] {
    let (mut out, mut i) = ([0; 128], 0);
    while i < 128 {
        let reversed = (i as u32).reverse_bits() >> 25;
        let exponent = if odd { 2 * reversed + 1 } else { reversed };
        let (mut power, mut n) = (1, 0);
        while n < exponent {
            power = power * 17 % Q;
            n += 1;
        }
        out[i] = power as u16;
        i += 1;
    }
    out
}

/// Resta `q` si hace falta, sin ramas. Vale para `x < 2q`.
#[inline(always)]
fn reduce_once(x: u32) -> u16 {
    let reduced = x.wrapping_sub(Q);
    // Si no cabía, el resultado es «negativo» y sus bits altos son unos.
    reduced.wrapping_add(Q & (reduced >> 16)) as u16
}

/// Barrett: aproxima la división por `q` con un producto. Vale para `x < 2²⁴`, y un producto de dos coeficientes lo cumple.
#[inline(always)]
fn reduce(x: u32) -> u16 {
    let quotient = ((u64::from(x) * 5039) >> 24) as u32;
    reduce_once(x - quotient * Q)
}

#[inline(always)]
fn multiply(a: u16, b: u16) -> u16 {
    reduce(u32::from(a) * u32::from(b))
}

#[inline(always)]
fn sum(a: u16, b: u16) -> u16 {
    reduce_once(u32::from(a) + u32::from(b))
}

#[inline(always)]
fn difference(a: u16, b: u16) -> u16 {
    reduce_once(u32::from(a) + Q - u32::from(b))
}

fn add(a: &Poly, b: &Poly) -> Poly {
    std::array::from_fn(|i| sum(a[i], b[i]))
}

/// Algoritmo 9: evalúa el polinomio en las raíces de la unidad.
fn ntt(mut f: Poly) -> Poly {
    let mut zetas = ZETAS[1..].iter();
    for len in [128, 64, 32, 16, 8, 4, 2] {
        for (block, zeta) in f.chunks_exact_mut(2 * len).zip(&mut zetas) {
            let (low, high) = block.split_at_mut(len);
            for (a, b) in low.iter_mut().zip(high) {
                let t = multiply(*zeta, *b);
                (*a, *b) = (sum(*a, t), difference(*a, t));
            }
        }
    }
    f
}

/// Algoritmo 10: la inversa.
fn inverse_ntt(mut f: Poly) -> Poly {
    for (len, first) in [(2, 127), (4, 63), (8, 31), (16, 15), (32, 7), (64, 3), (128, 1)] {
        for (i, block) in f.chunks_exact_mut(2 * len).enumerate() {
            let zeta = ZETAS[first - i];
            let (low, high) = block.split_at_mut(len);
            for (a, b) in low.iter_mut().zip(high) {
                (*a, *b) = (sum(*a, *b), multiply(zeta, difference(*b, *a)));
            }
        }
    }
    // 3303 = 128⁻¹ módulo q.
    f.map(|x| multiply(x, 3303))
}

/// `acc += a·b` en el dominio transformado: cada pareja de coeficientes es un polinomio módulo `x² − γ`.
fn multiply_add(acc: &mut Poly, a: &Poly, b: &Poly) {
    let pairs = acc.as_chunks_mut::<2>().0.iter_mut().zip(a.as_chunks::<2>().0).zip(b.as_chunks::<2>().0);
    for (((acc, a), b), gamma) in pairs.zip(GAMMAS) {
        acc[0] = sum(acc[0], sum(multiply(a[0], b[0]), multiply(multiply(a[1], b[1]), gamma)));
        acc[1] = sum(acc[1], sum(multiply(a[0], b[1]), multiply(a[1], b[0])));
    }
}

fn dot(a: &Vector, b: &Vector) -> Poly {
    let mut out = [0; N];
    a.iter().zip(b).for_each(|(a, b)| multiply_add(&mut out, a, b));
    out
}

/// La entrada `(row, column)` de la matriz pública `A`, ya transformada: coeficientes uniformes sacados de la semilla (algoritmo 7).
///
/// Descartar los que se pasan de `q` depende solo de datos públicos.
fn matrix_entry(rho: &[u8; 32], row: usize, column: usize) -> Poly {
    let mut sponge = Sponge::shake128().absorb(rho).absorb(&[column as u8, row as u8]);
    let (mut out, mut filled) = ([0; N], 0);
    loop {
        let mut bytes = [0; 168];
        sponge.squeeze(&mut bytes);
        for [a, b, c] in bytes.as_chunks().0 {
            let (a, b, c) = (u16::from(*a), u16::from(*b), u16::from(*c));
            for candidate in [a | (b & 15) << 8, b >> 4 | c << 4] {
                if u32::from(candidate) < Q {
                    out[filled] = candidate;
                    filled += 1;
                    if filled == N {
                        return out;
                    }
                }
            }
        }
    }
}

/// Un polinomio de coeficientes entre −2 y 2 con distribución binomial (algoritmo 8, con η = 2).
fn noise(seed: &[u8; 32], index: u8) -> Poly {
    let mut bytes = [0; 128];
    Sponge::shake256().absorb(seed).absorb(&[index]).squeeze(&mut bytes);
    std::array::from_fn(|i| {
        let bits = u16::from(bytes[i / 2] >> (4 * (i % 2)));
        difference((bits & 1) + (bits >> 1 & 1), (bits >> 2 & 1) + (bits >> 3 & 1))
    })
}

fn noise_vector(seed: &[u8; 32], first: u8) -> Vector {
    std::array::from_fn(|i| noise(seed, first + i as u8))
}

/// `round(x·2^bits / q) mod 2^bits`.
fn compress(x: u16, bits: usize) -> u16 {
    // Dividir por `q` con un producto: 2⁴⁰/q redondeado hacia arriba es exacto para todos los valores posibles (hay una prueba).
    let scaled = (u64::from(x) << bits) + u64::from(Q / 2);
    ((scaled * (1_u64 << 40).div_ceil(Q as u64)) >> 40) as u16 & ((1 << bits) - 1)
}

/// `round(x·q / 2^bits)`.
fn decompress(x: u16, bits: usize) -> u16 {
    ((u32::from(x) * Q + (1 << (bits - 1))) >> bits) as u16
}

/// Coloca los coeficientes uno tras otro con `bits` bits cada uno, empezando por el bajo.
fn pack(f: &Poly, bits: usize, out: &mut Vec<u8>) {
    let (mut buffer, mut held) = (0_u32, 0);
    for x in f {
        buffer |= u32::from(*x) << held;
        held += bits;
        while held >= 8 {
            out.push(buffer as u8);
            buffer >>= 8;
            held -= 8;
        }
    }
}

/// Lo contrario de [`pack`]. `bytes` mide `32·bits`.
fn unpack(bytes: &[u8], bits: usize) -> Poly {
    let (mut buffer, mut held, mut bytes) = (0_u32, 0, bytes.iter());
    std::array::from_fn(|_| {
        while held < bits {
            buffer |= u32::from(*bytes.next().expect("hay 32·bits bytes")) << held;
            held += 8;
        }
        let x = buffer & ((1 << bits) - 1);
        buffer >>= bits;
        held -= bits;
        x as u16
    })
}

fn pack_vector(v: &Vector) -> Vec<u8> {
    let mut out = Vec::with_capacity(VECTOR_LEN + 32);
    v.iter().for_each(|f| pack(f, 12, &mut out));
    out
}

fn unpack_vector(bytes: &[u8]) -> Vector {
    std::array::from_fn(|i| unpack(&bytes[384 * i..384 * (i + 1)], 12))
}

/// El cifrado de clave pública que hay debajo (algoritmo 14). `coins` sustituye al azar, para poder repetirlo.
fn encrypt(t: &Vector, rho: &[u8; 32], message: &[u8; 32], coins: &[u8; 32]) -> Vec<u8> {
    let y = noise_vector(coins, 0).map(ntt);
    let e1 = noise_vector(coins, K as u8);
    let e2 = noise(coins, 2 * K as u8);
    let mut out = Vec::with_capacity(CIPHERTEXT_LEN);
    for (column, e1) in e1.iter().enumerate() {
        let a = std::array::from_fn(|row| matrix_entry(rho, row, column));
        let u = add(&inverse_ntt(dot(&a, &y)), e1);
        pack(&u.map(|x| compress(x, DU)), DU, &mut out);
    }
    // Cada bit del mensaje va a un coeficiente: 0 o la mitad de `q`.
    let message = unpack(message, 1).map(|bit| decompress(bit, 1));
    let v = add(&add(&inverse_ntt(dot(t, &y)), &e2), &message);
    pack(&v.map(|x| compress(x, DV)), DV, &mut out);
    out
}

/// Encapsula un secreto para quien tenga la clave privada de `public_key`, a partir de 32 bytes de azar. Devuelve el secreto y lo que hay
/// que enviar.
///
/// Es lo que hace el servidor en TLS. Falla si la clave no mide lo que debe o tiene coeficientes sin reducir.
pub fn encapsulate(public_key: &[u8], random: &[u8; 32]) -> Result<([u8; SHARED_LEN], Vec<u8>), CryptoError> {
    let (vector, rho) = public_key.split_last_chunk::<32>().ok_or(CryptoError::BadKey)?;
    if public_key.len() != PUBLIC_KEY_LEN {
        return Err(CryptoError::BadKey);
    }
    let t = unpack_vector(vector);
    if t.iter().flatten().any(|x| u32::from(*x) >= Q) {
        return Err(CryptoError::BadKey);
    }
    let (shared, coins) = split(sha3_512(&[random, &sha3_256(&[public_key])]));
    Ok((shared, encrypt(&t, rho, random, &coins)))
}

fn split(bytes: [u8; 64]) -> ([u8; 32], [u8; 32]) {
    let (mut a, mut b) = ([0; 32], [0; 32]);
    a.copy_from_slice(&bytes[..32]);
    b.copy_from_slice(&bytes[32..]);
    (a, b)
}

/// Una clave privada (de desencapsulado).
///
/// ```
/// use faro_crypto::mlkem::{self, PrivateKey};
///
/// let clave = PrivateKey::from_seed(&[1; 64]);
/// let (secreto, cifrado) = mlkem::encapsulate(clave.public_key(), &[2; 32])?;
/// assert_eq!(clave.decapsulate(&cifrado)?, secreto);
/// # Ok::<(), faro_crypto::CryptoError>(())
/// ```
pub struct PrivateKey {
    /// `s`, ya transformado.
    s: Vector,
    t: Vector,
    rho: [u8; 32],
    public: Vec<u8>,
    public_hash: [u8; 32],
    /// Con lo que se contesta a un cifrado falso.
    reject: [u8; 32],
}

impl PrivateKey {
    /// La clave que sale de 64 bytes de azar (`d ‖ z` en la norma).
    pub fn from_seed(seed: &[u8; 64]) -> PrivateKey {
        let (d, reject) = split(*seed);
        let (rho, sigma) = split(sha3_512(&[&d, &[K as u8]]));
        let s = noise_vector(&sigma, 0).map(ntt);
        let e = noise_vector(&sigma, K as u8).map(ntt);
        let t = std::array::from_fn(|row| {
            let a = std::array::from_fn(|column| matrix_entry(&rho, row, column));
            add(&dot(&a, &s), &e[row])
        });
        let mut public = pack_vector(&t);
        public.extend_from_slice(&rho);
        let public_hash = sha3_256(&[&public]);
        PrivateKey { s, t, rho, public, public_hash, reject }
    }

    /// La clave pública, de [`PUBLIC_KEY_LEN`] bytes.
    pub fn public_key(&self) -> &[u8] {
        &self.public
    }

    /// Recupera el secreto.
    ///
    /// Solo falla si la longitud es incorrecta. Si el cifrado es falso, devuelve un secreto que nadie puede predecir, y no lo dice: avisar
    /// permitiría averiguar la clave preguntando muchas veces. En TLS la conversación fallará poco después, al comprobar el `Finished`.
    pub fn decapsulate(&self, ciphertext: &[u8]) -> Result<[u8; SHARED_LEN], CryptoError> {
        if ciphertext.len() != CIPHERTEXT_LEN {
            return Err(CryptoError::BadKey);
        }
        let (u, v) = ciphertext.split_at(32 * DU * K);
        let u: Vector =
            std::array::from_fn(|i| ntt(unpack(&u[32 * DU * i..32 * DU * (i + 1)], DU).map(|x| decompress(x, DU))));
        let v = unpack(v, DV).map(|x| decompress(x, DV));
        // v − s·u = mensaje + ruido pequeño: redondear al más cercano de 0 y q/2 quita el ruido.
        let noisy = inverse_ntt(dot(&self.s, &u));
        let mut message = Vec::with_capacity(32);
        pack(&std::array::from_fn(|i| compress(difference(v[i], noisy[i]), 1)), 1, &mut message);
        let message: [u8; 32] = message.try_into().expect("son 256 bits");

        let (shared, coins) = split(sha3_512(&[&message, &self.public_hash]));
        let mut fallback = [0; 32];
        Sponge::shake256().absorb(&self.reject).absorb(ciphertext).squeeze(&mut fallback);
        // Volver a cifrar y comparar descubre los cifrados amañados.
        let honest = ct::equal(ciphertext, &encrypt(&self.t, &self.rho, &message, &coins));
        let mask = ct::mask(u64::from(honest)) as u8;
        Ok(std::array::from_fn(|i| fallback[i] ^ (mask & (fallback[i] ^ shared[i]))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_reducciones_son_exactas() {
        for x in 0..1 << 24 {
            assert_eq!(u32::from(reduce(x)), x % Q, "{x}");
        }
        for bits in [1, 4, 10] {
            for x in 0..Q {
                let expected = ((x << (bits + 1)) + Q) / (2 * Q) % (1 << bits);
                assert_eq!(u32::from(compress(x as u16, bits)), expected, "compress({x}, {bits})");
            }
        }
    }

    /// Multiplicar por la vía rápida da lo mismo que la definición: módulo x²⁵⁶ + 1.
    #[test]
    fn la_transformada_multiplica_polinomios() {
        faro_base::rng::check("NTT", 20, |rng| {
            let [a, b]: [Poly; 2] = std::array::from_fn(|_| std::array::from_fn(|_| rng.below(Q as usize) as u16));
            let mut expected = [0_i64; N];
            for (i, a) in a.iter().enumerate() {
                for (j, b) in b.iter().enumerate() {
                    let sign = if i + j < N { 1 } else { -1 };
                    expected[(i + j) % N] += sign * i64::from(*a) * i64::from(*b);
                }
            }
            let mut product = [0; N];
            multiply_add(&mut product, &ntt(a), &ntt(b));
            let expected = expected.map(|x| x.rem_euclid(i64::from(Q)) as u16);
            assert_eq!(inverse_ntt(product), expected);
            assert_eq!(inverse_ntt(ntt(a)), a);
        });
    }

    #[test]
    fn un_cifrado_alterado_da_otro_secreto_sin_avisar() {
        let key = PrivateKey::from_seed(&[3; 64]);
        let (shared, mut ciphertext) = encapsulate(key.public_key(), &[4; 32]).unwrap();
        assert_eq!(key.decapsulate(&ciphertext), Ok(shared));
        ciphertext[500] ^= 1;
        let other = key.decapsulate(&ciphertext).unwrap();
        assert_ne!(other, shared);
        assert_eq!(key.decapsulate(&ciphertext), Ok(other), "es siempre el mismo");
        assert_eq!(key.decapsulate(&ciphertext[1..]), Err(CryptoError::BadKey));
    }

    #[test]
    fn las_claves_publicas_mal_formadas_se_rechazan() {
        let key = PrivateKey::from_seed(&[3; 64]);
        let mut unreduced = key.public_key().to_vec();
        unreduced[..2].fill(0xff);
        assert!(encapsulate(&unreduced, &[0; 32]).is_err());
        assert!(encapsulate(&key.public_key()[1..], &[0; 32]).is_err());
        assert!(encapsulate(&[], &[0; 32]).is_err());
    }
}
