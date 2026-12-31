//! Análisis de una respuesta de HTTP/1.1. Tolera lo que toleran los navegadores, menos lo que haría dudar de dónde acaba.

use super::chunked;
use crate::error::{Error, ErrorKind, Result};
use crate::headers::{self, Headers};
use crate::syntax;

/// Lo más que puede medir la cabecera, el mismo tope que Chromium.
const MAX_HEAD: usize = 256 * 1024;
/// Cuántas cabeceras puede haber.
const MAX_HEADERS: usize = 2000;
/// Cuántos bytes de saltos de línea se perdonan delante de la línea de estado.
const MAX_BLANK: usize = 16;
/// Cuántas respuestas informativas (1xx) se aguantan antes de la de verdad.
const MAX_INFORMATIONAL: usize = 20;

/// Lo que va saliendo de una respuesta.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Estado, texto y cabeceras.
    Head { status: u16, reason: String, headers: Headers },
    /// Un trozo del cuerpo, nunca vacío.
    Body(Vec<u8>),
    /// Se acabó.
    End,
}

/// Cómo se sabe dónde acaba el cuerpo.
#[derive(Debug)]
enum State {
    Head,
    Length(u64),
    Chunked(chunked::Decoder),
    UntilClose,
    /// La conexión ya no es HTTP: ha contestado 101.
    Upgraded,
    Done,
}

/// Lee una respuesta. Es de un solo uso: cada petición lleva el suyo.
#[derive(Debug)]
pub(crate) struct ResponseParser {
    state: State,
    /// La cabecera según llega, hasta que está entera.
    head: Vec<u8>,
    /// Por dónde se buscó ya el final de la cabecera, para no empezar desde el principio con cada byte.
    searched: usize,
    is_head_request: bool,
    accepts_upgrade: bool,
    keep_alive: bool,
    informational: usize,
}

impl ResponseParser {
    /// `is_head_request`: la petición es HEAD, y la respuesta no tiene cuerpo aunque diga cuánto mediría.
    pub fn new(is_head_request: bool) -> ResponseParser {
        ResponseParser {
            state: State::Head,
            head: Vec::new(),
            searched: 0,
            is_head_request,
            accepts_upgrade: false,
            keep_alive: false,
            informational: 0,
        }
    }

    /// Para una petición que pidió cambiar de protocolo: un 101 es la respuesta definitiva.
    pub fn for_upgrade() -> ResponseParser {
        ResponseParser { accepts_upgrade: true, ..ResponseParser::new(false) }
    }

    pub fn is_done(&self) -> bool {
        matches!(self.state, State::Done | State::Upgraded)
    }

    /// Si después de esta respuesta se puede mandar otra petición por la misma conexión.
    pub fn can_reuse(&self) -> bool {
        matches!(self.state, State::Done) && self.keep_alive
    }

    /// Si todavía no ha llegado nada de la respuesta.
    pub fn is_untouched(&self) -> bool {
        matches!(self.state, State::Head) && self.head.is_empty() && self.informational == 0
    }

    /// Lee otro trozo. Devuelve cuántos bytes ha usado: lo que sobra detrás del final no es de esta respuesta.
    pub fn push(&mut self, data: &[u8], events: &mut Vec<Event>) -> Result<usize> {
        let mut used = 0;
        while used < data.len() && !self.is_done() {
            used += match &mut self.state {
                State::Head => self.push_head(&data[used..], events)?,
                State::Length(left) => {
                    let take = usize::try_from(*left).unwrap_or(usize::MAX).min(data.len() - used);
                    events.push(Event::Body(data[used..used + take].to_vec()));
                    *left -= take as u64;
                    if *left == 0 {
                        self.end(events);
                    }
                    take
                }
                State::Chunked(decoder) => {
                    let mut body = Vec::new();
                    let taken = decoder.push(&data[used..], &mut body);
                    let is_done = decoder.is_done();
                    // Aunque el envoltorio se estropee, lo que venía delante es bueno.
                    if !body.is_empty() {
                        events.push(Event::Body(body));
                    }
                    let taken = taken?;
                    if is_done {
                        self.end(events);
                    }
                    taken
                }
                State::UntilClose => {
                    events.push(Event::Body(data[used..].to_vec()));
                    data.len() - used
                }
                State::Upgraded | State::Done => 0,
            };
        }
        Ok(used)
    }

