//! Qué direcciones son del mismo sitio, y cuáles son de fiar.

use faro_url::{Host, Origin, Url};

use crate::cookie::registrable_domain;

/// Si dos direcciones son del mismo sitio: el mismo esquema y el mismo dominio registrado. `ws` cuenta como `http`, y `wss`, como `https`.
pub fn is_same_site(a: &Url, b: &Url) -> bool {
    is_same_host_site(a.host(), b.host()) && secure_name(a.scheme()) == secure_name(b.scheme())
}

/// Lo mismo entre el origen de una página y una dirección. Un origen opaco no es del mismo sitio que nadie.
pub(crate) fn is_origin_same_site(origin: &Origin, url: &Url) -> bool {
    match origin {
        Origin::Opaque(_) => false,
        Origin::Tuple(scheme, host, _) => {
            is_same_host_site(Some(host), url.host()) && secure_name(scheme) == secure_name(url.scheme())
        }
    }
}

fn secure_name(scheme: &str) -> &str {
    match scheme {
        "ws" => "http",
        "wss" => "https",
        other => other,
    }
}

fn is_same_host_site(a: Option<&Host>, b: Option<&Host>) -> bool {
    match (a, b) {
        (Some(Host::Domain(a)), Some(Host::Domain(b))) => {
            a == b || registrable_domain(a).is_some_and(|site| registrable_domain(b) == Some(site))
        }
        (Some(Host::Empty), _) => false,
        _ => a.is_some() && a == b,
    }
}

/// Si nadie por el camino puede leer o cambiar lo que viaja: va cifrado, o no sale de esta máquina.
pub fn is_trustworthy(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "wss" | "file" | "about" | "data") || url.host().is_some_and(is_loopback)
}

/// Si es esta misma máquina.
pub(crate) fn is_loopback(host: &Host) -> bool {
    match host {
        Host::Domain(name) => {
            let name = name.strip_suffix('.').unwrap_or(name);
            name == "localhost" || name.ends_with(".localhost")
        }
        Host::Ipv4(ip) => ip >> 24 == 127,
        Host::Ipv6(parts) => *parts == [0, 0, 0, 0, 0, 0, 0, 1],
        Host::Opaque(_) | Host::Empty => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismo_sitio() {
        let same = |a: &str, b: &str| is_same_site(&Url::parse(a).unwrap(), &Url::parse(b).unwrap());
        assert!(same("https://a.ejemplo.co.uk/", "https://ejemplo.co.uk:8443/x"));
        assert!(same("wss://ejemplo.es/", "https://www.ejemplo.es/"));
        assert!(same("http://127.0.0.1:1/", "http://127.0.0.1:2/"));
        assert!(same("http://localhost:1/", "http://localhost/"));
        assert!(!same("http://ejemplo.es/", "https://ejemplo.es/"), "con distinto esquema");
        assert!(!same("https://ana.github.io/", "https://luis.github.io/"));
        assert!(!same("https://co.uk/", "https://a.co.uk/"));
        assert!(!same("http://127.0.0.1/", "http://localhost/"));
        assert!(!same("file:///a", "file:///a"));
    }

    #[test]
    fn de_fiar() {
        let check = |url: &str| is_trustworthy(&Url::parse(url).unwrap());
        assert!(
            ["https://a/", "http://localhost/", "http://a.localhost:8/", "http://127.9.9.9/", "http://[::1]/"]
                .into_iter()
                .all(check)
        );
        assert!(!["http://a/", "http://localhost.es/", "http://128.0.0.1/", "ftp://a/"].into_iter().any(check));
    }
}
