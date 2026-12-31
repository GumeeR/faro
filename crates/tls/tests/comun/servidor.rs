//! Un servidor de TLS para hacerlo mal a propósito. Los de verdad no mandan mensajes fuera de orden ni firmas falsas; este, lo que se le diga.
//!
//! Deriva sus propias claves con `faro-crypto`: que él y Faro se entiendan no demuestra que ninguno siga la norma (de eso se ocupan las
//! conversaciones con OpenSSL), sino que el error que se prueba es el único.

use std::collections::HashMap;
use std::sync::Arc;

use faro_crypto::aead::{AeadAlgorithm, AeadKey};
use faro_crypto::hash::HashAlgorithm;
use faro_crypto::kdf::{Hmac, hkdf_expand, hkdf_extract, tls12_prf};
use faro_crypto::{NistCurve, NistPrivateKey, x25519};
use faro_tls::{Alert, Client, Config, Error, Group, ServerName, SessionStore, UnixTime};

use super::{SeededRandom, data_path, roots};

pub const HASH: HashAlgorithm = HashAlgorithm::Sha256;
/// El 1 de julio de 2026: dentro del plazo de los certificados de prueba.
pub const NOW: UnixTime = UnixTime(1_782_864_000);
const SERVER_SHARE: [u8; 32] = [0x42; 32];

pub fn pem(name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(data_path(&format!("certificados/{name}"))).unwrap();
    let symbols = text.lines().filter(|line| !line.starts_with('-')).flat_map(str::bytes).filter(|b| *b != b'=');
    let (mut out, mut buffer, mut bits) = (Vec::new(), 0_u32, 0);
    for symbol in symbols {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        buffer = buffer << 6 | ALPHABET.iter().position(|b| *b == symbol).unwrap() as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

/// La clave del certificado `sitio`, que en su PKCS#8 va detrás de estos bytes.
fn site_key() -> NistPrivateKey {
    let der = pem("sitio.key");
    let marker = [2, 1, 1, 4, 32];
    let at = der.windows(5).position(|w| w == marker).unwrap() + 5;
    NistPrivateKey::from_bytes(NistCurve::P256, &der[at..at + 32]).unwrap()
}

pub fn ecdsa(content: &[u8]) -> Vec<u8> {
    let integer = |bytes: &[u8]| {
        let first = bytes.iter().position(|b| *b != 0).unwrap();
        let pad = if bytes[first] >= 0x80 { vec![0] } else { vec![] };
        let value = [&pad[..], &bytes[first..]].concat();
        [&[2, value.len() as u8], &value[..]].concat()
    };
    let (r, s) = site_key().sign(HASH, content);
    let body = [integer(&r), integer(&s)].concat();
    [&[0x30, body.len() as u8], &body[..]].concat()
}

pub fn vec8(bytes: &[u8]) -> Vec<u8> {
    [&[bytes.len() as u8], bytes].concat()
}

pub fn vec16(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u16).to_be_bytes(), bytes].concat()
}

pub fn vec24(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_be_bytes()[1..], bytes].concat()
}

pub fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    [&[kind], &vec24(body)[..]].concat()
}

pub fn extension(kind: u16, body: &[u8]) -> Vec<u8> {
    [&kind.to_be_bytes(), &vec16(body)[..]].concat()
}

pub fn record(kind: u8, data: &[u8]) -> Vec<u8> {
    [&[kind, 3, 3], &vec16(data)[..]].concat()
}

/// Lo que interesa del saludo del cliente.
#[derive(Default)]
pub struct Hello {
    pub random: Vec<u8>,
    pub session_id: Vec<u8>,
    pub suites: Vec<u16>,
    pub extensions: HashMap<u16, Vec<u8>>,
    /// Las claves públicas ofrecidas, por grupo.
    pub shares: HashMap<u16, Vec<u8>>,
}

impl Hello {
    fn parse(message: &[u8]) -> Hello {
        fn take<'a>(bytes: &mut &'a [u8], count: usize) -> &'a [u8] {
            let (head, tail) = bytes.split_at(count);
            *bytes = tail;
            head
        }
        fn sized<'a>(bytes: &mut &'a [u8], width: usize) -> &'a [u8] {
            let len = take(bytes, width).iter().fold(0, |acc, b| acc << 8 | usize::from(*b));
            take(bytes, len)
        }
        let rest = &mut &message[6..];
        let mut hello = Hello { random: take(rest, 32).to_vec(), ..Hello::default() };
        hello.session_id = sized(rest, 1).to_vec();
        hello.suites = sized(rest, 2).chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        sized(rest, 1);
        let list = &mut sized(rest, 2);
        while !list.is_empty() {
            let kind = u16::from_be_bytes(take(list, 2).try_into().unwrap());
            hello.extensions.insert(kind, sized(list, 2).to_vec());
        }
        if let Some(shares) = hello.extensions.get(&51) {
            let list = &mut &shares[2..];
            while !list.is_empty() {
                let group = u16::from_be_bytes(take(list, 2).try_into().unwrap());
                hello.shares.insert(group, sized(list, 2).to_vec());
            }
        }
        hello
    }
}

