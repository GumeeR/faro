//! Compara con OpenSSL lo que usan las páginas a través de `crypto.subtle`. Los casos los escribe `herramientas/crypto_paginas.mjs`.

use faro_crypto::cipher::AesKey;
use faro_crypto::hash::HashAlgorithm;
use faro_crypto::kdf::pbkdf2;
use faro_crypto::pkcs::{self, KeyKind};
use faro_crypto::rsa::{RsaPrivateKey, RsaPublicKey};
use faro_crypto::{NistCurve, NistPrivateKey, SystemRandom, ed25519, x25519};

fn hex(text: &str) -> Vec<u8> {
    if text == "-" {
        return Vec::new();
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hexadecimal")).collect()
}

fn array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    bytes.try_into().expect("la longitud es la que toca")
}

fn hash(name: &str) -> HashAlgorithm {
    match name {
        "sha1" => HashAlgorithm::Sha1,
        "sha256" => HashAlgorithm::Sha256,
        "sha384" => HashAlgorithm::Sha384,
        _ => HashAlgorithm::Sha512,
    }
}

fn key_pair(name: &str, private: &[u8], public: &[u8]) {
    let ((kind, inner), (other, point)) = (pkcs::decode_pkcs8(private).unwrap(), pkcs::decode_spki(public).unwrap());
    assert_eq!(kind, other);
    let inner = match kind {
        KeyKind::Ec(curve) => {
            assert_eq!(curve, if name == "prime256v1" { NistCurve::P256 } else { NistCurve::P384 });
            let (secret, own) = pkcs::decode_ec_private(inner, curve).unwrap();
            assert_eq!(NistPrivateKey::from_bytes(curve, secret).unwrap().public_key(), point);
            assert_eq!(own, Some(point));
            pkcs::encode_ec_private(secret, point)
        }
        KeyKind::Ed25519 => {
            assert_eq!(ed25519::SigningKey::from_seed(&array(inner)).public_key(), point);
            inner.to_vec()
        }
        _ => {
            assert_eq!(x25519::public_key(&array(inner)), point);
            inner.to_vec()
        }
    };
    assert_eq!(pkcs::encode_pkcs8(kind, &inner), private);
    assert_eq!(pkcs::encode_spki(kind, point), public);
}

