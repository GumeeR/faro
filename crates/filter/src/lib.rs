//! El bloqueador de anuncios y rastreadores. Contesta a una sola pregunta: esta dirección, pedida desde esta página y para esto, ¿pasa, no pasa o se
//! contesta con un suplente?
//!
//! ```
//! use faro_filter::Blocker;
//! use faro_http::{Destination, Gate, Initiator, Request, Verdict};
//! use faro_url::Url;
//!
//! let blocker = Blocker::new();
//! let judge = |address: &str, destination, page: &str| {
//!     let page = Initiator::page(&Url::parse(page).unwrap());
//!     blocker.judge(&Request::subresource(Url::parse(address).unwrap(), destination, &page))
//! };
//! assert_eq!(judge("https://cdn.taboola.com/a.png", Destination::Image, "https://ejemplo.es/"), Verdict::Stop);
//! assert_eq!(judge("https://ejemplo.es/a.png", Destination::Image, "https://ejemplo.es/"), Verdict::Pass);
//! // Hay guiones sin los que muchas webs se quedan a medias: se contesta con otro que dice que no hay anuncio.
//! let script = judge("https://securepubads.g.doubleclick.net/tag/js/gpt.js", Destination::Script, "https://ejemplo.es/");
//! assert!(matches!(script, Verdict::Answer(_)));
//! ```
//!
//! # Las reglas
//!
//! - **Solo lo de otros.** Lo que una web pide a su propio sitio pasa siempre, y abrir una página también.
//! - **Solo lo que está en la lista,** que es propia: se ha decidido sitio a sitio por lo que hace cada empresa. Lo que usa una web para funcionar
//!   (avisos de consentimiento, iniciar sesión, vídeos y mensajes incrustados, comentarios, pagos) no está, aunque también mida.
//! - **La persona manda:** se puede quitar en un sitio o en todos.
//!
//! # Lo que no hace
//!
//! - Quitar los anuncios que pone la propia web desde su dirección, ni los que van dentro de un vídeo, como en YouTube.
//! - Actualizar la lista: es la que lleva dentro.

mod list;
mod substitutes;

use std::collections::HashSet;
use std::sync::{PoisonError, RwLock};

use faro_http::{Destination, Gate, Initiator, Request, Verdict, registrable_domain};
use faro_url::{Host, Origin, Url};

/// El bloqueador, con lo que ha elegido la persona. Se comparte entre todas las páginas, y se puede cambiar mientras se usa.
#[derive(Debug, Default)]
pub struct Blocker(RwLock<Choice>);

/// Dónde no se bloquea.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Choice {
    /// En ningún sitio.
    pub is_off: bool,
    /// En estos, como los da [`site`].
    pub trusted: HashSet<String>,
}

impl Blocker {
    /// Uno que bloquea en todas partes.
    pub fn new() -> Blocker {
        Blocker::default()
    }

    /// Cambia lo que ha elegido la persona. Vale desde la siguiente petición.
    pub fn choose(&self, choice: Choice) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = choice;
    }

    /// Si se bloquea en las páginas de un sitio, que solo se averigua si hace falta.
    fn works_on(&self, site: impl FnOnce() -> Option<String>) -> bool {
        let choice = self.0.read().unwrap_or_else(PoisonError::into_inner);
        !choice.is_off && (choice.trusted.is_empty() || site().is_none_or(|site| !choice.trusted.contains(&site)))
    }
}

impl Gate for Blocker {
    fn judge(&self, request: &Request) -> Verdict {
        let (Some(from), Some(Host::Domain(host))) = (&request.initiator, request.url.host()) else {
            return Verdict::Pass;
        };
        if request.destination == Destination::Document {
            return Verdict::Pass;
        }
        // Casi nada está en la lista, así que de quién es cada cual solo se averigua si hace falta.
        let path = request.url.path();
        let is_own = || page_host(from).and_then(Host::domain).is_some_and(|page| own(page) == own(host));
        if !list::has(host, &path) || is_own() || !self.works_on(|| page_host(from).map(site_of)) {
            return Verdict::Pass;
        }
        let substitute = if request.destination == Destination::Script { substitutes::find(host, &path) } else { None };
        substitute.map_or(Verdict::Stop, Verdict::Answer)
    }

    fn wants_privacy(&self, request: &Request) -> bool {
        // Al abrir una página, la que cuenta es la nueva.
        let from = request.initiator.as_ref().filter(|_| request.destination != Destination::Document);
        self.works_on(|| from.map_or_else(|| request.url.host(), page_host).map(site_of))
    }
}

/// De quién es una dirección: su dominio registrado o, si no tiene, el servidor entero. Es lo que se recuerda de los sitios en los que no se bloquea.
/// `None` si no es de un servidor.
pub fn site(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.host().map(site_of)
}

fn site_of(host: &Host) -> String {
    match host {
        Host::Domain(name) => own(name).to_owned(),
        host => host.to_string(),
    }
}

fn own(host: &str) -> &str {
    registrable_domain(host).unwrap_or(host)
}

/// El servidor de la página que se ve en la pestaña.
fn page_host(from: &Initiator) -> Option<&Host> {
    let host = from.top_level().host().filter(|host| **host != Host::Empty);
    host.or(match &from.origin {
        // Una ventana en blanco es de quien la abrió.
        Origin::Tuple(_, host, _) if from.top_level.is_none() => Some(host),
        _ => None,
    })
}

#[cfg(test)]
mod tests;
