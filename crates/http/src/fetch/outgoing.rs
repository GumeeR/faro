//! Las cabeceras que el navegador añade a cada petición: quién es, qué acepta, desde dónde se pide.

use faro_url::{Origin, Url};

use crate::cookie::SiteContext;
use crate::fetch::{name, referrer::ReferrerPolicy, site};
use crate::headers::Headers;
use crate::request::{Destination, Mode, Priority, Referrer, Request};
use crate::syntax;

/// Lo que se dice de la persona en cada petición. Con qué nombre se presenta Faro está en [`name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    pub languages: String,
}

/// Una petición en marcha: lo que hay que recordar de las redirecciones que lleva.
#[derive(Debug, Clone)]
pub(crate) struct Trip {
    pub request: Request,
    /// Direcciones por las que ha pasado, sin la de ahora.
    pub redirects: Vec<Url>,
    /// Ha saltado entre orígenes ajenos: el último no debe saber quién pregunta, porque el del medio podría estar haciéndose pasar por él.
    pub is_tainted: bool,
}

impl Trip {
    pub fn new(request: Request) -> Trip {
        Trip { request, redirects: Vec::new(), is_tainted: false }
    }

    /// Anota que `request` ya apunta a la dirección siguiente.
    pub fn moved_from(&mut self, previous: Url) {
        let left = previous.origin();
        let asker = self.request.initiator.as_ref().map(|page| &page.origin);
        self.is_tainted |= left != self.request.url.origin() && asker != Some(&left);
        self.redirects.push(previous);
    }

    /// El origen de quien pide, si es una página.
    pub fn origin(&self) -> Option<&Origin> {
        self.request.initiator.as_ref().map(|page| &page.origin)
    }

    /// Como viaja en `Origin`.
    pub fn origin_text(&self) -> String {
        self.origin().filter(|_| !self.is_tainted).map_or("null".into(), Origin::to_string)
    }

    fn urls(&self) -> impl Iterator<Item = &Url> {
        self.redirects.iter().chain([&self.request.url])
    }

