//! Redirecciones: a dónde llevan y cómo cambian la petición (Fetch §4.4, «HTTP-redirect fetch»).

use crate::error::{Error, ErrorKind, Result};
use crate::headers::Headers;
use crate::request::{Mode, Request};

/// Cuántas se siguen antes de pensar que no acaban nunca.
pub(crate) const MAX_REDIRECTS: usize = 20;

/// Si una respuesta manda a otra dirección. Sin `Location`, o si está vacía, es una respuesta normal, con su cuerpo.
pub(crate) fn is_redirect(status: u16, headers: &Headers) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
        && headers.get("location").is_some_and(|location| !location.is_empty())
}

/// Convierte la petición en la siguiente.
pub(crate) fn follow(request: &mut Request, status: u16, headers: &Headers) -> Result<()> {
    let error = |what: String| Error::new(ErrorKind::Redirect, what);
    let mut locations = headers.get_all("location");
    let first = locations.next();
    if locations.any(|other| Some(other) != first) {
        return Err(error("el servidor redirige a dos direcciones distintas".into()));
    }
    let location = headers.get_utf8("location").unwrap_or_default();
    let mut target = request
        .url
        .join(&location)
        .map_err(|_| error(format!("el servidor redirige a «{location}», que no es una dirección válida")))?;
    if !matches!(target.scheme(), "http" | "https") {
        return Err(error(format!("el servidor redirige a una dirección «{}:», y eso no se permite", target.scheme())));
    }
    if target.fragment().is_none()
        && let Some(fragment) = request.url.fragment()
    {
        target.set_hash(fragment);
    }
    let is_same_origin = target.origin() == request.url.origin();
    let has_credentials = !target.username().is_empty() || !target.password().is_empty();
    if request.mode == Mode::Cors && has_credentials && !is_same_origin {
        return Err(Error::new(
            ErrorKind::Cors,
            "el servidor redirige a una dirección con usuario y contraseña, y CORS no lo permite",
        ));
    }
    // Los navegadores convierten POST en GET con 301 y 302 desde siempre; 307 y 308 existen para evitarlo.
    let becomes_get = match status {
        301 | 302 => request.method == "POST",
        303 => !matches!(request.method.as_str(), "GET" | "HEAD"),
        _ => false,
    };
    if becomes_get {
        request.method = "GET".into();
        request.body = None;
        for name in ["content-encoding", "content-language", "content-location", "content-type"] {
            request.headers.remove(name);
        }
    }
    if !is_same_origin {
        // Las claves eran para el otro servidor.
        request.headers.remove("authorization");
    }
    request.url = target;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::Initiator;
    use faro_url::Url;

    fn post() -> Request {
        let url = Url::parse("https://a.es/x/y#ancla").unwrap();
        let mut request = Request::fetch(url.clone(), &Initiator::page(&url));
        request.method = "POST".into();
        request.body = Some(b"cuerpo".as_slice().into());
        request.headers = Headers::from([("Content-Type", "text/plain"), ("Authorization", "clave"), ("X-A", "1")]);
        request
    }

    fn to(location: &str) -> Headers {
        Headers::from([("Location", location)])
    }

    #[test]
    fn metodo_y_cabeceras() {
        for (status, method, expected) in [
            (301, "POST", "GET"),
            (302, "POST", "GET"),
            (303, "POST", "GET"),
            (307, "POST", "POST"),
            (308, "POST", "POST"),
        ]
        .into_iter()
        .chain([
            (301, "PUT", "PUT"),
            (302, "DELETE", "DELETE"),
            (303, "PUT", "GET"),
            (303, "HEAD", "HEAD"),
            (302, "HEAD", "HEAD"),
        ]) {
            let mut request = Request { method: method.into(), ..post() };
            follow(&mut request, status, &to("z")).unwrap();
            assert_eq!(
                (request.method.as_str(), request.url.href().as_str()),
                (expected, "https://a.es/x/z#ancla"),
                "{status} {method}"
            );
            assert_eq!(request.body.is_some(), expected == method, "{status} {method}");
            assert_eq!(request.headers.contains("content-type"), expected == method);
            assert!(request.headers.contains("authorization") && request.headers.contains("x-a"));
        }
        let mut request = post();
        follow(&mut request, 307, &to("//b.es/#otra")).unwrap();
        assert_eq!(request.url.href(), "https://b.es/#otra");
        assert!(!request.headers.contains("authorization") && request.body.is_some());
    }

    #[test]
    fn destinos_prohibidos() {
        for bad in ["file:///etc/passwd", "data:,x", "javascript:1", "http://[", "https://ana:clave@b.es/"] {
            assert!(follow(&mut post(), 302, &to(bad)).is_err(), "{bad}");
        }
        assert!(follow(&mut post(), 302, &Headers::from([("location", "/a"), ("location", "/b")])).is_err());
        assert!(follow(&mut post(), 302, &Headers::from([("location", "/a"), ("location", "/a")])).is_ok());
        assert!(
            !is_redirect(302, &Headers::new())
                && !is_redirect(304, &to("/"))
                && !is_redirect(308, &to(""))
                && is_redirect(308, &to("/"))
        );
    }
}
