//! Un servidor de verdad en 127.0.0.1, con un guion por conexión, y lo que hace falta para hablar WebSocket desde el otro lado.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_http::Client;
use faro_url::Url;
use faro_web::{Answer, Online, Options, Page};

use super::js;

/// Una conexión vista desde el servidor.
pub struct Peer {
    stream: TcpStream,
    /// La petición, con sus cabeceras.
    pub request: String,
}

/// Atiende conexiones de una en una, cada una en su hilo, y devuelve el puerto. `work` recibe también cuántas ha habido antes.
pub fn serve(work: impl Fn(usize, &mut Peer) + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("hay puertos");
    let port = listener.local_addr().expect("ya escucha").port();
    let work = std::sync::Arc::new(work);
    std::thread::spawn(move || {
        for (number, stream) in listener.incoming().enumerate() {
            let (Ok(stream), work) = (stream, work.clone()) else { return };
            std::thread::spawn(move || {
                stream.set_read_timeout(Some(Duration::from_secs(10))).expect("vale");
                stream.set_write_timeout(Some(Duration::from_secs(10))).expect("vale");
                let mut peer = Peer { stream, request: String::new() };
                let mut byte = [0];
                while !peer.request.ends_with("\r\n\r\n") {
                    if peer.stream.read(&mut byte).unwrap_or(0) == 0 {
                        return;
                    }
                    peer.request.push(byte[0] as char);
                }
                work(number, &mut peer);
            });
        }
    });
    port
}

impl Peer {
    /// Falso si el otro lado ya no está.
    pub fn send(&mut self, bytes: impl AsRef<[u8]>) -> bool {
        self.stream.write_all(bytes.as_ref()).is_ok()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.request.lines().find_map(|line| {
            let (known, value) = line.split_once(':')?;
            known.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    /// Contesta al apretón de manos.
    pub fn accept(&mut self, extra: &str) {
        let key = self.header("sec-websocket-key").expect("manda su clave").to_owned();
        let accept = sha1_base64(&format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11"));
        self.send(format!("HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{extra}\r\n"));
    }

    fn take(&mut self, count: usize) -> Option<Vec<u8>> {
        let mut out = vec![0; count];
        self.stream.read_exact(&mut out).ok()?;
        Some(out)
    }

    /// Una trama del navegador, ya sin máscara: su primer octeto y lo que lleva.
    pub fn frame(&mut self) -> Option<(u8, Vec<u8>)> {
        let head = self.take(2)?;
        assert!(head[1] & 0x80 != 0, "el navegador tiene que enmascarar");
        let length = match head[1] & 0x7f {
            126 => usize::from(u16::from_be_bytes(self.take(2)?.try_into().ok()?)),
            127 => usize::try_from(u64::from_be_bytes(self.take(8)?.try_into().ok()?)).ok()?,
            length => length.into(),
        };
        let mask = self.take(4)?;
        let body = self.take(length)?;
        Some((head[0], body.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect()))
    }

    /// Espera a que el navegador cuelgue. Falso si no lo hace a tiempo.
    pub fn wait_close(&mut self) -> bool {
        let mut chunk = [0; 4096];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(error) => return error.kind() == ErrorKind::ConnectionReset,
            }
        }
    }
}

/// Una trama del servidor, con su longitud como toca.
pub fn frame(head: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![head];
    match body.len() {
        n @ 0..126 => out.push(n as u8),
        n @ 126..65536 => {
            out.push(126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    out.extend(body);
    out
}

/// SHA-1 escrito aparte del del navegador.
fn sha1_base64(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0x80);
    while bytes.len() % 64 != 56 {
        bytes.push(0);
    }
    bytes.extend((text.len() as u64 * 8).to_be_bytes());
    let mut h = [0x67452301u32, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for block in bytes.chunks(64) {
        let mut w: Vec<u32> = block.chunks(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).collect();
        for t in 16..80 {
            w.push((w[t - 3] ^ w[t - 8] ^ w[t - 14] ^ w[t - 16]).rotate_left(1));
        }
        let mut v = h;
        for (t, w) in w.iter().enumerate() {
            let (f, k) = match t / 20 {
                0 => ((v[1] & v[2]) | (!v[1] & v[3]), 0x5A827999),
                1 => (v[1] ^ v[2] ^ v[3], 0x6ED9EBA1),
                2 => ((v[1] & v[2]) | (v[1] & v[3]) | (v[2] & v[3]), 0x8F1BBCDC),
                _ => (v[1] ^ v[2] ^ v[3], 0xCA62C1D6u32),
            };
            let next = v[0].rotate_left(5).wrapping_add(f).wrapping_add(v[4]).wrapping_add(k).wrapping_add(*w);
            v = [next, v[0], v[1].rotate_left(30), v[2], v[3]];
        }
        (0..5).for_each(|i| h[i] = h[i].wrapping_add(v[i]));
    }
    let digest: String = h.iter().map(|word| format!("{word:032b}")).collect::<String>() + "00";
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let six = digest.as_bytes().chunks(6).map(|six| six.iter().fold(0, |n, bit| n * 2 + usize::from(bit - b'0')));
    six.map(|n| alphabet[n] as char).collect::<String>() + "="
}

/// Abre una página conectada de verdad.
pub fn online(url: &str, html: &str) -> Page {
    let url = Url::parse(url).expect("es una dirección");
    let mut answer = Answer::local(url, Some("text/html"), format!("<!DOCTYPE html>{html}").into_bytes());
    answer.charset = Some("utf-8".into());
    let mut page = Page::open(&answer, Rc::new(Online::new(Client::new())), Options::new(Size::new(800.0, 600.0)));
    page.advance(Duration::ZERO);
    page
}

/// Deja pasar el tiempo de verdad hasta que una expresión valga eso.
pub fn until(page: &mut Page, source: &str, expected: &str) {
    let start = Instant::now();
    let base: f64 = js(page, "performance.now()").parse().expect("un número");
    loop {
        page.advance(Duration::from_secs_f64(base / 1000.0) + start.elapsed());
        let seen = js(page, source);
        if seen == expected {
            return;
        }
        if start.elapsed() > Duration::from_secs(8) {
            assert_eq!(seen, expected, "{source}\nconsola: {}", super::console(page));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
