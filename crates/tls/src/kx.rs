//! El intercambio de claves: cómo dos desconocidos acuerdan un secreto delante de todo el mundo.

use faro_crypto::{CryptoError, NistCurve, NistPrivateKey, Random, mlkem, x25519};

use crate::error::{Alert, Error};

/// Con qué se acuerda la clave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// X25519 y ML-KEM-768 a la vez: aguanta aunque se rompa uno de los dos. Solo en TLS 1.3.
    X25519MlKem768,
    /// X25519.
    X25519,
    /// La curva P-256.
    P256,
    /// La curva P-384.
    P384,
}

impl Group {
    /// Todos, por orden de preferencia.
    pub const ALL: [Group; 4] = [Group::X25519MlKem768, Group::X25519, Group::P256, Group::P384];

    /// El número que lo identifica en el protocolo.
    pub const fn code(self) -> u16 {
        match self {
            Group::X25519MlKem768 => 0x11ec,
            Group::X25519 => 0x001d,
            Group::P256 => 0x0017,
            Group::P384 => 0x0018,
        }
    }

    pub(crate) fn from_code(code: u16) -> Option<Group> {
        Group::ALL.into_iter().find(|group| group.code() == code)
    }
}

/// La mitad secreta de un intercambio. Sirve para uno solo.
pub(crate) struct KeyShare {
    group: Group,
    secret: Secret,
    public: Vec<u8>,
}

enum Secret {
    X25519([u8; 32]),
    Nist(NistPrivateKey),
    Hybrid(Box<mlkem::PrivateKey>, [u8; 32]),
}

impl KeyShare {
    pub(crate) fn generate(group: Group, random: &mut dyn Random) -> Result<KeyShare, Error> {
        let unavailable = |_| Error::RandomUnavailable;
        let mut nist = |curve| NistPrivateKey::generate(curve, random).map_err(unavailable);
        let (secret, public) = match group {
            Group::P256 | Group::P384 => {
                let key = nist(if group == Group::P256 { NistCurve::P256 } else { NistCurve::P384 })?;
                let public = key.public_key();
                (Secret::Nist(key), public)
            }
            Group::X25519 => {
                let mut key = [0; 32];
                random.fill(&mut key).map_err(unavailable)?;
                (Secret::X25519(key), x25519::public_key(&key).to_vec())
            }
            Group::X25519MlKem768 => {
                let (mut seed, mut key) = ([0; 64], [0; 32]);
                random.fill(&mut seed).map_err(unavailable)?;
                random.fill(&mut key).map_err(unavailable)?;
                let post_quantum = Box::new(mlkem::PrivateKey::from_seed(&seed));
                let public = [post_quantum.public_key(), &x25519::public_key(&key)].concat();
                (Secret::Hybrid(post_quantum, key), public)
            }
        };
        Ok(KeyShare { group, secret, public })
    }

    pub(crate) fn group(&self) -> Group {
        self.group
    }

    /// Lo que se manda.
    pub(crate) fn public(&self) -> &[u8] {
        &self.public
    }

    /// El secreto común, con lo que ha mandado la otra parte.
    pub(crate) fn finish(&self, peer: &[u8]) -> Result<Vec<u8>, Error> {
        let point = |bytes: &[u8]| bytes.try_into().map_err(|_| CryptoError::BadKey);
        let result = match &self.secret {
            Secret::X25519(key) => point(peer).and_then(|peer| x25519::shared_secret(key, &peer)).map(|s| s.to_vec()),
            Secret::Nist(key) => key.shared_secret(peer),
            Secret::Hybrid(post_quantum, key) => peer
                .split_at_checked(mlkem::CIPHERTEXT_LEN)
                .ok_or(CryptoError::BadKey)
                .and_then(|(ciphertext, peer)| {
                    let classic = x25519::shared_secret(key, &point(peer)?)?;
                    Ok([post_quantum.decapsulate(ciphertext)?, classic].concat())
                }),
        };
        result.map_err(|_| Error::protocol(Alert::ILLEGAL_PARAMETER, "la clave que propone el servidor no es válida"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_crypto::SystemRandom;

    #[test]
    fn las_dos_partes_llegan_al_mismo_secreto() {
        let mut random = SystemRandom::new().unwrap();
        for group in [Group::X25519, Group::P256, Group::P384] {
            let [a, b] = std::array::from_fn(|_| KeyShare::generate(group, &mut random).unwrap());
            assert_eq!(a.finish(b.public()), b.finish(a.public()));
            assert!(a.finish(&b.public()[1..]).is_err() && a.finish(&[]).is_err());
        }
    }

    #[test]
    fn el_hibrido_junta_los_dos_secretos() {
        let mut random = SystemRandom::new().unwrap();
        let client = KeyShare::generate(Group::X25519MlKem768, &mut random).unwrap();
        let (encapsulation, point) = client.public().split_at(mlkem::PUBLIC_KEY_LEN);
        let (first, ciphertext) = mlkem::encapsulate(encapsulation, &[7; 32]).unwrap();
        let second = x25519::shared_secret(&[9; 32], point.try_into().unwrap()).unwrap();
        let reply = [&ciphertext[..], &x25519::public_key(&[9; 32])].concat();
        assert_eq!(client.finish(&reply), Ok([first, second].concat()));
        assert!(client.finish(&reply[1..]).is_err());
        assert!(client.finish(&[&ciphertext[..], &[0; 32]].concat()).is_err(), "punto de orden pequeño");
    }
}
