use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use faro_http::{ErrorKind, Event, Request, Source};

use crate::comun::{Net, Peer, get};

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RST_STREAM: u8 = 3;
const SETTINGS: u8 = 4;
const GOAWAY: u8 = 7;
const END_STREAM: u8 = 1;
const END_HEADERS: u8 = 4;

fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let length = (payload.len() as u32).to_be_bytes();
    [&length[1..], &[kind, flags], &stream.to_be_bytes(), payload].concat()
}

/// `:status: 200` es el índice 8 de la tabla estática: no hace falta más HPACK para contestar.
fn answer(stream: u32, body: &[u8]) -> Vec<u8> {
    [frame(HEADERS, END_HEADERS, stream, &[0x88]), frame(DATA, END_STREAM, stream, body)].concat()
}

/// Un servidor HTTP/2 mínimo sobre una conexión de mentira.
struct Server(Peer);

impl Server {
    fn new(mut peer: Peer, settings: &[u8]) -> Server {
        assert_eq!(peer.take(24).as_deref(), Some(&b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"[..]));
        peer.send(frame(SETTINGS, 0, 0, settings));
        Server(peer)
    }

    fn frame(&mut self) -> Option<(u8, u8, u32, Vec<u8>)> {
        let head = self.0.take(9)?;
        let length = usize::from(head[1]) << 8 | usize::from(head[2]);
        let stream = u32::from_be_bytes([head[5], head[6], head[7], head[8]]);
        Some((head[3], head[4], stream, self.0.take(length)?))
    }

    /// El flujo de la siguiente petición.
    fn request(&mut self) -> Option<u32> {
        loop {
            if let (HEADERS, _, stream, _) = self.frame()? {
                return Some(stream);
            }
        }
    }
}

#[test]
fn todas_por_la_misma_conexion() {
    let net = Net::new(|_, peer| {
        let mut server = Server::new(peer, &[]);
        // Espera a tenerlas todas y contesta al revés de como llegaron.
        let streams: Vec<u32> = (0..20).map_while(|_| server.request()).collect();
        for stream in streams.into_iter().rev() {
            server.0.send(answer(stream, stream.to_string().as_bytes()));
        }
        server.0.wait_close();
    });
    let client = net.client();
    let fetches: Vec<_> = (0..20).map(|_| client.fetch(get("https://x.es/"))).collect();
    let mut streams = Vec::new();
    for fetch in fetches {
        for event in fetch {
            match event {
                Event::Response(head) => assert_eq!((head.status, head.source), (200, Source::Http2)),
                Event::Data(data) => streams.push(String::from_utf8(data).unwrap().parse::<u32>().unwrap()),
                Event::End => {}
                Event::Failed(error) => panic!("{error}"),
            }
        }
    }
    streams.sort_unstable();
    assert_eq!((streams, net.count()), ((0..20).map(|i| 2 * i + 1).collect(), 1));
}

#[test]
fn el_servidor_limita_los_flujos() {
    let peak = Arc::new(Mutex::new((0, 0)));
    let theirs = peak.clone();
    let net = Net::new(move |_, peer| {
        let mut server = Server::new(peer, &[0, 3, 0, 0, 0, 2]);
        let mut open = Vec::new();
        // El primero puede salir antes de que lleguen los ajustes; se espera a que los haya confirmado.
        for _ in 0..10 {
            let Some(stream) = server.request() else { return };
            open.push(stream);
            let mut peak = theirs.lock().unwrap();
            peak.0 = open.len().max(peak.0);
            peak.1 += 1;
            if open.len() == 2 || peak.1 == 10 {
                open.drain(..).for_each(|stream| server.0.send(answer(stream, b"x")));
            }
        }
        server.0.wait_close();
    });
    let client = net.client();
    client.fetch(get("https://x.es/")).recv_timeout(Duration::from_millis(100));
    let fetches: Vec<_> = (0..9).map(|_| client.fetch(get("https://x.es/"))).collect();
    // La primera se ha cancelado al soltarla, pero el servidor la cuenta: con otra ya tiene dos.
    assert!(fetches.into_iter().all(|fetch| fetch.last() == Some(Event::End)));
    assert_eq!((peak.lock().unwrap().0, net.count()), (2, 1));
}

#[test]
fn una_despedida_no_pierde_peticiones() {
    let net = Net::new(|number, peer| {
        let mut server = Server::new(peer, &[]);
        if number == 0 {
            let first = server.request().unwrap();
            let second = server.request().unwrap();
            // Solo atiende la primera. La segunda se puede repetir aunque sea un POST, porque dice que no la ha mirado.
            server.0.send(frame(GOAWAY, 0, 0, &[first.to_be_bytes(), [0; 4]].concat()));
            assert!(second > first);
            std::thread::sleep(Duration::from_millis(50));
            server.0.send(answer(first, b"0"));
        } else {
            let stream = server.request().unwrap();
            server.0.send(answer(stream, b"1"));
        }
        server.0.wait_close();
    });
    let client = net.client();
    let request = || Request { method: "POST".into(), body: Some(b"x".as_slice().into()), ..get("https://x.es/") };
    let fetches = [client.fetch(request()), client.fetch(request())];
    let mut bodies: Vec<Vec<u8>> = fetches
        .into_iter()
        .map(|fetch| fetch.filter_map(|e| if let Event::Data(d) = e { Some(d) } else { None }).flatten().collect())
        .collect();
    bodies.sort();
    assert_eq!((bodies, net.count()), (vec![b"0".to_vec(), b"1".to_vec()], 2));
}

#[test]
fn cancelar_una_no_molesta_a_las_demas() {
    let gate = Arc::new(Barrier::new(2));
    let theirs = gate.clone();
    let net = Net::new(move |_, peer| {
        let mut server = Server::new(peer, &[]);
        let first = server.request().unwrap();
        server.0.send(frame(HEADERS, END_HEADERS, first, &[0x88]));
        theirs.wait();
        let mut second = None;
        let mut is_reset = false;
        while second.is_none() || !is_reset {
            match server.frame().unwrap() {
                (HEADERS, _, stream, _) => second = Some(stream),
                (RST_STREAM, _, stream, code) => {
                    assert_eq!((stream, &code[..]), (first, &[0, 0, 0, 8][..]));
                    is_reset = true;
                }
                _ => {}
            }
        }
        server.0.send(frame(DATA, 0, first, b"tarde"));
        server.0.send(answer(second.unwrap(), b"bien"));
        server.0.wait_close();
    });
    let client = net.client();
    let mut first = client.fetch(get("https://x.es/"));
    assert!(matches!(first.recv(), Some(Event::Response(_))));
    gate.wait();
    drop(first);
    assert_eq!(client.load(get("https://x.es/")).unwrap().text(), "bien");
    assert_eq!(net.count(), 1);
}

#[test]
fn control_de_flujo_de_principio_a_fin() {
    let net = Net::new(|_, peer| {
        let mut server = Server::new(peer, &[]);
        let stream = server.request().unwrap();
        server.0.send(frame(HEADERS, END_HEADERS, stream, &[0x88]));
        // Cinco megas con una ventana de uno: hay que ir esperando a que la amplíen.
        let (mut window, mut left) = (1i64 << 20, 5_000_000i64);
        while left > 0 {
            let size = left.min(window).min(16_384);
            if size > 0 {
                (window, left) = (window - size, left - size);
                server.0.send(frame(DATA, u8::from(left == 0), stream, &vec![b'x'; size as usize]));
                continue;
            }
            if let (8, _, id, credit) = server.frame().unwrap()
                && id == stream
            {
                window += i64::from(u32::from_be_bytes(credit.try_into().unwrap()));
            }
        }
        server.0.wait_close();
    });
    assert_eq!(net.client().load(get("https://x.es/")).unwrap().body.len(), 5_000_000);
}

#[test]
fn un_servidor_que_incumple() {
    for wire in [frame(DATA, 0, 99, b"x"), frame(9, 0, 1, b""), b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec()] {
        let net = Net::new(move |_, peer| {
            let mut server = Server::new(peer, &[]);
            server.request();
            server.0.send(&wire);
            server.0.wait_close();
        });
        assert_eq!(net.client().load(get("https://x.es/")).unwrap_err().kind(), ErrorKind::Protocol);
    }
}

/// Un servidor que pregunta sin parar si seguimos vivos y no recoge las respuestas: hay que dejar de hacerle caso, no acumularlas.
#[test]
fn los_ping_sin_recoger_no_se_acumulan() {
    const PINGS: usize = 5_000;
    let sent = Arc::new(AtomicUsize::new(0));
    let theirs = sent.clone();
    let net = Net::new(move |_, peer| {
        let mut server = Server::new(peer, &[]);
        let stream = server.request().unwrap();
        server.0.send(frame(HEADERS, END_HEADERS, stream, &[0x88]));
        // Con un byte de cuerpo de vez en cuando no cuentan como tramas vacías seguidas.
        let pings = [frame(6, 0, 0, b"seguimos").repeat(PINGS), frame(DATA, 0, stream, b"x")].concat();
        for _ in 0..100 {
            server.0.send(&pings);
            theirs.fetch_add(pings.len(), Ordering::SeqCst);
        }
    });
    let client = net.client();
    let fetch = client.fetch(get("https://x.es/"));
    std::thread::sleep(Duration::from_millis(700));
    let sent = sent.load(Ordering::SeqCst);
    drop(fetch);
    assert!((500_000..3_000_000).contains(&sent), "{sent}");
}
