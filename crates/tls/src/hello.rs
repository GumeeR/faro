//! El primer mensaje de cada parte: lo que ofrece el navegador y lo que elige el servidor (RFC 8446, 4.1).

use faro_crypto::Random;
use faro_crypto::hash::Hasher;

use crate::codec::{Reader, handshake_message, with_length};
use crate::config::Config;
use crate::error::{Alert, Error};
use crate::kx::{Group, KeyShare};
use crate::schedule::{Schedule, finished_mac};
use crate::scheme;
use crate::session::Session;
use crate::suite::{CipherSuite, Version};
use crate::time::UnixTime;
use crate::x509::ServerName;

/// Tipos de mensaje.
pub(crate) mod kind {
    pub(crate) const HELLO_REQUEST: u8 = 0;
    pub(crate) const CLIENT_HELLO: u8 = 1;
    pub(crate) const SERVER_HELLO: u8 = 2;
    pub(crate) const NEW_SESSION_TICKET: u8 = 4;
    pub(crate) const ENCRYPTED_EXTENSIONS: u8 = 8;
    pub(crate) const CERTIFICATE: u8 = 11;
    pub(crate) const SERVER_KEY_EXCHANGE: u8 = 12;
    pub(crate) const CERTIFICATE_REQUEST: u8 = 13;
    pub(crate) const SERVER_HELLO_DONE: u8 = 14;
    pub(crate) const CERTIFICATE_VERIFY: u8 = 15;
    pub(crate) const CLIENT_KEY_EXCHANGE: u8 = 16;
    pub(crate) const FINISHED: u8 = 20;
    pub(crate) const KEY_UPDATE: u8 = 24;
    /// No viaja: representa en la transcripción al primer saludo cuando hay que repetirlo.
    pub(crate) const MESSAGE_HASH: u8 = 254;
}

/// Tipos de extensión.
pub(crate) mod extension {
    pub(crate) const SERVER_NAME: u16 = 0;
    pub(crate) const SUPPORTED_GROUPS: u16 = 10;
    pub(crate) const EC_POINT_FORMATS: u16 = 11;
    pub(crate) const SIGNATURE_ALGORITHMS: u16 = 13;
    pub(crate) const ALPN: u16 = 16;
    pub(crate) const EXTENDED_MASTER_SECRET: u16 = 23;
    pub(crate) const PRE_SHARED_KEY: u16 = 41;
    pub(crate) const SUPPORTED_VERSIONS: u16 = 43;
    pub(crate) const COOKIE: u16 = 44;
    pub(crate) const PSK_KEY_EXCHANGE_MODES: u16 = 45;
    pub(crate) const KEY_SHARE: u16 = 51;
    pub(crate) const RENEGOTIATION_INFO: u16 = 0xff01;
}

/// Lo que se ha ofrecido y hay que recordar hasta que conteste el servidor.
pub(crate) struct Offer {
    pub(crate) random: [u8; 32],
    /// Sin uso en TLS 1.3, pero hay aparatos intermedios que esperan verlo. El servidor tiene que devolverlo igual.
    pub(crate) session_id: Vec<u8>,
    pub(crate) shares: Vec<KeyShare>,
    pub(crate) session: Option<Session>,
    /// Lo que pide el servidor que se le repita.
    cookie: Vec<u8>,
    /// El mensaje, con su cabecera.
    pub(crate) message: Vec<u8>,
    /// La transcripción hasta ahora y el cifrado elegido, si el servidor ha pedido repetir el saludo.
    pub(crate) retry: Option<(Hasher, CipherSuite)>,
}

fn fill<const N: usize>(random: &mut dyn Random) -> Result<[u8; N], Error> {
    let mut out = [0; N];
    random.fill(&mut out).map_err(|_| Error::RandomUnavailable)?;
    Ok(out)
}

