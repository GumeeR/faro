//! `blob:`: direcciones que nombran datos que una página tiene en memoria.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use faro_url::{Origin, Url};

use super::Emit;
use crate::error::{Error, ErrorKind, Result};
use crate::random;
use crate::request::Request;
use crate::response::ResponseHead;

/// Los datos que tienen dirección. Es lo que hay detrás de `URL.createObjectURL`.
#[derive(Debug, Default)]
pub struct BlobStore(Mutex<HashMap<String, Blob>>);

#[derive(Debug, Clone)]
struct Blob {
    origin: Origin,
    content_type: String,
    data: Arc<[u8]>,
}

impl BlobStore {
    /// Da una dirección a unos datos. Dura hasta que se llame a [`revoke`](Self::revoke).
    pub fn create(&self, origin: &Origin, content_type: &str, data: Arc<[u8]>) -> Url {
        let mut id = [0u8; 16];
        random::fill(&mut id);
        // UUID de la versión 4, como en los navegadores.
        id[6] = id[6] & 0x0f | 0x40;
        id[8] = id[8] & 0x3f | 0x80;
        let hex: Vec<String> =
            [0..4, 4..6, 6..8, 8..10, 10..16].map(|part| id[part].iter().map(|b| format!("{b:02x}")).collect()).into();
        let text = format!("blob:{origin}/{}", hex.join("-"));
        let blob = Blob { origin: origin.clone(), content_type: content_type.to_owned(), data };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(text.clone(), blob);
        Url::parse(&text).expect("un origen y un UUID siempre forman una dirección")
    }

    /// Olvida una dirección. Quien ya estuviera leyendo termina de leer.
    pub fn revoke(&self, url: &Url) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&url.without_fragment().href());
    }

    /// Olvida todas las de un origen: la página que las creó se ha cerrado.
    pub fn revoke_origin(&self, origin: &Origin) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, blob| blob.origin != *origin);
    }

    pub(super) fn load(&self, request: &Request, emit: Emit) -> Result<()> {
        let blob =
            self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&request.url.without_fragment().href()).cloned();
        // A quien no es de ese origen se le contesta lo mismo que si no existiera.
        let blob = blob.filter(|blob| request.initiator.as_ref().is_none_or(|page| page.origin == blob.origin));
        let blob =
            blob.ok_or_else(|| Error::new(ErrorKind::NotFound, "esa dirección «blob:» no existe o ya se ha liberado"))?;
        let mut head = ResponseHead::local(request.url.clone(), &blob.content_type);
        if blob.content_type.is_empty() {
            head.headers.remove("content-type");
        }
        head.headers.append("Content-Length", &blob.data.len().to_string());
        super::emit_whole(head, &blob.data, emit)
    }
}
