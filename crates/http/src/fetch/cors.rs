//! CORS (Fetch §3.3): cuándo puede un guion leer la respuesta de otro origen, y cuándo hay que preguntar antes de pedir nada.
//!
//! Son funciones puras. `web` usa las públicas para las guardas de `Headers`; el resto lo aplica [`Client`](crate::Client) por su cuenta.

use std::collections::HashMap;

use faro_url::{Host, Origin, Url};

use crate::cookie::registrable_domain;
use crate::error::{Error, ErrorKind, Result};
use crate::fetch::site;
use crate::headers::Headers;
use crate::request::Request;
use crate::syntax;

/// Lo que puede medir, en total, lo que se manda a otro origen sin preguntarle.
const MAX_SAFELISTED: usize = 1024;

/// Métodos que cualquier página podía usar ya con un formulario.
pub fn is_safelisted_method(method: &str) -> bool {
    matches!(method, "GET" | "HEAD" | "POST")
}

/// Cabeceras que se pueden mandar a otro origen sin preguntar, porque un formulario ya podía mandar algo equivalente.
pub fn is_safelisted_request_header(name: &str, value: &str) -> bool {
    if value.chars().count() > 128 {
        return false;
    }
    let is_unsafe = |c: char| c < ' ' && c != '\t' || "\"():<>?@[\\]{}\u{7f}".contains(c);
    match name.to_ascii_lowercase().as_str() {
        "accept" => !value.contains(is_unsafe),
        "accept-language" | "content-language" => {
            value.chars().all(|c| c.is_ascii_alphanumeric() || " *,-.;=".contains(c))
        }
        "content-type" => {
            let essence = syntax::trim(value.split(';').next().unwrap_or("")).to_ascii_lowercase();
            !value.contains(is_unsafe)
                && matches!(
                    essence.as_str(),
                    "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"
                )
        }
        "range" => value.strip_prefix("bytes=").and_then(|range| range.split_once('-')).is_some_and(|(start, end)| {
            let number = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
            !start.is_empty() && number(start) && number(end)
        }),
        _ => false,
    }
}

/// Si se puede mandar a otro origen sin pedirle permiso ni después (`mode: 'no-cors'`, Fetch §2.2.2).
pub fn is_simple_request_header(name: &str, value: &str) -> bool {
    !name.eq_ignore_ascii_case("range") && is_safelisted_request_header(name, value)
}

/// Cabeceras que un guion no puede poner: las controla el navegador, y falsearlas engañaría al servidor. `User-Agent` ya no está en la norma, pero Chrome
/// tampoco la deja.
pub fn is_forbidden_request_header(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "accept-charset"
        | "accept-encoding"
        | "access-control-request-headers"
        | "access-control-request-method"
        | "connection"
        | "content-length"
        | "cookie"
        | "cookie2"
        | "date"
        | "dnt"
        | "expect"
        | "host"
        | "keep-alive"
        | "origin"
        | "referer"
        | "set-cookie"
        | "te"
        | "trailer"
        | "transfer-encoding"
        | "upgrade"
        | "user-agent"
        | "via" => true,
        "x-http-method" | "x-http-method-override" | "x-method-override" => syntax::list(value)
            .any(|method| ["CONNECT", "TRACE", "TRACK"].iter().any(|m| method.eq_ignore_ascii_case(m))),
        _ => name.starts_with("proxy-") || name.starts_with("sec-"),
    }
}

