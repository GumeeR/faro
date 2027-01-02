//! Cómo se presenta Faro.

use faro_url::Url;

use crate::cookie::registrable_domain;
use crate::request::{Destination, Request};

/// El de casi siempre. Los sitios miran a quién se parece un navegador antes de decidir qué le mandan, y por eso lleva los nombres de todos; el propio va
/// antes que ellos, porque algunos no entienden al que lo lleva al final. No cuenta nada del equipo ni de la persona.
const COMMON: &str = concat!(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Faro/",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    " Chrome/159.0.0.0 Safari/537.36"
);

/// El que no lleva el de ningún navegador de hoy.
const PLAIN: &str = concat!(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Safari/537.36 Faro/",
    env!("CARGO_PKG_VERSION")
);

/// Con qué nombre se presenta Faro en una pestaña, según la dirección de su página principal. Es lo que va en `User-Agent` y lo que tiene que decir
/// `navigator.userAgent`.
///
/// ```
/// use faro_http::user_agent;
/// use faro_url::Url;
///
/// let name = user_agent(&Url::parse("https://ejemplo.es/")?);
/// assert!(name.starts_with("Mozilla/5.0 (") && name.contains(" Faro/"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn user_agent(top_level: &Url) -> &'static str {
    // Estos comprueban que quien lleva el nombre de Chrome lo sea, y a los demás no les abren. Al que no lo lleva, sí.
    let host = top_level.host_str();
    let is_strict = registrable_domain(&host).is_some_and(|site| site == "nytimes.com" || site.starts_with("ebay."));
    if is_strict { PLAIN } else { COMMON }
}

/// El nombre que va en una petición.
pub(crate) fn sent_with(request: &Request) -> &'static str {
    match &request.initiator {
        Some(page) if request.destination != Destination::Document => user_agent(page.top_level()),
        _ => user_agent(&request.url),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::Initiator;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn segun_la_pagina_principal() {
        for strict in
            ["https://www.nytimes.com/es/", "https://ebay.com/", "https://www.ebay.co.uk/x", "http://ebay.es/"]
        {
            assert_eq!(user_agent(&url(strict)), PLAIN, "{strict}");
        }
        let common = [
            "https://a.es/",
            "https://noebay.com/",
            "https://ebay.com.malo.es/",
            "https://ebay.malo.es/",
            "http://127.0.0.1/",
            "https://ebay/",
            "about:blank",
            "file:///ebay.com/",
            "data:text/html,x",
        ];
        for common in common {
            assert_eq!(user_agent(&url(common)), COMMON, "{common}");
        }
    }

    #[test]
    fn todo_lo_de_una_pestana_va_con_el_mismo() {
        let page = Initiator::page(&url("https://ebay.es/"));
        let framed =
            Initiator { top_level: Some(url("https://ebay.es/")), ..Initiator::page(&url("https://anuncios.es/")) };
        for from in [&page, &framed] {
            assert_eq!(sent_with(&Request::fetch(url("https://otro.es/a.js"), from)), PLAIN);
        }
        // La página que se abre desde ahí ya es otra.
        let mut next = Request::navigate(url("https://otro.es/"));
        next.initiator = Some(page);
        assert_eq!(sent_with(&next), COMMON);
        assert_eq!(sent_with(&Request::navigate(url("https://ebay.es/"))), PLAIN);
    }
}