#[test]
fn coincide_con_openssl() {
    let mut rsa: Option<RsaPrivateKey> = None;
    let mut random = SystemRandom::new().unwrap();
    for (number, line) in include_str!("datos/paginas.txt").lines().enumerate() {
        let fields: Vec<&str> = line.split(' ').collect();
        let at = number + 1;
        match fields[..] {
            ["cbc", key, iv, data, packed] => {
                let (key, iv) = (AesKey::new(&hex(key)).unwrap(), array(&hex(iv)));
                assert_eq!(key.cbc_encrypt(&iv, &hex(data)), hex(packed), "línea {at}");
                assert_eq!(key.cbc_decrypt(&iv, &hex(packed)).unwrap(), hex(data), "línea {at}");
            }
            ["ctr", key, iv, data, packed] => {
                let key = AesKey::new(&hex(key)).unwrap();
                assert_eq!(key.ctr(&array(&hex(iv)), 128, &hex(data)).unwrap(), hex(packed), "línea {at}");
            }
            ["gcm", key, iv, aad, tag, data, packed] => {
                let (key, tag) = (AesKey::new(&hex(key)).unwrap(), tag.parse().unwrap());
                assert_eq!(key.gcm_seal(&hex(iv), &hex(aad), &hex(data), tag), hex(packed), "línea {at}");
                assert_eq!(key.gcm_open(&hex(iv), &hex(aad), &hex(packed), tag).unwrap(), hex(data), "línea {at}");
            }
            ["kw", key, secret, packed] => {
                let key = AesKey::new(&hex(key)).unwrap();
                assert_eq!(key.wrap(&hex(secret)).unwrap(), hex(packed), "línea {at}");
                assert_eq!(key.unwrap(&hex(packed)).unwrap(), hex(secret), "línea {at}");
            }
            ["pbkdf2", name, password, salt, turns, expected] => {
                let mut out = vec![0; expected.len() / 2];
                let turns = turns.parse().unwrap();
                assert!(pbkdf2(hash(name), &hex(password), &hex(salt), turns, &mut out, &|| false));
                assert_eq!(out, hex(expected), "línea {at}");
            }
            ["rsa", private, public] => {
                let (private, public) = (hex(private), hex(public));
                let (KeyKind::Rsa, inner) = pkcs::decode_pkcs8(&private).unwrap() else { panic!("línea {at}") };
                let key = RsaPrivateKey::from_parts(&pkcs::decode_rsa_private(inner).unwrap()).expect("vale");
                assert_eq!(pkcs::encode_pkcs8(KeyKind::Rsa, &pkcs::encode_rsa_private(&key.parts())), private);
                let (n, e) = pkcs::decode_rsa_public(pkcs::decode_spki(&public).unwrap().1).unwrap();
                let other = RsaPublicKey::new(n, e).unwrap();
                assert_eq!((other.modulus(), other.exponent()), (key.parts().n, key.parts().e));
                rsa = Some(key);
            }
            ["firma", name, message, signature] => {
                let (key, hash) = (rsa.as_ref().unwrap(), hash(name));
                assert_eq!(key.sign_pkcs1(hash, &hash.digest(&hex(message))).unwrap(), hex(signature), "línea {at}");
            }
            ["pss", name, salt, message, signature] => {
                let (key, hash) = (rsa.as_ref().unwrap(), hash(name));
                let digest = hash.digest(&hex(message));
                let result = key.public_key().verify_pss(hash, salt.parse().unwrap(), &digest, &hex(signature));
                assert_eq!(result, Ok(()), "línea {at}");
            }
            ["oaep", name, label, data, packed] => {
                let (key, hash) = (rsa.as_ref().unwrap(), hash(name));
                assert_eq!(key.decrypt_oaep(hash, &hex(label), &hex(packed)).unwrap(), hex(data), "línea {at}");
                let again = key.public_key().encrypt_oaep(hash, &hex(label), &hex(data), &mut random);
                let again = key.decrypt_oaep(hash, &hex(label), &again.unwrap().unwrap());
                assert_eq!(again.unwrap(), hex(data), "línea {at}");
            }
            ["clave", name, private, public] => key_pair(name, &hex(private), &hex(public)),
            _ => panic!("línea {at}: no se entiende"),
        }
    }
}

/// Cuánto cuesta cada cosa. `cargo test --test paginas -- --ignored --nocapture`.
#[test]
#[ignore = "mide tiempos"]
fn tiempos() {
    let mut random = SystemRandom::new().unwrap();
    for bits in [2048, 4096] {
        let start = std::time::Instant::now();
        let key = RsaPrivateKey::generate(bits, 65537, &mut random, &|| false).unwrap().unwrap();
        let generated = start.elapsed();
        let start = std::time::Instant::now();
        key.sign_pkcs1(HashAlgorithm::Sha256, &[0; 32]).unwrap();
        println!("RSA de {bits}: generar {generated:?}, firmar {:?}", start.elapsed());
    }
    let start = std::time::Instant::now();
    pbkdf2(HashAlgorithm::Sha256, b"a", b"b", 100_000, &mut [0; 32], &|| false);
    println!("PBKDF2 con 100000 vueltas: {:?}", start.elapsed());
    let (key, data) = (AesKey::new(&[1; 16]).unwrap(), vec![0; 16 << 20]);
    for (name, work) in [
        ("GCM", &(|| key.gcm_seal(&[0; 12], &[], &data, 16).len()) as &dyn Fn() -> usize),
        ("CTR", &|| key.ctr(&[0; 16], 64, &data).unwrap().len()),
        ("CBC", &|| key.cbc_encrypt(&[0; 16], &data).len()),
        ("SHA-256", &|| HashAlgorithm::Sha256.digest(&data).len()),
        ("SHA-512", &|| HashAlgorithm::Sha512.digest(&data).len()),
    ] {
        let start = std::time::Instant::now();
        work();
        println!("{name}: {:.0} MB/s", 16.0 / start.elapsed().as_secs_f64());
    }
}
