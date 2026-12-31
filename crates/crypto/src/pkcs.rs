//! Cómo se guardan las claves en DER: `SubjectPublicKeyInfo` (RFC 5280) para las públicas y PKCS#8 (RFC 5958) para las privadas.
//!
//! Se lee DER estricto, y no se admite nada de sobra: una clave tiene una sola forma de escribirse.

use crate::CryptoError;
use crate::curve::nist::NistCurve;
use crate::rsa::RsaParts;

/// De qué es una clave, según el identificador que lleva delante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs, reason = "los nombres lo dicen todo")]
pub enum KeyKind {
    Rsa,
    Ec(NistCurve),
    Ed25519,
    X25519,
}

const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const SEQUENCE: u8 = 0x30;

impl KeyKind {
    const ALL: [KeyKind; 5] =
        [KeyKind::Rsa, KeyKind::Ec(NistCurve::P256), KeyKind::Ec(NistCurve::P384), KeyKind::Ed25519, KeyKind::X25519];

    /// El contenido de `AlgorithmIdentifier`: el identificador y sus parámetros.
    fn identifier(self) -> &'static [u8] {
        match self {
            KeyKind::Rsa => &[6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 13, 1, 1, 1, 5, 0],
            KeyKind::Ec(NistCurve::P256) => {
                &[6, 7, 0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1, 6, 8, 0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7]
            }
            KeyKind::Ec(NistCurve::P384) => &[6, 7, 0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1, 6, 5, 0x2b, 0x81, 4, 0, 0x22],
            KeyKind::Ed25519 => &[6, 3, 0x2b, 0x65, 0x70],
            KeyKind::X25519 => &[6, 3, 0x2b, 0x65, 0x6e],
        }
    }

    fn find(identifier: &[u8]) -> Result<KeyKind, CryptoError> {
        KeyKind::ALL.into_iter().find(|kind| kind.identifier() == identifier).ok_or(CryptoError::BadKey)
    }
}

/// Escribe un valor: qué es, cuánto mide y lo que lleva dentro, en partes.
fn wrap(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let len: usize = parts.iter().map(|part| part.len()).sum();
    let mut out = vec![tag];
    if len < 128 {
        out.push(len as u8);
    } else {
        let bytes = len.to_be_bytes();
        let bytes = &bytes[bytes.iter().take_while(|b| **b == 0).count()..];
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(bytes);
    }
    parts.iter().for_each(|part| out.extend_from_slice(part));
    out
}

/// Un entero sin signo que ya viene sin ceros delante.
fn integer(bytes: &[u8]) -> Vec<u8> {
    let needs_zero = bytes.first().is_none_or(|b| b & 0x80 != 0);
    wrap(INTEGER, &[if needs_zero { &[0] } else { &[] }, bytes])
}

/// Lo que queda por leer.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// El contenido del siguiente valor, que tiene que ser de esa clase.
    fn take(&mut self, tag: u8) -> Result<&'a [u8], CryptoError> {
        let bad = CryptoError::BadKey;
        let [found, first, rest @ ..] = self.0 else { return Err(bad) };
        let (len, rest) = if *first < 0x80 {
            (usize::from(*first), rest)
        } else {
            let (len, rest) = rest.split_at_checked(usize::from(first & 0x7f)).ok_or(bad)?;
            // La forma larga, solo si hace falta y sin ceros delante.
            if !(1..=4).contains(&len.len()) || len[0] == 0 || (len.len() == 1 && len[0] < 0x80) {
                return Err(bad);
            }
            (len.iter().fold(0, |acc, b| acc << 8 | usize::from(*b)), rest)
        };
        if *found != tag {
            return Err(bad);
        }
        let (content, rest) = rest.split_at_checked(len).ok_or(bad)?;
        self.0 = rest;
        Ok(content)
    }

    fn peek(&self) -> Option<u8> {
        self.0.first().copied()
    }

    /// Un entero que no es negativo, sin ceros delante.
    fn integer(&mut self) -> Result<&'a [u8], CryptoError> {
        match self.take(INTEGER)? {
            [0] => Ok(&[]),
            [0, rest @ ..] if rest[0] & 0x80 != 0 => Ok(rest),
            [0, ..] | [] => Err(CryptoError::BadKey),
            [first, ..] if first & 0x80 != 0 => Err(CryptoError::BadKey),
            bytes => Ok(bytes),
        }
    }

    fn end(&self) -> Result<(), CryptoError> {
        if self.0.is_empty() { Ok(()) } else { Err(CryptoError::BadKey) }
    }
}

