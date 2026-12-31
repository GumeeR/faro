//! Conexiones TCP: buscar las direcciones de un nombre y probarlas sin esperar a que falle una para empezar con la siguiente (RFC 8305).

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use faro_url::Host;

use super::link::no_threads;
use super::{Connector, Duplex};
use crate::error::{Error, ErrorKind, Result};
use crate::fetch::site;

/// Lo que se espera a una dirección antes de probar también con la siguiente.
const HEAD_START: Duration = Duration::from_millis(250);
/// Cada cuánto vuelve un envío que no avanza, para poder atender otras cosas.
const WRITE_TIMEOUT: Duration = Duration::from_millis(100);
/// Más direcciones no aportan nada, y un nombre puede tener cientos.
const MAX_ADDRESSES: usize = 8;

/// El que se usa si no se pone otro.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TcpConnector;

impl Connector for TcpConnector {
    fn connect(&self, host: &Host, port: u16, timeout: Duration) -> Result<Duplex> {
        let addresses = resolve(host, port)?;
        let stream = race(&addresses, timeout).map_err(|e| describe(host, port, &e))?;
        duplex(stream).map_err(|e| describe(host, port, &e))
    }
}

fn duplex(stream: TcpStream) -> io::Result<Duplex> {
    // Las peticiones salen de una pieza: esperar a juntarlas con otra cosa solo las retrasa.
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let (reader, handle) = (stream.try_clone()?, stream.try_clone()?);
    let close = move || {
        let _ = handle.shutdown(Shutdown::Both);
    };
    Ok(Duplex { reader: Box::new(reader), writer: Box::new(stream), close: Arc::new(close) })
}

fn resolve(host: &Host, port: u16) -> Result<Vec<SocketAddr>> {
    let one = |ip: IpAddr| Ok(vec![SocketAddr::new(ip, port)]);
    match host {
        Host::Ipv4(ip) => one(Ipv4Addr::from(*ip).into()),
        Host::Ipv6(parts) => one(Ipv6Addr::from(*parts).into()),
        // `localhost` y lo que cuelgue de él es esta máquina, sin preguntar a un servidor de nombres que podría decir otra cosa.
        _ if site::is_loopback(host) => {
            Ok([Ipv6Addr::LOCALHOST.into(), Ipv4Addr::LOCALHOST.into()].map(|ip| SocketAddr::new(ip, port)).into())
        }
        Host::Domain(name) => {
            let missing = || {
                Error::new(
                    ErrorKind::Dns,
                    format!("no se encuentra el servidor «{name}»: comprueba la dirección y la conexión a internet"),
                )
            };
            let found: Vec<SocketAddr> = (name.as_str(), port).to_socket_addrs().map_err(|_| missing())?.collect();
            if found.is_empty() { Err(missing()) } else { Ok(interleave(found)) }
        }
        Host::Opaque(_) | Host::Empty => {
            Err(Error::new(ErrorKind::InvalidRequest, "la dirección no dice a qué servidor hay que ir"))
        }
    }
}

/// Alterna las dos familias, empezando por la que el sistema prefiere: si una no funciona en esta red, la otra está a un paso.
fn interleave(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let prefers_v6 = addresses.first().is_some_and(SocketAddr::is_ipv6);
    let (first, second): (Vec<_>, Vec<_>) = addresses.into_iter().partition(|a| a.is_ipv6() == prefers_v6);
    let mut out = Vec::new();
    let (mut first, mut second) = (first.into_iter(), second.into_iter());
    while out.len() < MAX_ADDRESSES {
        let pair = [first.next(), second.next()];
        if pair == [None, None] {
            break;
        }
        out.extend(pair.into_iter().flatten());
    }
    out.dedup();
    out
}

/// La primera conexión que se consiga con alguna de las direcciones.
fn race(addresses: &[SocketAddr], timeout: Duration) -> io::Result<TcpStream> {
    if let [only] = addresses {
        return TcpStream::connect_timeout(only, timeout);
    }
    let deadline = Instant::now() + timeout;
    let (sender, results) = mpsc::channel();
    let mut last_error = io::Error::from(io::ErrorKind::TimedOut);
    let (mut next, mut running) = (addresses.iter(), 0);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Some(&address) = next.next() {
            let sender = sender.clone();
            let attempt = thread::Builder::new().name("faro-conecta".into()).stack_size(128 * 1024);
            // Si otra gana antes, nadie recoge esta y se cierra sola.
            let started = attempt.spawn(move || drop(sender.send(TcpStream::connect_timeout(&address, left))));
            started.map_err(|_| io::Error::other(no_threads()))?;
            running += 1;
        } else if running == 0 {
            return Err(last_error);
        }
        let patience = if next.len() > 0 { HEAD_START.min(left) } else { left };
        match results.recv_timeout(patience) {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(e)) => {
                running -= 1;
                last_error = e;
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        }
    }
}

fn describe(host: &Host, port: u16, error: &io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => {
            Error::new(ErrorKind::Connect, format!("«{host}» no acepta conexiones en el puerto {port}"))
        }
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
            Error::new(ErrorKind::Timeout, format!("«{host}» no contesta"))
        }
        io::ErrorKind::HostUnreachable | io::ErrorKind::NetworkUnreachable | io::ErrorKind::NetworkDown => {
            Error::new(ErrorKind::Connect, format!("no hay camino hasta «{host}»: comprueba la conexión a internet"))
        }
        _ => Error::new(ErrorKind::Connect, format!("no se puede conectar con «{host}»: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn orden_de_las_direcciones() {
        let a = |text: &str| text.parse::<SocketAddr>().unwrap();
        let found = vec![a("[::1]:1"), a("[::2]:1"), a("[::3]:1"), a("1.1.1.1:1")];
        assert_eq!(interleave(found), [a("[::1]:1"), a("1.1.1.1:1"), a("[::2]:1"), a("[::3]:1")]);
        assert_eq!(interleave((0..99).map(|i| SocketAddr::from(([1, 1, 1, i], 1))).collect()).len(), MAX_ADDRESSES);
    }

    #[test]
    fn pasa_a_la_direccion_que_funciona() {
        // Solo escucha en IPv4, y `localhost` empieza por IPv6.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(TcpConnector.connect(&Host::Domain("a.localhost".into()), port, Duration::from_secs(5)).is_ok());
        drop(listener);
        let error =
            TcpConnector.connect(&Host::Domain("localhost".into()), port, Duration::from_secs(5)).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::Connect);
        assert!(error.to_string().contains("no acepta conexiones"), "{error}");
    }
}
