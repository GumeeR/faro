//! El saludo de TLS 1.3 y lo que puede pasar después (RFC 8446, 4).

use std::sync::Arc;

use faro_crypto::constant_time_eq;
use faro_crypto::hash::{Digest, HashAlgorithm, Hasher};

use super::{ConnectionInfo, Core, unexpected};
use crate::codec::{Reader, handshake_message};
use crate::error::{Alert, Error};
use crate::hello::{Offer, ServerHello, extension, kind, read_alpn, unsupported};
use crate::kx::Group;
use crate::record::Message;
use crate::schedule::{Schedule, expand_secret, finished_mac, next_traffic_secret, traffic_cipher};
use crate::scheme;
use crate::session::Session;
use crate::suite::{CipherSuite, Version};
use crate::time::UnixTime;
use crate::x509::Certificate;

/// Lo siguiente que tiene que mandar el servidor. El orden es fijo, y saltarse un paso (el certificado, por ejemplo) es un error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    EncryptedExtensions,
    CertificateOrRequest,
    Certificate,
    CertificateVerify,
    Finished,
}

pub(super) struct Handshake {
    expect: Expect,
    suite: CipherSuite,
    group: Group,
    transcript: Hasher,
    schedule: Schedule,
    client_secret: Digest,
    server_secret: Digest,
    alpn: Option<String>,
    resumed: bool,
    /// El servidor quiere que el navegador se identifique.
    certificate_requested: bool,
    chain: Arc<[Certificate]>,
}

fn illegal(detail: &'static str) -> Error {
    Error::protocol(Alert::ILLEGAL_PARAMETER, detail)
}

impl Handshake {
    /// El servidor ya ha elegido: se calcula el secreto y desde aquí todo va cifrado.
    pub(super) fn new(
        core: &mut Core,
        offer: &mut Offer,
        hello: &ServerHello,
        message: &Message,
    ) -> Result<Handshake, Error> {
        let (mut share, mut psk_index) = (None, None);
        for (kind, body) in &hello.extensions {
            let mut body = *body;
            match *kind {
                extension::SUPPORTED_VERSIONS => continue,
                extension::KEY_SHARE => share = Some((body.u16()?, body.vec16()?)),
                extension::PRE_SHARED_KEY if offer.session.is_some() => psk_index = Some(body.u16()?),
                _ => return Err(unsupported()),
            }
            body.finish()?;
        }
        let (code, peer) =
            share.ok_or(Error::protocol(Alert::MISSING_EXTENSION, "el servidor no manda su parte de la clave"))?;
        let own = offer
            .shares
            .iter()
            .find(|share| share.group().code() == code)
            .ok_or_else(|| illegal("el servidor usa una curva de la que no tiene la otra mitad"))?;
        let shared = own.finish(peer)?;

        let hash = hello.suite.hash();
        let session = match psk_index {
            None => None,
            Some(0) => offer.session.take().filter(|session| session.suite.hash() == hash),
            Some(_) => None,
        };
        if psk_index.is_some() && session.is_none() {
            return Err(illegal("el servidor continúa una sesión que no se le ha ofrecido"));
        }
        let mut transcript = match offer.retry.take() {
            Some((transcript, _)) => {
                let mut transcript = transcript;
                transcript.update(&offer.message);
                transcript
            }
            None => {
                // Es el único momento en el que se manda: con el saludo repetido, ya ha salido.
                core.send_change_cipher_spec()?;
                let mut transcript = Hasher::new(hash);
                transcript.update(&offer.message);
                transcript
            }
        };
        transcript.update(&message.raw);

        let mut schedule = Schedule::new(hash, session.as_ref().map(|s| &s.psk[..]));
        schedule.advance(Some(&shared));
        let digest = transcript.clone().finish();
        let client_secret = schedule.derive("c hs traffic", &digest);
        let server_secret = schedule.derive("s hs traffic", &digest);
        core.change_read_cipher(traffic_cipher(hello.suite, &server_secret))?;
        core.writer.set_cipher(traffic_cipher(hello.suite, &client_secret));
        Ok(Handshake {
            expect: Expect::EncryptedExtensions,
            suite: hello.suite,
            group: own.group(),
            transcript,
            schedule,
            client_secret,
            server_secret,
            alpn: None,
            resumed: session.is_some(),
            certificate_requested: false,
            chain: session.map_or_else(|| Arc::new([]) as Arc<[_]>, |session| session.chain),
        })
    }

