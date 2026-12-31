use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use faro_crypto::hash::Digest;

use crate::ServerName;
use crate::suite::CipherSuite;
use crate::time::UnixTime;
use crate::x509::Certificate;

/// Lo que hace falta para continuar una conversación anterior sin que el servidor vuelva a presentar el certificado.
#[derive(Clone)]
pub(crate) struct Session {
    pub(crate) suite: CipherSuite,
    pub(crate) psk: Digest,
    /// Opaco: solo lo entiende el servidor.
    pub(crate) ticket: Vec<u8>,
    pub(crate) age_add: u32,
    pub(crate) received_at: UnixTime,
    pub(crate) expires_at: UnixTime,
    /// La cadena que se comprobó entonces.
    pub(crate) chain: Arc<[Certificate]>,
}

/// Las sesiones que se pueden reanudar. Se comparte entre conexiones dentro de un `Arc`.
///
/// Un pase sirve **una sola vez**: usarlo dos permitiría a quien mira la red saber que las dos conexiones son del mismo navegador. Por lo
/// mismo, no hay que compartir un almacén entre perfiles ni con la navegación privada. Un pase tampoco dura más que el certificado con el
/// que se obtuvo.
#[derive(Default)]
pub struct SessionStore {
    by_server: Mutex<HashMap<ServerName, VecDeque<Session>>>,
}

impl SessionStore {
    const MAX_SERVERS: usize = 256;
    const MAX_PER_SERVER: usize = 4;

    /// Un almacén vacío.
    pub fn new() -> SessionStore {
        SessionStore::default()
    }

    /// Olvida todas las sesiones: cuando se borran los datos de navegación.
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<ServerName, VecDeque<Session>>> {
        // Un pánico ajeno no deja el mapa a medias: como mucho falta una sesión.
        self.by_server.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn add(&self, server: &ServerName, session: Session) {
        let mut map = self.lock();
        if map.len() >= SessionStore::MAX_SERVERS && !map.contains_key(server) {
            map.retain(|_, sessions| sessions.iter().any(|s| s.expires_at > session.received_at));
            if map.len() >= SessionStore::MAX_SERVERS {
                map.clear();
            }
        }
        let sessions = map.entry(server.clone()).or_default();
        if sessions.len() == SessionStore::MAX_PER_SERVER {
            sessions.pop_front();
        }
        sessions.push_back(session);
    }

    /// Saca la más reciente que siga valiendo y que cumpla `usable`.
    pub(crate) fn take(
        &self,
        server: &ServerName,
        now: UnixTime,
        usable: impl Fn(&Session) -> bool,
    ) -> Option<Session> {
        let mut map = self.lock();
        let sessions = map.get_mut(server)?;
        // Si el reloj va hacia atrás no se puede calcular la edad del pase, así que tampoco vale.
        sessions.retain(|s| s.received_at <= now && now < s.expires_at);
        let index = sessions.iter().rposition(usable);
        let session = index.and_then(|i| sessions.remove(i));
        if sessions.is_empty() {
            map.remove(server);
        }
        session
    }
}

impl fmt::Debug for SessionStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SessionStore({} servidores)", self.lock().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_crypto::hash::HashAlgorithm;

    fn session(id: u8, received_at: i64, expires_at: i64) -> Session {
        Session {
            suite: CipherSuite::Aes128GcmSha256,
            psk: Digest::zero(HashAlgorithm::Sha256),
            ticket: vec![id],
            age_add: 0,
            received_at: UnixTime(received_at),
            expires_at: UnixTime(expires_at),
            chain: Arc::new([]),
        }
    }

    #[test]
    fn cada_pase_se_usa_una_vez_y_caduca() {
        let (store, server) = (SessionStore::new(), ServerName::parse("ejemplo.es").unwrap());
        let take = |now| store.take(&server, UnixTime(now), |_| true).map(|s| s.ticket[0]);
        for id in 0..6 {
            store.add(&server, session(id, 100, 200 + i64::from(id)));
        }
        assert_eq!(store.take(&server, UnixTime(150), |s| s.ticket[0] == 3).map(|s| s.ticket[0]), Some(3));
        assert_eq!(take(150), Some(5), "la más reciente primero");
        assert_eq!(take(203), Some(4));
        assert_eq!(take(150), None, "la 2 caducó en la consulta anterior; la 0 y la 1 no cabían");
        store.add(&server, session(9, 100, 200));
        assert_eq!(take(99), None, "el reloj ha ido hacia atrás");
        let other = ServerName::parse("otro.es").unwrap();
        store.add(&server, session(9, 100, 200));
        assert!(store.take(&other, UnixTime(150), |_| true).is_none());
    }

    #[test]
    fn el_almacen_no_crece_sin_limite() {
        let store = SessionStore::new();
        for i in 0..2000 {
            store.add(&ServerName::parse(&format!("s{i}.es")).unwrap(), session(0, 100, 200));
        }
        assert!(store.lock().len() <= SessionStore::MAX_SERVERS);
    }
}
