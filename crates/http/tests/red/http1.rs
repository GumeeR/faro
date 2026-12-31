use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use faro_http::{Destination, ErrorKind, Event, Initiator, Request, Source};

use crate::comun::{Net, get, ok, url};

fn post(address: &str, body: &[u8]) -> Request {
    Request { method: "POST".into(), body: Some(body.into()), ..get(address) }
}

#[test]
fn la_conexion_se_reutiliza() {
    let net = Net::answering(|request| ok(request.lines().next().unwrap()));
    let client = net.client();
    for path in ["/a", "/b?c", "/d#e"] {
        let response = client.load(get(&format!("http://x.es{path}"))).unwrap();
        assert_eq!(response.text(), format!("GET {} HTTP/1.1", path.split('#').next().unwrap()));
        assert_eq!((response.head.source, response.head.status_text.as_str()), (Source::Http1, "OK"));
    }
    assert_eq!(net.count(), 1);
    client.load(get("http://otro.es/")).unwrap();
    assert_eq!(net.count(), 2);
}

#[test]
fn la_respuesta_llega_byte_a_byte() {
    let net = Net::new(|_, mut peer| {
        peer.request();
        peer.send_slowly("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nhola\r\n3;x\r\n, f\r\n");
        peer.send_slowly("3\r\naro\r\n0\r\nX: y\r\n\r\n");
        peer.wait_close();
    });
    assert_eq!(net.client().load(get("http://x.es/")).unwrap().text(), "hola, faro");
    assert_eq!(net.client().load(get("https://x.es:8443/")).unwrap().text(), "hola, faro");
}

#[test]
fn los_trozos_se_entregan_segun_llegan() {
    let gate = Arc::new(Barrier::new(2));
    let theirs = gate.clone();
    let net = Net::new(move |_, mut peer| {
        peer.request();
        peer.send("HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n");
        theirs.wait();
        peer.send("uno");
        theirs.wait();
        peer.send("dos");
        peer.wait_close();
    });
    let mut fetch = net.client().fetch(get("http://x.es/"));
    assert!(matches!(fetch.recv(), Some(Event::Response(_))));
    assert_eq!(fetch.recv_timeout(Duration::ZERO), None);
    gate.wait();
    assert_eq!(fetch.recv(), Some(Event::Data(b"uno".to_vec())));
    gate.wait();
    assert_eq!(fetch.recv(), Some(Event::Data(b"dos".to_vec())));
    assert_eq!(fetch.recv(), Some(Event::End));
    assert_eq!((fetch.recv(), fetch.is_finished()), (None, true));
}

#[test]
fn una_conexion_que_se_cierra_justo_al_usarla() {
    // La primera conexión atiende una petición y se cierra al recibir la segunda, sin contestar.
    let net = Net::new(|number, mut peer| {
        peer.request();
        peer.send(ok(&number.to_string()));
        peer.request();
        if number > 0 {
            peer.send(ok("segunda"));
            peer.wait_close();
        }
    });
    let client = net.client();
    assert_eq!(client.load(get("http://x.es/")).unwrap().text(), "0");
    assert_eq!(client.load(get("http://x.es/")).unwrap().text(), "1", "se repite por otra conexión");
    assert_eq!(net.count(), 2);

    let client = net.client();
    client.load(get("http://y.es/")).unwrap();
    let net = Net::new(|_, mut peer| {
        peer.request();
        peer.send(ok(""));
        peer.request();
    });
    let client_for_post = net.client();
    client_for_post.load(get("http://x.es/")).unwrap();
    let error = client_for_post.load(post("http://x.es/", b"pagar")).unwrap_err();
    assert_eq!((error.kind(), net.count()), (ErrorKind::Closed, 1), "un POST no se repite: quizá se atendió");
}

#[test]
fn una_conexion_nueva_que_no_contesta_no_se_repite() {
    let net = Net::new(|_, mut peer| drop(peer.request()));
    let error = net.client().load(get("http://x.es/")).unwrap_err();
    assert_eq!((error.kind(), net.count()), (ErrorKind::Closed, 1));
}