    /// El servidor ha cerrado la conexión.
    pub fn finish(&mut self, events: &mut Vec<Event>) -> Result<()> {
        match self.state {
            State::UntilClose => {
                self.end(events);
                Ok(())
            }
            State::Done | State::Upgraded => Ok(()),
            State::Head if self.head.is_empty() => {
                Err(Error::new(ErrorKind::Closed, "el servidor ha cerrado la conexión sin contestar"))
            }
            _ => Err(Error::closed()),
        }
    }

    fn end(&mut self, events: &mut Vec<Event>) {
        self.state = State::Done;
        events.push(Event::End);
    }

    fn push_head(&mut self, data: &[u8], events: &mut Vec<Event>) -> Result<usize> {
        let before = self.head.len();
        // Se copia por tandas para que buscar el final no cueste más que lo que mide la cabecera.
        let take = data.len().min(4096);
        self.head.extend_from_slice(&data[..take]);
        // Los saltos de línea que sobren de la respuesta anterior no son nada.
        let blank = self.head.iter().take_while(|b| matches!(b, b'\r' | b'\n')).count();
        if blank > MAX_BLANK {
            return Err(Error::protocol("la respuesta no empieza por una línea de estado"));
        }
        if blank == self.head.len() {
            return Ok(take);
        }
        let Some(end) = self.find_end(blank) else {
            if self.head.len() > MAX_HEAD {
                return Err(Error::new(ErrorKind::TooLarge, "la cabecera de la respuesta es demasiado larga"));
            }
            return Ok(take);
        };
        let head = std::mem::take(&mut self.head);
        self.searched = 0;
        self.parse_head(&head[..end], events)?;
        Ok(end - before)
    }

    /// Dónde acaba la línea vacía que cierra la cabecera.
    fn find_end(&mut self, start: usize) -> Option<usize> {
        let from = self.searched.max(start);
        for at in from..self.head.len() {
            if self.head[at] == b'\n' {
                match self.head[at + 1..] {
                    [b'\n', ..] => return Some(at + 2),
                    [b'\r', b'\n', ..] => return Some(at + 3),
                    // Falta por llegar lo que decide: la próxima vez se empieza en este salto.
                    [] | [b'\r'] => {
                        self.searched = at;
                        return None;
                    }
                    _ => {}
                }
            }
        }
        self.searched = self.head.len();
        None
    }

    fn parse_head(&mut self, head: &[u8], events: &mut Vec<Event>) -> Result<()> {
        if head.contains(&0) {
            return Err(Error::protocol("la cabecera de la respuesta contiene un byte nulo"));
        }
        let mut lines = head.split(|&b| b == b'\n').map(|line| line.strip_suffix(b"\r").unwrap_or(line));
        let status_line = lines.find(|line| !line.is_empty()).unwrap_or_default();
        let (minor, status, reason) = parse_status_line(status_line)?;
        let headers = parse_headers(lines)?;
        if (100..200).contains(&status) && !(status == 101 && self.accepts_upgrade) {
            if status == 101 {
                return Err(Error::protocol("el servidor quiere cambiar de protocolo sin que se le haya pedido"));
            }
            self.informational += 1;
            if self.informational > MAX_INFORMATIONAL {
                return Err(Error::protocol("el servidor manda respuestas provisionales sin fin"));
            }
            return Ok(());
        }
        self.keep_alive = if minor == 0 {
            headers.has_token("connection", "keep-alive")
        } else {
            !headers.has_token("connection", "close")
        };
        self.state = self.framing(minor, status, &headers)?;
        events.push(Event::Head { status, reason, headers });
        if matches!(self.state, State::Length(0)) {
            self.end(events);
        }
        Ok(())
    }

