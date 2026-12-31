//! Las cuentas de `crypto.subtle`, que se hacen aquí mismo o en otro hilo. No sabe nada de JavaScript: recibe octetos y da octetos.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use faro_crypto::cipher::AesKey;
use faro_crypto::hash::HashAlgorithm;
use faro_crypto::kdf::{Hmac, hkdf_expand, hkdf_extract, pbkdf2};
use faro_crypto::pkcs::{self, KeyKind};
use faro_crypto::rsa::{RsaParts, RsaPrivateKey, RsaPublicKey};
use faro_crypto::{NistCurve, NistPrivateKey, NistPublicKey, Random, SystemRandom, constant_time_eq, ed25519, x25519};

/// Hilos para lo que tarda. Entre todas las pestañas: es un procesador, no uno por página.
const MAX_THREADS: usize = 3;

/// Lo más que se deriva de una vez de una contraseña. Más no es una clave, es gastar.
const MAX_DERIVED: usize = 16 << 20;

/// A partir de aquí se nota en la página, y se hace aparte.
const SLOW_BYTES: usize = 4 << 20;
const SLOW_TURNS: u64 = 50_000;
const SLOW_BITS: u32 = 1536;

/// Un argumento: octetos o un número.
pub(crate) enum Arg {
    Bytes(Vec<u8>),
    Number(u32),
}

/// Una cuenta por hacer.
pub(crate) struct Job {
    pub name: String,
    pub args: Vec<Arg>,
}

/// Lo que sale: unas cuantas cadenas de octetos, o nada si no se puede.
pub(crate) type Answer = Option<Vec<Vec<u8>>>;

fn hash(id: u32) -> HashAlgorithm {
    match id {
        1 => HashAlgorithm::Sha1,
        256 => HashAlgorithm::Sha256,
        384 => HashAlgorithm::Sha384,
        _ => HashAlgorithm::Sha512,
    }
}

fn curve(id: u32) -> NistCurve {
    if id == 256 { NistCurve::P256 } else { NistCurve::P384 }
}

fn yes_or_no(is_true: bool) -> Answer {
    Some(vec![vec![u8::from(is_true)]])
}

fn private(der: &[u8]) -> Option<RsaPrivateKey> {
    RsaPrivateKey::from_parts(&pkcs::decode_rsa_private(der).ok()?).ok()
}

fn public(der: &[u8]) -> Option<RsaPublicKey> {
    let (n, e) = pkcs::decode_rsa_public(der).ok()?;
    RsaPublicKey::new(n, e).ok()
}

fn public_der(key: &RsaPublicKey) -> Vec<u8> {
    pkcs::encode_rsa_public(&key.modulus(), &key.exponent())
}

/// El nombre de cada clase de clave, para la parte de JavaScript, y su curva.
fn kind_name(kind: KeyKind) -> Vec<u8> {
    match kind {
        KeyKind::Rsa => b"RSA".to_vec(),
        KeyKind::Ec(NistCurve::P256) => b"P-256".to_vec(),
        KeyKind::Ec(NistCurve::P384) => b"P-384".to_vec(),
        KeyKind::Ed25519 => b"Ed25519".to_vec(),
        KeyKind::X25519 => b"X25519".to_vec(),
    }
}

fn kind_of(name: &[u8]) -> Option<KeyKind> {
    let kinds =
        [KeyKind::Rsa, KeyKind::Ec(NistCurve::P256), KeyKind::Ec(NistCurve::P384), KeyKind::Ed25519, KeyKind::X25519];
    kinds.into_iter().find(|kind| kind_name(*kind) == name)
}

impl Job {
    fn bytes(&self, index: usize) -> &[u8] {
        match self.args.get(index) {
            Some(Arg::Bytes(bytes)) => bytes,
            _ => &[],
        }
    }

    fn number(&self, index: usize) -> u32 {
        match self.args.get(index) {
            Some(Arg::Number(number)) => *number,
            _ => 0,
        }
    }