/// Cabeceras de respuesta que un guion no ve nunca.
pub fn is_forbidden_response_header(name: &str) -> bool {
    ["set-cookie", "set-cookie2"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// Si un guion puede ver una cabecera de la respuesta de otro origen, siendo `exposed` las que el servidor deja ver.
pub(crate) fn is_exposed(name: &str, exposed: &[String]) -> bool {
    let name = name.to_ascii_lowercase();
    let is_safelisted = matches!(
        name.as_str(),
        "cache-control"
            | "content-language"
            | "content-length"
            | "content-type"
            | "expires"
            | "last-modified"
            | "pragma"
    );
    !is_forbidden_response_header(&name)
        && (is_safelisted || exposed.contains(&name) || exposed.iter().any(|e| e == "*"))
}

/// Las que hay que dejar ver según `Access-Control-Expose-Headers`. El asterisco solo es un comodín si no se han mandado cookies.
pub(crate) fn exposed_headers(headers: &Headers, has_credentials: bool) -> Vec<String> {
    let names = headers.list("access-control-expose-headers").map(str::to_ascii_lowercase);
    names.filter(|name| name != "*" || !has_credentials).collect()
}

/// Las cabeceras de la petición por las que hay que preguntar, en minúsculas, ordenadas y sin repetir (Fetch §2.2.2).
pub(crate) fn unsafe_request_headers(headers: &Headers) -> Vec<String> {
    let safe_size: usize = headers
        .iter()
        .filter(|(n, v)| is_safelisted_request_header(n, v))
        .map(|(_, value)| value.chars().count())
        .sum();
    let is_unsafe =
        |&(name, value): &(&str, &str)| safe_size > MAX_SAFELISTED || !is_safelisted_request_header(name, value);
    let mut names: Vec<String> = headers.iter().filter(is_unsafe).map(|(name, _)| name.to_ascii_lowercase()).collect();
    names.sort_unstable();
    names.dedup();
    names
}

pub(crate) fn needs_preflight(request: &Request) -> bool {
    if request.is_event_stream {
        return false;
    }
    !is_safelisted_method(&request.method) || !unsafe_request_headers(&request.headers).is_empty()
}

/// Cabeceras de la pregunta previa. `Origin` lo pone quien monta la petición, como en las demás.
pub(crate) fn preflight_headers(request: &Request) -> Headers {
    let mut headers = Headers::from([("Accept", "*/*"), ("Access-Control-Request-Method", request.method.as_str())]);
    let names = unsafe_request_headers(&request.headers);
    if !names.is_empty() {
        headers.append("Access-Control-Request-Headers", &names.join(","));
    }
    headers
}

fn denied(url: &str, reason: &str) -> Error {
    Error::new(ErrorKind::Cors, format!("«{url}» no deja que esta página lea su respuesta: {reason}"))
}

/// Si el servidor da permiso a este origen (Fetch §4.10, «CORS check»). `origin` es el valor que se mandó en `Origin`.
pub(crate) fn check_response(request: &Request, origin: &str, has_credentials: bool, headers: &Headers) -> Result<()> {
    let denied = |reason: &str| Err(denied(&request.url.href(), reason));
    let Some(allowed) = headers.get_joined("access-control-allow-origin") else {
        return denied("no manda la cabecera Access-Control-Allow-Origin");
    };
    if allowed == "*" {
        return if has_credentials {
            denied("acepta cualquier origen (*), pero eso no vale si se mandan cookies")
        } else {
            Ok(())
        };
    }
    if allowed != origin {
        return denied(&format!("solo se lo permite a «{allowed}», y esta es de «{origin}»"));
    }
    if has_credentials && headers.get_joined("access-control-allow-credentials").as_deref() != Some("true") {
        return denied("no acepta peticiones con cookies (falta Access-Control-Allow-Credentials)");
    }
    Ok(())
}

/// Lo que un servidor ha dicho que acepta de un origen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Grant {
    methods: Vec<String>,
    headers: Vec<String>,
    /// Los asteriscos valen de comodín.
    allows_wildcard: bool,
    expires: i64,
}

impl Grant {
    /// Lee la respuesta a la pregunta previa, que ya ha pasado [`check_response`].
    pub fn from_response(
        request: &Request,
        status: u16,
        headers: &Headers,
        has_credentials: bool,
        now: i64,
    ) -> Result<Grant> {
        if !(200..300).contains(&status) {
            return Err(denied(&request.url.href(), &format!("a la pregunta previa contesta con un error {status}")));
        }
        // Lo normal son cinco segundos, y más de dos horas no se cree a nadie.
        let max_age =
            headers.get("access-control-max-age").and_then(|age| age.parse::<i64>().ok()).unwrap_or(5).clamp(0, 7200);
        Ok(Grant {
            methods: headers.list("access-control-allow-methods").map(str::to_owned).collect(),
            headers: headers.list("access-control-allow-headers").map(str::to_ascii_lowercase).collect(),
            allows_wildcard: !has_credentials,
            expires: now.saturating_add(max_age),
        })
    }

    /// Si permite esta petición.
    pub fn check(&self, request: &Request) -> Result<()> {
        let has = |list: &[String], item: &str| list.iter().any(|allowed| allowed == item);
        if !is_safelisted_method(&request.method)
            && !has(&self.methods, &request.method)
            && !(self.allows_wildcard && has(&self.methods, "*"))
        {
            return Err(denied(
                &request.url.href(),
                &format!("no acepta el método {} desde otra página", request.method),
            ));
        }
        for name in unsafe_request_headers(&request.headers) {
            // `Authorization` no entra en el comodín: hay que nombrarla.
            let by_wildcard = self.allows_wildcard && name != "authorization" && has(&self.headers, "*");
            if !has(&self.headers, &name) && !by_wildcard {
                return Err(denied(&request.url.href(), &format!("no acepta la cabecera {name} desde otra página")));
            }
        }
        Ok(())
    }
}

/// Permisos recientes, para no preguntar dos veces lo mismo.
#[derive(Debug, Default)]
pub(crate) struct PreflightCache(HashMap<(String, String, bool), Grant>);

const MAX_GRANTS: usize = 1000;

impl PreflightCache {
    pub fn allows(&self, origin: &str, request: &Request, has_credentials: bool, now: i64) -> bool {
        let key = (origin.to_owned(), request.url.without_fragment().href(), has_credentials);
        self.0.get(&key).is_some_and(|grant| grant.expires > now && grant.check(request).is_ok())
    }

    pub fn insert(&mut self, origin: &str, request: &Request, has_credentials: bool, grant: Grant, now: i64) {
        if self.0.len() >= MAX_GRANTS {
            self.0.retain(|_, grant| grant.expires > now);
        }
        if self.0.len() < MAX_GRANTS && grant.expires > now {
            self.0.insert((origin.to_owned(), request.url.without_fragment().href(), has_credentials), grant);
        }
    }

    pub fn remove(&mut self, origin: &str, request: &Request, has_credentials: bool) {
        self.0.remove(&(origin.to_owned(), request.url.without_fragment().href(), has_credentials));
    }
}

/// `Cross-Origin-Resource-Policy`: un servidor puede prohibir que otros usen sus recursos incluso sin leerlos (Fetch §3.7).
pub(crate) fn check_resource_policy(request: &Request, origin: &Origin, headers: &Headers) -> Result<()> {
    // Una dirección IP no es de ningún dominio registrado, y para Chromium eso basta para no ser del mismo sitio que nadie.
    let has_domain =
        |url: &Url| url.host().and_then(Host::domain).is_some_and(|name| registrable_domain(name).is_some());
    let is_same_origin = *origin == request.url.origin();
    let is_allowed = match headers.get_joined("cross-origin-resource-policy").as_deref() {
        Some("same-origin") => is_same_origin,
        Some("same-site") => {
            is_same_origin || has_domain(&request.url) && site::is_origin_same_site(origin, &request.url)
        }
        _ => true,
    };
    if is_allowed {
        return Ok(());
    }
    Err(Error::new(ErrorKind::Cors, format!("«{}» no deja que lo usen páginas de otros sitios", request.url.href())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::Initiator;
    use faro_url::Url;

    fn request(method: &str, headers: Headers) -> Request {
        let page = Initiator::page(&Url::parse("https://a.es/").unwrap());
        Request { method: method.into(), headers, ..Request::fetch(Url::parse("https://b.es/x").unwrap(), &page) }
    }

    #[test]
    fn cuando_hay_que_preguntar() {
        let ask =
            |method: &str, name: &str, value: &str| needs_preflight(&request(method, Headers::from([(name, value)])));
        for (method, name, value, expected) in [
            ("GET", "Accept", "text/html", false),
            ("GET", "Accept", "text/html;x=\"y\"", true),
            ("POST", "Content-Type", "Text/Plain; charset=utf-8", false),
            ("POST", "Content-Type", "application/json", true),
            ("POST", "Content-Type", "text/plain, application/json", true),
            ("PUT", "Accept", "*/*", true),
            ("get", "Accept", "*/*", true),
            ("GET", "X-A", "1", true),
            ("GET", "Accept-Language", "es-ES,es;q=0.9", false),
            ("GET", "Accept-Language", "es@", true),
            ("GET", "Range", "bytes=0-10", false),
            ("GET", "Range", "bytes=-10", true),
            ("GET", "Range", "bytes=0-1,5-6", true),
        ] {
            assert_eq!(ask(method, name, value), expected, "{method} {name}: {value}");
        }
        assert!(ask("GET", "Accept", &"a".repeat(129)));
        let many: Headers = (0..9).map(|_| ("Accept", "a".repeat(120))).collect();
        assert_eq!(unsafe_request_headers(&many), ["accept"], "entre todas pasan de 1024");
        let mixed = Headers::from([("X-B", "1"), ("Accept", "*/*"), ("x-a", "1"), ("x-b", "2")]);
        assert_eq!(preflight_headers(&request("PUT", mixed)).get("access-control-request-headers"), Some("x-a,x-b"));
    }

    #[test]
    fn permiso_de_lectura() {
        let check = |origin, credentials, pairs: &[(&str, &str)]| {
            check_response(&request("GET", Headers::new()), origin, credentials, &pairs.iter().copied().collect())
                .is_ok()
        };
        let (allow, creds) = ("Access-Control-Allow-Origin", "Access-Control-Allow-Credentials");
        assert!(check("https://a.es", false, &[(allow, "*")]));
        assert!(check("https://a.es", false, &[(allow, "https://a.es")]));
        assert!(check("null", false, &[(allow, "null")]));
        assert!(check("https://a.es", true, &[(allow, "https://a.es"), (creds, "true")]));
        assert!(!check("https://a.es", false, &[]));
        assert!(!check("https://a.es", false, &[(allow, "https://a.es/")]));
        assert!(!check("https://a.es", false, &[(allow, "https://a.es"), (allow, "https://a.es")]));
        assert!(!check("https://a.es", true, &[(allow, "*"), (creds, "true")]));
        assert!(!check("https://a.es", true, &[(allow, "https://a.es"), (creds, "True")]));
    }

    #[test]
    fn permisos_de_la_pregunta_previa() {
        let grant = |pairs: &[(&str, &str)], credentials| {
            Grant::from_response(&request("PUT", Headers::new()), 204, &pairs.iter().copied().collect(), credentials, 0)
                .unwrap()
        };
        let put = request("PUT", Headers::from([("X-A", "1")]));
        let with_key = request("GET", Headers::from([("Authorization", "1")]));
        let (methods, names) = ("Access-Control-Allow-Methods", "Access-Control-Allow-Headers");
        assert!(grant(&[(methods, "PATCH, PUT"), (names, "x-b,X-a")], true).check(&put).is_ok());
        assert!(grant(&[(methods, "*"), (names, "*")], false).check(&put).is_ok());
        assert!(grant(&[(methods, "*"), (names, "*")], true).check(&put).is_err(), "con cookies no hay comodines");
        assert!(grant(&[(methods, "put"), (names, "*")], false).check(&put).is_err(), "el método distingue mayúsculas");
        assert!(grant(&[(methods, "PUT")], false).check(&put).is_err());
        assert!(grant(&[(names, "*")], false).check(&with_key).is_err());
        assert!(grant(&[(names, "*, authorization")], false).check(&with_key).is_ok());
        assert!(Grant::from_response(&put, 301, &Headers::new(), false, 0).is_err());

        let mut cache = PreflightCache::default();
        let long = grant(&[(methods, "PUT"), (names, "x-a"), ("Access-Control-Max-Age", "99999")], false);
        cache.insert("https://a.es", &put, false, long, 0);
        assert!(cache.allows("https://a.es", &put, false, 7199) && !cache.allows("https://a.es", &put, false, 7200));
        assert!(!cache.allows("https://c.es", &put, false, 1) && !cache.allows("https://a.es", &put, true, 1));
        assert!(!cache.allows("https://a.es", &with_key, false, 1), "permite otras cabeceras");
    }

    #[test]
    fn lo_que_ve_un_guion() {
        let exposed = exposed_headers(&Headers::from([("Access-Control-Expose-Headers", "X-A, *")]), true);
        assert_eq!(exposed, ["x-a"]);
        assert!(is_exposed("X-a", &exposed) && is_exposed("Content-Type", &exposed) && !is_exposed("x-b", &exposed));
        let all = exposed_headers(&Headers::from([("Access-Control-Expose-Headers", "*")]), false);
        assert!(is_exposed("x-b", &all) && !is_exposed("Set-Cookie", &all));
    }
}
