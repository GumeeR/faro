//! RSA (RFC 8017): firmar y comprobar con PKCS#1 v1.5 y con PSS, y cifrar con OAEP.
//!
//! Aquí está la mitad pública, que es la que usan los certificados y TLS. La privada está en `private.rs`, que solo la piden las páginas. El módulo
//! puede tener cualquier tamaño, y por eso los números son listas y no matrices de tamaño fijo.
//!
//! El cifrado de PKCS#1 v1.5 no está, ni va a estar: es imposible usarlo sin abrir un oráculo.

mod generate;
mod padding;
mod private;

pub use private::{RsaParts, RsaPrivateKey};

use std::io;

use crate::bignum::{self, Montgomery};
use crate::hash::{HashAlgorithm, Hasher};
use crate::{CryptoError, Random};

/// Tope del módulo. Comprobar una firma cuesta el cuadrado del tamaño: sin tope, un certificado podría tener ocupado al navegador.
const MAX_BITS: usize = 8192;

/// Una clave pública de RSA.
#[derive(Clone)]
pub struct RsaPublicKey {
    n: Montgomery,
    exponent: u64,
    bits: usize,
}

impl RsaPublicKey {
    /// El módulo y el exponente, primero el byte alto.
    ///
    /// Falla si el módulo es par o pasa de 8192 bits, o si el exponente es par, menor que 3 o de más de 64 bits. **No** exige un tamaño
    /// mínimo: eso lo decide quien valida el certificado, con [`RsaPublicKey::bits`].
    pub fn new(modulus: &[u8], exponent: &[u8]) -> Result<RsaPublicKey, CryptoError> {
        let (modulus, exponent) = (strip_zeros(modulus), strip_zeros(exponent));
        let bits = 8 * modulus.len() - modulus.first().map_or(0, |b| b.leading_zeros() as usize);
        if !(512..=MAX_BITS).contains(&bits) || exponent.len() > 8 {
            return Err(CryptoError::BadKey);
        }
        let exponent = exponent.iter().fold(0, |acc, b| acc << 8 | u64::from(*b));
        let n = bignum::from_bytes(modulus, modulus.len().div_ceil(8));
        if n[0] & 1 == 0 || exponent & 1 == 0 || exponent < 3 {
            return Err(CryptoError::BadKey);
        }
        Ok(RsaPublicKey { n: Montgomery::new(n), exponent, bits })
    }

    /// Bits del módulo: la medida de su fortaleza.
    pub fn bits(&self) -> usize {
        self.bits
    }

    /// Comprueba una firma RSASSA-PKCS1-v1_5 de un mensaje del que ya se tiene el resumen.
    ///
    /// El bloque que se espera se construye entero y se compara. Interpretar el que llega, y dejar pasar bytes de sobra al final, es lo
    /// que permitió falsificar firmas en 2006 (Bleichenbacher) y otra vez en 2014.
    pub fn verify_pkcs1(&self, algorithm: HashAlgorithm, digest: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
        let block = self.recover(signature)?;
        let expected = padding::pkcs1(algorithm, digest, block.len()).ok_or(CryptoError::BadSignature)?;
        if block == expected { Ok(()) } else { Err(CryptoError::BadSignature) }
    }

    /// Comprueba una firma RSASSA-PSS. La máscara (MGF1) usa el mismo resumen que el mensaje, y la sal mide exactamente `salt_len`.
    pub fn verify_pss(
        &self,
        algorithm: HashAlgorithm,
        salt_len: usize,
        digest: &[u8],
        signature: &[u8],
    ) -> Result<(), CryptoError> {
        let recovered = self.recover(signature)?;
        let hash_len = algorithm.output_len();
        // El mensaje codificado tiene un bit menos que el módulo; si el módulo tiene 8k+1 bits, también un byte menos.
        let em_bits = self.bits - 1;
        let (extra, block) = recovered.split_at(recovered.len() - em_bits.div_ceil(8));
        let unused = 8 * block.len() - em_bits;
        if digest.len() != hash_len
            || extra.iter().any(|b| *b != 0)
            || block.len() < salt_len.saturating_add(hash_len + 2)
        {
            return Err(CryptoError::BadSignature);
        }
        let (masked, rest) = block.split_at(block.len() - hash_len - 1);
        let (hash, trailer) = rest.split_at(hash_len);
        if trailer != [0xbc] || (u16::from(masked[0]) << unused) >> 8 != 0 {
            return Err(CryptoError::BadSignature);
        }
        let mut db = masked.to_vec();
        padding::mask(algorithm, hash, &mut db);
        db[0] &= 0xff >> unused;
        // Debe quedar `00 … 00 01 ‖ sal`.
        let (padding, salt) = db.split_at(db.len() - salt_len);
        let (one, zeros) = padding.split_last().expect("hay sitio para el separador");
        if *one != 1 || zeros.iter().any(|b| *b != 0) {
            return Err(CryptoError::BadSignature);
        }
        let mut hasher = Hasher::new(algorithm);
        hasher.update(&[0; 8]);
        hasher.update(digest);
        hasher.update(salt);
        if hasher.finish()[..] == *hash { Ok(()) } else { Err(CryptoError::BadSignature) }
    }