    /// Dónde acaba el cuerpo (RFC 9112 §6.3).
    fn framing(&mut self, minor: u8, status: u16, headers: &Headers) -> Result<State> {
        if status == 101 {
            return Ok(State::Upgraded);
        }
        if self.is_head_request || matches!(status, 204 | 304) {
            return Ok(State::Length(0));
        }
        // Si alguien por el camino sí entiende los trozos, no estaría de acuerdo con nosotros en dónde acaba esta respuesta y empieza la
        // siguiente: no se reutiliza (RFC 9112 §6.1).
        self.keep_alive &= minor > 0 || !headers.contains("transfer-encoding");
        let mut codings = headers.list("transfer-encoding").filter(|coding| !coding.eq_ignore_ascii_case("identity"));
        // HTTP/1.0 no conoce los trozos: quien los anuncie ahí se ha equivocado de cabecera, no de cuerpo.
        if minor > 0
            && let Some(coding) = codings.next()
        {
            if !coding.eq_ignore_ascii_case("chunked") || codings.next().is_some() {
                return Err(Error::protocol("la respuesta usa una codificación de transferencia que no se admite"));
            }
            // Con las dos cabeceras manda `Transfer-Encoding`, pero alguien por el camino puede haber entendido la otra: no se reutiliza.
            self.keep_alive &= !headers.contains("content-length");
            return Ok(State::Chunked(chunked::Decoder::new()));
        }
        let mut lengths = headers.list("content-length");
        if let Some(first) = lengths.next() {
            if lengths.any(|other| other != first) {
                return Err(Error::protocol("la respuesta declara dos longitudes distintas"));
            }
            if first.bytes().all(|b| b.is_ascii_digit())
                && let Ok(length) = first.parse::<u64>()
            {
                return Ok(State::Length(length));
            }
            // Una longitud que no es un número se ignora, como en los navegadores. No es peligroso: se lee hasta que cierren.
        }
        self.keep_alive = false;
        Ok(State::UntilClose)
    }
}

/// Versión menor, estado y texto. `HTTP/1.1 200` sin nada detrás también vale.
fn parse_status_line(line: &[u8]) -> Result<(u8, u16, String)> {
    let malformed = || Error::protocol("el servidor no contesta en HTTP/1.1");
    let rest = line.strip_prefix(b"HTTP/1.").ok_or_else(malformed)?;
    let (&minor, rest) = rest.split_first().filter(|(b, _)| b.is_ascii_digit()).ok_or_else(malformed)?;
    let digits_at = rest.iter().position(|&b| b != b' ').filter(|&n| n > 0).ok_or_else(malformed)?;
    let rest = &rest[digits_at..];
    let digits = rest.get(..3).filter(|d| d.iter().all(u8::is_ascii_digit)).ok_or_else(malformed)?;
    let status = digits.iter().fold(0, |n, b| n * 10 + u16::from(b - b'0'));
    let reason = &rest[3..];
    if !(reason.is_empty() || reason.starts_with(b" ")) || status < 100 {
        return Err(malformed());
    }
    Ok((minor - b'0', status, syntax::trim(&headers::from_bytes(reason)).to_owned()))
}