/// El contenido de una secuencia que ocupa todo.
fn sequence(der: &[u8]) -> Result<Reader<'_>, CryptoError> {
    let mut outer = Reader(der);
    let inner = outer.take(SEQUENCE)?;
    outer.end()?;
    Ok(Reader(inner))
}

/// Una clave pública con su identificador delante. `key` es lo que toque a cada una: un punto, 32 bytes o lo que da [`encode_rsa_public`].
pub fn encode_spki(kind: KeyKind, key: &[u8]) -> Vec<u8> {
    wrap(SEQUENCE, &[&wrap(SEQUENCE, &[kind.identifier()]), &wrap(BIT_STRING, &[&[0], key])])
}

/// Lo contrario de [`encode_spki`].
pub fn decode_spki(der: &[u8]) -> Result<(KeyKind, &[u8]), CryptoError> {
    let mut reader = sequence(der)?;
    let kind = KeyKind::find(reader.take(SEQUENCE)?)?;
    let [0, key @ ..] = reader.take(BIT_STRING)? else { return Err(CryptoError::BadKey) };
    reader.end()?;
    Ok((kind, key))
}

/// Una clave privada con su identificador delante. `key` es lo que dan [`encode_rsa_private`] y [`encode_ec_private`], o los 32 bytes.
pub fn encode_pkcs8(kind: KeyKind, key: &[u8]) -> Vec<u8> {
    let key = match kind {
        KeyKind::Ed25519 | KeyKind::X25519 => wrap(OCTET_STRING, &[key]),
        _ => key.to_vec(),
    };
    wrap(SEQUENCE, &[&integer(&[]), &wrap(SEQUENCE, &[kind.identifier()]), &wrap(OCTET_STRING, &[&key])])
}

/// Lo contrario de [`encode_pkcs8`]. Los atributos que pueda llevar detrás no se miran.
pub fn decode_pkcs8(der: &[u8]) -> Result<(KeyKind, &[u8]), CryptoError> {
    let mut reader = sequence(der)?;
    if !reader.integer()?.is_empty() {
        return Err(CryptoError::BadKey);
    }
    let kind = KeyKind::find(reader.take(SEQUENCE)?)?;
    let mut key = reader.take(OCTET_STRING)?;
    if reader.peek() == Some(0xa0) {
        reader.take(0xa0)?;
    }
    reader.end()?;
    if matches!(kind, KeyKind::Ed25519 | KeyKind::X25519) {
        let mut inner = Reader(key);
        key = inner.take(OCTET_STRING)?;
        inner.end()?;
    }
    Ok((kind, key))
}

/// `RSAPublicKey` (RFC 8017, A.1.1): el módulo y el exponente.
pub fn encode_rsa_public(n: &[u8], e: &[u8]) -> Vec<u8> {
    wrap(SEQUENCE, &[&integer(n), &integer(e)])
}

/// Lo contrario de [`encode_rsa_public`].
pub fn decode_rsa_public(der: &[u8]) -> Result<(&[u8], &[u8]), CryptoError> {
    let mut reader = sequence(der)?;
    let out = (reader.integer()?, reader.integer()?);
    reader.end()?;
    Ok(out)
}

/// `RSAPrivateKey` (RFC 8017, A.1.2), con dos primos.
pub fn encode_rsa_private(parts: &RsaParts) -> Vec<u8> {
    let RsaParts { n, e, d, p, q, dp, dq, qi } = parts;
    let numbers: Vec<Vec<u8>> = [&vec![], n, e, d, p, q, dp, dq, qi].iter().map(|x| integer(x)).collect();
    wrap(SEQUENCE, &numbers.iter().map(Vec::as_slice).collect::<Vec<_>>())
}

/// Lo contrario de [`encode_rsa_private`].
pub fn decode_rsa_private(der: &[u8]) -> Result<RsaParts, CryptoError> {
    let mut reader = sequence(der)?;
    if !reader.integer()?.is_empty() {
        return Err(CryptoError::BadKey);
    }
    let mut next = || reader.integer().map(<[u8]>::to_vec);
    let parts =
        RsaParts { n: next()?, e: next()?, d: next()?, p: next()?, q: next()?, dp: next()?, dq: next()?, qi: next()? };
    reader.end()?;
    Ok(parts)
}

