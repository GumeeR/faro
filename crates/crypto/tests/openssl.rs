//! Compara cada primitiva con OpenSSL. Los casos los escribe `herramientas/crypto_casos.mjs`.
//!
//! De cada caso se prueba también una versión alterada: que algo correcto se acepte no dice nada de si lo incorrecto se rechaza.

use std::collections::BTreeMap;

use faro_crypto::aead::{AeadAlgorithm, AeadKey};
use faro_crypto::hash::HashAlgorithm;
use faro_crypto::kdf::{Hmac, hkdf_expand, hkdf_extract, tls12_prf};
use faro_crypto::rsa::RsaPublicKey;
use faro_crypto::{NistCurve, NistPrivateKey, NistPublicKey, ed25519, mlkem, x25519};

fn hex(text: &str) -> Vec<u8> {
    if text == "-" {
        return Vec::new();
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hexadecimal")).collect()
}

fn array<const N: usize>(text: &str) -> [u8; N] {
    hex(text).try_into().expect("la longitud es la que toca")
}

fn hash(name: &str) -> HashAlgorithm {
    match name {
        "sha1" => HashAlgorithm::Sha1,
        "sha256" => HashAlgorithm::Sha256,
        "sha384" => HashAlgorithm::Sha384,
        "sha512" => HashAlgorithm::Sha512,
        other => panic!("resumen desconocido: {other}"),
    }
}

fn curve(name: &str) -> NistCurve {
    match name {
        "prime256v1" => NistCurve::P256,
        "secp384r1" => NistCurve::P384,
        other => panic!("curva desconocida: {other}"),
    }
}

/// Los mismos bytes con un bit cambiado, en una posición que depende del contenido.
fn altered(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let at = bytes.iter().map(|b| usize::from(*b)).sum::<usize>() % bytes.len();
    out[at] ^= 1 << (at % 8);
    out
}

fn aead(algorithm: &str, key: &str, nonce: &str, aad: &str, text: &str, ciphertext: &str, tag: &str) {
    let algorithm = match algorithm {
        "aes-128-gcm" => AeadAlgorithm::Aes128Gcm,
        "aes-256-gcm" => AeadAlgorithm::Aes256Gcm,
        _ => AeadAlgorithm::ChaCha20Poly1305,
    };
    let key = AeadKey::new(algorithm, &hex(key)).unwrap();
    let (nonce, aad, text, tag) = (array(nonce), hex(aad), hex(text), array(tag));
    let mut data = text.clone();
    assert_eq!(key.seal(&nonce, &aad, &mut data), tag);
    assert_eq!(data, hex(ciphertext));
    let bad_tag = altered(&tag).try_into().unwrap();
    assert!(key.open(&nonce, &aad, &mut data, &bad_tag).is_err());
    if !data.is_empty() {
        let mut bad = altered(&data);
        let before = bad.clone();
        assert!(key.open(&nonce, &aad, &mut bad, &tag).is_err());
        assert_eq!(bad, before, "un fallo no descifra nada");
    }
    if !aad.is_empty() {
        assert!(key.open(&nonce, &altered(&aad), &mut data, &tag).is_err());
    }
    key.open(&nonce, &aad, &mut data, &tag).unwrap();
    assert_eq!(data, text);
}

fn run(fields: &[&str]) {
    match fields {
        ["hash", algorithm, data, expected] => assert_eq!(hash(algorithm).digest(&hex(data))[..], hex(expected)),
        ["hmac", algorithm, key, data, expected] => {
            assert_eq!(Hmac::mac(hash(algorithm), &hex(key), &[&hex(data)])[..], hex(expected));
        }
        ["hkdf", algorithm, secret, salt, info, expected] => {
            let prk = hkdf_extract(hash(algorithm), &hex(salt), &hex(secret));
            let mut out = vec![0; hex(expected).len()];
            hkdf_expand(hash(algorithm), &prk, &[&hex(info)], &mut out).unwrap();
            assert_eq!(out, hex(expected));
        }
        ["prf", algorithm, secret, label, seed, expected] => {
            let mut out = vec![0; hex(expected).len()];
            tls12_prf(hash(algorithm), &hex(secret), &hex(label), &[&hex(seed)], &mut out);
            assert_eq!(out, hex(expected));
        }
        ["aead", algorithm, key, nonce, aad, text, ciphertext, tag] => {
            aead(algorithm, key, nonce, aad, text, ciphertext, tag);
        }
        ["x25519", secret, public, peer, expected] => {
            assert_eq!(x25519::public_key(&array(secret)), array(public));
            assert_eq!(x25519::shared_secret(&array(secret), &array(peer)), Ok(array(expected)));
        }
        ["ed25519", seed, public, message, signature] => {
            let (key, message, signature) =
                (ed25519::SigningKey::from_seed(&array(seed)), hex(message), hex(signature));
            assert_eq!(key.public_key(), array(public));
            assert_eq!(key.sign(&message)[..], signature);
            ed25519::verify(&array(public), &message, &signature[..].try_into().unwrap()).unwrap();
            let bad = altered(&signature).try_into().unwrap();
            assert!(ed25519::verify(&array(public), &message, &bad).is_err());
        }
        ["ecdh", name, secret, public, peer, expected] => {
            let key = NistPrivateKey::from_bytes(curve(name), &hex(secret)).unwrap();
            assert_eq!(key.public_key(), hex(public));
            assert_eq!(key.shared_secret(&hex(peer)).unwrap(), hex(expected));
            assert!(key.shared_secret(&altered(&hex(peer))).is_err());
        }
        ["ecdsa", name, algorithm, public, message, signature] => {
            let key = NistPublicKey::from_bytes(curve(name), &hex(public)).unwrap();
            let digest = hash(algorithm).digest(&hex(message));
            let verify = |digest: &[u8], signature: &[u8]| {
                let (r, s) = signature.split_at(signature.len() / 2);
                key.verify(digest, r, s)
            };
            verify(&digest, &hex(signature)).unwrap();
            assert!(verify(&digest, &altered(&hex(signature))).is_err());
            // Con P-256 solo cuentan los 32 primeros bytes del resumen: el cambio va en el primero.
            let mut other = digest.to_vec();
            other[0] ^= 1;
            assert!(verify(&other, &hex(signature)).is_err());
        }
        ["rsa-pkcs1", algorithm, n, e, message, signature] => {
            let key = RsaPublicKey::new(&hex(n), &hex(e)).unwrap();
            let (algorithm, signature) = (hash(algorithm), hex(signature));
            let digest = algorithm.digest(&hex(message));
            key.verify_pkcs1(algorithm, &digest, &signature).unwrap();
            assert!(key.verify_pkcs1(algorithm, &digest, &altered(&signature)).is_err());
            assert!(key.verify_pkcs1(algorithm, &altered(&digest), &signature).is_err());
            assert!(key.verify_pss(algorithm, 20, &digest, &signature).is_err());
        }
        ["rsa-pss", algorithm, salt, n, e, message, signature] => {
            let key = RsaPublicKey::new(&hex(n), &hex(e)).unwrap();
            let (algorithm, salt, signature) = (hash(algorithm), salt.parse().unwrap(), hex(signature));
            let digest = algorithm.digest(&hex(message));
            key.verify_pss(algorithm, salt, &digest, &signature).unwrap();
            assert!(key.verify_pss(algorithm, salt, &digest, &altered(&signature)).is_err());
            assert!(key.verify_pss(algorithm, salt, &altered(&digest), &signature).is_err());
            assert!(key.verify_pss(algorithm, salt + 1, &digest, &signature).is_err());
            assert!(key.verify_pkcs1(algorithm, &digest, &signature).is_err());
        }
        ["mlkem", seed, public, ciphertext, shared] => {
            let key = mlkem::PrivateKey::from_seed(&array(seed));
            assert!(*public == "-" || key.public_key() == hex(public));
            assert_eq!(key.decapsulate(&hex(ciphertext)), Ok(array(shared)));
        }
        other => panic!("caso mal escrito: {other:?}"),
    }
}

#[test]
fn todo_coincide_con_openssl() {
    let mut counts = BTreeMap::new();
    for (number, line) in include_str!("datos/openssl.txt").lines().enumerate() {
        let fields: Vec<&str> = line.split(' ').collect();
        if let Err(panic) = std::panic::catch_unwind(|| run(&fields)) {
            eprintln!("falla la línea {}: {}…", number + 1, &line[..line.len().min(200)]);
            std::panic::resume_unwind(panic);
        }
        *counts.entry(fields[0].to_owned()).or_insert(0) += 1;
    }
    println!("{counts:?}");
    assert!(counts.len() == 12 && counts.values().sum::<i32>() > 1400, "faltan casos: {counts:?}");
}
