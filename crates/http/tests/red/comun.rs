//! Una red de mentira: conexiones en memoria con un guion al otro lado, y un cifrado de juguete para probar las que van por TLS.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use faro_http::{Client, ClientBuilder, Connector, Duplex, Error, ErrorKind, Request, TlsProvider, TlsSession};
use faro_url::{Host, Url};

/// Un sentido de una conexión.
#[derive(Default)]
struct Pipe {
    state: Mutex<(VecDeque<u8>, bool)>,
    changed: Condvar,
}

/// Lo que cabe en el camino antes de que quien escribe tenga que esperar, como en un socket.
const CAPACITY: usize = 100_000;

impl Pipe {
    fn write(&self, data: &[u8], patience: Duration) -> io::Result<usize> {
        let state = self.state.lock().unwrap();
        let is_full = |s: &mut (VecDeque<u8>, bool)| s.0.len() >= CAPACITY && !s.1;
        let (mut state, wait) = self.changed.wait_timeout_while(state, patience, is_full).unwrap();
        if state.1 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if wait.timed_out() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = data.len().min(CAPACITY - state.0.len());
        state.0.extend(&data[..n]);
        self.changed.notify_all();
        Ok(n)
    }

    fn read(&self, out: &mut [u8]) -> usize {
        let mut state = self.changed.wait_while(self.state.lock().unwrap(), |s| s.0.is_empty() && !s.1).unwrap();
        let n = out.len().min(state.0.len());
        out.iter_mut().zip(state.0.drain(..n)).for_each(|(out, byte)| *out = byte);
        self.changed.notify_all();
        n
    }

    fn close(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

struct Reader(Arc<Pipe>);
struct Writer(Arc<Pipe>);

impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        Ok(self.0.read(out))
    }
}

impl Write for Writer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data, Duration::from_millis(20))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// El extremo del servidor. Al soltarlo, la conexión se cierra.
pub struct Peer {
    from_client: Arc<Pipe>,
    to_client: Arc<Pipe>,
    is_secret: bool,
    /// Lo leído de más.
    buffer: Vec<u8>,
}

impl Peer {
    pub fn send(&self, data: impl AsRef<[u8]>) {
        let mut data = self.veil(data.as_ref());
        while !data.is_empty() {
            match self.to_client.write(&data, Duration::from_secs(5)) {
                Ok(n) => drop(data.drain(..n)),
                Err(_) => return,
            }
        }
    }

    /// Lo mismo, pero cada byte llega por separado.
    pub fn send_slowly(&self, data: impl AsRef<[u8]>) {
        for byte in data.as_ref() {
            self.send([*byte]);
            self.wait_until_read();
        }
    }

    fn wait_until_read(&self) {
        let state = self.to_client.state.lock().unwrap();
        drop(self.to_client.changed.wait_while(state, |s| !s.0.is_empty() && !s.1).unwrap());
    }

    fn veil(&self, data: &[u8]) -> Vec<u8> {
        data.iter().map(|b| if self.is_secret { b ^ 0x55 } else { *b }).collect()
    }

    /// Más bytes del cliente. Falso si ha cerrado.
    fn fill(&mut self) -> bool {
        let mut chunk = [0; 4096];
        let n = self.from_client.read(&mut chunk);
        let plain = self.veil(&chunk[..n]);
        self.buffer.extend(plain);
        n > 0
    }

    /// Exactamente `n` bytes, o `None` si el cliente cierra antes.
    pub fn take(&mut self, n: usize) -> Option<Vec<u8>> {
        while self.buffer.len() < n {
            if !self.fill() {
                return None;
            }
        }
        Some(self.buffer.drain(..n).collect())
    }

    /// Una petición con su cuerpo, entera, o `None` si el cliente cierra.
    pub fn request(&mut self) -> Option<String> {
        let end = loop {
            if let Some(at) = self.buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            if !self.fill() {
                return None;
            }
        };
        let head = String::from_utf8(self.take(end)?).unwrap();
        let length =
            head.lines().find_map(|line| line.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().unwrap());
        Some(head + &String::from_utf8_lossy(&self.take(length)?))
    }

