//! Lo que no se pide aunque se pueda: puertos de otros servicios, archivos locales desde internet, HTTP desde una página segura. Y HSTS, los
//! sitios que han pedido que nunca se les hable sin cifrar.

use std::collections::HashMap;

use faro_url::{Host, Origin, Url};

use crate::cookie::registrable_domain;
use crate::error::{Error, ErrorKind, Result};
use crate::fetch::site;
use crate::headers::Headers;
use crate::request::{Destination, Initiator, Request};
use crate::syntax;

/// Puertos de servicios que no son HTTP pero podrían entender como órdenes suyas una petición (Fetch §2.10, «bad port»).
#[rustfmt::skip]
const BAD_PORTS: [u16; 83] = [
    0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110, 111, 113, 115, 117,
    119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636,
    989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080,
];

pub(crate) fn check_port(url: &Url) -> Result<()> {
    match url.port_or_default().filter(|port| BAD_PORTS.contains(port)) {
        None => Ok(()),
        Some(port) => Err(Error::new(
            ErrorKind::Blocked,
            format!("el puerto {port} es de otro servicio y no se puede usar para páginas"),
        )),
    }
}

/// Solo la persona, u otra página que ya sea un archivo, puede abrir un archivo.
pub(crate) fn check_local_access(request: &Request) -> Result<()> {
    match &request.initiator {
        Some(page) if page.url.scheme() != "file" => {
            Err(Error::new(ErrorKind::Blocked, "una página de internet no puede leer los archivos de este equipo"))
        }
        _ => Ok(()),
    }
}

/// Si quien pide algo es una página segura, o va dentro de una. Cuenta el origen y no solo la dirección: una página `blob:` hecha por un sitio seguro es
/// tan segura como él.
pub(crate) fn is_from_secure_page(page: &Initiator) -> bool {
    let is_secure = |origin: &Origin| matches!(origin, Origin::Tuple(scheme, ..) if scheme == "https");
    is_secure(&page.origin) || is_secure(&page.url.origin()) || is_secure(&page.top_level().origin())
}

/// Contenido mixto (Mixed Content §4): lo que una página segura pide sin cifrar se pasa a HTTPS si es una imagen, un sonido o un vídeo, y si
/// no, se bloquea. Navegar siempre se puede.
pub(crate) fn fix_mixed_content(request: &mut Request) -> Result<()> {
    let Some(page) = &request.initiator else { return Ok(()) };
    let is_secure_page = is_from_secure_page(page);
    let is_new_document = request.destination == Destination::Document;
    if !is_secure_page || is_new_document || request.url.scheme() != "http" || site::is_trustworthy(&request.url) {
        return Ok(());
    }
    if request.destination.is_upgradable_media() && matches!(request.url.host(), Some(Host::Domain(_))) {
        request.url = secured(&request.url);
        return Ok(());
    }
    Err(Error::new(
        ErrorKind::Blocked,
        format!("la página es segura y pide «{}» sin cifrar: cualquiera podría haberlo cambiado", request.url.href()),
    ))
}

/// La misma dirección por HTTPS (o WSS). El puerto 80 pasa a ser el 443; otro puerto se queda.
pub(crate) fn secured(url: &Url) -> Url {
    let mut url = url.clone();
    url.set_protocol(if url.scheme() == "ws" { "wss" } else { "https" });
    url
}

/// Los servidores que han pedido HTTPS para siempre (RFC 6797).
#[derive(Debug, Default)]
pub(crate) struct Hsts(HashMap<String, Policy>);

#[derive(Debug)]
struct Policy {
    expires: i64,
    includes_subdomains: bool,
}

/// Para que nadie llene la memoria visitando un millón de subdominios.
const MAX_HSTS: usize = 10_000;

