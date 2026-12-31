//! Repite las conversaciones con servidores de Node (OpenSSL) que graba `herramientas/tls_grabar.mjs`, sin red.
//!
//! Con el mismo azar, Faro tiene que mandar exactamente los mismos bytes: OpenSSL ya los aceptó una vez, así que cualquier diferencia es un
//! cambio de comportamiento. Y con las conversaciones alteradas, nunca tiene que entregar algo que el servidor no dijo.

mod comun;

use std::sync::Arc;

use comun::{Connection, Recording, SeededRandom, Step, recordings};
use faro_crypto::hash::HashAlgorithm;
use faro_tls::{Client, Event, ServerName, SessionStore};

fn client(recording: &Recording, connection: &Connection, sessions: &Arc<SessionStore>) -> Client {
    let config = Arc::new(recording.scenario.config(sessions.clone()));
    let name = ServerName::parse(recording.scenario.host()).unwrap();
    Client::new(config, name, recording.now, Box::new(SeededRandom::new(connection.seed))).unwrap()
}

/// Repite una conversación. `chunk` es el tamaño de los trozos en los que llega lo del servidor.
fn replay(recording: &Recording, connection: &Connection, sessions: &Arc<SessionStore>, chunk: usize) {
    let name = &recording.name;
    let mut client = client(recording, connection, sessions);
    let request = recording.scenario.request();
    let mut data = Vec::new();
    for step in &connection.steps {
        match step {
            // Al partir lo recibido, las respuestas pueden salir antes, pero juntas son las mismas.
            Step::Sent(expected) => assert!(client.take_output() == *expected, "{name}: no manda lo mismo"),
            Step::Received(bytes) => {
                for piece in bytes.chunks(chunk) {
                    client.receive(piece).unwrap_or_else(|e| panic!("{name}: {e}"));
                    data.extend(comun::drain(&mut client));
                    comun::react(&mut client, &request);
                }
            }
        }
    }
    assert!(!client.has_output(), "{name}: manda algo de más");
    let digest = comun::hex(&HashAlgorithm::Sha256.digest(&data)[..8]);
    let ending = format!("bien {} bytes={} resumen={digest}", comun::describe(&client), data.len());
    assert_eq!(ending, connection.ending, "{name}");
    assert_eq!(data, comun::expected_answer(recording.scenario.number("pide").unwrap() as usize), "{name}");
}

#[test]
fn todas_las_conversaciones_se_repiten_igual() {
    let recordings = recordings();
    assert!(recordings.len() >= 24, "faltan grabaciones: {}", recordings.len());
    for recording in &recordings {
        for chunk in [usize::MAX, 1, 7, 1460] {
            let sessions = Arc::new(SessionStore::new());
            for connection in &recording.connections {
                replay(recording, connection, &sessions, chunk);
            }
        }
    }
}

/// Lo que ha pasado al dar al cliente unos bytes que quizá no son los originales.
struct Outcome {
    connected: bool,
    data: Vec<u8>,
    failed: bool,
    closed: bool,
}

/// Le da al cliente todo lo que mandó el servidor, venga de donde venga.
fn feed(recording: &Recording, connection: &Connection, incoming: &[u8]) -> Outcome {
    let mut client = client(recording, connection, &Arc::new(SessionStore::new()));
    let failed = client.receive(incoming).is_err();
    let mut connected = false;
    while let Some(event) = client.next_event() {
        connected |= event == Event::Connected;
    }
    Outcome { connected, data: comun::drain(&mut client), failed, closed: client.is_peer_closed() }
}

/// Los únicos bytes que pueden cambiar sin que se note: los que no significan nada y la norma manda ignorar.
///
/// Es la versión en la cabecera del primer registro, que en su momento cada servidor puso a su gusto. No influye en nada de lo que se decide.
fn is_ignored(position: usize) -> bool {
    position == 2
}