    /// Valor de `Sec-Fetch-Site`: la relación más lejana entre quien pide y cualquiera de las direcciones por las que ha pasado.
    pub fn site_relation(&self) -> &'static str {
        let Some(origin) = self.origin() else { return "none" };
        if self.urls().any(|url| !site::is_origin_same_site(origin, url)) {
            "cross-site"
        } else if self.urls().any(|url| url.origin() != *origin) {
            "same-site"
        } else {
            "same-origin"
        }
    }

    /// Qué cookies pueden acompañar a la petición y cuáles puede poner la respuesta.
    pub fn cookie_contexts(&self) -> (SiteContext, SiteContext) {
        let request = &self.request;
        let is_top_navigation = request.destination == Destination::Document;
        let Some(page) = &request.initiator else { return (SiteContext::Strict, SiteContext::Strict) };
        let is_own_site = site::is_origin_same_site(&page.origin, &request.url);
        if is_top_navigation {
            // El documento va a ser el principal: sus cookies serán propias, venga de donde venga.
            let send = if is_own_site {
                SiteContext::Strict
            } else if request.is_safe_method() {
                SiteContext::Lax
            } else {
                SiteContext::CrossSite
            };
            return (send, SiteContext::Strict);
        }
        let is_first_party = is_own_site && site::is_same_site(page.top_level(), &request.url);
        let context = if is_first_party { SiteContext::Strict } else { SiteContext::CrossSite };
        (context, context)
    }

    /// Valor de `Referer`.
    pub fn referrer(&self) -> Option<String> {
        let source = match &self.request.referrer {
            Referrer::None => return None,
            Referrer::Client => &self.request.initiator.as_ref()?.url,
            Referrer::Url(url) => url,
        };
        self.request.referrer_policy.referrer_for(source, &self.request.url)
    }

    /// Deja fijo `Referer` como quedó en esta dirección: las siguientes solo pueden recortarlo más (Fetch §4.1). Si no, un servidor de fuera
    /// podría devolver la petición a casa con la dirección completa.
    pub fn settle_referrer(&mut self) {
        let settled = self.referrer().and_then(|text| Url::parse(&text).ok());
        self.request.referrer = settled.map_or(Referrer::None, Referrer::Url);
    }

    /// `Origin` acompaña a lo que un guion puede leer de otro origen y a todo lo que puede cambiar algo en el servidor (Fetch §3.1).
    fn origin_header(&self, is_cors: bool) -> Option<String> {
        if is_cors {
            return Some(self.origin_text());
        }
        if matches!(self.request.method.as_str(), "GET" | "HEAD") || self.request.initiator.is_none() {
            return None;
        }
        // Al navegar, con una política de referencia que lo oculta, `Origin` tampoco puede contarlo. La norma dice lo mismo para el resto de
        // peticiones sin CORS, pero Chromium no lo cumple.
        let origin = self.origin_text();
        let page = &self.request.initiator.as_ref()?.url;
        let is_hidden = self.request.mode == Mode::Navigate
            && match self.request.referrer_policy {
                ReferrerPolicy::NoReferrer => true,
                ReferrerPolicy::SameOrigin => self.site_relation() != "same-origin",
                ReferrerPolicy::NoReferrerWhenDowngrade
                | ReferrerPolicy::StrictOrigin
                | ReferrerPolicy::StrictOriginWhenCrossOrigin => {
                    page.scheme() == "https" && self.request.url.scheme() != "https"
                }
                _ => false,
            };
        Some(if is_hidden { "null".into() } else { origin })
    }

    /// Todas las cabeceras de la petición. `is_cors` dice si la respuesta hay que comprobarla con CORS.
    pub fn headers(&self, identity: &Identity, is_cors: bool, cookies: &str) -> Headers {
        let request = &self.request;
        let mut headers = request.headers.clone();
        headers.set_default("User-Agent", name::sent_with(request));
        headers.set_default("Accept", accept(request.destination));
        // Con `Range` interesa el trozo tal cual, no el trozo de algo comprimido.
        headers
            .set_default("Accept-Encoding", if headers.contains("range") { "identity" } else { "gzip, deflate, br" });
        headers.set_default("Accept-Language", &identity.languages);
        if let Some(referrer) = self.referrer() {
            headers.set("Referer", &referrer);
        }
        if let Some(origin) = self.origin_header(is_cors) {
            headers.set("Origin", &origin);
        }
        if !cookies.is_empty() {
            headers.set("Cookie", cookies);
        }
        if !request.url.username().is_empty() || !request.url.password().is_empty() {
            let decode = |text: &str| faro_url::percent::decode(text.as_bytes());
            let pair = [&decode(request.url.username())[..], b":", &decode(request.url.password())].concat();
            headers.set_default("Authorization", &format!("Basic {}", syntax::base64_encode(&pair)));
        }
        if request.mode == Mode::Navigate {
            headers.set("Upgrade-Insecure-Requests", "1");
        }
        if site::is_trustworthy(&request.url) {
            headers.set("Sec-Fetch-Site", self.site_relation());
            headers.set("Sec-Fetch-Mode", mode_name(request.mode));
            headers.set("Sec-Fetch-Dest", request.destination.as_str());
            if request.mode == Mode::Navigate && request.user_activated {
                headers.set("Sec-Fetch-User", "?1");
            }
        }
        // RFC 9218: cuanto más bajo, antes. Es una pista para repartir una conexión HTTP/2.
        headers.set_default("Priority", priority_name(request.priority));
        headers
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Navigate => "navigate",
        Mode::SameOrigin => "same-origin",
        Mode::NoCors => "no-cors",
        Mode::Cors => "cors",
    }
}

fn priority_name(priority: Priority) -> &'static str {
    match priority {
        Priority::Highest => "u=0, i",
        Priority::High => "u=1, i",
        Priority::Medium => "u=3",
        Priority::Low => "u=4, i",
        Priority::Lowest => "u=5",
    }
}