    /// Espera a que el cliente cierre.
    pub fn wait_close(&mut self) {
        while self.fill() {
            self.buffer.clear();
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.to_client.close();
        self.from_client.close();
    }
}

type Script = Arc<dyn Fn(usize, Peer) + Send + Sync>;

/// Abre conexiones con un guion, que recibe el número de conexión (desde cero) y su extremo.
#[derive(Clone)]
pub struct Net {
    script: Script,
    pub connections: Arc<AtomicUsize>,
}

impl Net {
    pub fn new(script: impl Fn(usize, Peer) + Send + Sync + 'static) -> Net {
        Net { script: Arc::new(script), connections: Arc::default() }
    }

    /// Uno que contesta a cada petición con lo que diga una función, por conexiones que se reutilizan.
    pub fn answering(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> Net {
        Net::new(move |_, mut peer| {
            while let Some(request) = peer.request() {
                peer.send(answer(&request));
            }
        })
    }

    pub fn client(&self) -> Client {
        self.builder().build()
    }

    pub fn builder(&self) -> ClientBuilder {
        Client::builder().connector(self.clone()).tls(ToyTls).patience(Duration::from_secs(5))
    }

    pub fn count(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

impl Connector for Net {
    fn connect(&self, _: &Host, port: u16, _: Duration) -> Result<Duplex, Error> {
        let number = self.connections.fetch_add(1, Ordering::SeqCst);
        let (up, down) = (Arc::new(Pipe::default()), Arc::new(Pipe::default()));
        let mut peer = Peer { from_client: up.clone(), to_client: down.clone(), is_secret: false, buffer: Vec::new() };
        let script = self.script.clone();
        thread::spawn(move || {
            if port != 80 {
                // Apretón de manos: el cliente ofrece protocolos y el servidor elige el primero si el puerto es 443, y el segundo si no.
                let Some(length) = peer.take(1) else { return };
                let Some(offer) = peer.take(length[0].into()) else { return };
                let offer = String::from_utf8(offer).unwrap();
                let choice = offer.split(',').nth(usize::from(port != 443)).unwrap_or("").to_owned();
                peer.send([&[choice.len() as u8], choice.as_bytes()].concat());
                peer.is_secret = true;
            }
            script(number, peer);
        });
        let (a, b) = (up.clone(), down.clone());
        let close = move || {
            a.close();
            b.close();
        };
        Ok(Duplex { reader: Box::new(Reader(down)), writer: Box::new(Writer(up)), close: Arc::new(close) })
    }
}

/// Un cifrado que no protege nada, pero que tiene las mismas partes: apretón de manos, elección de protocolo y bytes que no se parecen a los
/// que entran.
struct ToyTls;

struct ToySession {
    output: Vec<u8>,
    input: Vec<u8>,
    protocol: Option<String>,
}

impl TlsProvider for ToyTls {
    fn start(&self, host: &Host, protocols: &[&str]) -> Result<Box<dyn TlsSession>, Error> {
        if host.to_string() == "caducado.es" {
            return Err(Error::new(ErrorKind::Tls, "el certificado caducó ayer"));
        }
        let offer = protocols.join(",");
        let output = [&[offer.len() as u8], offer.as_bytes()].concat();
        Ok(Box::new(ToySession { output, input: Vec::new(), protocol: None }))
    }
}

impl TlsSession for ToySession {
    fn receive(&mut self, wire: &[u8], plain: &mut Vec<u8>) -> Result<(), Error> {
        self.input.extend(wire);
        if self.protocol.is_none() {
            let Some(&length) = self.input.first() else { return Ok(()) };
            let length = usize::from(length);
            if self.input.len() <= length {
                return Ok(());
            }
            self.protocol = Some(String::from_utf8_lossy(&self.input[1..=length]).into_owned());
            self.input.drain(..=length);
        }
        plain.extend(self.input.drain(..).map(|b| b ^ 0x55));
        Ok(())
    }

    fn send(&mut self, plain: &[u8]) -> Result<(), Error> {
        self.output.extend(plain.iter().map(|b| b ^ 0x55));
        Ok(())
    }

    fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output)
    }

    fn is_ready(&self) -> bool {
        self.protocol.is_some()
    }

    fn protocol(&self) -> Option<String> {
        self.protocol.clone().filter(|p| !p.is_empty())
    }

    fn close(&mut self) {}

    fn is_closed(&self) -> bool {
        false
    }
}

pub fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

pub fn get(text: &str) -> Request {
    Request::navigate(url(text))
}

/// Una respuesta sencilla de HTTP/1.1.
pub fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}