/// Una línea que no se entiende se salta: hay servidores que cuelan texto entre las cabeceras y los navegadores no se quejan.
fn parse_headers<'a>(lines: impl Iterator<Item = &'a [u8]>) -> Result<Headers> {
    let mut parsed = Headers::new();
    let mut previous_is_valid = false;
    for line in lines.filter(|line| !line.is_empty()) {
        if matches!(line[0], b' ' | b'\t') {
            // Una línea que empieza por espacio continúa la anterior (y si la anterior se descartó, también esto).
            if previous_is_valid && let Some(value) = parsed.last_value_mut() {
                let more = headers::from_bytes(line);
                let more = syntax::trim(&more);
                if !value.is_empty() && !more.is_empty() {
                    value.push(' ');
                }
                value.push_str(more);
            }
            continue;
        }
        let colon = line.iter().position(|&b| b == b':').unwrap_or(0);
        let name = headers::from_bytes(&line[..colon]);
        let name = syntax::trim(&name);
        previous_is_valid = syntax::is_token(name);
        if previous_is_valid {
            let value = headers::from_bytes(&line[colon + 1..]).replace('\r', " ");
            parsed.append(name, syntax::trim(&value));
        }
        if parsed.len() > MAX_HEADERS {
            return Err(Error::new(ErrorKind::TooLarge, "la respuesta tiene demasiadas cabeceras"));
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct Parsed {
        status: u16,
        reason: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        left: Vec<u8>,
        reusable: bool,
    }

    /// Da la respuesta de `step` en `step` bytes y, si no ha terminado, cierra la conexión.
    fn parse_with(mut parser: ResponseParser, wire: &[u8], step: usize) -> Result<Parsed> {
        let (mut events, mut left) = (Vec::new(), Vec::new());
        for piece in wire.chunks(step) {
            let used = parser.push(piece, &mut events)?;
            left.extend_from_slice(&piece[used..]);
        }
        let reusable = parser.can_reuse();
        parser.finish(&mut events)?;
        assert!(parser.is_done());
        let mut out = Parsed { status: 0, reason: String::new(), headers: vec![], body: vec![], left, reusable };
        for event in events {
            match event {
                Event::Head { status, reason, headers } => {
                    assert_eq!(out.status, 0, "dos cabeceras");
                    (out.status, out.reason) = (status, reason);
                    out.headers = headers.iter().map(|(n, v)| (n.to_owned(), v.to_owned())).collect();
                }
                Event::Body(data) => {
                    assert!(!data.is_empty());
                    out.body.extend(data);
                }
                Event::End => {}
            }
        }
        Ok(out)
    }

    fn parse(wire: &[u8]) -> Result<Parsed> {
        let whole = parse_with(ResponseParser::new(false), wire, usize::MAX);
        for step in [1, 2, 3, 5, 17] {
            assert_eq!(parse_with(ResponseParser::new(false), wire, step), whole, "de {step} en {step}");
        }
        whole
    }

    #[test]
    fn el_cuerpo_acaba_donde_toca() {
        // (respuesta, cuerpo, lo que sobra, si se puede reutilizar la conexión)
        let cases: [(&str, &str, &str, bool); 15] = [
            ("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcHTTP", "abc", "HTTP", true),
            ("HTTP/1.1 200 OK\r\nContent-Length: 3, 3\r\nContent-Length: 3\r\n\r\nabc", "abc", "", true),
            ("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", "", "", true),
            ("HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\nX", "abc", "X", true),
            (
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 9\r\n\r\n1\r\na\r\n0\r\n\r\n",
                "a",
                "",
                false,
            ),
            ("HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc", "3\r\nabc", "", false),
            (
                "HTTP/1.0 200 OK\r\nConnection: keep-alive\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n3\r\n",
                "3\r\n",
                "",
                false,
            ),
            ("HTTP/1.0 200 OK\r\nContent-Length: 1\r\n\r\na", "a", "", false),
            ("HTTP/1.0 200 OK\r\nConnection: Keep-Alive\r\nContent-Length: 1\r\n\r\na", "a", "", true),
            ("HTTP/1.1 200 OK\r\nConnection: x, close\r\nContent-Length: 1\r\n\r\na", "a", "", false),
            ("HTTP/1.1 200 OK\r\n\r\nabc\r\n", "abc\r\n", "", false),
            ("HTTP/1.1 200 OK\r\nContent-Length: -3\r\n\r\nabcd", "abcd", "", false),
            ("HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999999\r\n\r\nabcd", "abcd", "", false),
            ("HTTP/1.1 204 No Content\r\nContent-Length: 3\r\n\r\nabc", "", "abc", true),
            ("HTTP/1.1 304 Not Modified\r\nTransfer-Encoding: chunked\r\n\r\n", "", "", true),
        ];
        for (wire, body, left, reusable) in cases {
            let parsed = parse(wire.as_bytes()).unwrap_or_else(|e| panic!("{wire:?}: {e}"));
            assert_eq!((parsed.body, parsed.left, parsed.reusable), (body.into(), left.into(), reusable), "{wire:?}");
        }
        let head = parse_with(ResponseParser::new(true), b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n", 1).unwrap();
        assert_eq!((head.body, head.reusable), (vec![], true));
    }

    #[test]
    fn cabeceras_descuidadas() {
        let parsed = parse(
            b"\r\nHTTP/1.1 200\nA:1\n B :  dos \t\nplegada: uno\r\n \t dos\r\n\ttres\r\nbasura\r\n: vacio\r\nx y: 1\r\n  sigue\r\n\
              Con\xf1: \xf1\r\nvacia:\r\n algo\r\n: \r\nContent-Length: 0\r\n\r\n",
        )
        .unwrap();
        let headers: Vec<_> = parsed.headers.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        // « B :» empieza por espacio, así que continúa la anterior.
        let expected = [("A", "1 B :  dos"), ("plegada", "uno dos tres"), ("vacia", "algo"), ("Content-Length", "0")];
        assert_eq!(headers, expected);
        assert_eq!((parsed.status, parsed.reason.as_str()), (200, ""));
        assert_eq!(parse(b"HTTP/1.1  404   No   est\xe1 \r\nContent-Length:0\r\n\r\n").unwrap().reason, "No   está");
    }

    #[test]
    fn respuestas_informativas() {
        let parsed = parse(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: x\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\na");
        let parsed = parsed.unwrap();
        assert_eq!((parsed.status, parsed.headers.len(), parsed.body), (200, 1, b"a".to_vec()));
        assert!(parse(b"HTTP/1.1 101 Switching Protocols\r\n\r\n").is_err());
        assert!(parse(&b"HTTP/1.1 100 Continue\r\n\r\n".repeat(MAX_INFORMATIONAL + 1)).is_err());
        let upgraded =
            parse_with(ResponseParser::for_upgrade(), b"HTTP/1.1 101 X\r\nUpgrade: websocket\r\n\r\n\x81\x00", 1)
                .unwrap();
        assert_eq!((upgraded.status, upgraded.left, upgraded.reusable), (101, b"\x81\x00".to_vec(), false));
    }

    #[test]
    fn respuestas_que_se_rechazan() {
        let cases = [
            "",
            "HTTP/1.1 200 OK\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nab",
            "HTTP/2 200 OK\r\n\r\n",
            "HTTP/1.1 20 OK\r\n\r\n",
            "HTTP/1.1 2000\r\n\r\n",
            "HTTP/1.1200 OK\r\n\r\n",
            "HTTP/1.1 099 X\r\n\r\n",
            "<html>\r\n\r\n",
            "http/1.1 200 OK\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\nabcd",
            "HTTP/1.1 200 OK\r\nContent-Length: 3, 4\r\n\r\nabcd",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked, chunked\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n",
            "HTTP/1.1 200 OK\r\nA: \0\r\n\r\n",
            "\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\nHTTP/1.1 200 OK\r\n\r\n",
        ];
        for wire in cases {
            assert!(parse(wire.as_bytes()).is_err(), "{wire:?}");
        }
    }

    #[test]
    fn cabeceras_enormes() {
        let mut huge = b"HTTP/1.1 200 OK\r\nA: ".to_vec();
        huge.resize(MAX_HEAD + 5000, b'a');
        for step in [1000, 1 << 20] {
            assert_eq!(parse_with(ResponseParser::new(false), &huge, step).unwrap_err().kind(), ErrorKind::TooLarge);
        }
        let many = [b"HTTP/1.1 200 OK\r\n".as_slice(), &b"a:\r\n".repeat(MAX_HEADERS + 1), b"\r\n"].concat();
        assert_eq!(parse_with(ResponseParser::new(false), &many, 1000).unwrap_err().kind(), ErrorKind::TooLarge);
    }

    #[test]
    fn respuestas_estropeadas_al_azar() {
        let samples: [&[u8]; 3] = [
            b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nX: a\r\n b\r\n\r\nhola, mundo",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhola,\r\n6;x\r\n mundo\r\n0\r\nT: 1\r\n\r\n",
            b"HTTP/1.1 103 X\r\nA: b\r\n\r\nHTTP/1.0 404 No\r\n\r\nhola, mundo",
        ];
        faro_base::rng::check("respuestas estropeadas", 20_000, |rng| {
            let mut wire = rng.pick(&samples).to_vec();
            for _ in 0..rng.between(1, 4) {
                let at = rng.below(wire.len());
                match rng.below(4) {
                    0 => wire[at] = rng.u64() as u8,
                    1 => wire[at] = *rng.pick(b"\r\n:; 0fF,\0"),
                    2 => wire.truncate(at.max(1)),
                    _ => wire.insert(at, *rng.pick(b"\r\n:; 0fF,\0")),
                }
            }
            let whole = parse_with(ResponseParser::new(false), &wire, usize::MAX);
            let step = 1 + rng.below(9);
            assert_eq!(parse_with(ResponseParser::new(false), &wire, step), whole, "{}", wire.escape_ascii());
            if let Ok(parsed) = whole {
                assert!(parsed.body.len() + parsed.left.len() <= wire.len());
            }
        });
    }
}