    /// Procesa un mensaje. Devuelve la conexión cuando el saludo ha acabado.
    pub(super) fn handle(&mut self, core: &mut Core, message: &Message) -> Result<Option<Connection>, Error> {
        let mut body = Reader::new(message.body());
        self.expect = match (self.expect, message.kind()) {
            (Expect::EncryptedExtensions, kind::ENCRYPTED_EXTENSIONS) => {
                self.read_extensions(core, body)?;
                // Al reanudar no hay certificado: la clave de la sesión anterior ya demuestra quién es.
                if self.resumed { Expect::Finished } else { Expect::CertificateOrRequest }
            }
            (Expect::CertificateOrRequest, kind::CERTIFICATE_REQUEST) => {
                if !body.vec8()?.is_empty() {
                    return Err(illegal("el servidor pide un certificado con una etiqueta que no toca"));
                }
                let extensions = body.extensions()?;
                body.finish()?;
                if extensions.iter().all(|(kind, _)| *kind != extension::SIGNATURE_ALGORITHMS) {
                    return Err(Error::protocol(
                        Alert::MISSING_EXTENSION,
                        "el servidor pide un certificado sin decir de qué tipo",
                    ));
                }
                self.certificate_requested = true;
                Expect::Certificate
            }
            (Expect::CertificateOrRequest | Expect::Certificate, kind::CERTIFICATE) => {
                self.chain = read_certificates(core, body)?.into();
                Expect::CertificateVerify
            }
            (Expect::CertificateVerify, kind::CERTIFICATE_VERIFY) => {
                let (scheme, signature) = (body.u16()?, body.vec16()?);
                body.finish()?;
                self.verify_signature(scheme, signature)?;
                Expect::Finished
            }
            (Expect::Finished, kind::FINISHED) => {
                let expected = finished_mac(self.suite.hash(), &self.server_secret, &self.transcript.clone().finish());
                if !constant_time_eq(&expected, message.body()) {
                    return Err(Error::protocol(
                        Alert::DECRYPT_ERROR,
                        "alguien ha alterado el comienzo de la conversación",
                    ));
                }
                self.transcript.update(&message.raw);
                return self.finish(core).map(Some);
            }
            _ => return Err(unexpected()),
        };
        self.transcript.update(&message.raw);
        Ok(None)
    }

    fn read_extensions(&mut self, core: &Core, mut body: Reader) -> Result<(), Error> {
        let extensions = body.extensions()?;
        body.finish()?;
        for (kind, value) in extensions {
            match kind {
                extension::ALPN => self.alpn = Some(read_alpn(value, &core.config)?),
                // Dice que ha usado el nombre, y viene vacía.
                extension::SERVER_NAME => value.finish()?,
                // Sus preferencias para la próxima vez.
                extension::SUPPORTED_GROUPS => {}
                extension::KEY_SHARE
                | extension::PRE_SHARED_KEY
                | extension::SUPPORTED_VERSIONS
                | extension::SIGNATURE_ALGORITHMS
                | extension::COOKIE => return Err(illegal("el servidor manda una extensión donde no va")),
                _ => return Err(unsupported()),
            }
        }
        Ok(())
    }

    /// La firma cubre todo lo hablado hasta el certificado: no se puede reutilizar en otra conexión.
    fn verify_signature(&self, scheme: u16, signature: &[u8]) -> Result<(), Error> {
        let digest = self.transcript.clone().finish();
        let content = [&[b' '; 64][..], b"TLS 1.3, server CertificateVerify\0", &digest].concat();
        let leaf = self.chain.first().expect("la cadena comprobada nunca está vacía");
        scheme::verify(scheme, Version::Tls13, leaf.public_key(), &content, signature)
    }

