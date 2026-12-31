//! Habla con los servidores de Node que arranca `herramientas/http_interop.mjs`, que es quien lo ejecuta. Recibe los puertos (HTTP, HTTPS con
//! HTTP/1.1, HTTPS con HTTP/2 y HTTPS con un certificado de otro) y el certificado en el que hay que confiar.

use std::error::Error;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use faro_http::{Client, ErrorKind, Event, Message, Request, Response, SocketEvent, SocketRequest, Source, Tls};
use faro_tls::RootStore;
use faro_url::Url;

/// El mismo relleno que genera Node: cada byte depende de su posición.
fn pattern(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8 ^ (i >> 10) as u8).collect()
}

struct Site<'a> {
    client: &'a Client,
    base: String,
    source: Source,
}

impl Site<'_> {
    fn request(&self, path: &str) -> Request {
        Request::navigate(Url::parse(&format!("{}{path}", self.base)).unwrap())
    }

    fn load(&self, path: &str) -> Response {
        self.client.load(self.request(path)).unwrap_or_else(|e| panic!("{}{path}: {e}", self.base))
    }

    fn check(&self) {
        let echo = self.load("/eco?a=1");
        assert_eq!((echo.head.status, echo.head.source), (200, self.source));
        assert!(echo.text().starts_with("GET /eco?a=1 "), "{}", echo.text());
        for size in [0, 1, 16_384, 70_000, 5_000_000] {
            let expected = pattern(size);
            for coding in ["identity", "gzip", "deflate", "br"] {
                let body = self.load(&format!("/datos?n={size}&como={coding}")).body;
                assert!(body == expected, "{}: {size} {coding}: {}", self.base, body.len());
            }
            let mut upload = self.request("/repite");
            upload.method = "POST".into();
            upload.body = Some(expected.clone().into());
            assert!(self.client.load(upload).unwrap().body == expected, "{}: subida de {size}", self.base);
        }
        assert_eq!(self.load("/pistas").text(), "después", "un 103 por delante");
        assert_eq!(self.load("/remolques").text(), "con remolques");
        assert_eq!(self.load("/redirige").head.url.path(), "/eco");
        assert_eq!((self.load("/nada").head.status, self.load("/nada").body.len()), (204, 0));
        let mut head = self.request("/datos?n=100&como=identity");
        head.method = "HEAD".into();
        let head = self.client.load(head).unwrap();
        assert_eq!((head.head.content_length(), head.body.len()), (Some(100), 0));
        let big = self.load("/cabecera?n=60000");
        assert_eq!(big.head.headers.get("x-grande").map(str::len), Some(60_000));
        for path in ["/corta", "/corta-antes"] {
            let error = self.client.load(self.request(path)).unwrap_err();
            assert!(matches!(error.kind(), ErrorKind::Closed | ErrorKind::Protocol), "{path}: {error:?}");
        }
        assert_eq!(self.load("/eco").head.status, 200, "después de un corte se puede seguir");
        self.many();
        self.cancel();
    }

    /// Doscientas a la vez, con respuestas que llegan desordenadas.
    fn many(&self) {
        let fetches: Vec<_> =
            (0..200).map(|i| self.client.fetch(self.request(&format!("/tarda?ms={}&i={i}", i * 7 % 20)))).collect();
        for (i, fetch) in fetches.into_iter().enumerate() {
            let body: Vec<u8> = fetch
                .flat_map(|event| match event {
                    Event::Data(data) => data,
                    Event::Failed(error) => panic!("{i}: {error}"),
                    _ => Vec::new(),
                })
                .collect();
            assert_eq!(body, i.to_string().as_bytes());
        }
    }

    fn cancel(&self) {
        let mut fetch = self.client.fetch(self.request("/infinito"));
        assert!(matches!(fetch.recv(), Some(Event::Response(_))));
        assert!(matches!(fetch.recv(), Some(Event::Data(_))));
        fetch.cancel();
        let last = fetch.last().unwrap();
        assert!(matches!(&last, Event::Failed(e) if e.kind() == ErrorKind::Cancelled), "{last:?}");
        assert_eq!(self.load("/eco").head.status, 200);
    }

    fn socket(&self) {
        let (sender, events) = channel();
        let request = SocketRequest {
            url: self.request("/ws").url,
            protocols: vec!["otro".into(), "eco".into()],
            initiator: None,
        };
        let socket = self.client.websocket(request, move |event| drop(sender.send(event)));
        let next = || events.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(next(), SocketEvent::Open { protocol: "eco".into() });
        for size in [0, 1, 125, 126, 65_535, 65_536, 1_000_000] {
            let message = Message::Binary(pattern(size));
            socket.send(message.clone());
            assert!(next() == SocketEvent::Message(message), "{size}");
        }
        // Node lo devuelve partido letra a letra y con pings en medio.
        socket.send(Message::Text("parte: ñandú 水 🦊".into()));
        assert_eq!(next(), SocketEvent::Message(Message::Text("parte: ñandú 水 🦊".into())));
        socket.close(Some(4000), "adiós").unwrap();
        assert_eq!(next(), SocketEvent::Closed { code: 4000, reason: "adiós".into(), was_clean: true });
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [plain, h1, h2, stranger, certificate] = &arguments[..] else { return Err("faltan argumentos".into()) };
    let mut roots = RootStore::empty();
    assert_eq!(roots.add_pem(&std::fs::read_to_string(certificate)?), 1);
    let client = Client::builder().tls(Tls::with_roots(roots)).build();
    let site = |scheme: &str, port: &str, source| Site {
        client: &client,
        base: format!("{scheme}://localhost:{port}"),
        source,
    };
    let sites =
        [site("http", plain, Source::Http1), site("https", h1, Source::Http1), site("https", h2, Source::Http2)];
    for site in &sites {
        let start = Instant::now();
        site.check();
        println!("{}: bien en {:.1?}", site.base, start.elapsed());
    }
    for site in &sites[..2] {
        site.socket();
        println!("{}: WebSocket bien", site.base);
    }
    for path in ["/adios", "/rechaza"] {
        for _ in 0..5 {
            assert_eq!(sites[2].load(path).head.status, 200, "{path}");
        }
    }
    println!("GOAWAY y REFUSED_STREAM bien");
    for address in [
        format!("https://localhost:{stranger}/"),
        format!("https://[::1]:{h1}/"),
        format!("https://localhost:{plain}/"),
    ] {
        let error = client.load(Request::navigate(Url::parse(&address)?)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Tls, "{address}: {error}");
        println!("{address}: {error}");
    }
    let start = Instant::now();
    for site in &sites {
        let (start, size) = (Instant::now(), 100 << 20);
        let mut received = 0;
        for event in client.fetch(site.request(&format!("/bruto?n={size}"))) {
            match event {
                Event::Data(data) => received += data.len(),
                Event::Failed(error) => panic!("{error}"),
                _ => {}
            }
        }
        assert_eq!(received, size);
        println!("{}: {:.0} MB/s", site.base, 100.0 / start.elapsed().as_secs_f64());
    }
    for site in &sites {
        let start = Instant::now();
        (0..1000).for_each(|_| assert_eq!(site.load("/eco").head.status, 200));
        println!("{}: {:.0} µs por petición", site.base, start.elapsed().as_secs_f64() * 1000.0);
    }
    println!("medidas en {:.1?}", start.elapsed());
    Ok(())
}
