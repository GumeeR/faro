//! Las reglas del navegador de punta a punta, con un servidor que es una función y un reloj que se mueve a mano. Lo que se puede preguntar a
//! Chromium está en `contra_chromium.rs`; aquí está lo que necesita HTTPS, dominios de verdad, tiempo o límites.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use faro_http::{
    CacheMode, Client, ClientBuilder, Destination, ErrorKind, Event, Headers, Initiator, Request, Served, Sighting,
    SocketEvent, SocketRequest, Source, Visibility,
};

use crate::comun::{get, url};

type Log = Arc<Mutex<Vec<Sighting>>>;

/// Un cliente cuyo servidor apunta todo lo que le llega.
fn recording(answer: impl Fn(&Sighting) -> Served + Send + Sync + 'static) -> (ClientBuilder, Log) {
    let log = Log::default();
    let theirs = log.clone();
    let builder = Client::builder().server(move |request| {
        theirs.lock().unwrap().push(request.clone());
        answer(request)
    });
    (builder, log)
}

fn addresses(log: &Log) -> Vec<String> {
    log.lock().unwrap().drain(..).map(|request| request.url.href()).collect()
}

fn from(page: &str) -> Initiator {
    Initiator::page(&url(page))
}

#[test]
fn hsts_recuerda_que_hay_que_ir_cifrado() {
    let (builder, log) = recording(|request| match request.url.scheme() {
        "https" => Served::ok("text/plain", "bien").with("Strict-Transport-Security", "max-age=100; includeSubDomains"),
        _ => Served::status(301).with("Location", &request.url.href().replace("http:", "https:")),
    });
    let time = Arc::new(AtomicI64::new(1000));
    let clock = time.clone();
    let client = builder.clock(move || clock.load(Ordering::SeqCst)).cache_size(0).build();
    client.load(get("http://x.es/a")).unwrap();
    assert_eq!(addresses(&log), ["http://x.es/a", "https://x.es/a"]);
    client.load(get("http://sub.x.es/b")).unwrap();
    assert_eq!(addresses(&log), ["https://sub.x.es/b"], "la segunda vez no se pasa por http");
    time.store(1100, Ordering::SeqCst);
    client.load(get("http://x.es/c")).unwrap();
    assert_eq!(addresses(&log), ["http://x.es/c", "https://x.es/c"], "ya ha caducado");
    let (sender, events) = std::sync::mpsc::channel();
    let request =
        SocketRequest { url: url("ws://x.es/"), protocols: Vec::new(), initiator: Some(from("http://x.es/")) };
    let _socket = client.websocket(request, move |event| drop(sender.send(event)));
    assert!(matches!(events.recv().unwrap(), SocketEvent::Failed(_)), "sin red no se abre");
    assert_eq!(addresses(&log), ["wss://x.es/"]);
}

#[test]
fn contenido_mixto_y_referencias_desde_una_pagina_segura() {
    let (builder, log) = recording(|_| Served::ok("image/png", "x"));
    let client = builder.build();
    let page = from("https://x.es/blog/?secreto#aqui");
    client.load(Request::subresource(url("http://y.es/a.png"), Destination::Image, &page)).unwrap();
    assert_eq!(addresses(&log), ["https://y.es/a.png"], "las imágenes se piden cifradas");
    for request in [
        Request::subresource(url("http://y.es/a.js"), Destination::Script, &page),
        Request::subresource(url("http://1.2.3.4/a.png"), Destination::Image, &page),
        Request::fetch(url("http://x.es/api"), &page),
    ] {
        assert_eq!(client.load(request).unwrap_err().kind(), ErrorKind::Blocked);
    }
    assert_eq!(addresses(&log), [""; 0], "no ha salido nada");
    // Lo de esta máquina no lo puede tocar nadie por el camino.
    client.load(Request::subresource(url("http://127.0.0.1:8080/a.js"), Destination::Script, &page)).unwrap();
    let mut link = get("http://y.es/");
    link.initiator = Some(page.clone());
    client.load(link).unwrap();
    client.load(Request::subresource(url("https://y.es/b"), Destination::Image, &page)).unwrap();
    client.load(Request::subresource(url("https://x.es/b"), Destination::Image, &page)).unwrap();
    let seen: Vec<_> = log.lock().unwrap().iter().map(|r| r.headers.get("referer").map(str::to_owned)).collect();
    let referrers = [Some("https://x.es/"), None, Some("https://x.es/"), Some("https://x.es/blog/?secreto")];
    assert_eq!(seen, referrers.map(|text| text.map(str::to_owned)), "por la red y sin cifrar no se cuenta nada");
}

