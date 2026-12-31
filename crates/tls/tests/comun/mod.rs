//! Lo que comparten las pruebas y el ejemplo `conversar`: el azar repetible, los escenarios y el formato de las grabaciones.

#![allow(dead_code)] // Cada programa usa una parte.

#[cfg(test)]
pub mod servidor;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use faro_crypto::Random;
use faro_crypto::hash::HashAlgorithm;
use faro_tls::{CipherSuite, Client, Config, Event, Group, RootStore, SessionStore, UnixTime, Version};

/// Azar que se repite con la misma semilla. Con él, una conversación grabada se puede volver a tener entera sin red.
pub struct SeededRandom {
    seed: u64,
    counter: u64,
}

impl SeededRandom {
    pub fn new(seed: u64) -> SeededRandom {
        SeededRandom { seed, counter: 0 }
    }
}

impl Random for SeededRandom {
    fn fill(&mut self, out: &mut [u8]) -> io::Result<()> {
        for chunk in out.chunks_mut(32) {
            self.counter += 1;
            let input = [self.seed.to_be_bytes(), self.counter.to_be_bytes()].concat();
            chunk.copy_from_slice(&HashAlgorithm::Sha256.digest(&input)[..chunk.len()]);
        }
        Ok(())
    }
}

pub fn data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(name)
}

pub fn roots(names: &str) -> RootStore {
    let mut store = RootStore::empty();
    for name in names.split(',') {
        let path = data_path(&format!("certificados/{name}.pem"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(store.add_pem(&text), 1, "{name}");
    }
    store
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hexadecimal")).collect()
}

/// Una línea de `clave=valor` separados por espacios.
pub struct Scenario {
    pub text: String,
    fields: HashMap<String, String>,
}

impl Scenario {
    pub fn parse(text: &str) -> Scenario {
        let fields = text
            .split_whitespace()
            .map(|word| word.split_once('=').unwrap_or_else(|| panic!("falta el «=» en «{word}»")))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        Scenario { text: text.to_owned(), fields }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }

    pub fn number(&self, key: &str) -> Option<u64> {
        self.get(key).map(|value| value.parse().unwrap_or_else(|_| panic!("{key}={value}")))
    }

    pub fn host(&self) -> &str {
        self.get("servidor").unwrap_or("ejemplo.test")
    }

    /// Lo que se manda al conectar.
    pub fn request(&self) -> Vec<u8> {
        match self.number("pide") {
            Some(count) => format!("DAME {count}\n").into_bytes(),
            None => b"GET / HTTP/1.0\r\n\r\n".to_vec(),
        }
    }

    pub fn config(&self, sessions: Arc<SessionStore>) -> Config {
        let mut config = Config::new(Arc::new(roots(self.get("raices").unwrap_or("raiz"))));
        let version = |text: &str| if text == "1.2" { Version::Tls12 } else { Version::Tls13 };
        if let Some(text) = self.get("version") {
            (config.min_version, config.max_version) = (version(text), version(text));
        }
        if let Some(names) = self.get("cifrado") {
            config.suites.retain(|suite| names.split(',').any(|name| name == suite.name()));
            assert!(!config.suites.is_empty(), "ningún cifrado se llama {names}");
        }
        if let Some(names) = self.get("grupo") {
            config.groups = names
                .split(',')
                .map(|name| Group::ALL.into_iter().find(|g| format!("{g:?}") == name).expect("un grupo conocido"))
                .collect();
        }
        if let Some(protocols) = self.get("alpn") {
            config.alpn = protocols.split(',').map(str::to_owned).collect();
        }
        config.sessions = self.get("sesiones").map(|_| sessions);
        config
    }
}

/// Los datos que manda el servidor de prueba cuando se le piden `count` bytes.
pub fn expected_answer(count: usize) -> Vec<u8> {
    (0..count).map(|i| (i * 7 + (i >> 8)) as u8).collect()
}

/// Todo lo acordado, en una línea que se puede comparar.
pub fn describe(client: &Client) -> String {
    match client.info() {
        None => "sin conectar".to_owned(),
        Some(info) => format!(
            "version={} cifrado={} grupo={:?} alpn={} reanudada={} certificados={}",
            if info.version == Version::Tls12 { "1.2" } else { "1.3" },
            CipherSuite::name(info.suite),
            info.group,
            info.alpn.as_deref().unwrap_or("-"),
            info.resumed,
            info.certificates.len(),
        ),
    }
}

/// Lee todo lo que haya descifrado.
pub fn drain(client: &mut Client) -> Vec<u8> {
    let mut out = vec![0; client.available()];
    let count = client.read(&mut out);
    assert_eq!(count, out.len());
    out
}

/// Lo que hace el programa que usa la conexión: pregunta en cuanto se abre y se despide cuando lo hace el servidor.
pub fn react(client: &mut Client, request: &[u8]) {
    while let Some(event) = client.next_event() {
        match event {
            Event::Connected => client.send(request).expect("acaba de conectarse"),
            Event::PeerClosed => client.close(),
            _ => {}
        }
    }
}

/// Un paso de la conversación.
pub enum Step {
    Sent(Vec<u8>),
    Received(Vec<u8>),
}

pub struct Connection {
    pub seed: u64,
    pub steps: Vec<Step>,
    /// Cómo acabó, según quien la grabó.
    pub ending: String,
}

pub struct Recording {
    pub name: String,
    pub scenario: Scenario,
    pub now: UnixTime,
    pub connections: Vec<Connection>,
}

pub fn recordings() -> Vec<Recording> {
    let mut paths: Vec<_> =
        std::fs::read_dir(data_path("conversaciones")).unwrap().map(|entry| entry.unwrap().path()).collect();
    paths.retain(|path| path.extension().is_some_and(|extension| extension == "txt"));
    paths.sort();
    paths
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let mut lines = text.lines();
            let scenario = Scenario::parse(lines.next().unwrap());
            let now = lines.next().unwrap().strip_prefix("ahora ").unwrap().parse().unwrap();
            let mut connections: Vec<Connection> = Vec::new();
            for line in lines {
                let (kind, value) = line.split_once(' ').unwrap();
                if kind == "conexion" {
                    let seed = value.parse().unwrap();
                    connections.push(Connection { seed, steps: Vec::new(), ending: String::new() });
                    continue;
                }
                let connection = connections.last_mut().unwrap();
                match kind {
                    ">" => connection.steps.push(Step::Sent(unhex(value))),
                    "<" => connection.steps.push(Step::Received(unhex(value))),
                    "fin" => connection.ending = value.to_owned(),
                    other => panic!("línea desconocida: {other}"),
                }
            }
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            Recording { name, scenario, now: UnixTime(now), connections }
        })
        .collect()
}

impl Connection {
    /// Todo lo que mandó el servidor, seguido.
    pub fn incoming(&self) -> Vec<u8> {
        let received = self.steps.iter().filter_map(|step| match step {
            Step::Received(bytes) => Some(&bytes[..]),
            Step::Sent(_) => None,
        });
        received.collect::<Vec<_>>().concat()
    }
}
