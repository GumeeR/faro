//! HTTP/1.1 (RFC 9112) sin sockets: escribir una petición y entender una respuesta que llega a trozos de cualquier tamaño.

mod chunked;
mod response;

pub(crate) use response::{Event, ResponseParser};

use crate::headers::{self, Headers};

/// Escribe la petición menos el cuerpo. `length` es lo que mide, si lo hay.
///
/// Los nombres se escriben con mayúscula inicial: la norma dice que da igual, pero hay servidores y cortafuegos que solo conocen esa forma.
pub(crate) fn write_request(
    out: &mut Vec<u8>,
    method: &str,
    target: &str,
    host: &str,
    headers: &Headers,
    length: Option<usize>,
) {
    let mut line = |parts: &[&str]| {
        parts.iter().for_each(|part| headers::push_bytes(out, part));
        out.extend_from_slice(b"\r\n");
    };
    line(&[method, " ", target, " HTTP/1.1"]);
    line(&["Host: ", host]);
    if !headers.contains("connection") {
        line(&["Connection: keep-alive"]);
    }
    if let Some(length) = length {
        line(&["Content-Length: ", &length.to_string()]);
    }
    for (name, value) in headers.iter() {
        line(&[&title_case(name), ": ", value]);
    }
    line(&[]);
}

fn title_case(name: &str) -> String {
    if name.eq_ignore_ascii_case("dnt") {
        return "DNT".into();
    }
    let mut at_start = true;
    let letters = name.chars().map(|c| {
        let c = if at_start { c.to_ascii_uppercase() } else { c };
        at_start = c == '-';
        c
    });
    letters.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peticion_exacta() {
        let headers = Headers::from([("accept", "*/*"), ("Content-type", "text/plain"), ("sec-fetch-dest", "\u{f1}")]);
        let mut out = Vec::new();
        write_request(&mut out, "POST", "/a?b", "x.es:81", &headers, Some(0));
        let expected =
            b"POST /a?b HTTP/1.1\r\nHost: x.es:81\r\nConnection: keep-alive\r\nContent-Length: 0\r\nAccept: */*\r\n\
                         Content-Type: text/plain\r\nSec-Fetch-Dest: \xf1\r\n\r\n";
        assert_eq!(out, expected);
    }
}