#[test]
fn cookies_segun_quien_pregunta() {
    let (builder, log) = recording(|_| {
        let mut served = Served::ok("text/html", "x");
        for cookie in
            ["s=1; SameSite=Strict", "l=1", "n=1; SameSite=None; Secure", "d=1; Domain=x.co.uk", "mal=1; Domain=co.uk"]
        {
            served.headers.append("Set-Cookie", cookie);
        }
        served
    });
    let client = builder.cache_size(0).build();
    client.load(get("https://www.x.co.uk/")).unwrap();
    log.lock().unwrap().clear();
    let sent = |request: Request| {
        client.load(request).unwrap();
        let last = log.lock().unwrap().pop().unwrap();
        let mut names: Vec<_> = last
            .headers
            .get("cookie")
            .unwrap_or("")
            .split("; ")
            .map(|c| c.split('=').next().unwrap().to_owned())
            .collect();
        names.sort();
        names.concat()
    };
    assert_eq!(sent(get("https://www.x.co.uk/")), "dlns", "la persona la abre");
    let click = |method: &str| {
        let mut request = get("https://www.x.co.uk/");
        (request.method, request.initiator) = (method.into(), Some(from("https://otro.es/")));
        request
    };
    assert_eq!(sent(click("GET")), "dln", "un enlace desde otro sitio");
    assert_eq!(sent(click("DELETE")), "n", "un envío desde otro sitio");
    let image = |target: &str, page: &Initiator| Request::subresource(url(target), Destination::Image, page);
    assert_eq!(sent(image("https://www.x.co.uk/a", &from("https://otro.es/"))), "n");
    assert_eq!(sent(image("https://www.x.co.uk/a", &from("https://b.x.co.uk/"))), "dlns", "otro origen, mismo sitio");
    assert_eq!(sent(image("https://b.x.co.uk/a", &from("https://b.x.co.uk/"))), "d");
    let framed = Initiator { top_level: Some(url("https://otro.es/")), ..from("https://www.x.co.uk/") };
    assert_eq!(sent(image("https://www.x.co.uk/a", &framed)), "n", "dentro de un marco en otro sitio");
}

#[test]
fn la_cache_caduca_se_valida_y_no_mezcla_sitios() {
    let (builder, log) = recording(|request| match request.headers.get("if-none-match") {
        Some("\"v1\"") => Served::status(304).with("Cache-Control", "max-age=10"),
        _ => Served::ok("text/plain", "cuerpo").with("ETag", "\"v1\"").with("Cache-Control", "max-age=10"),
    });
    let time = Arc::new(AtomicI64::new(0));
    let clock = time.clone();
    let client = builder.clock(move || clock.load(Ordering::SeqCst)).build();
    let source = |at: i64, request: Request| {
        time.store(at, Ordering::SeqCst);
        let response = client.load(request).unwrap();
        assert_eq!((response.head.status, response.text().as_str()), (200, "cuerpo"));
        response.head.source
    };
    let page = || get("https://x.es/a");
    assert_eq!(source(0, page()), Source::Http1);
    assert_eq!(source(9, page()), Source::Cache);
    assert_eq!(source(10, page()), Source::Revalidated);
    assert_eq!(source(19, page()), Source::Cache, "la validación le da otros diez segundos");
    assert_eq!(source(19, Request { cache: CacheMode::NoCache, ..page() }), Source::Revalidated);
    assert_eq!(source(19, Request { cache: CacheMode::Reload, ..page() }), Source::Http1);
    assert_eq!(source(500, Request { cache: CacheMode::ForceCache, ..page() }), Source::Cache);
    let image = |top: &str| Request::subresource(url("https://x.es/a"), Destination::Image, &from(top));
    assert_eq!(source(500, image("https://a.es/")), Source::Http1, "otro sitio no puede saber qué has visitado");
    assert_eq!(source(500, image("https://www.a.es/")), Source::Cache);
    assert_eq!(log.lock().unwrap().len(), 5);
    client.clear_cache();
    assert_eq!((client.cache_size(), source(500, page())), (0, Source::Http1));
}