impl Offer {
    pub(crate) fn new(
        config: &Config,
        name: &ServerName,
        session: Option<Session>,
        now: UnixTime,
        random: &mut dyn Random,
    ) -> Result<Offer, Error> {
        let client_random = fill(random)?;
        let (mut session_id, mut shares) = (Vec::new(), Vec::new());
        if config.accepts(Version::Tls13) {
            session_id = fill::<32>(random)?.to_vec();
            let first = config.groups.first().copied();
            if let Some(group) = first {
                shares.push(KeyShare::generate(group, random)?);
            }
            // Si el servidor no conoce el híbrido, que no haga falta otra vuelta.
            if first == Some(Group::X25519MlKem768) && config.groups.contains(&Group::X25519) {
                shares.push(KeyShare::generate(Group::X25519, random)?);
            }
        }
        let mut offer = Offer {
            random: client_random,
            session_id,
            shares,
            session,
            cookie: Vec::new(),
            message: Vec::new(),
            retry: None,
        };
        offer.write(config, name, now);
        Ok(offer)
    }

    /// Rehace el saludo como pide un `HelloRetryRequest` (RFC 8446, 4.1.4).
    pub(crate) fn retry(
        &mut self,
        config: &Config,
        name: &ServerName,
        now: UnixTime,
        request: &ServerHello,
        raw: &[u8],
        random: &mut dyn Random,
    ) -> Result<(), Error> {
        let illegal = |detail| Error::protocol(Alert::ILLEGAL_PARAMETER, detail);
        let mut group = None;
        for (kind, body) in &request.extensions {
            let mut body = *body;
            match *kind {
                extension::SUPPORTED_VERSIONS => continue,
                extension::KEY_SHARE => group = Some(body.u16()?),
                extension::COOKIE => self.cookie = body.vec16()?.to_vec(),
                _ => return Err(unsupported()),
            }
            body.finish()?;
        }
        if let Some(code) = group {
            // Tiene que ser uno de los que se conocen y del que no se haya mandado ya la clave.
            let group = config
                .groups
                .iter()
                .copied()
                .find(|g| g.code() == code && self.shares.iter().all(|share| share.group() != *g))
                .ok_or_else(|| illegal("el servidor pide una curva que no se le ha ofrecido"))?;
            self.shares = vec![KeyShare::generate(group, random)?];
        } else if self.cookie.is_empty() {
            return Err(illegal("el servidor pide repetir el saludo sin decir qué cambiar"));
        }
        let suite = request.suite;
        let hash = suite.hash();
        // El primer saludo queda resumido en un mensaje ficticio: así el servidor no tiene que recordarlo.
        let mut transcript = Hasher::new(hash);
        let digest = hash.digest(&self.message);
        transcript.update(&handshake_message(kind::MESSAGE_HASH, |out| out.extend_from_slice(&digest)));
        transcript.update(raw);
        self.retry = Some((transcript, suite));
        // La sesión anterior solo sirve si usa el mismo resumen que el cifrado elegido.
        self.session = self.session.take().filter(|session| session.suite.hash() == hash);
        self.write(config, name, now);
        Ok(())
    }