    /// Lo que ocupan sus datos.
    pub fn size(&self) -> usize {
        self.args.iter().map(|arg| if let Arg::Bytes(bytes) = arg { bytes.len() } else { 0 }).sum()
    }

    /// Hay que hacerla aparte, o la página se quedaría parada.
    pub fn is_slow(&self) -> bool {
        let is_costly = match self.name.as_str() {
            "pbkdf2" => {
                let blocks = self.number(4).div_ceil(hash(self.number(0)).output_len() as u32).max(1);
                u64::from(blocks) * u64::from(self.number(3)) > SLOW_TURNS
            }
            "rsaGenerate" => self.number(0) > SLOW_BITS,
            _ => false,
        };
        is_costly || self.size() > SLOW_BYTES
    }

    /// La hace. `stop` dice si ya no hace falta.
    pub fn run(&self, stop: &dyn Fn() -> bool) -> Answer {
        let one = |bytes: Vec<u8>| Some(vec![bytes]);
        match self.name.as_str() {
            // ---------------------------------------------- resúmenes y derivación: el primero siempre es el resumen
            "digest" => one(hash(self.number(0)).digest(self.bytes(1)).to_vec()),
            "hmac" => one(Hmac::mac(hash(self.number(0)), self.bytes(1), &[self.bytes(2)]).to_vec()),
            "hmacCheck" => {
                let mac = Hmac::mac(hash(self.number(0)), self.bytes(1), &[self.bytes(2)]);
                yes_or_no(constant_time_eq(&mac, self.bytes(3)))
            }
            "pbkdf2" => {
                let mut out = vec![0; self.output(4)?];
                pbkdf2(hash(self.number(0)), self.bytes(1), self.bytes(2), self.number(3), &mut out, stop)
                    .then_some(())?;
                one(out)
            }
            "hkdf" => {
                let algorithm = hash(self.number(0));
                let mut out = vec![0; self.output(4)?];
                let key = hkdf_extract(algorithm, self.bytes(2), self.bytes(1));
                hkdf_expand(algorithm, &key, &[self.bytes(3)], &mut out).ok()?;
                one(out)
            }
            name if name.starts_with("aes") => self.aes(&name[3..]).map(|out| vec![out]),
            name if name.starts_with("rsa") => self.rsa(&name[3..], stop),
            name if name.starts_with("ec") => self.elliptic(&name[2..]),
            // ---------------------------------------------- Ed25519 y X25519
            "edPublic" => one(ed25519::SigningKey::from_seed(self.bytes(0).try_into().ok()?).public_key().to_vec()),
            "edSign" => {
                one(ed25519::SigningKey::from_seed(self.bytes(0).try_into().ok()?).sign(self.bytes(1)).to_vec())
            }
            "edCheck" => {
                let signature = self.bytes(2).try_into();
                let key = self.bytes(0).try_into().ok()?;
                yes_or_no(signature.is_ok_and(|signature| ed25519::verify(key, self.bytes(1), signature).is_ok()))
            }
            "xPublic" => one(x25519::public_key(self.bytes(0).try_into().ok()?).to_vec()),
            "xShared" => one(x25519::shared_secret(self.bytes(0).try_into().ok()?, self.bytes(1).try_into().ok()?)
                .ok()?
                .to_vec()),
            // ---------------------------------------------- claves en DER
            "spki" => one(pkcs::encode_spki(kind_of(self.bytes(0))?, self.bytes(1))),
            "readSpki" => {
                let (kind, key) = pkcs::decode_spki(self.bytes(0)).ok()?;
                Some(vec![kind_name(kind), key.to_vec()])
            }
            "pkcs8" => {
                let kind = kind_of(self.bytes(0))?;
                let ec = pkcs::encode_ec_private(self.bytes(1), self.bytes(2));
                one(pkcs::encode_pkcs8(kind, if matches!(kind, KeyKind::Ec(_)) { &ec } else { self.bytes(1) }))
            }
            "readPkcs8" => {
                let (kind, key) = pkcs::decode_pkcs8(self.bytes(0)).ok()?;
                let KeyKind::Ec(curve) = kind else { return Some(vec![kind_name(kind), key.to_vec()]) };
                let (secret, public) = pkcs::decode_ec_private(key, curve).ok()?;
                Some(vec![kind_name(kind), secret.to_vec(), public.unwrap_or_default().to_vec()])
            }
            _ => None,
        }
    }