#[test]
fn la_cache_no_crece_sin_limite() {
    let (builder, _) = recording(|_| Served::ok("text/plain", vec![b'x'; 10_000]).with("Cache-Control", "max-age=10"));
    let client = builder.cache_size(200_000).build();
    for i in 0..100 {
        client.load(get(&format!("https://x.es/{i}"))).unwrap();
        assert!(client.cache_size() <= 200_000, "{}", client.cache_size());
    }
    assert_eq!(client.load(get("https://x.es/99")).unwrap().head.source, Source::Cache);
    assert_eq!(client.load(get("https://x.es/0")).unwrap().head.source, Source::Http1);
}

/// Un mebibyte de ceros en mil bytes de gzip (`gzipSync(Buffer.alloc(1 << 20), { level: 9 })` de Node).
fn bomb() -> Vec<u8> {
    include_bytes!("../datos/ceros.gz").to_vec()
}

#[test]
fn limites_del_cuerpo() {
    let (builder, _) = recording(|request| match request.url.path().as_str() {
        "/bomba" => Served::ok("text/plain", bomb()).with("Content-Encoding", "gzip"),
        "/doble" => Served::ok("text/plain", bomb()).with("Content-Encoding", "gzip, gzip, gzip, gzip"),
        _ => Served::ok("text/plain", vec![0; 200_000]),
    });
    let client = builder.max_body(100_000).build();
    for path in ["bomba", "doble", "grande"] {
        let kind = client.load(get(&format!("https://x.es/{path}"))).unwrap_err().kind();
        assert_eq!(kind, if path == "doble" { ErrorKind::Decode } else { ErrorKind::TooLarge }, "{path}");
    }
    // A trozos, quien la pide decide cuándo parar.
    let events = client.fetch(get("https://x.es/grande"));
    let size: usize = events.map(|event| if let Event::Data(data) = event { data.len() } else { 0 }).sum();
    assert_eq!(size, 200_000);
    let roomy = Client::builder().server(|_| Served::ok("", bomb()).with("Content-Encoding", "gzip")).build();
    assert_eq!(roomy.load(get("https://x.es/")).unwrap().body, vec![0; 1 << 20]);
}

#[test]
fn lo_que_no_es_de_la_red() {
    let (builder, log) = recording(|_| Served::status(302).with("Location", "file:///etc/hosts"));
    let client = builder.build();
    let page = from("https://x.es/");
    let blob = client.blobs().create(&page.origin, "text/plain", b"dentro".as_slice().into());
    assert_eq!(client.load(Request::fetch(blob.clone(), &page)).unwrap().text(), "dentro");
    assert!(client.load(Request::fetch(blob, &from("https://otro.es/"))).is_err(), "un blob es de su origen");
    assert_eq!(client.load(get("about:blank")).unwrap().body, b"");
    for (target, kind) in [
        ("file:///etc/hosts", ErrorKind::Blocked),
        ("ftp://x.es/", ErrorKind::UnsupportedScheme),
        ("http://x.es:25/", ErrorKind::Blocked),
        ("mailto:a@x.es", ErrorKind::UnsupportedScheme),
    ] {
        let mut request = get(target);
        request.initiator = Some(page.clone());
        assert_eq!(client.load(request).unwrap_err().kind(), kind, "{target}");
    }
    assert_eq!(log.lock().unwrap().len(), 0);
    assert_eq!(client.load(get("https://x.es/")).unwrap_err().kind(), ErrorKind::Redirect, "ni con una redirección");
}

#[test]
fn una_respuesta_opaca_no_cuenta_nada_al_guion() {
    let (builder, _) = recording(|_| Served::ok("image/png", "x").with("X-Secreto", "1"));
    let request = Request::subresource(url("https://y.es/a.png"), Destination::Image, &from("https://x.es/"));
    let head = builder.build().load(request).unwrap().head;
    assert_eq!((head.status, head.visibility), (200, Visibility::Opaque), "el navegador sí lo ve");
    let visible = head.visible_to_script();
    assert_eq!((visible.status, visible.headers), (0, Headers::new()));
}