    /// Escribe el mensaje. El orden y el contenido no son secretos; lo único que importa es que `pre_shared_key` vaya al final.
    fn write(&mut self, config: &Config, name: &ServerName, now: UnixTime) {
        let tls13 = config.accepts(Version::Tls13);
        let tls12 = config.accepts(Version::Tls12);
        let mut message = handshake_message(kind::CLIENT_HELLO, |out| {
            out.extend_from_slice(&Version::Tls12.code().to_be_bytes());
            out.extend_from_slice(&self.random);
            with_length::<1>(out, |out| out.extend_from_slice(&self.session_id));
            with_length::<2>(out, |out| {
                config.offered_suites().for_each(|suite| out.extend_from_slice(&suite.code().to_be_bytes()));
            });
            // Sin compresión: mezclada con el cifrado delata el contenido.
            out.extend_from_slice(&[1, 0]);
            with_length::<2>(out, |out| {
                let mut add = |kind: u16, body: &dyn Fn(&mut Vec<u8>)| {
                    out.extend_from_slice(&kind.to_be_bytes());
                    with_length::<2>(out, |out| body(out));
                };
                if let ServerName::Dns(name) = name {
                    add(extension::SERVER_NAME, &|out| {
                        with_length::<2>(out, |out| {
                            out.push(0);
                            with_length::<2>(out, |out| out.extend_from_slice(name.as_str().as_bytes()));
                        });
                    });
                }
                let highest = if tls13 { Version::Tls13 } else { Version::Tls12 };
                add(extension::SUPPORTED_GROUPS, &|out| {
                    write_codes::<2>(out, config.groups_for(highest).map(Group::code));
                });
                add(extension::SIGNATURE_ALGORITHMS, &|out| {
                    write_codes::<2>(out, scheme::OFFERED.into_iter());
                });
                if !config.alpn.is_empty() {
                    add(extension::ALPN, &|out| {
                        with_length::<2>(out, |out| {
                            for protocol in &config.alpn {
                                with_length::<1>(out, |out| out.extend_from_slice(protocol.as_bytes()));
                            }
                        });
                    });
                }
                if tls12 {
                    // Solo puntos sin comprimir.
                    add(extension::EC_POINT_FORMATS, &|out| out.extend_from_slice(&[1, 0]));
                    add(extension::EXTENDED_MASTER_SECRET, &|_| {});
                    add(extension::RENEGOTIATION_INFO, &|out| out.push(0));
                }
                if tls13 {
                    let versions = [Version::Tls13, Version::Tls12];
                    add(extension::SUPPORTED_VERSIONS, &|out| {
                        write_codes::<1>(out, versions.into_iter().filter(|v| config.accepts(*v)).map(Version::code));
                    });
                    add(extension::KEY_SHARE, &|out| {
                        with_length::<2>(out, |out| {
                            for share in &self.shares {
                                out.extend_from_slice(&share.group().code().to_be_bytes());
                                with_length::<2>(out, |out| out.extend_from_slice(share.public()));
                            }
                        });
                    });
                    // Reanudar siempre con un intercambio nuevo: así, robar el pase no descifra nada.
                    add(extension::PSK_KEY_EXCHANGE_MODES, &|out| out.extend_from_slice(&[1, 1]));
                    if !self.cookie.is_empty() {
                        add(extension::COOKIE, &|out| {
                            with_length::<2>(out, |out| out.extend_from_slice(&self.cookie));
                        });
                    }
                }
                if let Some(session) = &self.session {
                    add(extension::PRE_SHARED_KEY, &|out| {
                        with_length::<2>(out, |out| {
                            with_length::<2>(out, |out| out.extend_from_slice(&session.ticket));
                            let age = now.0.saturating_sub(session.received_at.0).saturating_mul(1000) as u32;
                            // Sumarle un número que solo conoce el servidor impide relacionar dos conexiones por la edad.
                            out.extend_from_slice(&age.wrapping_add(session.age_add).to_be_bytes());
                        });
                        with_length::<2>(out, |out| {
                            with_length::<1>(out, |out| {
                                out.extend_from_slice(&vec![0; session.suite.hash().output_len()])
                            });
                        });
                    });
                }
            });
        });
        if let Some(session) = &self.session {
            self.write_binder(session, &mut message);
        }
        self.message = message;
    }

    /// Demuestra que se tiene la clave de la sesión anterior, con un código sobre el saludo hasta justo antes del propio código.
    fn write_binder(&self, session: &Session, message: &mut [u8]) {
        let hash = session.suite.hash();
        let covered = message.len() - hash.output_len() - 3;
        let mut transcript = match &self.retry {
            Some((transcript, _)) => transcript.clone(),
            None => Hasher::new(hash),
        };
        transcript.update(&message[..covered]);
        let key = Schedule::new(hash, Some(&session.psk)).derive("res binder", &hash.digest(b""));
        let binder = finished_mac(hash, &key, &transcript.finish());
        message[covered + 3..].copy_from_slice(&binder);
    }
}

fn write_codes<const N: usize>(out: &mut Vec<u8>, codes: impl Iterator<Item = u16>) {
    with_length::<N>(out, |out| codes.for_each(|code| out.extend_from_slice(&code.to_be_bytes())));
}

pub(crate) fn unsupported() -> Error {
    Error::protocol(Alert::UNSUPPORTED_EXTENSION, "el servidor contesta a algo que no se le ha preguntado")
}

/// Lo que ha elegido el servidor.
pub(crate) struct ServerHello<'a> {
    pub(crate) random: [u8; 32],
    pub(crate) version: Version,
    pub(crate) suite: CipherSuite,
    /// En realidad es un `HelloRetryRequest`: pide que se repita el saludo.
    pub(crate) is_retry: bool,
    pub(crate) extensions: Vec<(u16, Reader<'a>)>,
}

/// El resumen SHA-256 de «HelloRetryRequest», que va en lugar del azar.
const RETRY_RANDOM: [u8; 32] = [
    0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8, 0x91, 0xc2, 0xa2, 0x11,
    0x16, 0x7a, 0xbb, 0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8, 0x33, 0x9c,
];

