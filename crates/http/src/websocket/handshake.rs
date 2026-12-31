//! El apretón de manos: una petición HTTP que pide cambiar de protocolo y una respuesta que demuestra haberlo entendido (§4).

use super::sha1::sha1;
use crate::error::{Error, ErrorKind, Result};
use crate::headers::Headers;
use crate::syntax;

/// Texto fijo de la norma. Nadie contestaría con el resumen correcto por casualidad.
const MAGIC: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Un apretón de manos a medias.
#[derive(Debug)]
pub(crate) struct Handshake {
    key: String,
    protocols: Vec<String>,
}

impl Handshake {
    pub fn new(nonce: [u8; 16], protocols: &[String]) -> Result<Handshake> {
        let is_repeated = |(i, name): (usize, &String)| protocols[..i].contains(name);
        if !protocols.iter().all(|name| syntax::is_token(name)) || protocols.iter().enumerate().any(is_repeated) {
            return Err(Error::new(
                ErrorKind::InvalidRequest,
                "los subprotocolos de WebSocket no son válidos o se repiten",
            ));
        }
        Ok(Handshake { key: syntax::base64_encode(&nonce), protocols: protocols.to_vec() })
    }

    /// Añade a una petición lo que la convierte en un apretón de manos.
    pub fn add_headers(&self, headers: &mut Headers) {
        headers.set("Connection", "Upgrade");
        headers.set("Upgrade", "websocket");
        headers.set("Sec-WebSocket-Version", "13");
        headers.set("Sec-WebSocket-Key", &self.key);
        if !self.protocols.is_empty() {
            headers.set("Sec-WebSocket-Protocol", &self.protocols.join(", "));
        }
    }

    /// Comprueba la respuesta y devuelve el subprotocolo elegido, vacío si no hay.
    pub fn check(&self, status: u16, headers: &Headers) -> Result<String> {
        let error = |what: &str| Err(Error::protocol(format!("el servidor no acepta el WebSocket: {what}")));
        if status != 101 {
            return error(&format!("contesta con un {status}"));
        }
        if !headers.get_joined("upgrade").is_some_and(|value| value.eq_ignore_ascii_case("websocket")) {
            return error("falta la cabecera Upgrade");
        }
        if !headers.has_token("connection", "upgrade") {
            return error("falta la cabecera Connection");
        }
        let expected = syntax::base64_encode(&sha1(format!("{}{MAGIC}", self.key).as_bytes()));
        if headers.get_joined("sec-websocket-accept").as_deref() != Some(&expected) {
            return error("la clave de aceptación es incorrecta");
        }
        if headers.contains("sec-websocket-extensions") {
            return error("usa extensiones que no se han pedido");
        }
        match headers.get_joined("sec-websocket-protocol") {
            Some(chosen) if self.protocols.contains(&chosen) => Ok(chosen),
            Some(_) => error("elige un subprotocolo que no se le ha ofrecido"),
            None if self.protocols.is_empty() => Ok(String::new()),
            None => error("no elige ninguno de los subprotocolos ofrecidos"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_ejemplo_de_la_norma() {
        let handshake = Handshake::new(*b"the sample nonce", &["chat".into(), "superchat".into()]).unwrap();
        let mut request = Headers::new();
        handshake.add_headers(&mut request);
        assert_eq!(request.get("sec-websocket-key"), Some("dGhlIHNhbXBsZSBub25jZQ=="));
        assert_eq!(request.get("sec-websocket-protocol"), Some("chat, superchat"));
        let good = Headers::from([
            ("Upgrade", "WebSocket"),
            ("Connection", "keep-alive, Upgrade"),
            ("Sec-WebSocket-Accept", "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
            ("Sec-WebSocket-Protocol", "chat"),
        ]);
        assert_eq!(handshake.check(101, &good).as_deref(), Ok("chat"));
        assert!(handshake.check(200, &good).is_err());
        for (name, value) in [
            ("Upgrade", "h2c"),
            ("Connection", "close"),
            ("Sec-WebSocket-Accept", "s3pPLMBiTxaQ9kYGzzhZRbK+xOo"),
            ("Sec-WebSocket-Protocol", "otro"),
            ("Sec-WebSocket-Extensions", "permessage-deflate"),
        ] {
            let mut bad = good.clone();
            bad.set(name, value);
            assert!(handshake.check(101, &bad).is_err(), "{name}: {value}");
        }
        assert!(Handshake::new([0; 16], &["a".into(), "a".into()]).is_err());
        assert!(Handshake::new([0; 16], &["a b".into()]).is_err());
    }
}
