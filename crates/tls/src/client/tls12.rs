//! El saludo de TLS 1.2 con claves efímeras (RFC 5246 y RFC 8422).
//!
//! Aún lo usan muchos servidores. Se admite la parte que sigue siendo segura: intercambio ECDHE, cifrado con autenticación, resúmenes SHA-2 y
//! secreto maestro extendido si el servidor lo conoce. Ni renegociación ni reanudación.

use std::sync::Arc;

use faro_crypto::constant_time_eq;
use faro_crypto::hash::Hasher;
use faro_crypto::kdf::tls12_prf;

use super::{ConnectionInfo, Core, unexpected};
use crate::codec::{Reader, handshake_message, with_length};
use crate::error::{Alert, Error};
use crate::hello::{Offer, ServerHello, extension, kind, read_alpn, unsupported};
use crate::kx::{Group, KeyShare};
use crate::record::{Message, RecordCipher};
use crate::scheme;
use crate::suite::{Authentication, CipherSuite, Version};
use crate::x509::{Certificate, PublicKey};

const VERIFY_LEN: usize = 12;

/// Lo siguiente que tiene que mandar el servidor.
enum Expect {
    Certificate,
    ServerKeyExchange,
    /// Con la curva elegida y su mitad de la clave.
    RequestOrDone {
        share: KeyShare,
        peer: Vec<u8>,
        requested: bool,
    },
    ChangeCipherSpec {
        cipher: Box<RecordCipher>,
        group: Group,
    },
    Finished {
        group: Group,
    },
}

pub(super) struct Handshake {
    expect: Expect,
    suite: CipherSuite,
    client_random: [u8; 32],
    server_random: [u8; 32],
    transcript: Hasher,
    extended_master_secret: bool,
    master: [u8; 48],
    alpn: Option<String>,
    chain: Arc<[Certificate]>,
}

impl Handshake {
    pub(super) fn new(core: &Core, offer: &Offer, hello: &ServerHello, message: &Message) -> Result<Handshake, Error> {
        let (mut alpn, mut extended_master_secret) = (None, false);
        for (kind, value) in &hello.extensions {
            let mut value = *value;
            match *kind {
                extension::ALPN => alpn = Some(read_alpn(value, &core.config)?),
                extension::EXTENDED_MASTER_SECRET => {
                    value.finish()?;
                    extended_master_secret = true;
                }
                extension::SERVER_NAME => value.finish()?,
                extension::RENEGOTIATION_INFO => {
                    // En la primera negociación tiene que estar vacía. Si no, alguien ha empalmado esta conexión con otra.
                    if !value.vec8()?.is_empty() || !value.is_empty() {
                        return Err(Error::protocol(
                            Alert::HANDSHAKE_FAILURE,
                            "alguien intenta empalmar esta conexión con otra anterior",
                        ));
                    }
                }
                // Informativas; hay servidores que devuelven la segunda aunque no deban.
                extension::EC_POINT_FORMATS | extension::SUPPORTED_GROUPS => {}
                _ => return Err(unsupported()),
            }
        }
        let mut transcript = Hasher::new(hello.suite.hash());
        transcript.update(&offer.message);
        transcript.update(&message.raw);
        Ok(Handshake {
            expect: Expect::Certificate,
            suite: hello.suite,
            client_random: offer.random,
            server_random: hello.random,
            transcript,
            extended_master_secret,
            master: [0; 48],
            alpn,
            chain: Arc::new([]),
        })
    }

    /// Procesa un mensaje. Devuelve `true` cuando el saludo ha acabado.
    pub(super) fn handle(&mut self, core: &mut Core, message: &Message) -> Result<bool, Error> {
        let mut body = Reader::new(message.body());
        match (&mut self.expect, message.kind()) {
            // Puede llegar en cualquier momento, no cuenta en la transcripción y no hay nada que renegociar todavía.
            (_, kind::HELLO_REQUEST) if message.body().is_empty() && !core.reader.has_cipher() => return Ok(false),
            (Expect::Certificate, kind::CERTIFICATE) => {
                let mut list = Reader::new(body.vec24()?);
                body.finish()?;
                let mut certificates = Vec::new();
                while !list.is_empty() {
                    certificates.push(list.vec24()?);
                }
                self.chain = core.verify_chain(&certificates)?.into();
                self.check_key_type()?;
                self.expect = Expect::ServerKeyExchange;
            }
            (Expect::ServerKeyExchange, kind::SERVER_KEY_EXCHANGE) => {
                self.expect = self.read_key_exchange(core, body)?;
            }
            (Expect::RequestOrDone { requested, .. }, kind::CERTIFICATE_REQUEST) if !*requested => {
                // Tipos de clave, firmas y autoridades: da igual, porque no hay certificado que presentar.
                body.vec8()?;
                body.vec16()?;
                body.vec16()?;
                body.finish()?;
                *requested = true;
            }
            (Expect::RequestOrDone { share, peer, requested }, kind::SERVER_HELLO_DONE) => {
                body.finish()?;
                let (secret, public, group) = (share.finish(peer)?, share.public().to_vec(), share.group());
                let requested = *requested;
                self.transcript.update(&message.raw);
                self.reply(core, &secret, &public, group, requested)?;
                return Ok(false);
            }
            (Expect::Finished { group }, kind::FINISHED) => {
                let group = *group;
                let expected = self.verify_data(b"server finished");
                if !constant_time_eq(&expected, message.body()) {
                    return Err(Error::protocol(
                        Alert::DECRYPT_ERROR,
                        "alguien ha alterado el comienzo de la conversación",
                    ));
                }
                if !core.joiner.is_empty() {
                    return Err(unexpected());
                }
                core.connected(ConnectionInfo {
                    version: Version::Tls12,
                    suite: self.suite,
                    group,
                    alpn: self.alpn.take(),
                    resumed: false,
                    certificates: self.chain.clone(),
                });
                return Ok(true);
            }
            _ => return Err(unexpected()),
        }
        self.transcript.update(&message.raw);
        Ok(false)
    }

