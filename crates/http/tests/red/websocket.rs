use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use faro_http::{Client, ErrorKind, Initiator, Message, SocketEvent, SocketRequest, WebSocket};

use crate::comun::{Net, Peer, url};

fn open(client: &Client, address: &str, protocols: &[&str]) -> (WebSocket, Receiver<SocketEvent>) {
    let (sender, receiver) = channel();
    let request = SocketRequest {
        url: url(address),
        protocols: protocols.iter().map(ToString::to_string).collect(),
        initiator: Some(Initiator::page(&url("http://x.es/"))),
    };
    (client.websocket(request, move |event| drop(sender.send(event))), receiver)
}

/// Contesta al apretón de manos, con estas cabeceras de más, y devuelve la petición.
fn accept(peer: &mut Peer, extra: &str) -> String {
    let request = peer.request().unwrap();
    let key = request.lines().find_map(|line| line.strip_prefix("Sec-WebSocket-Key: ")).unwrap();
    let accept = sha1_base64(&format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11"));
    peer.send(format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{extra}\r\n"
    ));
    request
}

/// SHA-1 escrito aparte del de la crate, bloque a bloque y sin prisa.
fn sha1_base64(text: &str) -> String {
    let mut bits = text.as_bytes().to_vec();
    bits.push(0x80);
    while bits.len() % 64 != 56 {
        bits.push(0);
    }
    bits.extend((text.len() as u64 * 8).to_be_bytes());
    let mut h = [0x67452301u32, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for block in bits.chunks(64) {
        let mut w: Vec<u32> = block.chunks(4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).collect();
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
    let digits = digest.as_bytes().chunks(6).map(|six| std::str::from_utf8(six).unwrap());
    digits.map(|six| alphabet[usize::from_str_radix(six, 2).unwrap()] as char).collect::<String>() + "="
}

/// Una trama del cliente, sin máscara.
fn read_frame(peer: &mut Peer) -> (u8, Vec<u8>) {
    let head = peer.take(2).unwrap();
    assert!(head[1] & 0x80 != 0, "el cliente tiene que enmascarar");
    let length = match head[1] & 0x7f {
        126 => usize::from(u16::from_be_bytes(peer.take(2).unwrap().try_into().unwrap())),
        127 => u64::from_be_bytes(peer.take(8).unwrap().try_into().unwrap()) as usize,
        n => n.into(),
    };
    let mask = peer.take(4).unwrap();
    let payload = peer.take(length).unwrap();
    (head[0], payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect())
}

fn next(events: &Receiver<SocketEvent>) -> SocketEvent {
    events.recv_timeout(Duration::from_secs(5)).unwrap()
}

#[test]
fn conversacion_completa() {
    let net = Net::new(|_, mut peer| {
        let request = accept(&mut peer, "Sec-WebSocket-Protocol: chat\r\nSet-Cookie: ws=1\r\n");
        for line in [
            "GET /eco?x HTTP/1.1",
            "Host: x.es",
            "Upgrade: websocket",
            "Origin: http://x.es",
            "Sec-WebSocket-Protocol: chat, otro",
        ] {
            assert!(request.lines().any(|l| l == line), "falta «{line}» en\n{request}");
        }
        assert_eq!(read_frame(&mut peer), (0x81, b"antes de abrir".to_vec()));
        peer.send_slowly(b"\x01\x03hol\x89\x01?\x80\x01a");
        assert_eq!(read_frame(&mut peer), (0x8a, b"?".to_vec()));
        let (kind, data) = read_frame(&mut peer);
        assert_eq!((kind, data.len()), (0x82, 100_000));
        assert_eq!(read_frame(&mut peer), (0x88, b"\x0b\xb8fin".to_vec()));
        peer.send(b"\x88\x02\x0b\xb8");
        peer.wait_close();
    });
    let client = net.client();
    let (socket, events) = open(&client, "ws://x.es/eco?x", &["chat", "otro"]);
    socket.send(Message::Text("antes de abrir".into()));
    assert_eq!(next(&events), SocketEvent::Open { protocol: "chat".into() });
    assert_eq!(next(&events), SocketEvent::Message(Message::Text("hola".into())));
    socket.send(Message::Binary(vec![7; 100_000]));
    assert!(socket.close(Some(1001), "").is_err());
    socket.close(Some(3000), "fin").unwrap();
    assert_eq!(next(&events), SocketEvent::Closed { code: 3000, reason: String::new(), was_clean: true });
    assert!(events.recv().is_err(), "no hay nada detrás del cierre");
    let page = url("http://x.es/");
    assert_eq!(client.cookies().document_cookie(&page, &page, client.now()), "ws=1");
}

#[test]
fn se_corta_o_no_se_abre() {
    let net = Net::new(|number, mut peer| match number {
        0 => drop(accept(&mut peer, "")),
        1 => {
            peer.request();
            peer.send("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n");
        }
        2 => {
            peer.request();
            peer.send(
                "HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: mentira\r\n\r\n",
            );
        }
        3 => {
            accept(&mut peer, "");
            peer.send(b"\x81\x81aaaaa");
            assert_eq!(read_frame(&mut peer), (0x88, 1002u16.to_be_bytes().to_vec()));
        }
        _ => {
            accept(&mut peer, "");
            peer.wait_close();
        }
    });
    let client = net.client();
    let (_socket, events) = open(&client, "ws://x.es/", &[]);
    assert_eq!(next(&events), SocketEvent::Open { protocol: String::new() });
    assert_eq!(next(&events), SocketEvent::Closed { code: 1006, reason: String::new(), was_clean: false });
    for _ in 1..3 {
        let (_socket, events) = open(&client, "ws://x.es/", &[]);
        assert!(matches!(next(&events), SocketEvent::Failed(e) if e.kind() == ErrorKind::Protocol));
    }
    let (_socket, events) = open(&client, "wss://x.es/", &[]);
    assert!(matches!(next(&events), SocketEvent::Open { .. }));
    assert!(matches!(next(&events), SocketEvent::Failed(e) if e.kind() == ErrorKind::Protocol));
    let (socket, events) = open(&client, "ws://x.es/", &[]);
    assert!(matches!(next(&events), SocketEvent::Open { .. }));
    drop(socket);
    assert!(matches!(next(&events), SocketEvent::Closed { code: 1006, .. }));
    let (_socket, events) = open(&client, "ftp://x.es/", &[]);
    assert!(matches!(next(&events), SocketEvent::Failed(e) if e.kind() == ErrorKind::InvalidRequest));
}