/// `ECPrivateKey` (RFC 5915), con la clave pública detrás.
pub fn encode_ec_private(secret: &[u8], public: &[u8]) -> Vec<u8> {
    let public = wrap(0xa1, &[&wrap(BIT_STRING, &[&[0], public])]);
    wrap(SEQUENCE, &[&integer(&[1]), &wrap(OCTET_STRING, &[secret]), &public])
}

/// Lo contrario de [`encode_ec_private`]. La clave pública puede no estar, y la curva puede venir repetida.
pub fn decode_ec_private(der: &[u8], curve: NistCurve) -> Result<(&[u8], Option<&[u8]>), CryptoError> {
    let mut reader = sequence(der)?;
    if reader.integer()? != [1] {
        return Err(CryptoError::BadKey);
    }
    let secret = reader.take(OCTET_STRING)?;
    if reader.peek() == Some(0xa0) && !KeyKind::Ec(curve).identifier().ends_with(reader.take(0xa0)?) {
        return Err(CryptoError::BadKey);
    }
    let mut public = None;
    if reader.peek() == Some(0xa1) {
        let mut inner = Reader(reader.take(0xa1)?);
        let [0, key @ ..] = inner.take(BIT_STRING)? else { return Err(CryptoError::BadKey) };
        inner.end()?;
        public = Some(key);
    }
    reader.end()?;
    Ok((secret, public))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::hex;

    /// RFC 8410, 10.1 y 10.3.
    #[test]
    fn las_de_curvas_de_edwards() {
        let public = hex("302a300506032b6570032100\
                          19bf44096984cdfe8541bac167dc3b96c85086aa30b6b6cb0c5c38ad703166e1");
        let (kind, key) = decode_spki(&public).unwrap();
        assert_eq!((kind, key.len()), (KeyKind::Ed25519, 32));
        assert_eq!(encode_spki(kind, key), public);
        let private = hex("302e020100300506032b657004220420\
                           d4ee72dbf913584ad5b6d8f1f769f8ad3afe7c28cbf1d4fbe097a88f44755842");
        let (kind, key) = decode_pkcs8(&private).unwrap();
        assert_eq!((kind, key.len()), (KeyKind::Ed25519, 32));
        assert_eq!(encode_pkcs8(kind, key), private);
    }

    #[test]
    fn ida_y_vuelta() {
        let parts = RsaParts {
            n: vec![0x81; 200],
            e: vec![1, 0, 1],
            d: vec![1; 130],
            p: vec![0xff],
            q: vec![0x7f],
            dp: vec![],
            dq: vec![2],
            qi: vec![0x80, 0],
        };
        let der = encode_pkcs8(KeyKind::Rsa, &encode_rsa_private(&parts));
        let (kind, inner) = decode_pkcs8(&der).unwrap();
        let back = decode_rsa_private(inner).unwrap();
        assert_eq!(
            (kind, &back.n, &back.p, &back.dp, &back.qi),
            (KeyKind::Rsa, &parts.n, &parts.p, &vec![], &parts.qi)
        );
        assert_eq!(decode_rsa_public(&encode_rsa_public(&[0x80], &[3])).unwrap(), (&[0x80][..], &[3][..]));
        let ec = encode_ec_private(&[5; 32], &[4; 65]);
        assert_eq!(decode_ec_private(&ec, NistCurve::P256).unwrap(), (&[5; 32][..], Some(&[4; 65][..])));
    }

    /// Ni recortada, ni con algo detrás, ni con longitudes escritas de otra forma.
    #[test]
    fn solo_vale_una_forma() {
        let good = encode_spki(KeyKind::Rsa, &encode_rsa_public(&[0x81; 200], &[3]));
        for len in 0..good.len() {
            assert!(decode_spki(&good[..len]).is_err());
        }
        assert!(decode_spki(&[&good[..], &[0]].concat()).is_err());
        for bad in
            ["3081060201010201", "308106020101020103", "30060201ff020103", "300702020001020103", "3006020100020103ff"]
        {
            assert!(decode_rsa_public(&hex(bad)).is_err(), "{bad}");
        }
        assert!(decode_rsa_public(&hex("3006020101020103")).is_ok());
        // Ninguna basura lo rompe.
        faro_base::rng::check("der", 2000, |rng| {
            let mut bytes = good.clone();
            for _ in 0..1 + rng.below(3) {
                let at = rng.below(bytes.len());
                bytes[at] = rng.u64() as u8;
            }
            if let Ok((_, key)) = decode_spki(&bytes) {
                let _ = decode_rsa_public(key);
            }
            let _ = (decode_pkcs8(&bytes).is_ok(), decode_rsa_private(&bytes).is_ok());
        });
    }
}