/// Las claves de un sentido.
pub struct Keys {
    key: AeadKey,
    iv: [u8; 12],
    sequence: u64,
    tls13: bool,
}

impl Keys {
    pub fn tls13(secret: &[u8]) -> Keys {
        let (key, iv) = (expand(secret, "key", b"", 32), expand(secret, "iv", b"", 12));
        Keys::new(&key, &iv, true)
    }

    fn new(key: &[u8], iv: &[u8], tls13: bool) -> Keys {
        let key = AeadKey::new(AeadAlgorithm::ChaCha20Poly1305, key).unwrap();
        Keys { key, iv: iv.try_into().unwrap(), sequence: 0, tls13 }
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut nonce = self.iv;
        nonce[4..].iter_mut().zip(self.sequence.to_be_bytes()).for_each(|(n, s)| *n ^= s);
        self.sequence += 1;
        nonce
    }

    fn aad12(&self, kind: u8, len: usize) -> Vec<u8> {
        [&self.sequence.to_be_bytes()[..], &[kind, 3, 3], &(len as u16).to_be_bytes()].concat()
    }

    /// Cifra un registro; en TLS 1.3, con `padding` ceros detrás.
    pub fn seal(&mut self, kind: u8, data: &[u8], padding: usize) -> Vec<u8> {
        if self.tls13 {
            let mut inner = [data, &[kind], &vec![0; padding]].concat();
            let header = [&[23, 3, 3], &((inner.len() + 16) as u16).to_be_bytes()[..]].concat();
            let nonce = self.nonce();
            let tag = self.key.seal(&nonce, &header, &mut inner);
            [header, inner, tag.to_vec()].concat()
        } else {
            let (aad, mut body) = (self.aad12(kind, data.len()), data.to_vec());
            let nonce = self.nonce();
            let tag = self.key.seal(&nonce, &aad, &mut body);
            record(kind, &[body, tag.to_vec()].concat())
        }
    }

    /// Descifra un registro del cliente. Devuelve su tipo y su contenido.
    pub fn open(&mut self, wire: &[u8]) -> (u8, Vec<u8>) {
        let (header, body) = wire.split_at(5);
        let (data, tag) = body.split_at(body.len() - 16);
        let mut data = data.to_vec();
        let aad = if self.tls13 { header.to_vec() } else { self.aad12(header[0], data.len()) };
        let nonce = self.nonce();
        self.key.open(&nonce, &aad, &mut data, tag.try_into().unwrap()).expect("el cliente cifra bien");
        let kind = if self.tls13 { data.pop().unwrap() } else { header[0] };
        (kind, data)
    }
}

pub fn expand(secret: &[u8], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    let label = [b"tls13 ", label.as_bytes()].concat();
    let info = [&(len as u16).to_be_bytes()[..], &vec8(&label), &vec8(context)].concat();
    let mut out = vec![0; len];
    hkdf_expand(HASH, secret, &[&info], &mut out).unwrap();
    out
}

pub fn split_records(mut wire: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while !wire.is_empty() {
        let (record, rest) = wire.split_at(5 + usize::from(u16::from_be_bytes([wire[3], wire[4]])));
        out.push(record);
        wire = rest;
    }
    out
}

/// El servidor y el cliente con el que habla.
pub struct Server {
    pub client: Client,
    pub hello: Hello,
    /// Todos los mensajes del saludo, para la transcripción.
    pub transcript: Vec<u8>,
    pub read: Option<Keys>,
    pub write: Option<Keys>,
    /// El secreto actual de la cadena de TLS 1.3, o el maestro de 1.2.
    pub secret: Vec<u8>,
    pub server_secret: Vec<u8>,
    pub client_secret: Vec<u8>,
    pub server_random: [u8; 32],
}

/// La configuración de casi todas las pruebas: solo X25519, para que no haya que repetir el saludo.
pub fn config() -> Config {
    let mut config = Config::new(Arc::new(roots("raiz")));
    config.groups = vec![Group::X25519, Group::P256];
    config.sessions = Some(Arc::new(SessionStore::new()));
    config
}

impl Server {
    pub fn new(config: &Arc<Config>, seed: u64) -> Server {
        Server::at(config, seed, NOW)
    }