impl Hsts {
    /// Toma nota de la cabecera de una respuesta. Solo vale si llegó cifrada: si no, la podría haber puesto cualquiera.
    pub fn receive(&mut self, url: &Url, headers: &Headers, now: i64) {
        let (Some(Host::Domain(host)), "https" | "wss", Some(value)) =
            (url.host(), url.scheme(), headers.get("strict-transport-security"))
        else {
            return;
        };
        let host = relative(host);
        // La sintaxis es la de los parámetros de otra cabecera, pero sin nada delante.
        let value = format!(";{value}");
        let (mut max_age, mut includes_subdomains) = (None, false);
        for (name, value) in syntax::parameters(&value) {
            if name.eq_ignore_ascii_case("max-age") {
                if max_age.is_some() || value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return;
                }
                max_age = Some(value.parse().unwrap_or(i64::MAX));
            } else if name.eq_ignore_ascii_case("includesubdomains") {
                includes_subdomains = true;
            }
        }
        match max_age {
            None => {}
            Some(0) => {
                self.0.remove(host);
            }
            Some(seconds) => {
                if self.0.len() >= MAX_HSTS {
                    self.0.retain(|_, policy| policy.expires > now);
                }
                if self.0.len() >= MAX_HSTS && !self.0.contains_key(host) {
                    self.forget_one();
                }
                self.0.insert(host.to_owned(), Policy { expires: now.saturating_add(seconds), includes_subdomains });
            }
        }
    }

    /// Hace sitio a costa del sitio que más tiene: quien llene esto con sus subdominios solo se perjudica a sí mismo.
    fn forget_one(&mut self) {
        let site = |host: &String| registrable_domain(host).unwrap_or(host).to_owned();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for host in self.0.keys() {
            *counts.entry(site(host)).or_default() += 1;
        }
        let Some(largest) = counts.into_iter().max_by_key(|(_, count)| *count).map(|(name, _)| name) else { return };
        // El dominio principal es el último en irse: es el que protege a los demás.
        let victim = self.0.keys().filter(|host| site(host) == largest).max_by_key(|host| host.len()).cloned();
        if let Some(victim) = victim {
            self.0.remove(&victim);
        }
    }

    /// Si hay que pedir una dirección por HTTPS aunque diga `http`.
    pub fn applies_to(&self, url: &Url, now: i64) -> bool {
        let (Some(Host::Domain(host)), "http" | "ws") = (url.host(), url.scheme()) else { return false };
        let is_active = |name: &str, is_parent: bool| {
            self.0.get(name).is_some_and(|policy| policy.expires > now && (policy.includes_subdomains || !is_parent))
        };
        let mut rest = relative(host);
        if is_active(rest, false) {
            return true;
        }
        while let Some((_, parent)) = rest.split_once('.') {
            if is_active(parent, true) {
                return true;
            }
            rest = parent;
        }
        false
    }
}

