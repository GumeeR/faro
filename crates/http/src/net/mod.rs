//! Lo que toca la red de verdad: conectarse, cifrar, y los hilos que mueven bytes entre los sockets y las máquinas de estados.
//!
//! Cada conexión tiene dos hilos: uno que solo lee y otro que hace todo lo demás. Así una conexión puede recibir mientras manda, y enterarse de
//! que la han cerrado aunque nadie la esté usando, sin preguntar a cada rato.

mod exchange;
mod http1;
mod http2;
mod link;
mod pool;
mod tcp;
mod tls;
pub(crate) mod websocket;

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

use faro_url::Host;

pub(crate) use exchange::{Exchange, Reply, WireRequest};
pub(crate) use link::Commander as LinkCommander;
pub(crate) use pool::{Endpoint, Pool, PoolConfig};
pub(crate) use tcp::TcpConnector;
pub use tls::Tls;

use crate::error::Result;

/// Una conexión abierta: por un lado se lee y por el otro se escribe, desde hilos distintos.
///
/// Conviene que escribir no se bloquee mucho tiempo: si pasa un rato sin poder mandar nada, que devuelva
/// [`WouldBlock`](std::io::ErrorKind::WouldBlock) y se volverá a intentar.
pub struct Duplex {
    /// De aquí se lee. Leer cero bytes es que el otro ha cerrado.
    pub reader: Box<dyn Read + Send>,
    /// Aquí se escribe.
    pub writer: Box<dyn Write + Send>,
    /// Cierra los dos lados. Tiene que hacer que una lectura en curso termine.
    pub close: Arc<dyn Fn() + Send + Sync>,
}

/// Quien abre las conexiones. El que se usa si no se pone otro es TCP; en las pruebas puede ser cualquier cosa.
pub trait Connector: Send + Sync {
    /// Se conecta, esperando como mucho `timeout`. Se llama desde un hilo que puede esperar.
    ///
    /// # Errors
    ///
    /// Si no se puede. El texto del error se enseña tal cual.
    fn connect(&self, host: &Host, port: u16, timeout: Duration) -> Result<Duplex>;
}

/// Quien cifra las conexiones seguras. El que se usa si no se pone otro es [`Tls`].
pub trait TlsProvider: Send + Sync {
    /// Empieza una sesión con un servidor, ofreciéndole por ALPN estos protocolos, del preferido al menos.
    ///
    /// # Errors
    ///
    /// Si no se puede ni empezar.
    fn start(&self, host: &Host, protocols: &[&str]) -> Result<Box<dyn TlsSession>>;
}

/// Una sesión de TLS sin sockets: por un lado, lo que viaja por el cable; por el otro, lo que se lee y se escribe.
pub trait TlsSession: Send {
    /// Entran bytes del cable. Lo que se pueda leer ya se añade a `plain`; no debe salir nada antes de haber comprobado el certificado.
    ///
    /// # Errors
    ///
    /// Si el certificado no vale o alguien ha tocado los datos. La conexión se cierra después de mandar lo que quede por salir.
    fn receive(&mut self, wire: &[u8], plain: &mut Vec<u8>) -> Result<()>;

    /// Cifra datos. Solo se llama cuando [`is_ready`](Self::is_ready).
    ///
    /// # Errors
    ///
    /// Si la sesión ya no puede mandar nada.
    fn send(&mut self, plain: &[u8]) -> Result<()>;

    /// Se lleva los bytes que hay que mandar por el cable.
    fn take_output(&mut self) -> Vec<u8>;

    /// Si el apretón de manos ha terminado bien.
    fn is_ready(&self) -> bool;

    /// El protocolo que ha elegido el servidor, de los ofrecidos.
    fn protocol(&self) -> Option<String>;

    /// Se despide. Los bytes salen con [`take_output`](Self::take_output).
    fn close(&mut self);

    /// Si el servidor se ha despedido: no va a mandar nada más.
    fn is_closed(&self) -> bool;
}
