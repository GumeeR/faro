//! `Stream` encima de una red de mentira que repite lo que dijo un servidor de verdad.

mod comun;

use std::cell::Cell;
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::sync::Arc;

use comun::{Recording, SeededRandom, Step, recordings};
use faro_tls::{Client, Error, ServerName, SessionStore, Stream};

/// Entrega lo grabado en trozos pequeños y, entre trozo y trozo, dice que aún no hay nada.
struct Wire {
    incoming: Vec<u8>,
    position: usize,
    outgoing: Vec<u8>,
    /// Bytes que admite todavía la red. La prueba lo cambia por fuera.
    room: Rc<Cell<usize>>,
    ready: bool,
}

impl Read for Wire {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.ready = !self.ready;
        if !self.ready {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let count = out.len().min(97).min(self.incoming.len() - self.position);
        out[..count].copy_from_slice(&self.incoming[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }
}

impl Write for Wire {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let count = data.len().min(50).min(self.room.get());
        if count == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.room.set(self.room.get() - count);
        self.outgoing.extend_from_slice(&data[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn recording(name: &str) -> Recording {
    recordings().into_iter().find(|r| r.name == name).unwrap()
}

fn stream(recording: &Recording, incoming: Vec<u8>) -> Stream<Wire> {
    let config = Arc::new(recording.scenario.config(Arc::new(SessionStore::new())));
    let name = ServerName::parse(recording.scenario.host()).unwrap();
    let random = Box::new(SeededRandom::new(recording.connections[0].seed));
    let client = Client::new(config, name, recording.now, random).unwrap();
    Stream::new(
        Wire { incoming, position: 0, outgoing: Vec::new(), room: Rc::new(Cell::new(usize::MAX)), ready: false },
        client,
    )
}

/// Repite la operación mientras la red diga que espere.
fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match work() {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            result => return result,
        }
    }
}

fn read_all(stream: &mut Stream<Wire>) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let mut buffer = [0; 33];
        match patiently(|| stream.read(&mut buffer))? {
            0 => return Ok(data),
            count => data.extend_from_slice(&buffer[..count]),
        }
    }
}

#[test]
fn se_lee_y_se_escribe_como_un_archivo_aunque_la_red_se_haga_de_rogar() {
    for name in ["12-ecdhe-rsa-aes128-gcm-sha256", "13-grupo-x25519", "13-repetir-saludo", "13-respuesta-larga"] {
        let recording = recording(name);
        let mut stream = stream(&recording, recording.connections[0].incoming());
        assert!(stream.info().is_none());
        let request = recording.scenario.request();
        assert_eq!(patiently(|| stream.write(&request)).unwrap(), request.len());
        assert!(stream.info().is_some());
        let expected = comun::expected_answer(recording.scenario.number("pide").unwrap() as usize);
        assert!(read_all(&mut stream).unwrap() == expected, "{name}");
        assert_eq!(stream.read(&mut [0; 8]).unwrap(), 0, "el final se repite");
        stream.close().unwrap();
        let sent: Vec<u8> = recording.connections[0]
            .steps
            .iter()
            .filter_map(|step| if let Step::Sent(bytes) = step { Some(bytes.clone()) } else { None })
            .flatten()
            .collect();
        assert!(stream.get_ref().outgoing == sent, "{name}: no manda lo mismo que la primera vez");
    }
}

#[test]
fn sin_despedida_no_es_un_final() {
    let recording = recording("13-grupo-x25519");
    let mut incoming = recording.connections[0].incoming();
    incoming.truncate(incoming.len() - 24);
    let mut stream = stream(&recording, incoming);
    patiently(|| stream.write(b"DAME 300\n")).unwrap();
    let error = read_all(&mut stream).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert_eq!(Stream::<Wire>::tls_error(&error), Some(&Error::Truncated));
}

#[test]
fn los_errores_se_repiten_sin_volver_a_la_red() {
    let recording = recording("13-grupo-x25519");
    let mut stream = stream(&recording, b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec());
    let error = patiently(|| stream.handshake()).unwrap_err();
    assert_eq!(Stream::<Wire>::tls_error(&error), Some(&Error::NotTls));
    for result in [stream.write(b"x"), stream.read(&mut [0; 9])] {
        assert_eq!(Stream::<Wire>::tls_error(&result.unwrap_err()), Some(&Error::NotTls));
    }
}

/// Un certificado que no vale: quien escribe no llega a mandar ni un byte de lo suyo, y al servidor se le dice por qué.
#[test]
fn con_un_certificado_malo_no_sale_nada() {
    let recording = recording("13-grupo-x25519");
    let config = Arc::new(faro_tls::Config {
        groups: vec![faro_tls::Group::X25519],
        roots: Arc::new(comun::roots("raiz-p384")),
        ..recording.scenario.config(Arc::new(SessionStore::new()))
    });
    let random = Box::new(SeededRandom::new(recording.connections[0].seed));
    let name = ServerName::parse("ejemplo.test").unwrap();
    let client = Client::new(config, name, recording.now, random).unwrap();
    let incoming = recording.connections[0].incoming();
    let wire = Wire { incoming, position: 0, outgoing: Vec::new(), room: Rc::new(Cell::new(usize::MAX)), ready: false };
    let mut stream = Stream::new(wire, client);
    let error = patiently(|| stream.write(b"GET / HTTP/1.1")).unwrap_err();
    let Some(Error::Certificate(reason)) = Stream::<Wire>::tls_error(&error) else { panic!("{error:?}") };
    assert_eq!(reason.to_string(), "el sitio no presenta el certificado de «Raiz RSA», que es quien responde por él");
    // El saludo, el aviso de compatibilidad y la alerta cifrada; nada más.
    let kinds: Vec<u8> = comun::servidor::split_records(&stream.get_ref().outgoing).iter().map(|r| r[0]).collect();
    assert_eq!(kinds, [22, 20, 23]);
}

/// Con la red atascada, lo ya aceptado espera y lo nuevo no se acepta: la memoria no crece.
#[test]
fn la_red_atascada_frena_a_quien_escribe() {
    let recording = recording("13-grupo-x25519");
    let mut incoming = recording.connections[0].incoming();
    incoming.truncate(incoming.len() - 24);
    let mut stream = stream(&recording, incoming);
    patiently(|| stream.handshake()).unwrap();
    let room = stream.get_ref().room.clone();
    let before = stream.get_ref().outgoing.len();
    room.set(100);
    let big = vec![7; 200_000];
    assert_eq!(stream.write(&big).unwrap(), 64 * 1024, "acepta por tandas");
    for _ in 0..3 {
        assert_eq!(stream.write(&big).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }
    room.set(usize::MAX);
    stream.flush().unwrap();
    // Cuatro registros de 16 KiB con su cabecera, su tipo y su etiqueta: ni uno repetido ni uno perdido.
    assert_eq!(stream.get_ref().outgoing.len() - before, 4 * (16 * 1024 + 5 + 1 + 16));
}
