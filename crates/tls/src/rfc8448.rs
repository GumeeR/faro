//! La traza «Simple 1-RTT Handshake» de la RFC 8448, 3, de principio a fin: cada secreto, cada registro cifrado y la firma.
//!
//! No se puede dar tal cual a [`Client`](crate::Client): su certificado es de 1024 bits y nadie responde por él, así que lo rechazaría.
//! Se recorre con las mismas piezas que usa.

use std::collections::HashMap;

use faro_crypto::hash::{Digest, HashAlgorithm};
use faro_crypto::x25519;

use crate::codec::Reader;
use crate::record::{ContentType, HandshakeJoiner, RecordReader, RecordWriter};
use crate::schedule::{Schedule, expand_secret, finished_mac, traffic_cipher};
use crate::scheme;
use crate::suite::{CipherSuite, Version};
use crate::x509::{Certificate, RootStore, ServerName, verify_server};
use crate::{CertificateError, UnixTime};

const SUITE: CipherSuite = CipherSuite::Aes128GcmSha256;
const HASH: HashAlgorithm = HashAlgorithm::Sha256;

fn trace() -> HashMap<&'static str, Vec<u8>> {
    let unhex =
        |text: &str| (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect();
    let lines = include_str!("../tests/datos/rfc8448.txt").lines();
    lines.map(|line| line.split_once(' ').unwrap()).map(|(name, value)| (name, unhex(value))).collect()
}

fn write(writer: &mut RecordWriter, kind: ContentType, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    writer.write(kind, data, &mut out).unwrap();
    out
}

fn read(reader: &mut RecordReader, wire: &[u8], kind: ContentType) -> Vec<u8> {
    reader.push(wire);
    let record = reader.next().unwrap().unwrap();
    assert_eq!(record.kind, kind);
    record.data
}

#[test]
fn la_traza_completa_de_la_rfc_8448() {
    let t = trace();
    let transcript =
        |names: &[&str]| -> Digest { HASH.digest(&names.iter().flat_map(|name| t[name].clone()).collect::<Vec<u8>>()) };

    // El intercambio de claves y los secretos del saludo.
    let server_share = t["server_hello"][52..84].try_into().unwrap();
    let shared = x25519::shared_secret(&t["client_private"][..].try_into().unwrap(), &server_share).unwrap();
    assert_eq!(shared[..], t["shared"]);
    let mut schedule = Schedule::new(HASH, None);
    schedule.advance(Some(&shared));
    let hello = transcript(&["client_hello", "server_hello"]);
    let client_secret = schedule.derive("c hs traffic", &hello);
    let server_secret = schedule.derive("s hs traffic", &hello);
    assert_eq!(client_secret[..], t["client_handshake_secret"]);
    assert_eq!(server_secret[..], t["server_handshake_secret"]);

    // El servidor manda cuatro mensajes en un solo registro.
    let mut reader = RecordReader::default();
    reader.set_cipher(traffic_cipher(SUITE, &server_secret));
    let mut joiner = HandshakeJoiner::default();
    joiner.push(&read(&mut reader, &t["server_flight"], ContentType::Handshake));
    for name in ["encrypted_extensions", "certificate", "certificate_verify", "server_finished"] {
        assert!(joiner.next().unwrap().unwrap().raw == t[name], "{name}");
    }
    assert!(joiner.is_empty());

    // La firma con RSA-PSS es buena, pero el certificado no lo aceptaría nadie.
    let certificate = Certificate::from_der(&t["certificate"][11..t["certificate"].len() - 2]).unwrap();
    let signed_part = transcript(&["client_hello", "server_hello", "encrypted_extensions", "certificate"]);
    let content = [&[b' '; 64][..], b"TLS 1.3, server CertificateVerify\0", &signed_part].concat();
    let mut body = Reader::new(&t["certificate_verify"][4..]);
    let (method, signature) = (body.u16().unwrap(), body.vec16().unwrap());
    scheme::verify(method, Version::Tls13, certificate.public_key(), &content, signature).unwrap();
    let name = ServerName::parse("server").unwrap();
    assert_eq!(
        verify_server(&[certificate], &RootStore::empty(), &name, UnixTime(1_500_000_000)),
        Err(CertificateError::WeakKey { bits: 1024 })
    );

    let before = ["client_hello", "server_hello", "encrypted_extensions", "certificate", "certificate_verify"];
    let mac = finished_mac(HASH, &server_secret, &transcript(&before));
    assert_eq!(mac[..], t["server_finished"][4..]);

    // Las claves definitivas y la respuesta del cliente.
    schedule.advance(None);
    let until_server = transcript(&[&before[..], &["server_finished"]].concat());
    let client_application = schedule.derive("c ap traffic", &until_server);
    let server_application = schedule.derive("s ap traffic", &until_server);
    assert_eq!(client_application[..], t["client_application_secret"]);
    assert_eq!(server_application[..], t["server_application_secret"]);
    assert_eq!(finished_mac(HASH, &client_secret, &until_server)[..], t["client_finished"][4..]);
    let mut writer = RecordWriter::default();
    writer.set_cipher(traffic_cipher(SUITE, &client_secret));
    let record = write(&mut writer, ContentType::Handshake, &t["client_finished"]);
    assert_eq!(record, t["client_finished_record"]);

    // El pase para la próxima vez, los datos y las despedidas.
    let all = transcript(&[&before[..], &["server_finished", "client_finished"]].concat());
    let resumption = schedule.derive("res master", &all);
    assert_eq!(resumption[..], t["resumption_secret"]);
    assert_eq!(expand_secret(HASH, &resumption, "resumption", &[0, 0])[..], t["resumption_psk"]);
    writer.set_cipher(traffic_cipher(SUITE, &client_application));
    reader.set_cipher(traffic_cipher(SUITE, &server_application));
    assert_eq!(read(&mut reader, &t["ticket_record"], ContentType::Handshake), t["ticket"]);
    assert_eq!(write(&mut writer, ContentType::ApplicationData, &t["data"]), t["client_data_record"]);
    assert_eq!(read(&mut reader, &t["server_data_record"], ContentType::ApplicationData), t["data"]);
    assert_eq!(write(&mut writer, ContentType::Alert, &[1, 0]), t["client_alert_record"]);
    assert_eq!(read(&mut reader, &t["server_alert_record"], ContentType::Alert), [1, 0]);
}