impl<'a> ServerHello<'a> {
    /// Lee el mensaje y comprueba que lo elegido es algo que se le había ofrecido.
    pub(crate) fn read(body: &'a [u8], offer: &Offer, config: &Config) -> Result<ServerHello<'a>, Error> {
        let illegal = |detail| Error::protocol(Alert::ILLEGAL_PARAMETER, detail);
        let bad_version =
            || Error::protocol(Alert::PROTOCOL_VERSION, "el servidor solo admite versiones antiguas e inseguras");
        let mut reader = Reader::new(body);
        let legacy_version = reader.u16()?;
        let random: [u8; 32] = reader.array()?;
        let session_id = reader.vec8()?;
        let code = reader.u16()?;
        let compression = reader.u8()?;
        // En TLS 1.2 la lista puede faltar entera.
        let extensions = if reader.is_empty() { Vec::new() } else { reader.extensions()? };
        reader.finish()?;

        let selected = extensions.iter().find(|(kind, _)| *kind == extension::SUPPORTED_VERSIONS);
        let version = match selected {
            None if legacy_version == Version::Tls12.code() => Version::Tls12,
            None => return Err(bad_version()),
            Some((_, body)) => {
                let mut body = *body;
                let version = body.u16()?;
                body.finish()?;
                // Por aquí solo se puede elegir la 1.3.
                if version != Version::Tls13.code() || legacy_version != Version::Tls12.code() {
                    return Err(illegal("el servidor elige una versión que no existe"));
                }
                Version::Tls13
            }
        };
        if !config.accepts(version) {
            return Err(match version {
                Version::Tls12 => bad_version(),
                Version::Tls13 => illegal("el servidor elige una versión que no se le ha ofrecido"),
            });
        }
        let is_retry = random == RETRY_RANDOM;
        if is_retry && (version == Version::Tls12 || offer.retry.is_some()) {
            return Err(Error::protocol(
                Alert::UNEXPECTED_MESSAGE,
                "el servidor pide repetir el saludo cuando no toca",
            ));
        }
        if version == Version::Tls12 && config.accepts(Version::Tls13) && random.ends_with(b"DOWNGRD\x01")
            || version == Version::Tls12 && random.ends_with(b"DOWNGRD\x00")
        {
            // El servidor firma este azar: si sabía hablar una versión mejor y aun así ha elegido esta, alguien ha tocado el saludo.
            return Err(illegal("alguien intenta que la conexión use una versión peor de la posible"));
        }
        let echoes = session_id == offer.session_id;
        if version == Version::Tls13 && !echoes || version == Version::Tls12 && echoes && !session_id.is_empty() {
            return Err(illegal("el servidor contesta a otra conexión"));
        }
        let suite = config
            .offered_suites()
            .find(|suite| suite.code() == code && suite.version() == version)
            .ok_or_else(|| illegal("el servidor elige un cifrado que no se le ha ofrecido"))?;
        if offer.retry.as_ref().is_some_and(|(_, before)| version != Version::Tls13 || *before != suite) {
            return Err(illegal("el servidor cambia de idea a mitad del saludo"));
        }
        if compression != 0 {
            return Err(illegal("el servidor quiere comprimir los datos cifrados"));
        }
        Ok(ServerHello { random, version, suite, is_retry, extensions })
    }
}

/// El protocolo elegido, que tiene que ser uno de los ofrecidos.
pub(crate) fn read_alpn(mut body: Reader, config: &Config) -> Result<String, Error> {
    if config.alpn.is_empty() {
        return Err(unsupported());
    }
    let mut list = Reader::new(body.vec16()?);
    body.finish()?;
    let chosen = list.vec8()?;
    list.finish()?;
    config
        .alpn
        .iter()
        .find(|p| p.as_bytes() == chosen)
        .cloned()
        .ok_or(Error::protocol(Alert::ILLEGAL_PARAMETER, "el servidor elige un protocolo que no se le ha ofrecido"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_crypto::hash::HashAlgorithm;

    #[test]
    fn el_azar_de_repetir_es_el_resumen_de_su_nombre() {
        assert_eq!(HashAlgorithm::Sha256.digest(b"HelloRetryRequest")[..], RETRY_RANDOM);
    }
}