    /// Como [`Server::new`], a otra hora.
    pub fn at(config: &Arc<Config>, seed: u64, now: UnixTime) -> Server {
        let name = ServerName::parse("ejemplo.test").unwrap();
        let client = Client::new(config.clone(), name, now, Box::new(SeededRandom::new(seed))).unwrap();
        let mut server = Server {
            client,
            hello: Hello::default(),
            transcript: Vec::new(),
            read: None,
            write: None,
            secret: Vec::new(),
            server_secret: Vec::new(),
            client_secret: Vec::new(),
            server_random: [0x33; 32],
        };
        server.read_hello();
        server
    }

    pub fn read_hello(&mut self) {
        let output = self.client.take_output();
        let hello = split_records(&output).into_iter().find(|record| record[0] == 22).expect("un saludo");
        self.hello = Hello::parse(&hello[5..]);
        self.transcript.extend_from_slice(&hello[5..]);
    }

    /// Manda bytes tal cual.
    pub fn raw(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.client.receive(bytes)
    }

    /// Manda un registro, cifrado si ya hay claves.
    pub fn send(&mut self, kind: u8, data: &[u8]) -> Result<(), Error> {
        let wire = match &mut self.write {
            Some(keys) => keys.seal(kind, data, 0),
            None => record(kind, data),
        };
        self.raw(&wire)
    }

    /// Manda un mensaje del saludo, en los registros que hagan falta, y lo apunta en la transcripción.
    pub fn say(&mut self, message: &[u8]) -> Result<(), Error> {
        self.transcript.extend_from_slice(message);
        message.chunks(16384).try_for_each(|chunk| self.send(22, chunk))
    }

    pub fn digest(&self) -> Vec<u8> {
        HASH.digest(&self.transcript).to_vec()
    }

    // ---- TLS 1.3 ----

    pub fn extensions13(&self) -> Vec<u8> {
        let share = [&29_u16.to_be_bytes()[..], &vec16(&x25519::public_key(&SERVER_SHARE))].concat();
        [extension(43, &[3, 4]), extension(51, &share)].concat()
    }

    pub fn server_hello(&self, suite: u16, extensions: &[u8]) -> Vec<u8> {
        let session_id = if suite >> 8 == 0x13 { self.hello.session_id.clone() } else { Vec::new() };
        let fields =
            [&[3, 3][..], &self.server_random, &vec8(&session_id), &suite.to_be_bytes(), &[0], &vec16(extensions)];
        message(2, &fields.concat())
    }

    /// Manda el `ServerHello` y pasa a cifrar con las claves del saludo.
    pub fn start13(&mut self, psk: Option<&[u8]>, extra: &[u8]) -> Result<(), Error> {
        let extensions = [self.extensions13(), extra.to_vec()].concat();
        self.say(&self.server_hello(0x1303, &extensions))?;
        self.keys13(psk);
        Ok(())
    }

    pub fn keys13(&mut self, psk: Option<&[u8]>) {
        let share = self.hello.shares[&29][..].try_into().unwrap();
        let shared = x25519::shared_secret(&SERVER_SHARE, &share).unwrap();
        let early = hkdf_extract(HASH, &[0; 32], psk.unwrap_or(&[0; 32]));
        self.secret = hkdf_extract(HASH, &expand(&early, "derived", &HASH.digest(b""), 32), &shared).to_vec();
        self.server_secret = expand(&self.secret, "s hs traffic", &self.digest(), 32);
        self.client_secret = expand(&self.secret, "c hs traffic", &self.digest(), 32);
        self.write = Some(Keys::tls13(&self.server_secret));
        self.read = Some(Keys::tls13(&self.client_secret));
    }

    pub fn certificate13(&self) -> Vec<u8> {
        let entries = ["sitio.pem", "intermedia.pem"].map(|name| [vec24(&pem(name)), vec16(&[])].concat());
        message(11, &[vec![0], vec24(&entries.concat())].concat())
    }

    pub fn signed_content(&self) -> Vec<u8> {
        [&[b' '; 64][..], b"TLS 1.3, server CertificateVerify\0", &self.digest()].concat()
    }

    pub fn certificate_verify(&self) -> Vec<u8> {
        message(15, &[&[4, 3][..], &vec16(&ecdsa(&self.signed_content()))].concat())
    }

    pub fn finished13(&self) -> Vec<u8> {
        let key = expand(&self.server_secret, "finished", b"", 32);
        message(20, &Hmac::mac(HASH, &key, &[&self.digest()]))
    }

