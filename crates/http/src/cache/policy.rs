//! Las reglas de la caché (RFC 9111): qué se puede guardar, cuánto dura y cómo se pone al día.

use crate::date;
use crate::headers::Headers;
use crate::request::{CacheMode, Request};
use crate::syntax;

/// Lo que interesa de una cabecera `Cache-Control`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct CacheControl {
    pub no_store: bool,
    pub no_cache: bool,
    pub must_revalidate: bool,
    pub is_public: bool,
    pub is_private: bool,
    pub max_age: Option<i64>,
}

impl CacheControl {
    pub fn parse(headers: &Headers) -> CacheControl {
        let mut control = CacheControl::default();
        for directive in headers.list("cache-control") {
            let (name, value) = directive.split_once('=').unwrap_or((directive, ""));
            match syntax::trim(name).to_ascii_lowercase().as_str() {
                "no-store" => control.no_store = true,
                // `no-cache="set-cookie"` solo habla de esa cabecera. Tratarlo como si fuera de toda la respuesta es seguro.
                "no-cache" => control.no_cache = true,
                "must-revalidate" => control.must_revalidate = true,
                "public" => control.is_public = true,
                "private" => control.is_private = true,
                // Con dos duraciones, la más corta. Una que no se entiende es cero: más vale preguntar de más (§4.2.1).
                "max-age" => {
                    let age = parse_seconds(&syntax::unquote(syntax::trim(value))).unwrap_or(0);
                    control.max_age = Some(control.max_age.map_or(age, |other| other.min(age)));
                }
                _ => {}
            }
        }
        // `Pragma` es de cuando no existía `Cache-Control`, y solo cuenta si falta esta.
        control.no_cache |= !headers.contains("cache-control") && headers.has_token("pragma", "no-cache");
        control
    }
}

fn parse_seconds(text: &str) -> Option<i64> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().unwrap_or(i64::MAX))
}

/// Cómo se usa la caché en esta petición, contando con lo que digan sus propias cabeceras.
pub(crate) fn effective_mode(request: &Request) -> CacheMode {
    if request.method != "GET" || request.headers.contains("range") {
        return CacheMode::NoStore;
    }
    if request.cache != CacheMode::Default {
        return request.cache;
    }
    // Quien valida por su cuenta quiere ver el 304, no lo que hay guardado aquí.
    if has_conditions(&request.headers) {
        return CacheMode::NoStore;
    }
    let control = CacheControl::parse(&request.headers);
    if control.no_store {
        CacheMode::NoStore
    } else if control.no_cache {
        CacheMode::Reload
    } else if control.max_age == Some(0) {
        CacheMode::NoCache
    } else {
        CacheMode::Default
    }
}

/// Si una petición solo quiere la respuesta en ciertas condiciones.
pub(crate) fn has_conditions(headers: &Headers) -> bool {
    let conditions = ["if-none-match", "if-modified-since", "if-match", "if-unmodified-since", "if-range"];
    conditions.iter().any(|name| headers.contains(name))
}

/// Estados que se pueden guardar aunque la respuesta no diga nada.
fn is_heuristically_cacheable(status: u16) -> bool {
    matches!(status, 200 | 203 | 300 | 301 | 308 | 410)
}

/// Si se puede guardar la respuesta a un GET.
pub(crate) fn is_storable(status: u16, headers: &Headers) -> bool {
    let control = CacheControl::parse(headers);
    let is_final = matches!(status, 200..=299 | 300 | 301 | 302 | 303 | 307 | 308 | 400..=599) && status != 206;
    let is_explicit =
        control.is_public || control.is_private || control.max_age.is_some() || headers.contains("expires");
    is_final
        && !control.no_store
        && !headers.has_token("vary", "*")
        && (is_explicit || is_heuristically_cacheable(status))
}

