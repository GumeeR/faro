//! Lo que no llega a salir: con un servidor que apunta todo lo que le llega y alguien que decide por el nombre del sitio.

use std::sync::{Arc, Mutex};
use std::thread;

use faro_http::{
    Client, Destination, ErrorKind, Event, Gate, Initiator, Request, Served, SocketEvent, SocketRequest, Source, Tally,
    Verdict, Visibility,
};

use crate::comun::{get, url};

/// No deja pasar `malo.es`, contesta por `suplente.es` y pide intimidad salvo en `confiado.es`.
struct Porter;

impl Gate for Porter {
    fn judge(&self, request: &Request) -> Verdict {
        match request.url.host_str().as_str() {
            "malo.es" => Verdict::Stop,
            "suplente.es" => Verdict::Answer("hola()"),
            _ => Verdict::Pass,
        }
    }

    fn wants_privacy(&self, request: &Request) -> bool {
        request.initiator.as_ref().is_none_or(|page| page.url.host_str() != "confiado.es")
    }
}

/// Un cliente con ese portero, y lo que ha llegado al servidor: método, dirección y `Sec-GPC`.
fn guarded() -> (Client, Arc<Mutex<Vec<String>>>) {
    let log = Arc::<Mutex<Vec<String>>>::default();
    let theirs = log.clone();
    let client = Client::builder().gate(Arc::new(Porter)).server(move |request| {
        let wish = request.headers.get("sec-gpc").unwrap_or("-");
        theirs.lock().unwrap().push(format!("{} {} {wish}", request.method, request.url.href()));
        match request.url.path().as_str() {
            "/a-malo" => Served::status(302).with("Location", "https://malo.es/x"),
            "/a-suplente" => Served::status(302).with("Location", "https://suplente.es/x.js"),
            "/a-bueno" => Served::status(302).with("Location", "https://bueno.es/fin"),
            _ => Served::ok("text/plain", "bien")
                .with("Access-Control-Allow-Origin", "*")
                .with("Access-Control-Allow-Headers", "*"),
        }
    });
    (client.build(), log)
}

fn page() -> Initiator {
    Initiator::page(&url("https://web.es/"))
}

fn ask(address: &str, destination: Destination) -> Request {
    Request::subresource(url(address), destination, &page())
}

#[test]
fn lo_que_no_pasa_no_sale_y_falla_en_el_acto() {
    let (client, log) = guarded();
    let here = thread::current().id();
    let (sender, events) = std::sync::mpsc::channel();
    client.start(ask("https://malo.es/a.png", Destination::Image), move |event| {
        sender.send((event, thread::current().id())).unwrap();
    });
    let (event, whose) = events.try_recv().expect("ha contestado antes de volver");
    assert!(matches!(event, Event::Failed(error) if error.kind() == ErrorKind::Filtered));
    assert_eq!(whose, here, "sin molestar a otro hilo");
    assert!(events.try_recv().is_err(), "y no dice nada más");
    assert_eq!(client.load(get("https://malo.es/")).unwrap_err().kind(), ErrorKind::Filtered);
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn en_una_redireccion_se_vuelve_a_preguntar() {
    let (client, log) = guarded();
    let error = client.load(ask("https://bueno.es/a-malo", Destination::Image)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Filtered);
    let script = client.load(ask("https://bueno.es/a-suplente", Destination::Script)).unwrap();
    assert_eq!((script.text().as_str(), script.head.source), ("hola()", Source::Substitute));
    assert_eq!(script.head.redirects, [url("https://bueno.es/a-suplente")]);
    assert_eq!(client.load(ask("https://bueno.es/a-bueno", Destination::Image)).unwrap().text(), "bien");
    let seen = ["a-malo", "a-suplente", "a-bueno", "fin"].map(|path| format!("GET https://bueno.es/{path} 1"));
    assert_eq!(*log.lock().unwrap(), seen);
}

#[test]
fn un_suplente_llega_como_si_lo_mandara_el_servidor() {
    let (client, log) = guarded();
    let events: Vec<_> = client.fetch(ask("https://suplente.es/x.js", Destination::Script)).collect();
    let [Event::Response(head), Event::Data(body), Event::End] = &events[..] else { panic!("{events:?}") };
    assert_eq!((head.status, head.source, &body[..]), (200, Source::Substitute, &b"hola()"[..]));
    assert_eq!(head.content_type().unwrap().essence(), "text/javascript");
    assert_eq!((head.url.href().as_str(), head.visibility), ("https://suplente.es/x.js", Visibility::Opaque));
    // Con `crossorigin`, la página ha pedido permiso para leerlo, y el de verdad se lo daría.
    let open = client.load(Request::fetch(url("https://suplente.es/x.js"), &page())).unwrap();
    assert_eq!(open.head.visibility, Visibility::Cors);
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn un_websocket_que_no_pasa_ni_se_intenta() {
    let (client, log) = guarded();
    let tally = Tally::default();
    let open = |address: &str| {
        let (sender, events) = std::sync::mpsc::channel();
        let request = SocketRequest { url: url(address), protocols: Vec::new(), initiator: Some(page()) };
        let socket = client.counting(tally.clone()).websocket(request, move |event| drop(sender.send(event)));
        (socket, events)
    };
    let (socket, events) = open("wss://malo.es/");
    assert!(matches!(events.try_recv(), Ok(SocketEvent::Failed(error)) if error.kind() == ErrorKind::Filtered));
    socket.send(faro_http::Message::Text("nada".into()));
    assert!(log.lock().unwrap().is_empty());
    let (_socket, events) = open("wss://bueno.es/");
    assert!(matches!(events.recv(), Ok(SocketEvent::Failed(error)) if error.kind() != ErrorKind::Filtered));
    assert_eq!((log.lock().unwrap().concat().as_str(), tally.count()), ("GET wss://bueno.es/ 1", 1));
}

#[test]
fn la_intimidad_se_pide_en_todas() {
    let (client, log) = guarded();
    client.load(get("https://bueno.es/")).unwrap();
    let mut api = Request::fetch(url("https://bueno.es/api"), &page());
    api.headers.append("X-Cosa", "1");
    client.load(api).unwrap();
    client.load(Request::fetch(url("https://bueno.es/b"), &Initiator::page(&url("https://confiado.es/")))).unwrap();
    let expected = [
        "GET https://bueno.es/ 1",
        "OPTIONS https://bueno.es/api 1",
        "GET https://bueno.es/api 1",
        "GET https://bueno.es/b -",
    ];
    assert_eq!(*log.lock().unwrap(), expected);
}

#[test]
fn cada_pagina_lleva_su_cuenta() {
    let (client, _) = guarded();
    let (one, two) = (Tally::default(), Tally::default());
    let (first, second) = (client.counting(one.clone()), client.counting(two.clone()));
    drop(first.load(ask("https://malo.es/", Destination::Image)));
    first.fetch(ask("https://suplente.es/", Destination::Script)).for_each(drop);
    first.clone().fetch(ask("https://bueno.es/a-malo", Destination::Image)).for_each(drop);
    first.load(ask("https://bueno.es/", Destination::Image)).unwrap();
    second.fetch(ask("https://malo.es/", Destination::Image)).for_each(drop);
    drop(client.load(ask("https://malo.es/", Destination::Image)));
    assert_eq!((one.count(), two.count()), (3, 1));
}