    /// Las claves definitivas. Hay que llamarlo tras apuntar el `Finished` propio.
    pub fn switch13(&mut self) {
        self.secret = hkdf_extract(HASH, &expand(&self.secret, "derived", &HASH.digest(b""), 32), &[0; 32]).to_vec();
        self.server_secret = expand(&self.secret, "s ap traffic", &self.digest(), 32);
        let next_client = expand(&self.secret, "c ap traffic", &self.digest(), 32);
        self.write = Some(Keys::tls13(&self.server_secret));
        // Lo que ha contestado el cliente: el aviso de compatibilidad en claro y su `Finished`.
        let output = self.client.take_output();
        let mut read = self.read.take().unwrap();
        for wire in split_records(&output).into_iter().filter(|wire| wire[0] != 20) {
            let (kind, data) = read.open(wire);
            assert_eq!(kind, 22);
            if data[0] == 20 {
                let key = expand(&self.client_secret, "finished", b"", 32);
                assert_eq!(data[4..], Hmac::mac(HASH, &key, &[&self.digest()])[..]);
            }
            self.transcript.extend_from_slice(&data);
        }
        self.client_secret = next_client;
        self.read = Some(Keys::tls13(&self.client_secret));
    }

    /// El saludo entero, sin errores.
    pub fn handshake13(&mut self) {
        self.start13(None, &[]).unwrap();
        self.say(&message(8, &[0, 0])).unwrap();
        self.say(&self.certificate13()).unwrap();
        self.say(&self.certificate_verify()).unwrap();
        self.say(&self.finished13()).unwrap();
        self.switch13();
        assert!(self.client.is_connected());
    }

    // ---- TLS 1.2 ----

    pub fn certificate12(&self) -> Vec<u8> {
        let list = ["sitio.pem", "intermedia.pem"].map(|name| vec24(&pem(name)));
        message(11, &vec24(&list.concat()))
    }

    /// Los parámetros del intercambio con X25519, sin firmar.
    pub fn parameters12(&self) -> Vec<u8> {
        [&[3, 0, 29][..], &vec8(&x25519::public_key(&SERVER_SHARE))].concat()
    }

    pub fn key_exchange12(&self, parameters: &[u8]) -> Vec<u8> {
        let signed = [&self.hello.random[..], &self.server_random, parameters].concat();
        message(12, &[parameters, &[4, 3], &vec16(&ecdsa(&signed))].concat())
    }

    /// Lee la respuesta del cliente y calcula las claves.
    pub fn switch12(&mut self, extended: bool) {
        let output = self.client.take_output();
        let records = split_records(&output);
        assert_eq!(records.len(), 3, "clave, aviso y final");
        self.transcript.extend_from_slice(&records[0][5..]);
        let share = records[0][records[0].len() - 32..].try_into().unwrap();
        let shared = x25519::shared_secret(&SERVER_SHARE, &share).unwrap();
        self.secret = vec![0; 48];
        let client_random = self.hello.random.clone();
        if extended {
            tls12_prf(HASH, &shared, b"extended master secret", &[&self.digest()], &mut self.secret);
        } else {
            let seed: [&[u8]; 2] = [&client_random, &self.server_random];
            tls12_prf(HASH, &shared, b"master secret", &seed, &mut self.secret);
        }
        let mut block = [0; 88];
        tls12_prf(HASH, &self.secret, b"key expansion", &[&self.server_random, &client_random], &mut block);
        let mut read = Keys::new(&block[..32], &block[64..76], false);
        self.write = Some(Keys::new(&block[32..64], &block[76..], false));
        let (kind, finished) = read.open(records[2]);
        assert_eq!((kind, &finished[4..]), (22, &self.verify_data12(b"client finished")[..]));
        self.transcript.extend_from_slice(&finished);
        self.read = Some(read);
    }

    pub fn verify_data12(&self, label: &[u8]) -> [u8; 12] {
        let mut out = [0; 12];
        tls12_prf(HASH, &self.secret, label, &[&self.digest()], &mut out);
        out
    }

    /// Hasta el `ServerHelloDone`, con el que el cliente contesta.
    pub fn start12(&mut self, extensions: &[u8]) -> Result<(), Error> {
        self.say(&self.server_hello(0xcca9, extensions))?;
        self.say(&self.certificate12())?;
        self.say(&self.key_exchange12(&self.parameters12()))?;
        self.say(&message(14, &[]))
    }

    /// El saludo entero, sin errores.
    pub fn handshake12(&mut self) {
        self.start12(&extension(23, &[])).unwrap();
        self.switch12(true);
        self.raw(&record(20, &[1])).unwrap();
        self.say(&message(20, &self.verify_data12(b"server finished"))).unwrap();
        assert!(self.client.is_connected());
    }
}

/// El aviso con el que se rechaza algo.
pub fn alert(result: Result<(), Error>) -> Alert {
    match result {
        Err(Error::Protocol { alert, .. }) => alert,
        other => panic!("se esperaba un error de protocolo: {other:?}"),
    }
}
