//! Mide las primitivas: `cargo run --release -p faro-crypto --example primitivas`.

use std::hint::black_box;
use std::time::Instant;

use faro_crypto::aead::{AeadAlgorithm, AeadKey};
use faro_crypto::hash::HashAlgorithm;
use faro_crypto::rsa::RsaPublicKey;
use faro_crypto::{NistCurve, NistPrivateKey, NistPublicKey, ed25519, mlkem, x25519};

/// Segundos de la repetición más rápida de cinco: la que menos ha molestado el resto del sistema.
fn best(times: u32, mut work: impl FnMut()) -> f64 {
    let round = |work: &mut dyn FnMut()| {
        let start = Instant::now();
        (0..times).for_each(|_| work());
        start.elapsed().as_secs_f64() / f64::from(times)
    };
    (0..5).map(|_| round(&mut work)).fold(f64::INFINITY, f64::min)
}

fn throughput(name: &str, bytes: usize, work: impl FnMut()) {
    println!("{name:<24} {:>8.0} MB/s", bytes as f64 / best(400, work) / 1e6);
}

fn latency(name: &str, times: u32, work: impl FnMut()) {
    println!("{name:<24} {:>8.1} µs", best(times, work) * 1e6);
}

fn main() {
    // El tamaño de un registro de TLS lleno.
    let mut data = vec![7; 16384];
    for algorithm in [AeadAlgorithm::Aes128Gcm, AeadAlgorithm::Aes256Gcm, AeadAlgorithm::ChaCha20Poly1305] {
        let key = AeadKey::new(algorithm, &vec![1; algorithm.key_len()]).expect("longitud correcta");
        throughput(&format!("{algorithm:?}"), data.len(), || {
            black_box(key.seal(&[0; 12], b"cabecera", &mut data));
        });
    }
    for algorithm in [HashAlgorithm::Sha1, HashAlgorithm::Sha256, HashAlgorithm::Sha512] {
        throughput(&format!("{algorithm:?}"), data.len(), || {
            black_box(algorithm.digest(&data));
        });
    }

    let public = x25519::public_key(&[2; 32]);
    latency("X25519", 50, || {
        black_box(x25519::shared_secret(&[1; 32], &public)).ok();
    });
    for (curve, hash) in [(NistCurve::P256, HashAlgorithm::Sha256), (NistCurve::P384, HashAlgorithm::Sha384)] {
        let key = NistPrivateKey::from_bytes(curve, &vec![3; curve.field_len()]).expect("está en el rango");
        let public = key.public_key();
        latency(&format!("ECDH {curve:?}"), 20, || {
            black_box(key.shared_secret(&public)).ok();
        });
        let (r, s) = key.sign(hash, b"hola");
        let verifier = NistPublicKey::from_bytes(curve, &public).expect("es un punto de la curva");
        let digest = hash.digest(b"hola");
        latency(&format!("ECDSA {curve:?}, comprobar"), 20, || {
            black_box(verifier.verify(&digest, &r, &s)).ok();
        });
    }
    let key = ed25519::SigningKey::from_seed(&[4; 32]);
    let signature = key.sign(b"hola");
    latency("Ed25519, comprobar", 20, || {
        black_box(ed25519::verify(&key.public_key(), b"hola", &signature)).ok();
    });
    for bytes in [256, 512] {
        // Módulo inventado: la firma es falsa, pero cuesta lo mismo que una buena.
        let modulus = vec![0xc5; bytes];
        let key = RsaPublicKey::new(&modulus, &[1, 0, 1]).expect("es impar");
        latency(&format!("RSA-{}, comprobar", 8 * bytes), 20, || {
            black_box(key.verify_pkcs1(HashAlgorithm::Sha256, &[0; 32], &vec![1; bytes])).ok();
        });
    }
    latency("ML-KEM-768, crear", 20, || {
        black_box(mlkem::PrivateKey::from_seed(&[5; 64]));
    });
    let key = mlkem::PrivateKey::from_seed(&[5; 64]);
    let (_, ciphertext) = mlkem::encapsulate(key.public_key(), &[6; 32]).expect("la clave es buena");
    latency("ML-KEM-768, abrir", 20, || {
        black_box(key.decapsulate(&ciphertext)).ok();
    });
}