    /// Cuántos octetos se piden.
    fn output(&self, index: usize) -> Option<usize> {
        let count = self.number(index) as usize;
        (count <= MAX_DERIVED).then_some(count)
    }

    fn aes(&self, name: &str) -> Option<Vec<u8>> {
        let key = AesKey::new(self.bytes(0)).ok()?;
        let iv = || self.bytes(1).try_into().ok();
        match name {
            "GcmSeal" => Some(key.gcm_seal(self.bytes(1), self.bytes(2), self.bytes(4), self.number(3) as usize)),
            "GcmOpen" => key.gcm_open(self.bytes(1), self.bytes(2), self.bytes(4), self.number(3) as usize).ok(),
            "CbcSeal" => Some(key.cbc_encrypt(iv()?, self.bytes(2))),
            "CbcOpen" => key.cbc_decrypt(iv()?, self.bytes(2)).ok(),
            "Ctr" => key.ctr(iv()?, self.number(2), self.bytes(3)).ok(),
            "Wrap" => key.wrap(self.bytes(1)).ok(),
            "Unwrap" => key.unwrap(self.bytes(1)).ok(),
            _ => None,
        }
    }

    /// Las claves van en DER, que es una sola cadena de octetos.
    fn rsa(&self, name: &str, stop: &dyn Fn() -> bool) -> Answer {
        let mut random = SystemRandom::new().ok()?;
        let algorithm = hash(self.number(0));
        match name {
            "Generate" => {
                let (bits, exponent) = (self.number(0) as usize, self.number(1));
                let key = RsaPrivateKey::generate(bits, exponent, &mut random, stop).ok()??;
                Some(vec![pkcs::encode_rsa_private(&key.parts()), public_der(key.public_key())])
            }
            // Comprueban la clave, y dan lo que la página puede preguntar de ella: el módulo y el exponente.
            "Private" => {
                let key = private(self.bytes(0))?;
                Some(vec![public_der(key.public_key()), key.public_key().modulus(), key.public_key().exponent()])
            }
            "Public" => public(self.bytes(0)).map(|key| vec![key.modulus(), key.exponent()]),
            "FromParts" => {
                let part = |index| self.bytes(index).to_vec();
                Some(vec![if self.args.len() == 2 {
                    pkcs::encode_rsa_public(self.bytes(0), self.bytes(1))
                } else {
                    let [n, e, d, p] = [part(0), part(1), part(2), part(3)];
                    let [q, dp, dq, qi] = [part(4), part(5), part(6), part(7)];
                    pkcs::encode_rsa_private(&RsaParts { n, e, d, p, q, dp, dq, qi })
                }])
            }
            "Parts" => {
                let RsaParts { n, e, d, p, q, dp, dq, qi } = pkcs::decode_rsa_private(self.bytes(0)).ok()?;
                Some(vec![n, e, d, p, q, dp, dq, qi])
            }
            "Sign" => {
                let digest = algorithm.digest(self.bytes(2));
                Some(vec![private(self.bytes(1))?.sign_pkcs1(algorithm, &digest).ok()?])
            }
            "Check" => {
                let digest = algorithm.digest(self.bytes(2));
                yes_or_no(public(self.bytes(1))?.verify_pkcs1(algorithm, &digest, self.bytes(3)).is_ok())
            }
            "PssSign" => {
                // Más sal de la que cabe no se llega ni a pedir.
                let mut salt = vec![0; (self.number(3) as usize).min(2048)];
                random.fill(&mut salt).ok()?;
                let digest = algorithm.digest(self.bytes(2));
                Some(vec![private(self.bytes(1))?.sign_pss(algorithm, &salt, &digest).ok()?])
            }
            "PssCheck" => {
                let digest = algorithm.digest(self.bytes(2));
                let (key, salt) = (public(self.bytes(1))?, self.number(4) as usize);
                yes_or_no(key.verify_pss(algorithm, salt, &digest, self.bytes(3)).is_ok())
            }
            "OaepSeal" => {
                let key = public(self.bytes(1))?;
                let packed = key.encrypt_oaep(algorithm, self.bytes(2), self.bytes(3), &mut random);
                Some(vec![packed.ok()?.ok()?])
            }
            "OaepOpen" => {
                Some(vec![private(self.bytes(1))?.decrypt_oaep(algorithm, self.bytes(2), self.bytes(3)).ok()?])
            }
            _ => None,
        }
    }

