use std::sync::Arc;

use crate::kx::Group;
use crate::session::SessionStore;
use crate::suite::{CipherSuite, Version};
use crate::x509::RootStore;

/// Cómo se conecta. Se comparte entre conexiones dentro de un `Arc`.
///
/// No hay ninguna opción para saltarse la comprobación del certificado, y es a propósito: quien quiera hablar con un servidor de pruebas
/// puede poner su certificado en `roots`.
///
/// ```
/// use std::sync::Arc;
/// use faro_tls::{Config, RootStore, SessionStore};
///
/// let mut config = Config::new(Arc::new(RootStore::empty()));
/// config.alpn = vec!["h2".to_owned(), "http/1.1".to_owned()];
/// config.sessions = Some(Arc::new(SessionStore::new()));
/// ```
#[derive(Debug, Clone)]
pub struct Config {
    /// En quién se confía.
    pub roots: Arc<RootStore>,
    /// Los protocolos que se ofrecen encima de TLS, por orden de preferencia. Vacío, no se negocia ninguno.
    pub alpn: Vec<String>,
    /// La versión más baja que se acepta.
    pub min_version: Version,
    /// La más alta.
    pub max_version: Version,
    /// Los cifrados que se ofrecen, por orden de preferencia. Los que no son de una versión aceptada no se mandan.
    pub suites: Vec<CipherSuite>,
    /// Con qué se acuerda la clave, por orden de preferencia. Se manda ya hecha la mitad del primero; si el servidor quiere otro, lo dice y
    /// cuesta una ida y vuelta más.
    pub groups: Vec<Group>,
    /// Dónde se guardan las sesiones para reanudarlas. Sin almacén, cada conexión empieza de cero.
    ///
    /// Al reanudar no se vuelve a comprobar el certificado, así que el almacén no se debe compartir con otra configuración que confíe en otras
    /// autoridades.
    pub sessions: Option<Arc<SessionStore>>,
}

impl Config {
    /// Lo normal para un navegador: TLS 1.2 y 1.3 con todos los cifrados, sin ALPN ni sesiones.
    pub fn new(roots: Arc<RootStore>) -> Config {
        Config {
            roots,
            alpn: Vec::new(),
            min_version: Version::Tls12,
            max_version: Version::Tls13,
            suites: CipherSuite::ALL.to_vec(),
            groups: Group::ALL.to_vec(),
            sessions: None,
        }
    }

    pub(crate) fn accepts(&self, version: Version) -> bool {
        (self.min_version..=self.max_version).contains(&version)
    }

    /// Los cifrados que de verdad se ofrecen.
    pub(crate) fn offered_suites(&self) -> impl Iterator<Item = CipherSuite> {
        self.suites.iter().copied().filter(|suite| self.accepts(suite.version()))
    }

    /// Los grupos que valen en esa versión: el híbrido solo está definido para TLS 1.3.
    pub(crate) fn groups_for(&self, version: Version) -> impl Iterator<Item = Group> {
        self.groups.iter().copied().filter(move |g| version == Version::Tls13 || *g != Group::X25519MlKem768)
    }
}