/// Segundos que vale una respuesta desde que se generó (§4.2.1). Cero obliga a validarla siempre.
pub(super) fn lifetime(status: u16, headers: &Headers, received_at: i64) -> i64 {
    let control = CacheControl::parse(headers);
    if control.no_cache {
        return 0;
    }
    if let Some(age) = control.max_age {
        return age;
    }
    let date = headers.get("date").and_then(date::parse).unwrap_or(received_at);
    if let Some(expires) = headers.get("expires") {
        // `Expires: 0` no es una fecha, y significa «ya».
        return date::parse(expires).map_or(0, |time| time.saturating_sub(date).max(0));
    }
    if control.must_revalidate {
        return 0;
    }
    match status {
        // Lo que lleva meses sin cambiar no va a cambiar hoy: se supone que aguanta otra décima parte de su edad (§4.2.2).
        200 | 203 => {
            let modified = headers.get("last-modified").and_then(date::parse);
            modified.map_or(0, |time| date.saturating_sub(time).max(0) / 10)
        }
        // Un cambio de dirección definitivo lo es mientras no se vacíe la caché.
        300 | 301 | 308 | 410 => i64::MAX,
        _ => 0,
    }
}

/// Edad de una respuesta (§4.2.3): la que ya traía de otras cachés, lo que tardó en llegar y lo que lleva aquí.
pub(super) fn age(headers: &Headers, requested_at: i64, received_at: i64, now: i64) -> i64 {
    let date = headers.get("date").and_then(date::parse).unwrap_or(received_at);
    let apparent = received_at.saturating_sub(date).max(0);
    let declared = headers.get("age").and_then(parse_seconds).unwrap_or(0);
    let corrected = declared.saturating_add(received_at.saturating_sub(requested_at).max(0));
    // Un reloj que retrocede no hace más joven a nadie.
    apparent.max(corrected).saturating_add(now.saturating_sub(received_at).max(0))
}