/// Lo que Faro sabe usar para cada cosa. Solo se nombran los formatos que decodifica.
fn accept(destination: Destination) -> &'static str {
    match destination {
        _ if destination.is_navigation() => {
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8"
        }
        Destination::Image => "image/webp,image/svg+xml,image/*,*/*;q=0.8",
        Destination::Style => "text/css,*/*;q=0.1",
        _ => "*/*",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::Initiator;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn trip(page: &str, path: &[&str]) -> Trip {
        let mut trip = Trip::new(Request::fetch(url(path[0]), &Initiator::page(&url(page))));
        for next in &path[1..] {
            let previous = std::mem::replace(&mut trip.request.url, url(next));
            trip.moved_from(previous);
        }
        trip
    }

    #[test]
    fn relacion_y_origen_tras_las_redirecciones() {
        for (path, relation, origin) in [
            (&["https://a.es/x"][..], "same-origin", "https://a.es"),
            (&["https://b.a.es/x"], "same-site", "https://a.es"),
            (&["https://c.es/x"], "cross-site", "https://a.es"),
            (&["https://a.es/x", "https://c.es/"], "cross-site", "https://a.es"),
            (&["https://c.es/x", "https://a.es/"], "cross-site", "null"),
            (&["https://c.es/x", "https://c.es/y"], "cross-site", "https://a.es"),
            (&["https://c.es/x", "https://d.es/y"], "cross-site", "null"),
        ] {
            let trip = trip("https://a.es/", path);
            assert_eq!((trip.site_relation(), trip.origin_text().as_str()), (relation, origin), "{path:?}");
        }
    }

    #[test]
    fn contexto_de_las_cookies() {
        use SiteContext::*;
        let page = Initiator::page(&url("https://a.es/"));
        let framed = Initiator { top_level: Some(url("https://z.es/")), ..page.clone() };
        let link = |to: &str, method: &str| {
            let request =
                Request { initiator: Some(page.clone()), method: method.into(), ..Request::navigate(url(to)) };
            Trip::new(request).cookie_contexts()
        };
        assert_eq!(link("https://a.es/x", "POST"), (Strict, Strict));
        assert_eq!(link("https://b.es/", "GET"), (Lax, Strict));
        assert_eq!(link("https://b.es/", "POST"), (CrossSite, Strict));
        assert_eq!(Trip::new(Request::navigate(url("https://b.es/"))).cookie_contexts(), (Strict, Strict));
        let image = |to: &str, from: &Initiator| {
            Trip::new(Request::subresource(url(to), Destination::Image, from)).cookie_contexts()
        };
        assert_eq!(image("https://img.a.es/", &page), (Strict, Strict));
        assert_eq!(image("https://b.es/", &page), (CrossSite, CrossSite));
        assert_eq!(image("https://a.es/", &framed), (CrossSite, CrossSite), "dentro de una página de otro sitio");
    }

    #[test]
    fn cabeceras_de_una_navegacion() {
        let identity = Identity { languages: "es".into() };
        let mut request = Request::navigate(url("https://ana:cl%C3%A1ve@a.es/"));
        request.headers.append("accept", "x/y");
        let headers = Trip::new(request).headers(&identity, false, "a=1");
        let get = |name| headers.get(name);
        assert_eq!((get("accept"), get("cookie"), get("accept-language")), (Some("x/y"), Some("a=1"), Some("es")));
        assert_eq!(get("user-agent"), Some(name::user_agent(&url("https://a.es/"))));
        assert_eq!(
            (get("sec-fetch-site"), get("sec-fetch-user"), get("sec-fetch-dest")),
            (Some("none"), Some("?1"), Some("document"))
        );
        assert_eq!((get("origin"), get("referer")), (None, None));
        assert_eq!(get("authorization"), Some("Basic YW5hOmNsw6F2ZQ=="));
        assert!(
            !Trip::new(Request::navigate(url("http://a.es/"))).headers(&identity, false, "").contains("sec-fetch-site")
        );
    }
}