/// Cambia bytes de cada conversación. En ningún caso salen datos distintos de los verdaderos ni parece que la conversación haya acabado
/// bien. Con una de TLS 1.2 y otra de 1.3 se prueban todos; con las demás, una muestra. `EXHAUSTIVO=1 cargo test --release` los prueba todos.
#[test]
fn ningun_byte_alterado_acaba_en_datos_aceptados() {
    let mut mutations = 0;
    for recording in recordings() {
        // La segunda conexión de una reanudación no se sostiene sin la primera, y ya la cubren las demás.
        let connection = &recording.connections[0];
        let good = connection.incoming();
        let truth = feed(&recording, connection, &good);
        assert!(truth.connected && truth.closed && !truth.failed, "{}", recording.name);
        let all = std::env::var_os("EXHAUSTIVO").is_some()
            || matches!(&*recording.name, "12-ecdhe-rsa-aes128-gcm-sha256" | "13-grupo-x25519");
        let step = if all { 1 } else { good.len() / 150 };
        for i in (0..good.len()).step_by(step) {
            let mut bad = good.clone();
            bad[i] ^= 1 << (i % 8);
            let outcome = feed(&recording, connection, &bad);
            let name = &recording.name;
            assert!(truth.data.starts_with(&outcome.data), "{name}: datos falsos al cambiar el byte {i}");
            assert!(!outcome.closed || is_ignored(i), "{name}: parece completa con el byte {i} cambiado");
            mutations += 1;
        }
    }
    assert!(mutations > 5000, "{mutations}");
}

/// Cortar la conversación en cualquier punto se distingue de un final de verdad.
#[test]
fn una_conversacion_cortada_no_parece_completa() {
    for recording in recordings() {
        let connection = &recording.connections[0];
        let good = connection.incoming();
        let step = (good.len() / 60).max(1);
        for len in (0..good.len()).step_by(step).chain([good.len() - 1]) {
            let mut client = client(&recording, connection, &Arc::new(SessionStore::new()));
            client.receive(&good[..len]).unwrap();
            assert!(!client.is_peer_closed());
            assert!(client.receive_eof().is_err(), "{}: cortada en {len}", recording.name);
        }
    }
}

/// Quitar, repetir o cambiar de sitio registros enteros, que es lo que puede hacer quien está en medio sin saber descifrarlos.
#[test]
fn quitar_repetir_o_reordenar_registros_se_nota() {
    for recording in recordings() {
        let connection = &recording.connections[0];
        let good = connection.incoming();
        let mut records: Vec<&[u8]> = Vec::new();
        let mut rest = &good[..];
        while !rest.is_empty() {
            let (record, tail) = rest.split_at(5 + usize::from(u16::from_be_bytes([rest[3], rest[4]])));
            records.push(record);
            rest = tail;
        }
        let truth = feed(&recording, connection, &good);
        let check = |records: &[&[u8]], what: &str| {
            let outcome = feed(&recording, connection, &records.concat());
            let name = &recording.name;
            assert!(truth.data.starts_with(&outcome.data), "{name}: datos falsos al {what}");
            assert!(!outcome.closed, "{name}: parece completa al {what}");
        };
        for i in 0..records.len() {
            // El `change_cipher_spec` de TLS 1.3 no significa nada: da igual que falte, que sobre o dónde esté.
            if records[i][0] == 20 && recording.name.starts_with("13") {
                continue;
            }
            let mut fewer = records.clone();
            fewer.remove(i);
            check(&fewer, &format!("quitar el registro {i}"));
            // Lo que va detrás de la despedida se ignora.
            if i + 1 < records.len() {
                let mut twice = records.clone();
                twice.insert(i, records[i]);
                check(&twice, &format!("repetir el registro {i}"));
                if records[i + 1][0] != 20 || !recording.name.starts_with("13") {
                    let mut swapped = records.clone();
                    swapped.swap(i, i + 1);
                    check(&swapped, &format!("cambiar de orden el registro {i}"));
                }
            }
        }
    }
}

/// Bytes al azar en mitad de una conversación, para llegar a los lectores de mensajes con contenido absurdo.
#[test]
fn la_basura_no_rompe_nada() {
    let recordings = recordings();
    faro_base::rng::check("conversaciones rotas", 2000, |rng| {
        let recording = rng.pick(&recordings);
        let connection = &recording.connections[0];
        let mut bytes = connection.incoming();
        bytes.truncate(4000);
        for _ in 0..=rng.below(3) {
            // Más cerca del principio, que es lo que va sin cifrar.
            let limit = if rng.chance(0.7) { 200 } else { bytes.len() };
            let at = rng.below(limit.min(bytes.len()));
            match rng.below(3) {
                0 => bytes[at] = rng.u64() as u8,
                1 => drop(bytes.remove(at)),
                _ => bytes.insert(at, rng.u64() as u8),
            }
        }
        let outcome = feed(recording, connection, &bytes);
        let expected = comun::expected_answer(recording.scenario.number("pide").unwrap() as usize);
        assert!(expected.starts_with(&outcome.data));
        assert!(!outcome.closed || bytes == connection.incoming() || outcome.data == expected);
    });
}