    /// El servidor empieza a cifrar. Solo se admite justo cuando toca: adelantarlo hizo posible descifrarlo todo en 2014 (CCS Injection).
    pub(super) fn change_cipher_spec(&mut self, core: &mut Core) -> Result<(), Error> {
        let Expect::ChangeCipherSpec { group, .. } = self.expect else { return Err(unexpected()) };
        let previous = std::mem::replace(&mut self.expect, Expect::Finished { group });
        if let Expect::ChangeCipherSpec { cipher, .. } = previous {
            core.change_read_cipher(*cipher)?;
        }
        Ok(())
    }

    fn leaf_key(&self) -> &PublicKey {
        self.chain.first().expect("la cadena comprobada nunca está vacía").public_key()
    }

    fn check_key_type(&self) -> Result<(), Error> {
        let fits = match self.suite.authentication() {
            Authentication::Any => true,
            Authentication::Rsa => matches!(self.leaf_key(), PublicKey::Rsa(_)),
            Authentication::Ecdsa => matches!(self.leaf_key(), PublicKey::Nist(..) | PublicKey::Ed25519(_)),
        };
        if fits {
            return Ok(());
        }
        Err(Error::protocol(
            Alert::ILLEGAL_PARAMETER,
            "la clave del certificado no es del tipo que exige el cifrado elegido",
        ))
    }

    /// La curva y la clave efímera del servidor, firmadas con la clave del certificado.
    fn read_key_exchange(&self, core: &mut Core, mut body: Reader) -> Result<Expect, Error> {
        let kind = body.u8()?;
        let code = body.u16()?;
        let peer = body.vec8()?.to_vec();
        let (scheme, signature) = (body.u16()?, body.vec16()?);
        body.finish()?;
        // 3 es «curva con nombre»: las que se describen con sus parámetros permiten colar una débil.
        let group = Group::from_code(code)
            .filter(|group| kind == 3 && core.config.groups_for(Version::Tls12).any(|g| g == *group))
            .ok_or(Error::protocol(Alert::ILLEGAL_PARAMETER, "el servidor usa una curva que no se le ha ofrecido"))?;
        let mut signed = [self.client_random, self.server_random].concat();
        signed.push(kind);
        signed.extend_from_slice(&code.to_be_bytes());
        with_length::<1>(&mut signed, |out| out.extend_from_slice(&peer));
        scheme::verify(scheme, Version::Tls12, self.leaf_key(), &signed, signature)?;
        Ok(Expect::RequestOrDone { share: KeyShare::generate(group, &mut *core.random)?, peer, requested: false })
    }

    /// La respuesta entera: la clave efímera propia, el aviso de que se empieza a cifrar y el `Finished`.
    fn reply(
        &mut self,
        core: &mut Core,
        secret: &[u8],
        public: &[u8],
        group: Group,
        certificate_requested: bool,
    ) -> Result<(), Error> {
        if certificate_requested {
            let message = handshake_message(kind::CERTIFICATE, |out| out.extend_from_slice(&[0; 3]));
            self.transcript.update(&message);
            core.send_handshake(&message)?;
        }
        let message = handshake_message(kind::CLIENT_KEY_EXCHANGE, |out| {
            with_length::<1>(out, |out| out.extend_from_slice(public));
        });
        self.transcript.update(&message);
        core.send_handshake(&message)?;

        let hash = self.suite.hash();
        if self.extended_master_secret {
            // Atado a toda la conversación (RFC 7627): sin esto, dos conexiones distintas pueden acabar con el mismo secreto.
            let digest = self.transcript.clone().finish();
            tls12_prf(hash, secret, b"extended master secret", &[&digest], &mut self.master);
        } else {
            let seed: [&[u8]; 2] = [&self.client_random, &self.server_random];
            tls12_prf(hash, secret, b"master secret", &seed, &mut self.master);
        }
        let (key_len, iv_len) = (self.suite.aead().key_len(), self.suite.tls12_iv_len());
        let mut block = vec![0; 2 * (key_len + iv_len)];
        tls12_prf(hash, &self.master, b"key expansion", &[&self.server_random, &self.client_random], &mut block);
        let (keys, ivs) = block.split_at(2 * key_len);
        let (client_key, server_key) = keys.split_at(key_len);
        let (client_iv, server_iv) = ivs.split_at(iv_len);

        core.send_change_cipher_spec()?;
        core.writer.set_cipher(RecordCipher::new(self.suite, client_key, client_iv));
        let verify_data = self.verify_data(b"client finished");
        let message = handshake_message(kind::FINISHED, |out| out.extend_from_slice(&verify_data));
        self.transcript.update(&message);
        core.send_handshake(&message)?;
        let cipher = Box::new(RecordCipher::new(self.suite, server_key, server_iv));
        self.expect = Expect::ChangeCipherSpec { cipher, group };
        Ok(())
    }

    fn verify_data(&self, label: &[u8]) -> [u8; VERIFY_LEN] {
        let mut out = [0; VERIFY_LEN];
        tls12_prf(self.suite.hash(), &self.master, label, &[&self.transcript.clone().finish()], &mut out);
        out
    }
}