/// El nombre sin el punto final. `http://ejemplo.es./` es el mismo servidor que `http://ejemplo.es/`, y no puede librarse de la política.
fn relative(host: &str) -> &str {
    host.strip_suffix('.').unwrap_or(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn hsts() {
        let mut hsts = Hsts::default();
        let mut receive = |from: &str, value: &str, now| {
            hsts.receive(&url(from), &Headers::from([("Strict-Transport-Security", value)]), now)
        };
        receive("https://a.es/", "Max-Age=\"100\" ; includeSubDomains; preload", 0);
        receive("https://b.es/", "max-age=100", 0);
        receive("http://c.es/", "max-age=100", 0);
        receive("https://1.2.3.4/", "max-age=100", 0);
        receive("https://d.es/", "max-age=1; max-age=2", 0);
        receive("https://e.es/", "includeSubDomains", 0);
        receive("https://f.es/", "max-age=99999999999999999999999", 0);
        receive("https://g.es/", "max-age=100", 0);
        receive("https://g.es/", "max-age=0", 1);
        receive("https://h.es./", "max-age=100", 0);
        let applies = |to: &str, now| hsts.applies_to(&url(to), now);
        assert!(
            applies("http://a.es/", 99)
                && applies("http://x.y.a.es/", 99)
                && applies("ws://b.es/", 99)
                && applies("http://f.es/", 1 << 60)
        );
        assert!(applies("http://a.es./", 99) && applies("http://x.a.es./", 99) && applies("http://h.es/", 99));
        assert!(!applies("http://a.es/", 100), "caducada");
        for no in [
            "http://x.b.es/",
            "http://c.es/",
            "http://1.2.3.4/",
            "http://d.es/",
            "http://e.es/",
            "http://g.es/",
            "http://xa.es/",
            "https://a.es/",
        ] {
            assert!(!applies(no, 50), "{no}");
        }
        assert_eq!(secured(&url("http://a.es/x")).href(), "https://a.es/x");
        assert_eq!(secured(&url("ws://a.es:81/x")).href(), "wss://a.es:81/x");
    }

    /// Un sitio con muchos subdominios no puede hacer que se olviden, o que no se apunten, las políticas de los demás.
    #[test]
    fn llenar_la_lista_solo_perjudica_a_quien_la_llena() {
        let mut hsts = Hsts::default();
        let headers = Headers::from([("Strict-Transport-Security", "max-age=1000")]);
        hsts.receive(&url("https://banco.es/"), &headers, 0);
        for i in 0..MAX_HSTS + 20 {
            hsts.receive(&url(&format!("https://{i}.malo.com/")), &headers, 0);
        }
        hsts.receive(&url("https://otro.es/"), &headers, 0);
        assert_eq!(hsts.0.len(), MAX_HSTS);
        assert!(hsts.applies_to(&url("http://banco.es/"), 1) && hsts.applies_to(&url("http://otro.es/"), 1));
    }

    #[test]
    fn contenido_mixto() {
        let page = Initiator::page(&url("https://a.es/"));
        let check = |target: &str, destination, page: &Initiator| {
            let mut request = Request::subresource(url(target), destination, page);
            fix_mixed_content(&mut request).map(|()| request.url.href()).map_err(|e| e.kind())
        };
        assert_eq!(check("http://b.es/x", Destination::Image, &page).as_deref(), Ok("https://b.es/x"));
        assert_eq!(check("http://b.es/x", Destination::Script, &page), Err(ErrorKind::Blocked));
        assert_eq!(check("http://1.2.3.4/x", Destination::Image, &page), Err(ErrorKind::Blocked));
        assert_eq!(check("http://localhost/x", Destination::Script, &page).as_deref(), Ok("http://localhost/x"));
        assert_eq!(check("http://b.es/x", Destination::Document, &page).as_deref(), Ok("http://b.es/x"));
        assert_eq!(
            check("http://b.es/x", Destination::Script, &Initiator::page(&url("http://a.es/"))).as_deref(),
            Ok("http://b.es/x")
        );
        // Una página hecha por otra segura, y una así dentro de un marco aislado.
        let blob = Initiator::page(&url("blob:https://a.es/1234"));
        assert_eq!(check("http://b.es/x", Destination::Script, &blob), Err(ErrorKind::Blocked));
        let isolated = Initiator { origin: url("data:,").origin(), ..blob };
        assert_eq!(check("http://b.es/x", Destination::Script, &isolated), Err(ErrorKind::Blocked));
        let framed = Initiator { top_level: Some(url("https://a.es/")), ..Initiator::page(&url("http://localhost/")) };
        assert_eq!(check("http://b.es/x", Destination::Script, &framed), Err(ErrorKind::Blocked));
    }

    #[test]
    fn puertos_y_archivos() {
        assert!(check_port(&url("http://a.es:25/")).is_err() && check_port(&url("http://a.es:8080/")).is_ok());
        let file =
            |page: &str| check_local_access(&Request::fetch(url("file:///etc/hosts"), &Initiator::page(&url(page))));
        assert!(file("https://a.es/").is_err() && file("data:text/html,x").is_err() && file("file:///a.html").is_ok());
        assert!(check_local_access(&Request::navigate(url("file:///"))).is_ok());
    }
}