    /// `firma^e mod n`, con tantos bytes como el módulo.
    fn recover(&self, signature: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let len = self.byte_len();
        if signature.len() != len {
            return Err(CryptoError::BadSignature);
        }
        let value = bignum::from_bytes(signature, self.n.modulus().len());
        if bignum::less(&value, self.n.modulus()) == 0 {
            return Err(CryptoError::BadSignature);
        }
        Ok(bignum::to_bytes(&self.raise(&value), len))
    }

    /// `x^e mod n`.
    fn raise(&self, x: &[u64]) -> Vec<u64> {
        self.n.decode(&self.n.pow_public(&self.n.encode(x), self.exponent))
    }

    /// Bytes del módulo, que son los de cada firma y cada mensaje cifrado.
    pub fn byte_len(&self) -> usize {
        self.bits.div_ceil(8)
    }

    /// El módulo, sin ceros delante y con el byte alto primero.
    pub fn modulus(&self) -> Vec<u8> {
        bignum::to_bytes(self.n.modulus(), self.byte_len())
    }

    /// El exponente, sin ceros delante y con el byte alto primero.
    pub fn exponent(&self) -> Vec<u8> {
        strip_zeros(&self.exponent.to_be_bytes()).to_vec()
    }

    /// Cifra con OAEP. MGF1 usa el mismo resumen. Falla si el mensaje no cabe: como mucho, los bytes del módulo menos dos resúmenes y dos.
    pub fn encrypt_oaep(
        &self,
        algorithm: HashAlgorithm,
        label: &[u8],
        message: &[u8],
        random: &mut dyn Random,
    ) -> io::Result<Result<Vec<u8>, CryptoError>> {
        let mut seed = vec![0; algorithm.output_len()];
        random.fill(&mut seed)?;
        let Some(block) = padding::oaep(algorithm, label, message, &seed, self.byte_len()) else {
            return Ok(Err(CryptoError::OutputTooLong));
        };
        let value = bignum::from_bytes(&block, self.n.modulus().len());
        Ok(Ok(bignum::to_bytes(&self.raise(&value), self.byte_len())))
    }
}

fn strip_zeros(bytes: &[u8]) -> &[u8] {
    &bytes[bytes.iter().take_while(|b| **b == 0).count()..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claves_que_no_valen() {
        let good = [&[0x80][..], &[0; 254], &[1]].concat();
        let even = [&[0x80][..], &[0; 255]].concat();
        assert_eq!(RsaPublicKey::new(&good, &[1, 0, 1]).unwrap().bits(), 2048);
        assert_eq!(RsaPublicKey::new(&[&[0, 0], &good[..]].concat(), &[0, 3]).unwrap().bits(), 2048);
        for (n, e) in [
            (&good[..], &[][..]),
            (&good, &[1]),
            (&good, &[4]),
            (&good, &[1; 9]),
            (&even, &[3]),
            (&[], &[3]),
            (&[0x81; 63], &[3]),
            (&[0x81; 1025], &[3]),
        ] {
            assert!(RsaPublicKey::new(n, e).is_err(), "{} bytes, exponente {e:?}", n.len());
        }
    }

    /// Con un módulo cualquiera y exponente 3 el cubo se puede calcular a mano: 2³ = 8.
    #[test]
    fn eleva_modulo_n() {
        let n = [&[0x80][..], &[7; 254], &[1]].concat();
        let key = RsaPublicKey::new(&n, &[3]).unwrap();
        let mut base = vec![0; 256];
        base[255] = 2;
        let mut cube = vec![0; 256];
        cube[255] = 8;
        assert_eq!(key.recover(&base), Ok(cube));
        assert_eq!(key.recover(&n), Err(CryptoError::BadSignature), "la firma tiene que ser menor que el módulo");
        assert_eq!(key.recover(&base[1..]), Err(CryptoError::BadSignature));
    }
}
