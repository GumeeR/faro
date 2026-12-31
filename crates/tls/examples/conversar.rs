//! Habla con servidores **locales** según lo que dice cada línea de la entrada y cuenta qué ha pasado. Lo manejan
//! `herramientas/tls_grabar.mjs` y `herramientas/tls_vivo.mjs`; el formato de las líneas está en `tests/comun/mod.rs`.
//!
//! Con `grabar=ruta`, guarda la conversación para que `cargo test` la repita sin red.

#[path = "../tests/comun/mod.rs"]
mod comun;

use std::fmt::Write as _;
use std::io::{self, BufRead, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use faro_crypto::hash::HashAlgorithm;
use faro_crypto::{Random, SystemRandom};
use faro_tls::{Client, ServerName, SessionStore, UnixTime};

fn converse(
    scenario: &comun::Scenario,
    sessions: &Arc<SessionStore>,
    random: Box<dyn Random + Send>,
    now: UnixTime,
    log: &mut String,
) -> Result<(String, Vec<u8>), Box<dyn std::error::Error>> {
    let port = scenario.number("puerto").expect("falta el puerto") as u16;
    // Nunca sale de este equipo.
    let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    socket.set_read_timeout(Some(Duration::from_secs(8)))?;
    let config = Arc::new(scenario.config(sessions.clone()));
    let mut client = Client::new(config, ServerName::parse(scenario.host())?, now, random)?;
    let (request, mut received) = (scenario.request(), Vec::new());
    let mut buffer = vec![0; 32 * 1024];
    loop {
        let output = client.take_output();
        if !output.is_empty() {
            writeln!(log, "> {}", comun::hex(&output))?;
            // El servidor puede haber cortado ya; lo que importa es lo que ha dicho antes, que está por leer.
            let _ = socket.write_all(&output);
        }
        if let Some(error) = client.error() {
            return Err(format!("{error} ({} bytes={})", comun::describe(&client), received.len()).into());
        }
        if client.is_peer_closed() {
            return Ok((comun::describe(&client), received));
        }
        let count = match socket.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => 0,
            result => result?,
        };
        if count > 0 {
            writeln!(log, "< {}", comun::hex(&buffer[..count]))?;
        }
        // El error se devuelve en la próxima vuelta, después de mandar el aviso.
        let _ = if count == 0 { client.receive_eof() } else { client.receive(&buffer[..count]) };
        received.extend(comun::drain(&mut client));
        comun::react(&mut client, &request);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for line in io::stdin().lock().lines() {
        let line = line?;
        let scenario = comun::Scenario::parse(&line);
        let recording = scenario.get("grabar");
        let sessions = Arc::new(SessionStore::new());
        let now = UnixTime::now();
        let mut log = format!("{line}\nahora {}\n", now.0);
        for repetition in 0..scenario.number("veces").unwrap_or(1) {
            let seed = HashAlgorithm::Sha256.digest(format!("{line} {repetition}").as_bytes());
            let seed = u64::from_be_bytes(seed[..8].try_into()?);
            let random: Box<dyn Random + Send> = match recording {
                Some(_) => Box::new(comun::SeededRandom::new(seed)),
                None => Box::new(SystemRandom::new()?),
            };
            writeln!(log, "conexion {seed}")?;
            let result = match converse(&scenario, &sessions, random, now, &mut log) {
                Ok((info, data)) => {
                    let good = scenario.number("pide").is_none_or(|n| data == comun::expected_answer(n as usize));
                    let verdict = if good { "bien" } else { "MAL" };
                    let digest = comun::hex(&HashAlgorithm::Sha256.digest(&data)[..8]);
                    format!("{verdict} {info} bytes={} resumen={digest}", data.len())
                }
                Err(error) => format!("error {error}"),
            };
            writeln!(log, "fin {result}")?;
            println!("{result}");
        }
        if let Some(path) = recording {
            std::fs::write(comun::data_path(&format!("conversaciones/{path}.txt")), log)?;
        }
    }
    Ok(())
}
