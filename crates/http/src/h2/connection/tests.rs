use super::*;

/// El otro extremo, a mano: lee lo que manda la conexión y le contesta tramas sueltas.
struct Server {
    connection: Connection,
    decoder: hpack::Decoder,
    encoder: hpack::Encoder,
    received: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
struct Sent {
    kind: u8,
    flags: u8,
    stream: u32,
    payload: Vec<u8>,
}

fn settings(pairs: &[(u16, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    frame::write_settings(&mut out, pairs);
    out
}

fn one(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    frame::write(&mut out, kind, flags, stream, payload);
    out
}

impl Server {
    fn new(pairs: &[(u16, u32)]) -> Server {
        let mut server = Server {
            connection: Connection::new(),
            decoder: hpack::Decoder::new(4096, 1 << 20),
            encoder: hpack::Encoder::new(),
            received: Vec::new(),
        };
        let hello = server.connection.take_output(0);
        let rest = hello.strip_prefix(frame::PREFACE).unwrap();
        assert_eq!(Frame::parse(rest).unwrap().unwrap().0.kind, kind::SETTINGS);
        server.connection.receive(&settings(pairs)).unwrap();
        assert_eq!(server.sent(), [Sent { kind: kind::SETTINGS, flags: frame::ACK, stream: 0, payload: vec![] }]);
        server
    }

    /// Lo que ha mandado la conexión desde la última vez.
    fn sent(&mut self) -> Vec<Sent> {
        self.received.extend(self.connection.take_output(1 << 20));
        let (mut at, mut frames) = (0, Vec::new());
        while let Some((f, size)) = Frame::parse(&self.received[at..]).unwrap() {
            frames.push(Sent { kind: f.kind, flags: f.flags, stream: f.stream, payload: f.payload.to_vec() });
            at += size;
        }
        self.received.drain(..at);
        frames
    }

    fn open(&mut self, method: &str, body: Option<&[u8]>) -> u32 {
        let headers = Headers::from([("Accept", "*/*"), ("Cookie", "a=1; b=2")]);
        let head = Head { method, scheme: "https", authority: "x.es", path: "/", headers: &headers };
        self.connection.open(&head, body.map(Into::into))
    }

    fn headers(&mut self, stream: u32, flags: u8, fields: &[(&str, &str)]) -> Vec<u8> {
        let mut block = Vec::new();
        self.encoder.encode(fields.iter().copied(), &mut block);
        one(kind::HEADERS, flags | frame::END_HEADERS, stream, &block)
    }

    fn answer(&mut self, stream: u32, body: &[u8]) -> Vec<u8> {
        let head = self.headers(stream, 0, &[(":status", "200"), ("x", "y")]);
        [head, one(kind::DATA, frame::END_STREAM, stream, body)].concat()
    }

    fn events(&mut self) -> Vec<Event> {
        std::iter::from_fn(|| self.connection.next_event()).collect()
    }
}

fn head(stream: u32) -> Event {
    Event::Head { stream, status: 200, headers: Headers::from([("x", "y")]) }
}

fn data(stream: u32, data: &[u8]) -> Event {
    Event::Data { stream, data: data.to_vec() }
}

#[test]
fn varias_peticiones_mezcladas_byte_a_byte() {
    let mut server = Server::new(&[]);
    let (a, b) = (server.open("GET", None), server.open("GET", None));
    assert_eq!((a, b), (1, 3));
    let sent = server.sent();
    let flags = frame::END_HEADERS | frame::END_STREAM;
    assert_eq!(sent.iter().map(|f| (f.kind, f.flags, f.stream)).collect::<Vec<_>>(), [(1, flags, 1), (1, flags, 3)]);
    let expected = [
        (":method", "GET"),
        (":authority", "x.es"),
        (":scheme", "https"),
        (":path", "/"),
        ("accept", "*/*"),
        ("cookie", "a=1"),
        ("cookie", "b=2"),
    ];
    let expected = expected.map(|(n, v)| (n.to_owned(), v.to_owned())).to_vec();
    assert_eq!(server.decoder.decode(&sent[0].payload), Ok(Block::Fields(expected.clone())));
    assert_eq!(server.decoder.decode(&sent[1].payload), Ok(Block::Fields(expected)));

    let wire = [
        server.headers(b, 0, &[(":status", "103"), ("link", "z")]),
        server.headers(b, 0, &[(":status", "200"), ("x", "y")]),
        server.headers(a, 0, &[(":status", "200"), ("x", "y")]),
        one(kind::DATA, 0x8, b, b"\x03hola\0\0\0"),
        one(0xfe, 0xff, 77, b"desconocida"),
        one(kind::DATA, 0, a, b"uno"),
        one(kind::DATA, frame::END_STREAM, b, b""),
        server.headers(a, frame::END_STREAM, &[("remolque", "1")]),
    ];
    for byte in wire.concat() {
        server.connection.receive(&[byte]).unwrap();
    }
    let expected =
        [head(b), head(a), data(b, b"hola"), data(a, b"uno"), Event::End { stream: b }, Event::End { stream: a }];
    assert_eq!(server.events(), expected);
    assert_eq!(server.connection.streams.len(), 0);
}

#[test]
fn el_cuerpo_respeta_las_dos_ventanas() {
    let mut server = Server::new(&[(setting::INITIAL_WINDOW_SIZE, 10)]);
    let body = vec![7; 100_000];
    let stream = server.open("POST", Some(&body));
    let size = |frames: &[Sent]| frames.iter().filter(|f| f.kind == kind::DATA).map(|f| f.payload.len()).sum::<usize>();
    assert_eq!(size(&server.sent()), 10);
    server.connection.receive(&one(kind::WINDOW_UPDATE, 0, stream, &200_000u32.to_be_bytes())).unwrap();
    let frames = server.sent();
    assert_eq!(size(&frames), 65_535 - 10, "la ventana de la conexión");
    assert!(frames.iter().all(|f| f.payload.len() <= frame::DEFAULT_MAX_SIZE));
    // Encoger la ventana inicial resta también a los flujos abiertos.
    server.connection.receive(&settings(&[(setting::INITIAL_WINDOW_SIZE, 0)])).unwrap();
    server.connection.receive(&one(kind::WINDOW_UPDATE, 0, 0, &1_000_000u32.to_be_bytes())).unwrap();
    let frames = server.sent();
    assert_eq!(size(&frames), 100_000 - 65_535);
    assert_eq!(frames.last().map(|f| f.flags), Some(frame::END_STREAM));
}

#[test]
fn los_cuerpos_se_turnan() {
    let mut server = Server::new(&[(setting::INITIAL_WINDOW_SIZE, 1 << 20)]);
    let body = vec![7; 40_000];
    let (a, b) = (server.open("POST", Some(&body)), server.open("POST", Some(&body)));
    let order: Vec<u32> = server.sent().iter().filter(|f| f.kind == kind::DATA).map(|f| f.stream).collect();
    assert_eq!(order, [a, b, a, b], "65 535 bytes entre los dos");
}

#[test]
fn quien_no_lee_frena_al_servidor() {
    let mut server = Server::new(&[]);
    let stream = server.open("GET", None);
    let start = server.headers(stream, 0, &[(":status", "200")]);
    server.connection.receive(&start).unwrap();
    server.sent();
    let piece = one(kind::DATA, 0, stream, &vec![1; 16_384]);
    for _ in 0..64 {
        server.connection.receive(&piece).unwrap();
    }
    assert_eq!(server.sent(), [], "la ventana del flujo está agotada y no se amplía sola");
    server.connection.consumed(stream, 600_000);
    let sent = server.sent();
    assert_eq!(
        (sent.len(), sent[0].kind, &sent[0].payload[..]),
        (1, kind::WINDOW_UPDATE, &600_000u32.to_be_bytes()[..])
    );
    for _ in 0..36 {
        server.connection.receive(&piece).unwrap();
    }
    server.events();
    server.connection.receive(&piece).unwrap();
    assert!(matches!(&server.events()[..], [Event::Failed { stream: 1, .. }]), "se ha pasado de la ventana");
    assert_eq!(server.sent().last().map(|f| f.kind), Some(kind::RST_STREAM));
}

#[test]
fn despedida_y_rechazo() {
    let mut server = Server::new(&[(setting::MAX_CONCURRENT_STREAMS, 3)]);
    let streams = [server.open("POST", Some(b"x")), server.open("GET", None), server.open("GET", None)];
    assert!(!server.connection.can_open() && server.connection.accepts_requests());
    server.connection.receive(&one(kind::RST_STREAM, 0, streams[2], &7u32.to_be_bytes())).unwrap();
    server.connection.receive(&one(kind::GOAWAY, 0, 0, &[0, 0, 0, 1, 0, 0, 0, 0])).unwrap();
    let events = server.events();
    let failed: Vec<_> = events
        .iter()
        .map(|e| match e {
            Event::Failed { stream, error } => (*stream, error.is_unprocessed()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(failed, [(5, true), (3, true)]);
    assert!(!server.connection.accepts_requests());
    let answer = server.answer(1, b"ok");
    server.connection.receive(&answer).unwrap();
    assert_eq!(server.events(), [head(1), data(1, b"ok"), Event::End { stream: 1 }]);
}

#[test]
fn un_flujo_cancelado_no_estropea_los_demas() {
    let mut server = Server::new(&[]);
    let (a, b) = (server.open("GET", None), server.open("GET", None));
    server.sent();
    server.connection.cancel(a);
    assert_eq!(
        server.sent(),
        [Sent { kind: kind::RST_STREAM, flags: 0, stream: a, payload: 8u32.to_be_bytes().to_vec() }]
    );
    // La respuesta de `a` ya estaba en camino y trae entradas nuevas para la tabla de cabeceras.
    let late = [server.answer(a, b"tarde"), server.answer(b, b"bien")].concat();
    server.connection.receive(&late).unwrap();
    assert_eq!(server.events(), [head(b), data(b, b"bien"), Event::End { stream: b }]);
}

#[test]
fn respuesta_antes_de_leer_la_peticion() {
    let mut server = Server::new(&[(setting::INITIAL_WINDOW_SIZE, 1)]);
    let stream = server.open("POST", Some(b"muy largo"));
    server.sent();
    let answer = server.answer(stream, b"no");
    server.connection.receive(&answer).unwrap();
    assert_eq!(server.events().last(), Some(&Event::End { stream }));
    assert_eq!(server.sent(), [Sent { kind: kind::RST_STREAM, flags: 0, stream, payload: vec![0; 4] }]);
}

/// Errores de un flujo: los demás siguen.
#[test]
fn respuestas_incorrectas() {
    let cases: [(&str, &[(&str, &str)], Option<&[u8]>); 12] = [
        ("sin estado", &[("x", "y")], None),
        ("dos estados", &[(":status", "200"), (":status", "200")], None),
        ("estado detrás de una cabecera", &[("x", "y"), (":status", "200")], None),
        ("estado que no es un número", &[(":status", "2000")], None),
        ("pseudocabecera de petición", &[(":status", "200"), (":path", "/")], None),
        ("mayúsculas", &[(":status", "200"), ("X", "y")], None),
        ("salto de línea", &[(":status", "200"), ("x", "a\r\nb: c")], None),
        ("101", &[(":status", "101")], None),
        ("más de lo que declara", &[(":status", "200"), ("content-length", "2")], Some(b"abc")),
        ("menos de lo que declara", &[(":status", "200"), ("content-length", "4")], Some(b"abc")),
        ("una longitud con signo", &[(":status", "200"), ("content-length", "+3")], Some(b"abc")),
        ("dos longitudes", &[(":status", "200"), ("content-length", "3"), ("content-length", "4")], Some(b"abc")),
    ];
    for (why, fields, body) in cases {
        let mut server = Server::new(&[]);
        let (bad, good) = (server.open("GET", None), server.open("GET", None));
        let mut wire = server.headers(bad, 0, fields);
        if let Some(body) = body {
            wire.extend(one(kind::DATA, frame::END_STREAM, bad, body));
        }
        wire.extend(server.answer(good, b"bien"));
        server.connection.receive(&wire).unwrap();
        let events = server.events();
        let failed = events.iter().any(
            |e| matches!(e, Event::Failed { stream, error } if *stream == bad && error.kind() == ErrorKind::Protocol),
        );
        assert!(failed, "{why}: {events:?}");
        assert!(events.contains(&Event::End { stream: good }), "{why}: el otro flujo sigue");
    }
    // En estas, lo que declara no cuenta.
    for (method, status) in [("HEAD", "200"), ("GET", "304"), ("GET", "204")] {
        let mut server = Server::new(&[]);
        let stream = server.open(method, None);
        let wire = server.headers(
            stream,
            frame::END_STREAM,
            &[(":status", status), ("content-length", "5"), ("connection", "x")],
        );
        server.connection.receive(&wire).unwrap();
        assert_eq!(server.events().last(), Some(&Event::End { stream }));
    }
}

/// Errores de toda la conexión: fallan todos los flujos y se manda una despedida con el motivo.
#[test]
fn conexiones_rotas() {
    let ping = |flags| one(kind::PING, flags, 0, &[0; 8]);
    let cases: Vec<(&str, Vec<u8>, Code)> = vec![
        ("promesa", one(kind::PUSH_PROMISE, 4, 1, &[0, 0, 0, 2]), Code::Protocol),
        ("flujo par", one(kind::HEADERS, 4, 2, &[0x88]), Code::Protocol),
        ("flujo sin abrir", one(kind::DATA, 0, 9, b"x"), Code::Protocol),
        ("DATA en el flujo cero", one(kind::DATA, 0, 0, b"x"), Code::Protocol),
        ("PING en un flujo", one(kind::PING, 0, 1, &[0; 8]), Code::Protocol),
        ("PING corto", one(kind::PING, 0, 0, &[0; 7]), Code::FrameSize),
        ("SETTINGS cortado", one(kind::SETTINGS, 0, 0, &[0; 5]), Code::FrameSize),
        ("SETTINGS con push", settings(&[(setting::ENABLE_PUSH, 1)]), Code::Protocol),
        ("ventana imposible", settings(&[(setting::INITIAL_WINDOW_SIZE, 1 << 31)]), Code::FlowControl),
        ("trama mínima imposible", settings(&[(setting::MAX_FRAME_SIZE, 100)]), Code::Protocol),
        ("incremento cero", one(kind::WINDOW_UPDATE, 0, 0, &[0; 4]), Code::FlowControl),
        ("incremento que desborda", one(kind::WINDOW_UPDATE, 0, 0, &[0x7f, 0xff, 0xff, 0xff]), Code::FlowControl),
        ("trama enorme", vec![0, 0x40, 1, 0, 0, 0, 0, 0, 1], Code::FrameSize),
        ("relleno mayor que la trama", one(kind::DATA, 0x8, 1, &[5, 0, 0]), Code::Protocol),
        ("HPACK roto", one(kind::HEADERS, 4, 1, &[0x80]), Code::Compression),
        ("CONTINUATION suelta", one(kind::CONTINUATION, 4, 1, &[]), Code::Protocol),
        ("bloque interrumpido", [one(kind::HEADERS, 0, 1, &[0x88]), ping(0)].concat(), Code::Protocol),
        (
            "sigue en otro flujo",
            [one(kind::HEADERS, 0, 1, &[0x88]), one(kind::CONTINUATION, 4, 3, &[])].concat(),
            Code::Protocol,
        ),
        (
            "cabeceras sin fin",
            [one(kind::HEADERS, 0, 1, &[]), one(kind::CONTINUATION, 0, 1, &[0; 16_000]).repeat(17)].concat(),
            Code::EnhanceYourCalm,
        ),
        (
            "CONTINUATION vacías sin fin",
            [one(kind::HEADERS, 0, 1, &[]), one(kind::CONTINUATION, 0, 1, &[]).repeat(10_001)].concat(),
            Code::EnhanceYourCalm,
        ),
        ("PING sin fin", ping(0).repeat(10_001), Code::EnhanceYourCalm),
        ("DATA vacías sin fin", one(kind::DATA, 0, 1, &[]).repeat(10_001), Code::EnhanceYourCalm),
        ("despedida corta", one(kind::GOAWAY, 0, 0, &[0; 7]), Code::FrameSize),
    ];
    for (why, wire, code) in cases {
        let mut server = Server::new(&[]);
        server.open("GET", None);
        server.open("GET", None);
        let start = server.headers(1, 0, &[(":status", "200")]);
        if why != "HPACK roto" {
            server.connection.receive(&start).unwrap();
        }
        server.sent();
        server.events();
        assert!(server.connection.receive(&wire).is_err(), "{why}");
        let goodbye = server.sent().pop().unwrap();
        assert_eq!((goodbye.kind, &goodbye.payload[4..]), (kind::GOAWAY, &(code as u32).to_be_bytes()[..]), "{why}");
        assert_eq!(server.events().iter().filter(|e| matches!(e, Event::Failed { .. })).count(), 2, "{why}");
        assert!(!server.connection.accepts_requests());
        assert!(server.connection.receive(&ping(0)).is_err());
    }
    let mut connection = Connection::new();
    assert!(connection.receive(&ping(0)).is_err(), "sin ajustes");
}

#[test]
fn cabeceras_en_varias_tramas() {
    let mut server = Server::new(&[]);
    let long = "v".repeat(50_000);
    let headers = Headers::from([("x", long.as_str())]);
    server
        .connection
        .open(&Head { method: "GET", scheme: "https", authority: "a", path: "/", headers: &headers }, None);
    let sent = server.sent();
    assert_eq!(sent.iter().map(|f| f.kind).collect::<Vec<_>>(), [1, 9, 9]);
    assert_eq!((sent[0].flags, sent[1].flags, sent[2].flags), (frame::END_STREAM, 0, frame::END_HEADERS));
    let block: Vec<u8> = sent.into_iter().flat_map(|f| f.payload).collect();
    let Ok(Block::Fields(fields)) = server.decoder.decode(&block) else { panic!("no se entiende") };
    assert_eq!(fields.last(), Some(&("x".to_owned(), long)));
}

#[test]
fn tramas_al_azar() {
    faro_base::rng::check("tramas al azar", 3000, |rng| {
        let mut server = Server::new(&[]);
        for _ in 0..3 {
            server.open(if rng.chance(0.5) { "GET" } else { "HEAD" }, None);
        }
        let mut wire = Vec::new();
        for _ in 0..rng.below(30) {
            let stream = rng.below(8) as u32;
            match rng.below(4) {
                0 => wire.extend(server.answer(stream, b"x")),
                1 => {
                    wire.extend(server.headers(stream, rng.u64() as u8, &[(":status", "200"), ("content-length", "1")]))
                }
                _ => {
                    let n = rng.below(20);
                    wire.extend(one(rng.below(11) as u8, rng.u64() as u8, stream, &rng.bytes(n)));
                }
            }
        }
        if rng.chance(0.3) && !wire.is_empty() {
            let at = rng.below(wire.len());
            wire[at] = rng.u64() as u8;
        }
        let mut finished = Vec::new();
        for piece in wire.chunks(1 + rng.below(50)) {
            let result = server.connection.receive(piece);
            for event in server.events() {
                let (Event::Head { stream, .. }
                | Event::Data { stream, .. }
                | Event::End { stream }
                | Event::Failed { stream, .. }) = event;
                assert!(!finished.contains(&stream), "sucesos después del último");
                if matches!(event, Event::End { .. } | Event::Failed { .. }) {
                    finished.push(stream);
                }
            }
            if result.is_err() {
                assert_eq!(finished.len(), 3);
                break;
            }
        }
        server.connection.closed();
        let left = server.events().len();
        assert_eq!(finished.len() + left, 3, "cada flujo acaba una vez");
    });
}