    /// El primero siempre es la curva.
    fn elliptic(&self, name: &str) -> Answer {
        let curve = curve(self.number(0));
        let secret = || NistPrivateKey::from_bytes(curve, self.bytes(1)).ok();
        match name {
            "Generate" => {
                let mut random = SystemRandom::new().ok()?;
                let mut bytes = vec![0; curve.field_len()];
                for _ in 0..64 {
                    random.fill(&mut bytes).ok()?;
                    if let Ok(key) = NistPrivateKey::from_bytes(curve, &bytes) {
                        return Some(vec![bytes, key.public_key()]);
                    }
                }
                None
            }
            "Public" => Some(vec![secret()?.public_key()]),
            "Point" => {
                let bytes = self.bytes(1);
                if matches!(bytes.first(), Some(2 | 3)) {
                    return Some(vec![NistPublicKey::decompress(curve, bytes).ok()?]);
                }
                NistPublicKey::from_bytes(curve, bytes).ok()?;
                Some(vec![bytes.to_vec()])
            }
            "Shared" => Some(vec![secret()?.shared_secret(self.bytes(2)).ok()?]),
            "Sign" => {
                let (r, s) = secret()?.sign(hash(self.number(2)), self.bytes(3));
                Some(vec![[r, s].concat()])
            }
            "Check" => {
                let key = NistPublicKey::from_bytes(curve, self.bytes(1)).ok()?;
                let digest = hash(self.number(2)).digest(self.bytes(3));
                let signature = self.bytes(4);
                let (r, s) = signature.split_at(signature.len() / 2);
                yes_or_no(signature.len() == 2 * curve.field_len() && key.verify(&digest, r, s).is_ok())
            }
            _ => None,
        }
    }
}

type Work = Box<dyn FnOnce() + Send>;

struct Pool {
    waiting: VecDeque<Work>,
    running: usize,
}

static POOL: Mutex<Pool> = Mutex::new(Pool { waiting: VecDeque::new(), running: 0 });

/// Hace algo en otro hilo cuando haya uno libre.
pub(crate) fn elsewhere(work: impl FnOnce() + Send + 'static) {
    let lock = || POOL.lock().unwrap_or_else(PoisonError::into_inner);
    let mut pool = lock();
    pool.waiting.push_back(Box::new(work));
    if pool.running == MAX_THREADS {
        return;
    }
    pool.running += 1;
    drop(pool);
    let thread = std::thread::Builder::new().name("faro-crypto".into());
    let started = thread.spawn(move || {
        loop {
            let mut pool = lock();
            let Some(work) = pool.waiting.pop_front() else {
                pool.running -= 1;
                return;
            };
            drop(pool);
            work();
        }
    });
    if started.is_err() {
        // Se hará cuando otro termine o cuando se pida lo siguiente.
        lock().running -= 1;
    }
}