#[test]
fn el_servidor_cierra_mientras_no_se_usa() {
    let net = Net::new(|_, mut peer| {
        peer.request();
        peer.send(ok("x"));
    });
    let client = net.client();
    for expected in 1..4 {
        client.load(post("http://x.es/", b"")).unwrap();
        assert_eq!(net.count(), expected);
        // El cierre llega enseguida, pero por otro hilo.
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn como_mucho_seis_conexiones_y_por_prioridad() {
    let (active, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let order = Arc::new(Mutex::new(Vec::new()));
    let gate = Arc::new(Barrier::new(7));
    let net = {
        let (active, peak, order, gate) = (active.clone(), peak.clone(), order.clone(), gate.clone());
        Net::new(move |_, mut peer| {
            while let Some(request) = peer.request() {
                peak.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                if request.contains("/lenta") {
                    gate.wait();
                    gate.wait();
                } else {
                    order.lock().unwrap().push(request.split(' ').nth(1).unwrap().to_owned());
                }
                active.fetch_sub(1, Ordering::SeqCst);
                peer.send(ok("x"));
            }
        })
    };
    let client = net.client();
    let page = Initiator::page(&url("http://x.es/"));
    let image = |path: &str| Request::subresource(url(&format!("http://x.es{path}")), Destination::Image, &page);
    let slow: Vec<_> = (0..6).map(|_| client.fetch(image("/lenta"))).collect();
    gate.wait();
    let mut rest: Vec<_> = (0..5).map(|i| client.fetch(image(&format!("/imagen{i}")))).collect();
    let style = Request::subresource(url("http://x.es/estilo"), Destination::Style, &page);
    rest.push(client.fetch(style));
    // Hay que dar tiempo a que las seis se pongan a la cola antes de abrir paso.
    std::thread::sleep(Duration::from_millis(100));
    gate.wait();
    for fetch in slow.into_iter().chain(rest) {
        assert_eq!(fetch.last(), Some(Event::End));
    }
    assert_eq!((net.count(), peak.load(Ordering::SeqCst)), (6, 6));
    assert!(order.lock().unwrap()[..6].contains(&"/estilo".to_owned()));
}

#[test]
fn cancelar_en_cada_momento() {
    let net = Net::new(|_, mut peer| {
        let request = peer.request().unwrap_or_default();
        if !request.contains("/muda") {
            peer.send("HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nx");
        }
        peer.wait_close();
    });
    let client = net.client();
    // Esperando la cabecera, y esperando el cuerpo.
    for path in ["/muda", "/a-medias"] {
        let fetch = client.fetch(get(&format!("http://x.es{path}")));
        std::thread::sleep(Duration::from_millis(50));
        let start = Instant::now();
        fetch.cancel();
        let Some(Event::Failed(error)) = fetch.last() else { panic!("tenía que fallar") };
        assert_eq!(error.kind(), ErrorKind::Cancelled);
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    // En la cola: las seis conexiones están ocupadas.
    let busy: Vec<_> = (0..6).map(|_| client.fetch(get("http://x.es/muda"))).collect();
    std::thread::sleep(Duration::from_millis(50));
    let queued = client.fetch(get("http://x.es/a-medias"));
    std::thread::sleep(Duration::from_millis(50));
    queued.cancel();
    assert!(matches!(queued.last(), Some(Event::Failed(e)) if e.kind() == ErrorKind::Cancelled));
    // Al soltar las otras, sus conexiones se cierran y dejan sitio.
    drop(busy);
    let mut fetch = client.fetch(get("http://x.es/a-medias"));
    assert!(matches!(fetch.recv(), Some(Event::Response(_))));
}

#[test]
fn quien_no_recoge_frena_al_servidor() {
    let sent = Arc::new(AtomicUsize::new(0));
    let theirs = sent.clone();
    let net = Net::new(move |_, mut peer| {
        peer.request();
        peer.send("HTTP/1.1 200 OK\r\nContent-Length: 20000000\r\n\r\n");
        for _ in 0..2000 {
            peer.send([b'x'; 10_000]);
            theirs.fetch_add(10_000, Ordering::SeqCst);
        }
        peer.wait_close();
    });
    let mut fetch = net.client().fetch(get("http://x.es/"));
    fetch.recv();
    std::thread::sleep(Duration::from_millis(200));
    assert!(sent.load(Ordering::SeqCst) < 3_000_000, "{}", sent.load(Ordering::SeqCst));
    let total: usize = fetch.map(|event| if let Event::Data(data) = event { data.len() } else { 0 }).sum();
    assert_eq!(total, 20_000_000);
}

#[test]
fn subidas_grandes_y_respuestas_adelantadas() {
    let net = Net::new(|_, mut peer| {
        while let Some(request) = peer.request() {
            peer.send(ok(&request.len().to_string()));
        }
    });
    let body = vec![b'x'; 1_000_000];
    let size: usize = net.client().load(post("http://x.es/", &body)).unwrap().text().parse().unwrap();
    assert!((1_000_000..1_001_000).contains(&size));

    // Rechaza la subida sin leerla: la respuesta interesa, pero la conexión no sirve para más.
    let net = Net::new(|_, mut peer| {
        peer.take(10);
        peer.send("HTTP/1.1 413 Muy grande\r\nContent-Length: 2\r\n\r\nno");
        std::thread::sleep(Duration::from_millis(50));
    });
    let client = net.client();
    for expected in 1..3 {
        let response = client.load(post("http://x.es/", &body)).unwrap();
        assert_eq!((response.head.status, response.text().as_str(), net.count()), (413, "no", expected));
    }
}

#[test]
fn respuestas_que_acaban_mal() {
    let cases = [
        ("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhola", ErrorKind::Closed),
        ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nhola\r\n", ErrorKind::Closed),
        ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nhola\r\nxx", ErrorKind::Protocol),
        ("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\nesto no es gzip", ErrorKind::Decode),
        ("SSH-2.0-OpenSSH_9.0\r\n\r\n", ErrorKind::Protocol),
        ("", ErrorKind::Closed),
    ];
    for (wire, kind) in cases {
        let net = Net::new(move |_, mut peer| {
            peer.request();
            peer.send(wire);
        });
        let events: Vec<Event> = net.client().fetch(get("http://x.es/")).collect();
        let Some(Event::Failed(error)) = events.last() else { panic!("{wire:?}: {events:?}") };
        assert_eq!(error.kind(), kind, "{wire:?}: {error}");
        if wire.contains("4\r\nhola") || wire.contains("10\r\n\r\nhola") {
            assert!(events.contains(&Event::Data(b"hola".to_vec())), "lo que llega bien se entrega");
        }
    }
}

#[test]
fn un_servidor_que_se_calla() {
    let net = Net::new(|_, mut peer| {
        peer.request();
        peer.send("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nx");
        peer.wait_close();
    });
    let client = net.builder().patience(Duration::from_millis(50)).build();
    assert_eq!(client.load(get("http://x.es/")).unwrap_err().kind(), ErrorKind::Timeout);
}

#[test]
fn con_un_certificado_malo_no_hay_nada_que_leer() {
    let net = Net::answering(|_| ok("secreto"));
    let error = net.client().load(get("https://caducado.es:8443/")).unwrap_err();
    assert_eq!((error.kind(), error.to_string().as_str()), (ErrorKind::Tls, "el certificado caducó ayer"));
    assert_eq!(net.count(), 0, "no se llega ni a conectar");
    assert_eq!(net.client().load(get("https://x.es:8443/")).unwrap().text(), "secreto");
}

#[test]
fn muchas_peticiones_a_un_solo_canal() {
    let net = Net::answering(|request| ok(request.split(' ').nth(1).unwrap()));
    let client = net.client();
    let (sender, receiver) = std::sync::mpsc::channel();
    let cancellers: Vec<_> = (0..200)
        .map(|i| {
            let sender = sender.clone();
            client.start(get(&format!("http://s{}.es/{i}", i % 5)), move |event| drop(sender.send((i, event))))
        })
        .collect();
    drop(sender);
    let mut bodies = vec![String::new(); 200];
    let mut finished = 0;
    for (i, event) in receiver {
        match event {
            Event::Data(data) => bodies[i].push_str(&String::from_utf8(data).unwrap()),
            Event::End => finished += 1,
            Event::Response(_) => {}
            Event::Failed(error) => panic!("{error}"),
        }
    }
    assert_eq!(finished, cancellers.len());
    assert!(bodies.iter().enumerate().all(|(i, body)| *body == format!("/{i}")));
    assert!(net.count() <= 30, "{}", net.count());
}

#[test]
fn respuestas_al_azar() {
    let pieces = [
        "HTTP/1.1 200 OK\r\n",
        "HTTP/1.1 302 X\r\n",
        "Location: /\r\n",
        "Content-Length: 5\r\n",
        "Transfer-Encoding: chunked\r\n",
        "\r\n",
        "5\r\nhola\n\r\n",
        "0\r\n\r\n",
        "Content-Encoding: gzip\r\n",
        "Set-Cookie: a=b\r\n",
        "hola",
        "\0",
        "HTTP/1.1 304 X\r\n",
        "HTTP/1.1 100 X\r\n\r\n",
        "Connection: close\r\n",
    ];
    faro_base::rng::check("respuestas al azar", 200, |rng| {
        let answers: Vec<String> = (0..4).map(|_| (0..rng.below(9)).map(|_| *rng.pick(&pieces)).collect()).collect();
        let net = Net::new(move |number, mut peer| {
            for answer in answers.iter().skip(number) {
                if peer.request().is_none() {
                    return;
                }
                peer.send(answer);
            }
        });
        let client = net.builder().patience(Duration::from_millis(5)).build();
        for _ in 0..2 {
            let events: Vec<Event> = client.fetch(get("http://x.es/")).collect();
            assert_eq!(events.iter().filter(|e| e.is_last()).count(), 1);
        }
    });
}
