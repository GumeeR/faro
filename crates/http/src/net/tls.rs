//! El puente entre las conexiones de esta crate y [`faro_tls`], que es quien cifra si no se pone otro.

use std::sync::{Arc, OnceLock};

use faro_crypto::SystemRandom;
use faro_tls::{Client, Config, RootStore, ServerName, SessionStore, UnixTime};
use faro_url::Host;

use super::{TlsProvider, TlsSession};
use crate::error::{Error, ErrorKind, Result};

/// TLS de verdad, con las autoridades del sistema o con las que se le digan. Los clones comparten las sesiones guardadas.
#[derive(Debug, Clone, Default)]
pub struct Tls(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    /// Leer las autoridades del sistema cuesta unos milisegundos: se hace con la primera conexión segura, y una sola vez.
    roots: OnceLock<Result<Arc<RootStore>, String>>,
    sessions: Arc<SessionStore>,
}

impl Tls {
    /// Confía en las autoridades del sistema operativo.
    pub fn system() -> Tls {
        Tls::default()
    }

    /// Confía solo en estas. Sirve para hablar con un servidor de pruebas, cuyo certificado no firma nadie conocido.
    ///
    /// ```
    /// use faro_http::{Client, Tls};
    /// use faro_tls::RootStore;
    ///
    /// let mut roots = RootStore::empty();
    /// roots.add_pem("…"); // el certificado del servidor de pruebas
    /// let client = Client::builder().tls(Tls::with_roots(roots)).build();
    /// # let _ = client;
    /// ```
    pub fn with_roots(roots: RootStore) -> Tls {
        Tls(Arc::new(Shared { roots: OnceLock::from(Ok(Arc::new(roots))), sessions: Arc::default() }))
    }

    /// Olvida las sesiones con las que se reanudan conexiones. Un servidor podría reconocer con ellas a quien vuelve, así que hay que
    /// llamarla al borrar los datos de navegación.
    pub fn forget_sessions(&self) {
        self.0.sessions.clear();
    }

    fn roots(&self) -> Result<Arc<RootStore>> {
        let read = || RootStore::system().map(Arc::new).map_err(|e| e.to_string());
        self.0.roots.get_or_init(read).clone().map_err(|reason| {
            Error::new(ErrorKind::Tls, format!("no se puede comprobar la identidad de ningún sitio: {reason}"))
        })
    }
}

impl TlsProvider for Tls {
    fn start(&self, host: &Host, protocols: &[&str]) -> Result<Box<dyn TlsSession>> {
        let mut config = Config::new(self.roots()?);
        config.alpn = protocols.iter().map(ToString::to_string).collect();
        config.sessions = Some(self.0.sessions.clone());
        let name = ServerName::parse(&host.to_string()).map_err(describe)?;
        let random = SystemRandom::new().map_err(|_| describe(faro_tls::Error::RandomUnavailable))?;
        let client = Client::new(Arc::new(config), name, UnixTime::now(), Box::new(random)).map_err(describe)?;
        Ok(Box::new(Session(client)))
    }
}

struct Session(Client);

impl TlsSession for Session {
    fn receive(&mut self, wire: &[u8], plain: &mut Vec<u8>) -> Result<()> {
        let result = self.0.receive(wire);
        // Aunque haya fallado, lo descifrado antes ya estaba comprobado.
        let start = plain.len();
        plain.resize(start + self.0.available(), 0);
        self.0.read(&mut plain[start..]);
        // El estado se consulta con métodos: los sucesos no hacen falta, pero hay que retirarlos para que no se acumulen.
        while self.0.next_event().is_some() {}
        result.map_err(describe)
    }

    fn send(&mut self, plain: &[u8]) -> Result<()> {
        self.0.send(plain).map_err(describe)
    }

    fn take_output(&mut self) -> Vec<u8> {
        self.0.take_output()
    }

    fn is_ready(&self) -> bool {
        self.0.is_connected()
    }

    fn protocol(&self) -> Option<String> {
        self.0.info()?.alpn.clone()
    }

    fn close(&mut self) {
        self.0.close();
    }

    fn is_closed(&self) -> bool {
        self.0.is_peer_closed()
    }
}

fn describe(error: faro_tls::Error) -> Error {
    Error::new(ErrorKind::Tls, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_saludo_lleva_el_nombre_y_los_protocolos() {
        let host = Host::Domain("ejemplo.es".into());
        let mut session = Tls::with_roots(RootStore::empty()).start(&host, &["h2", "http/1.1"]).unwrap();
        let hello = session.take_output();
        let has = |text: &[u8]| hello.windows(text.len()).any(|w| w == text);
        assert!(has(b"ejemplo.es") && has(b"\x02h2\x08http/1.1"));
        assert!(!session.is_ready() && !session.is_closed() && session.protocol().is_none());
        assert_eq!(session.send(b"GET").unwrap_err().kind(), ErrorKind::Tls, "nada sale antes de comprobar quién es");
        let mut plain = Vec::new();
        let error = session.receive(b"HTTP/1.1 400 Bad Request\r\n\r\n", &mut plain).unwrap_err();
        assert_eq!((error.kind(), plain.len()), (ErrorKind::Tls, 0));
    }
}