/// Pone al día las cabeceras guardadas con las de un 304 (§3.2). Las que describen el cuerpo se quedan, porque el cuerpo es el de antes.
pub(super) fn refresh(stored: &mut Headers, fresh: &Headers) {
    let is_kept = |name: &str| {
        let name = name.to_ascii_lowercase();
        name.starts_with("content-") && name != "content-security-policy"
            || matches!(
                name.as_str(),
                "connection" | "keep-alive" | "te" | "trailer" | "transfer-encoding" | "upgrade" | "etag"
            )
    };
    let names: Vec<&str> = fresh.iter().map(|(name, _)| name).filter(|name| !is_kept(name)).collect();
    names.iter().for_each(|name| stored.remove(name));
    fresh.iter().filter(|(name, _)| !is_kept(name)).for_each(|(name, value)| stored.append(name, value));
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 784_111_777;
    const DATE: (&str, &str) = ("Date", "Sun, 06 Nov 1994 08:49:37 GMT");

    fn headers(pairs: &[(&str, &str)]) -> Headers {
        pairs.iter().copied().collect()
    }

    #[test]
    fn duracion() {
        for (status, pairs, expected) in [
            (200, &[("Cache-Control", "max-age=60")][..], 60),
            (200, &[("Cache-Control", "public, Max-Age=\"60\"")], 60),
            (200, &[("Cache-Control", "max-age=60, max-age=10")], 10),
            (200, &[("Cache-Control", "max-age=x")], 0),
            (200, &[("Cache-Control", "max-age=-1")], 0),
            (200, &[("Cache-Control", "max-age=99999999999999999999")], i64::MAX),
            (200, &[("Cache-Control", "max-age=60, no-cache")], 0),
            (200, &[("Cache-Control", "s-maxage=9")], 0),
            (200, &[("Expires", "Sun, 06 Nov 1994 08:50:37 GMT")], 60),
            (200, &[("Expires", "Sun, 06 Nov 1994 08:48:37 GMT")], 0),
            (200, &[("Expires", "0"), ("Last-Modified", "Sun, 06 Nov 1994 08:47:57 GMT")], 0),
            (200, &[("Cache-Control", "max-age=5"), ("Expires", "Sun, 06 Nov 1994 08:50:37 GMT")], 5),
            (200, &[("Last-Modified", "Sun, 06 Nov 1994 08:47:57 GMT")], 10),
            (200, &[("Last-Modified", "Sun, 06 Nov 1994 08:47:57 GMT"), ("Cache-Control", "must-revalidate")], 0),
            (200, &[("Last-Modified", "Sun, 06 Nov 1994 09:47:57 GMT")], 0),
            (200, &[("Pragma", "no-cache"), ("Expires", "Sun, 06 Nov 1994 08:50:37 GMT")], 0),
            (200, &[("Pragma", "no-cache"), ("Cache-Control", "max-age=5")], 5),
            (404, &[("Last-Modified", "Sun, 06 Nov 1994 08:47:57 GMT")], 0),
            (404, &[("Cache-Control", "max-age=5")], 5),
            (301, &[], i64::MAX),
            (302, &[], 0),
            (200, &[], 0),
        ] {
            let mut all = headers(pairs);
            all.append(DATE.0, DATE.1);
            assert_eq!(lifetime(status, &all, NOW), expected, "{status} {pairs:?}");
        }
    }

    #[test]
    fn edad() {
        let with = |pairs: &[(&str, &str)], requested, received, now| {
            age(&headers(pairs), NOW + requested, NOW + received, NOW + now)
        };
        assert_eq!(with(&[], 0, 0, 7), 7);
        assert_eq!(with(&[DATE], 0, 5, 7), 7, "la fecha es de hace cinco segundos");
        assert_eq!(with(&[("Age", "100")], 0, 2, 3), 103);
        assert_eq!(with(&[("Age", "100")], 0, 2, -50), 102, "el reloj ha retrocedido");
        assert_eq!(with(&[("Age", "99999999999999999999")], 0, 2, 3), i64::MAX);
    }

    #[test]
    fn que_se_guarda() {
        for (status, pairs, expected) in [
            (200, &[][..], true),
            (200, &[("Cache-Control", "no-store, max-age=9")], false),
            (200, &[("Cache-Control", "no-cache")], true),
            (200, &[("Vary", "accept, *")], false),
            (302, &[], false),
            (302, &[("Cache-Control", "max-age=9")], true),
            (404, &[], false),
            (404, &[("Expires", "0")], true),
            (206, &[("Cache-Control", "max-age=9")], false),
            (304, &[("Cache-Control", "max-age=9")], false),
        ] {
            assert_eq!(is_storable(status, &headers(pairs)), expected, "{status} {pairs:?}");
        }
    }

    #[test]
    fn puesta_al_dia() {
        let mut stored =
            headers(&[("ETag", "1"), ("X", "a"), ("X", "b"), ("Content-Type", "text/css"), ("Content-Length", "9")]);
        refresh(&mut stored, &headers(&[("x", "c"), ("content-length", "0"), ("date", "hoy"), ("etag", "2")]));
        let expected =
            [("ETag", "1"), ("Content-Type", "text/css"), ("Content-Length", "9"), ("x", "c"), ("date", "hoy")];
        assert_eq!(stored.iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn modo_segun_las_cabeceras() {
        let mode = |pairs: &[(&str, &str)]| {
            let mut request = Request::navigate(faro_url::Url::parse("http://a/").unwrap());
            request.headers = headers(pairs);
            effective_mode(&request)
        };
        assert_eq!(mode(&[]), CacheMode::Default);
        assert_eq!(mode(&[("If-None-Match", "x")]), CacheMode::NoStore);
        assert_eq!(mode(&[("Range", "bytes=0-1")]), CacheMode::NoStore);
        assert_eq!(mode(&[("Cache-Control", "no-cache")]), CacheMode::Reload);
        assert_eq!(mode(&[("Pragma", "no-cache")]), CacheMode::Reload);
        assert_eq!(mode(&[("Cache-Control", "max-age=0")]), CacheMode::NoCache);
    }
}