    /// El servidor ha demostrado quién es: se contesta y se pasa a las claves definitivas.
    fn finish(&mut self, core: &mut Core) -> Result<Connection, Error> {
        let hash = self.suite.hash();
        self.schedule.advance(None);
        let digest = self.transcript.clone().finish();
        let write_secret = self.schedule.derive("c ap traffic", &digest);
        let read_secret = self.schedule.derive("s ap traffic", &digest);
        core.change_read_cipher(traffic_cipher(self.suite, &read_secret))?;

        if self.certificate_requested {
            // Una lista vacía: el navegador no tiene con qué identificarse, y el servidor decide si le vale.
            let message = handshake_message(kind::CERTIFICATE, |out| out.extend_from_slice(&[0; 4]));
            self.transcript.update(&message);
            core.send_handshake(&message)?;
        }
        let mac = finished_mac(hash, &self.client_secret, &self.transcript.clone().finish());
        let message = handshake_message(kind::FINISHED, |out| out.extend_from_slice(&mac));
        self.transcript.update(&message);
        core.send_handshake(&message)?;
        core.writer.set_cipher(traffic_cipher(self.suite, &write_secret));

        let resumption_secret = self.schedule.derive("res master", &self.transcript.clone().finish());
        core.connected(ConnectionInfo {
            version: Version::Tls13,
            suite: self.suite,
            group: self.group,
            alpn: self.alpn.take(),
            resumed: self.resumed,
            certificates: self.chain.clone(),
        });
        Ok(Connection { suite: self.suite, read_secret, write_secret, resumption_secret, chain: self.chain.clone() })
    }
}

fn read_certificates(core: &Core, mut body: Reader) -> Result<Vec<Certificate>, Error> {
    if !body.vec8()?.is_empty() {
        return Err(illegal("el certificado del servidor contesta a una petición que no existe"));
    }
    let mut list = Reader::new(body.vec24()?);
    body.finish()?;
    let mut certificates = Vec::new();
    while !list.is_empty() {
        certificates.push(list.vec24()?);
        // No se ha pedido ninguna (ni OCSP ni transparencia), así que no puede haberlas.
        if !list.extensions()?.is_empty() {
            return Err(unsupported());
        }
    }
    core.verify_chain(&certificates)
}

/// Una conexión abierta.
pub(super) struct Connection {
    suite: CipherSuite,
    read_secret: Digest,
    write_secret: Digest,
    resumption_secret: Digest,
    chain: Arc<[Certificate]>,
}

impl Connection {
    fn hash(&self) -> HashAlgorithm {
        self.suite.hash()
    }

    pub(super) fn handle(&mut self, core: &mut Core, message: &Message) -> Result<(), Error> {
        let mut body = Reader::new(message.body());
        match message.kind() {
            kind::NEW_SESSION_TICKET => self.store_ticket(core, body),
            kind::KEY_UPDATE => {
                let requested = match body.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(illegal("el servidor cambia de clave de una forma que no existe")),
                };
                body.finish()?;
                self.read_secret = next_traffic_secret(self.hash(), &self.read_secret);
                core.change_read_cipher(traffic_cipher(self.suite, &self.read_secret))?;
                if requested { self.update_write_key(core) } else { Ok(()) }
            }
            _ => Err(unexpected()),
        }
    }

    /// Avisa de que lo siguiente va con otra clave y la cambia.
    pub(super) fn update_write_key(&mut self, core: &mut Core) -> Result<(), Error> {
        core.send_handshake(&handshake_message(kind::KEY_UPDATE, |out| out.push(0)))?;
        self.write_secret = next_traffic_secret(self.hash(), &self.write_secret);
        core.writer.set_cipher(traffic_cipher(self.suite, &self.write_secret));
        Ok(())
    }

    /// Un pase para la próxima conexión (4.6.1).
    fn store_ticket(&self, core: &Core, mut body: Reader) -> Result<(), Error> {
        const WEEK: u32 = 7 * 24 * 3600;
        let (lifetime, age_add) = (body.u32()?, body.u32()?);
        let (nonce, ticket) = (body.vec8()?, body.vec16()?);
        body.extensions()?;
        body.finish()?;
        if ticket.is_empty() {
            return Err(Error::protocol(Alert::DECODE_ERROR, "el servidor manda un pase vacío"));
        }
        let Some(store) = &core.config.sessions else { return Ok(()) };
        // El certificado no se vuelve a ver al reanudar: el pase no puede valer cuando ya no valga él.
        let ticket_end = UnixTime(core.now.0.saturating_add(i64::from(lifetime.min(WEEK))));
        let expires_at = self.chain.iter().map(Certificate::not_after).fold(ticket_end, UnixTime::min);
        if expires_at > core.now {
            let session = Session {
                suite: self.suite,
                psk: expand_secret(self.hash(), &self.resumption_secret, "resumption", nonce),
                ticket: ticket.to_vec(),
                age_add,
                received_at: core.now,
                expires_at,
                chain: self.chain.clone(),
            };
            store.add(&core.name, session);
        }
        Ok(())
    }
}
