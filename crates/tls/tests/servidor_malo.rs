//! Lo que hace Faro cuando el servidor no cumple la norma, y lo que hace con lo que la norma permite pero casi nadie usa.

mod comun;

use std::sync::Arc;

use comun::servidor::*;
use faro_crypto::kdf::Hmac;
use faro_tls::{Alert, Certificate, Config, Error, Event, Group, UnixTime, Version};

fn server() -> Server {
    Server::new(&Arc::new(config()), 1)
}

fn server_with(change: impl FnOnce(&mut Config)) -> Server {
    let mut config = config();
    change(&mut config);
    Server::new(&Arc::new(config), 1)
}

/// Comprueba que la conexión ha muerto de verdad: ni datos, ni sucesos, ni más vida.
fn assert_dead(server: &mut Server) {
    assert!(server.client.error().is_some());
    assert!(!server.client.is_connected() && server.client.info().is_none());
    assert_eq!(server.client.available(), 0);
    assert_eq!(server.client.next_event(), None);
    assert!(server.client.receive(&[]).is_err() && server.client.send(b"x").is_err());
}

// ---------------------------------------------------------------- TLS 1.3

#[test]
fn el_saludo_bueno_de_1_3() {
    let mut server = server();
    server.handshake13();
    assert_eq!(server.client.next_event(), Some(Event::Connected));
    server.send(23, b"hola").unwrap();
    assert_eq!(server.client.next_event(), Some(Event::Data));
    assert_eq!(comun::drain(&mut server.client), b"hola");
    server.client.send(b"adios").unwrap();
    let output = server.client.take_output();
    assert_eq!(server.read.as_mut().unwrap().open(&output), (23, b"adios".to_vec()));
}

#[test]
fn server_hello_con_cosas_que_no_se_han_ofrecido() {
    let base = server();
    let good = base.extensions13();
    let share = |group: u16, key: &[u8]| {
        [extension(43, &[3, 4]), extension(51, &[&group.to_be_bytes()[..], &vec16(key)].concat())].concat()
    };
    for (what, hello, expected) in [
        ("un cifrado inventado", base.server_hello(0x1305, &good), Alert::ILLEGAL_PARAMETER),
        ("un cifrado de 1.2 en 1.3", base.server_hello(0xcca9, &good), Alert::ILLEGAL_PARAMETER),
        ("un cifrado de 1.3 en 1.2", base.server_hello(0x1301, &[]), Alert::ILLEGAL_PARAMETER),
        ("sin clave", base.server_hello(0x1303, &extension(43, &[3, 4])), Alert::MISSING_EXTENSION),
        ("versión 1.4", base.server_hello(0x1303, &extension(43, &[3, 5])), Alert::ILLEGAL_PARAMETER),
        ("versión 1.2 donde no va", base.server_hello(0x1303, &extension(43, &[3, 3])), Alert::ILLEGAL_PARAMETER),
        ("una curva sin su mitad", base.server_hello(0x1303, &share(23, &[4; 65])), Alert::ILLEGAL_PARAMETER),
        ("un punto de orden pequeño", base.server_hello(0x1303, &share(29, &[0; 32])), Alert::ILLEGAL_PARAMETER),
        ("un punto corto", base.server_hello(0x1303, &share(29, &[1; 31])), Alert::ILLEGAL_PARAMETER),
        (
            "una sesión que no se ha ofrecido",
            base.server_hello(0x1303, &[good.clone(), extension(41, &[0, 0])].concat()),
            Alert::UNSUPPORTED_EXTENSION,
        ),
        (
            "una extensión que no se ha pedido",
            base.server_hello(0x1303, &[good.clone(), extension(5, &[])].concat()),
            Alert::UNSUPPORTED_EXTENSION,
        ),
        ("una extensión repetida", base.server_hello(0x1303, &[&good[..], &good].concat()), Alert::ILLEGAL_PARAMETER),
        ("un mensaje cortado", message(2, &[3, 3, 0]), Alert::DECODE_ERROR),
        ("otro mensaje", message(11, &[0]), Alert::UNEXPECTED_MESSAGE),
    ] {
        let mut server = server();
        assert_eq!(alert(server.send(22, &hello)), expected, "{what}");
        assert_dead(&mut server);
        // Y se le dice al servidor, en claro porque aún no hay claves.
        assert_eq!(server.client.take_output(), record(21, &[2, expected.0]), "{what}");
    }
}

#[test]
fn server_hello_con_campos_fijos_cambiados() {
    let base = server();
    let good = base.server_hello(0x1303, &base.extensions13());
    // Versión antigua, identificador de sesión y compresión.
    for at in [4, 5, 40, good.len() - 2 - base.extensions13().len() - 1] {
        let mut bad = good.clone();
        bad[at] ^= 1;
        assert_eq!(alert(server().send(22, &bad)), Alert::ILLEGAL_PARAMETER, "byte {at}");
    }
}

#[test]
fn versiones_antiguas() {
    let mut hello = server().server_hello(0xcca9, &[]);
    hello[5] = 2; // TLS 1.1
    assert_eq!(alert(server().send(22, &hello)), Alert::PROTOCOL_VERSION);
    let mut only_13 = server_with(|c| c.min_version = Version::Tls13);
    let hello = only_13.server_hello(0xcca9, &[]);
    assert_eq!(alert(only_13.send(22, &hello)), Alert::PROTOCOL_VERSION);
}

/// Un servidor que sabe TLS 1.3 y contesta con 1.2 lo confiesa en su azar. Si ha pasado, alguien ha tocado el saludo.
#[test]
fn la_rebaja_de_version_se_detecta() {
    for (last, only_12, accepted) in [(1, false, false), (0, false, false), (0, true, false), (1, true, true)] {
        let mut server = server_with(|c| {
            if only_12 {
                c.max_version = Version::Tls12;
            }
        });
        server.server_random[24..].copy_from_slice(&[b'D', b'O', b'W', b'N', b'G', b'R', b'D', last]);
        let result = server.start12(&[]);
        if accepted {
            result.unwrap();
        } else {
            assert_eq!(alert(result), Alert::ILLEGAL_PARAMETER);
        }
    }
}

#[test]
fn mensajes_fuera_de_orden() {
    type Step = fn(&mut Server) -> Result<(), Error>;
    let extensions: Step = |s| s.say(&message(8, &[0, 0]));
    let certificate: Step = |s| s.say(&s.certificate13());
    let verify: Step = |s| s.say(&s.certificate_verify());
    let finished: Step = |s| s.say(&s.finished13());
    let request: Step = |s| s.say(&message(13, &[0, 0, 8, 0, 13, 0, 4, 0, 2, 4, 3]));
    let data: Step = |s| s.send(23, b"hola");
    let ticket: Step = |s| s.say(&message(4, &[0; 16]));
    let update: Step = |s| s.say(&message(24, &[0]));
    for (what, steps) in [
        ("sin extensiones", vec![certificate]),
        ("sin certificado", vec![extensions, finished]),
        ("sin certificado, con firma", vec![extensions, verify]),
        ("sin firma", vec![extensions, certificate, finished]),
        ("dos certificados", vec![extensions, certificate, certificate]),
        ("dos peticiones", vec![extensions, request, request]),
        ("petición tarde", vec![extensions, certificate, request]),
        ("datos nada más empezar", vec![data]),
        ("datos antes del final", vec![extensions, certificate, verify, data]),
        ("pase antes del final", vec![extensions, certificate, verify, ticket]),
        ("cambio de clave antes del final", vec![extensions, update]),
    ] {
        let mut server = server();
        server.start13(None, &[]).unwrap();
        let (last, before) = steps.split_last().unwrap();
        before.iter().for_each(|step| step(&mut server).unwrap());
        assert_eq!(alert(last(&mut server)), Alert::UNEXPECTED_MESSAGE, "{what}");
        assert_dead(&mut server);
    }
}

#[test]
fn firmas_que_no_valen() {
    let with = |build: &dyn Fn(&Server) -> Vec<u8>| {
        let mut server = server();
        server.start13(None, &[]).unwrap();
        server.say(&message(8, &[0, 0])).unwrap();
        server.say(&server.certificate13()).unwrap();
        let result = server.say(&build(&server));
        assert_dead(&mut server);
        alert(result)
    };
    let signed = |scheme: [u8; 2], signature: &[u8]| message(15, &[&scheme[..], &vec16(signature)].concat());
    // La de otra conversación, la del papel del cliente, una vacía y una con basura detrás.
    assert_eq!(with(&|_| signed([4, 3], &ecdsa(b"otra cosa"))), Alert::DECRYPT_ERROR);
    let client_context = |s: &Server| [&[b' '; 64][..], b"TLS 1.3, client CertificateVerify\0", &s.digest()].concat();
    assert_eq!(with(&|s| signed([4, 3], &ecdsa(&client_context(s)))), Alert::DECRYPT_ERROR);
    assert_eq!(with(&|_| signed([4, 3], &[])), Alert::DECRYPT_ERROR);
    let trailing = |s: &Server| [ecdsa(&s.signed_content()), vec![0]].concat();
    assert_eq!(with(&|s| signed([4, 3], &trailing(s))), Alert::DECRYPT_ERROR);
    // Métodos que no valen en 1.3 (PKCS#1), que no son de esta clave (P-384, RSA-PSS), o que nadie ha ofrecido (SHA-1).
    for scheme in [[4, 1], [5, 3], [2, 3], [0, 0]] {
        assert_eq!(with(&|s| signed(scheme, &ecdsa(&s.signed_content()))), Alert::ILLEGAL_PARAMETER, "{scheme:?}");
    }
    assert_eq!(with(&|s| signed([8, 4], &ecdsa(&s.signed_content()))), Alert::DECRYPT_ERROR);
}

#[test]
fn certificados_mal_presentados() {
    let with = |body: Vec<u8>| {
        let mut server = server();
        server.start13(None, &[]).unwrap();
        server.say(&message(8, &[0, 0])).unwrap();
        let result = server.say(&message(11, &body));
        assert_dead(&mut server);
        result.unwrap_err()
    };
    let entry = |der: &[u8], extensions: &[u8]| [vec24(der), vec16(extensions)].concat();
    let protocol = |error| alert(Err(error));
    assert_eq!(protocol(with([vec![0], vec24(&[])].concat())), Alert::DECODE_ERROR);
    assert_eq!(protocol(with([vec![1, 7], vec24(&[])].concat())), Alert::ILLEGAL_PARAMETER);
    let stapled = entry(&pem("sitio.pem"), &extension(5, &[1, 0]));
    assert_eq!(protocol(with([vec![0], vec24(&stapled)].concat())), Alert::UNSUPPORTED_EXTENSION);
    let alone = entry(&pem("sitio.pem"), &[]);
    assert!(matches!(with([vec![0], vec24(&alone)].concat()), Error::Certificate(_)), "falta el intermedio");
    let garbage = entry(b"no soy un certificado", &[]);
    assert!(matches!(with([vec![0], vec24(&garbage)].concat()), Error::Certificate(_)));
    let many = alone.repeat(40);
    assert!(matches!(with([vec![0], vec24(&many)].concat()), Error::Certificate(_)));
}

#[test]
fn un_finished_falso() {
    for bad in [vec![0; 32], vec![], vec![0; 12]] {
        let mut server = server();
        server.start13(None, &[]).unwrap();
        server.say(&message(8, &[0, 0])).unwrap();
        server.say(&server.certificate13()).unwrap();
        server.say(&server.certificate_verify()).unwrap();
        assert_eq!(alert(server.say(&message(20, &bad))), Alert::DECRYPT_ERROR);
        assert_dead(&mut server);
    }
}

#[test]
fn extensiones_cifradas_que_no_tocan() {
    let with = |change: fn(&mut Config), extensions: &[u8]| {
        let mut server = server_with(change);
        server.start13(None, &[]).unwrap();
        server.say(&message(8, &vec16(extensions)))
    };
    let alpn = |name: &[u8]| extension(16, &vec16(&vec8(name)));
    let offer: fn(&mut Config) = |c| c.alpn = vec!["h2".to_owned()];
    assert_eq!(alert(with(|_| {}, &alpn(b"h2"))), Alert::UNSUPPORTED_EXTENSION);
    assert_eq!(alert(with(offer, &alpn(b"http/1.1"))), Alert::ILLEGAL_PARAMETER);
    let two = extension(16, &vec16(&[vec8(b"h2"), vec8(b"h2")].concat()));
    assert_eq!(alert(with(offer, &two)), Alert::DECODE_ERROR);
    with(offer, &alpn(b"h2")).unwrap();
    with(|_| {}, &[extension(0, &[]), extension(10, &[0, 2, 0, 29])].concat()).unwrap();
    assert_eq!(alert(with(|_| {}, &extension(51, &[]))), Alert::ILLEGAL_PARAMETER);
    assert_eq!(alert(with(|_| {}, &extension(42, &[]))), Alert::UNSUPPORTED_EXTENSION);
}

const RETRY: [u8; 32] = [
    0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8, 0x91, 0xc2, 0xa2, 0x11,
    0x16, 0x7a, 0xbb, 0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8, 0x33, 0x9c,
];

fn retry(server: &mut Server, extensions: &[u8]) -> Result<(), Error> {
    let random = std::mem::replace(&mut server.server_random, RETRY);
    let request = server.server_hello(0x1303, &[extension(43, &[3, 4]), extensions.to_vec()].concat());
    server.server_random = random;
    server.transcript = message(254, &server.digest());
    server.say(&request)
}

#[test]
fn repetir_el_saludo_con_una_galleta() {
    let mut server = server_with(|c| c.groups = vec![Group::P256, Group::X25519]);
    let first_random = server.hello.random.clone();
    assert_eq!(server.hello.shares.keys().collect::<Vec<_>>(), [&23]);
    let cookie = extension(44, &vec16(b"galleta"));
    retry(&mut server, &[extension(51, &[0, 29]), cookie.clone()].concat()).unwrap();
    server.read_hello();
    assert_eq!(server.hello.random, first_random, "es el mismo saludo");
    assert_eq!(server.hello.shares.keys().collect::<Vec<_>>(), [&29]);
    assert_eq!(server.hello.extensions[&44], vec16(b"galleta"));
    server.handshake13();
}

#[test]
fn peticiones_de_repetir_sin_sentido() {
    let group = |code: u8| extension(51, &[0, code]);
    for (what, extensions, expected) in [
        ("el grupo que ya se ha mandado", group(29), Alert::ILLEGAL_PARAMETER),
        ("un grupo que no se ofrece", group(24), Alert::ILLEGAL_PARAMETER),
        ("no cambia nada", vec![], Alert::ILLEGAL_PARAMETER),
        ("una extensión rara", extension(16, &[]), Alert::UNSUPPORTED_EXTENSION),
    ] {
        assert_eq!(alert(retry(&mut server(), &extensions)), expected, "{what}");
    }
    let mut twice = server();
    retry(&mut twice, &group(23)).unwrap();
    twice.read_hello();
    assert_eq!(alert(retry(&mut twice, &group(29))), Alert::UNEXPECTED_MESSAGE);
    // Después de pedir P-256, contesta con X25519.
    let mut other = server();
    retry(&mut other, &group(23)).unwrap();
    other.read_hello();
    assert_eq!(alert(other.say(&other.server_hello(0x1303, &other.extensions13()))), Alert::ILLEGAL_PARAMETER);
    // O con otro cifrado.
    let mut other = server();
    retry(&mut other, &group(23)).unwrap();
    other.read_hello();
    assert_eq!(alert(other.say(&other.server_hello(0x1301, &other.extensions13()))), Alert::ILLEGAL_PARAMETER);
}

#[test]
fn mensajes_partidos_juntos_y_con_relleno() {
    let mut server = server();
    server.start13(None, &[]).unwrap();
    // Todo el resto del saludo en un solo bloque, repartido en registros de 3 bytes y con relleno.
    let mut flight = Vec::new();
    for build in [
        |_: &Server| message(8, &[0, 0]),
        |s: &Server| s.certificate13(),
        |s: &Server| s.certificate_verify(),
        |s: &Server| s.finished13(),
    ] {
        let next = build(&server);
        server.transcript.extend_from_slice(&next);
        flight.extend_from_slice(&next);
    }
    for (i, piece) in flight.chunks(3).enumerate() {
        let wire = server.write.as_mut().unwrap().seal(22, piece, i % 40);
        server.raw(&wire).unwrap();
    }
    server.switch13();
    let wire = server.write.as_mut().unwrap().seal(23, b"hola", 10_000);
    server.raw(&wire).unwrap();
    assert_eq!(comun::drain(&mut server.client), b"hola");
}

#[test]
fn registros_que_no_tocan_durante_el_saludo() {
    // Otra cosa en mitad de un mensaje partido.
    let mut s = server();
    s.start13(None, &[]).unwrap();
    s.send(22, &[8, 0, 0]).unwrap();
    assert_eq!(alert(s.send(21, &[1, 90])), Alert::UNEXPECTED_MESSAGE);
    // Un registro del saludo vacío.
    let mut s = server();
    s.start13(None, &[]).unwrap();
    assert_eq!(alert(s.send(22, &[])), Alert::UNEXPECTED_MESSAGE);
    // Un mensaje en claro cuando ya hay claves.
    let mut s = server();
    s.start13(None, &[]).unwrap();
    assert_eq!(alert(s.raw(&record(22, &message(8, &[0, 0])))), Alert::UNEXPECTED_MESSAGE);
    // Algo pegado al ServerHello, que quedaría sin cifrar.
    let mut s = server();
    let hello = s.server_hello(0x1303, &s.extensions13());
    assert_eq!(alert(s.send(22, &[hello, message(8, &[0, 0])].concat())), Alert::UNEXPECTED_MESSAGE);
    // Un mensaje enorme.
    let mut s = server();
    assert_eq!(alert(s.send(22, &[2, 0xff, 0xff, 0xff])), Alert::ILLEGAL_PARAMETER);
}

#[test]
fn el_aviso_de_compatibilidad() {
    let mut s = server();
    s.start13(None, &[]).unwrap();
    s.raw(&record(20, &[1])).unwrap();
    assert_eq!(alert(s.raw(&record(20, &[2]))), Alert::UNEXPECTED_MESSAGE);
    let mut s = server();
    assert_eq!(alert(s.raw(&record(20, &[1]))), Alert::UNEXPECTED_MESSAGE, "antes de que conteste el servidor");
    let mut s = server();
    s.handshake13();
    assert_eq!(alert(s.raw(&record(20, &[1]))), Alert::UNEXPECTED_MESSAGE, "con la conexión abierta");
    // Sin tope, tendrían ocupado al navegador.
    let mut s = server();
    s.start13(None, &[]).unwrap();
    assert_eq!(alert(s.raw(&record(20, &[1]).repeat(50))), Alert::UNEXPECTED_MESSAGE);
}

#[test]
fn cambios_de_clave() {
    let mut server = server();
    server.handshake13();
    for requested in [0, 1, 1] {
        server.send(22, &message(24, &[requested])).unwrap();
        server.server_secret = expand(&server.server_secret, "traffic upd", b"", 32);
        server.write = Some(Keys::tls13(&server.server_secret));
        server.send(23, b"con la nueva").unwrap();
        assert_eq!(comun::drain(&mut server.client), b"con la nueva");
        let output = server.client.take_output();
        if requested == 1 {
            assert_eq!(server.read.as_mut().unwrap().open(&output), (22, message(24, &[0])));
            server.client_secret = expand(&server.client_secret, "traffic upd", b"", 32);
            server.read = Some(Keys::tls13(&server.client_secret));
        } else {
            assert!(output.is_empty());
        }
        server.client.send(b"tambien").unwrap();
        let output = server.client.take_output();
        assert_eq!(server.read.as_mut().unwrap().open(&output), (23, b"tambien".to_vec()));
    }
}

#[test]
fn abusos_con_la_conexion_abierta() {
    let open = || {
        let mut server = server();
        server.handshake13();
        server
    };
    assert_eq!(alert(open().send(22, &message(24, &[2]))), Alert::ILLEGAL_PARAMETER);
    // Algo detrás del cambio de clave, todavía con la anterior.
    let glued = [message(24, &[0]), message(4, &[0; 16])].concat();
    assert_eq!(alert(open().send(22, &glued)), Alert::UNEXPECTED_MESSAGE);
    for kind in [0, 1, 2, 13, 20] {
        assert_eq!(alert(open().send(22, &message(kind, &[]))), Alert::UNEXPECTED_MESSAGE, "mensaje {kind}");
    }
    let mut server = open();
    let flood = (0..100).try_for_each(|_| server.send(23, &[]));
    assert_eq!(alert(flood), Alert::UNEXPECTED_MESSAGE, "registros vacíos");
    let mut server = open();
    let flood = (0..100).try_for_each(|_| {
        server.send(22, &message(24, &[0]))?;
        server.server_secret = expand(&server.server_secret, "traffic upd", b"", 32);
        server.write = Some(Keys::tls13(&server.server_secret));
        Ok(())
    });
    assert_eq!(alert(flood), Alert::UNEXPECTED_MESSAGE, "cambios de clave sin parar");
    let mut server = open();
    let too_big = server.write.as_mut().unwrap().seal(23, &vec![0; 16385], 0);
    assert_eq!(alert(server.raw(&too_big)), Alert::RECORD_OVERFLOW);
}

/// Un pase con vida `lifetime`. El `nonce` es siempre el mismo.
fn ticket(lifetime: u32) -> Vec<u8> {
    let fields = [&lifetime.to_be_bytes()[..], &[9; 4], &vec8(&[7]), &vec16(b"pase"), &[0, 0]];
    message(4, &fields.concat())
}

/// Dos conexiones: la primera recibe un pase y la segunda lo ofrece. Devuelve la segunda y la clave que tendría que usar.
fn with_ticket() -> (Server, Vec<u8>) {
    let config = Arc::new(config());
    let mut first = Server::new(&config, 1);
    first.handshake13();
    first.send(22, &ticket(3600)).unwrap();
    let resumption = expand(&first.secret, "res master", &first.digest(), 32);
    (Server::new(&config, 2), expand(&resumption, "resumption", &[7], 32))
}

#[test]
fn reanudar() {
    let (mut server, psk) = with_ticket();
    let offered = &server.hello.extensions[&41];
    assert_eq!(offered[..2 + 2 + 4 + 4], [&vec16(&[vec16(b"pase"), vec![9; 4]].concat())[..]].concat());
    // El cliente demuestra que conoce la clave.
    let early = Hmac::mac(HASH, &[0; 32], &[&psk]);
    let binder_key = expand(&early, "res binder", &HASH.digest(b""), 32);
    let covered = &server.transcript[..server.transcript.len() - 35];
    let expected = Hmac::mac(HASH, &expand(&binder_key, "finished", b"", 32), &[&HASH.digest(covered)]);
    assert_eq!(offered[offered.len() - 32..], expected[..]);

    server.start13(Some(&psk), &extension(41, &[0, 0])).unwrap();
    server.say(&message(8, &[0, 0])).unwrap();
    server.say(&server.finished13()).unwrap();
    server.switch13();
    let info = server.client.info().unwrap();
    assert!(info.resumed);
    assert_eq!(info.certificates.len(), 3, "la cadena de la primera vez");
}

#[test]
fn el_servidor_puede_no_querer_reanudar() {
    let (mut server, _) = with_ticket();
    server.handshake13();
    assert!(!server.client.info().unwrap().resumed);
}

#[test]
fn reanudaciones_falsas() {
    let (mut server, psk) = with_ticket();
    assert_eq!(alert(server.start13(Some(&psk), &extension(41, &[0, 1]))), Alert::ILLEGAL_PARAMETER);
    // Quien no conoce la clave no puede hacerse pasar por el servidor.
    let (mut server, _) = with_ticket();
    server.start13(Some(&[1; 32]), &extension(41, &[0, 0])).unwrap();
    assert_eq!(alert(server.say(&message(8, &[0, 0]))), Alert::BAD_RECORD_MAC);
    assert_dead(&mut server);
    // Al reanudar no se presenta certificado.
    let (mut server, psk) = with_ticket();
    server.start13(Some(&psk), &extension(41, &[0, 0])).unwrap();
    server.say(&message(8, &[0, 0])).unwrap();
    assert_eq!(alert(server.say(&server.certificate13())), Alert::UNEXPECTED_MESSAGE);
}

#[test]
fn pases_que_no_se_guardan() {
    let offers = |message: Vec<u8>, change: fn(&mut Config)| {
        let mut config = config();
        change(&mut config);
        let config = Arc::new(config);
        let mut first = Server::new(&config, 1);
        first.handshake13();
        first.send(22, &message).unwrap();
        Server::new(&config, 2).hello.extensions.contains_key(&41)
    };
    assert!(offers(ticket(3600), |_| {}));
    assert!(!offers(ticket(0), |_| {}));
    assert!(!offers(ticket(3600), |c| c.sessions = None));
    let empty = message(4, &[&[0; 8][..], &vec8(&[7]), &[0, 0, 0, 0]].concat());
    let mut server = server();
    server.handshake13();
    assert_eq!(alert(server.send(22, &empty)), Alert::DECODE_ERROR);
}

/// Al reanudar no se vuelve a ver el certificado, así que un pase no puede durar más que él aunque el servidor lo diga.
#[test]
fn un_pase_no_dura_mas_que_el_certificado() {
    let config = Arc::new(config());
    let end = Certificate::from_der(&pem("sitio.pem")).unwrap().not_after();
    let at = |seconds: i64| UnixTime(end.0 + seconds);
    for (when, offered) in [(at(-5), true), (at(5), false)] {
        let mut first = Server::at(&config, 1, at(-10));
        first.handshake13();
        first.send(22, &ticket(3600)).unwrap();
        assert_eq!(Server::at(&config, 2, when).hello.extensions.contains_key(&41), offered, "{when}");
    }
}

#[test]
fn avisos_y_despedidas() {
    let mut s = server();
    let refused = s.send(21, &[2, 40]);
    assert_eq!(refused, Err(Error::AlertReceived(Alert::HANDSHAKE_FAILURE)));
    assert_eq!(
        refused.unwrap_err().to_string(),
        "el servidor ha cortado la conexión segura: no hay ningún cifrado que admitan las dos partes"
    );
    assert!(s.client.take_output().is_empty(), "a un aviso no se le contesta con otro");

    let mut s = server();
    assert_eq!(s.send(21, &[1, 0]), Err(Error::AlertReceived(Alert::CLOSE_NOTIFY)), "despedirse sin haber empezado");
    assert_eq!(alert(server().send(21, &[1])), Alert::DECODE_ERROR);
    assert_eq!(alert(server().send(21, &[1, 0, 0])), Alert::DECODE_ERROR);

    let mut s = server();
    s.handshake13();
    s.send(23, b"ultimo").unwrap();
    let farewell = s.write.as_mut().unwrap().seal(21, &[1, 0], 0);
    s.raw(&[&farewell[..], b"lo que venga detras no cuenta"].concat()).unwrap();
    assert!(s.client.is_peer_closed());
    s.raw(b"y esto tampoco").unwrap();
    s.client.receive_eof().unwrap();
    assert_eq!(comun::drain(&mut s.client), b"ultimo");
    // Todavía se puede enviar, hasta despedirse.
    s.client.send(b"yo sigo").unwrap();
    s.client.close();
    s.client.close();
    assert_eq!(s.client.send(b"ya no"), Err(Error::NotConnected));
    let output = s.client.take_output();
    let records = split_records(&output);
    let read = s.read.as_mut().unwrap();
    assert_eq!(records.iter().map(|r| read.open(r)).collect::<Vec<_>>(), [(23, b"yo sigo".to_vec()), (21, vec![1, 0])]);

    // Un error con la conexión abierta: lo ya comprobado se puede leer, y nada más.
    let mut s = server();
    s.handshake13();
    s.send(23, b"bueno").unwrap();
    assert_eq!(s.send(21, &[2, 80]), Err(Error::AlertReceived(Alert::INTERNAL_ERROR)));
    assert_eq!(comun::drain(&mut s.client), b"bueno");
    assert!(s.client.receive_eof().is_err());
}

#[test]
fn cortar_sin_despedirse() {
    let mut s = server();
    s.handshake13();
    assert_eq!(s.client.receive_eof(), Err(Error::Truncated));
    let mut s = server();
    assert_eq!(s.client.receive_eof(), Err(Error::Truncated));
}

#[test]
fn enviar_antes_de_tiempo() {
    let mut s = server();
    assert_eq!(s.client.send(b"clave secreta"), Err(Error::NotConnected));
    assert!(!s.client.has_output());
    s.start13(None, &[]).unwrap();
    assert_eq!(s.client.send(b"clave secreta"), Err(Error::NotConnected));
}

// ---------------------------------------------------------------- TLS 1.2

#[test]
fn el_saludo_bueno_de_1_2() {
    let mut server = server();
    server.handshake12();
    server.send(23, b"hola").unwrap();
    assert_eq!(comun::drain(&mut server.client), b"hola");
    server.client.send(b"adios").unwrap();
    let output = server.client.take_output();
    assert_eq!(server.read.as_mut().unwrap().open(&output), (23, b"adios".to_vec()));
}

/// Sin secreto maestro extendido, como los servidores antiguos.
#[test]
fn el_secreto_maestro_de_siempre() {
    let mut server = server();
    server.start12(&extension(0xff01, &[0])).unwrap();
    server.switch12(false);
    server.raw(&record(20, &[1])).unwrap();
    server.say(&message(20, &server.verify_data12(b"server finished"))).unwrap();
    assert!(server.client.is_connected());
}

#[test]
fn mensajes_fuera_de_orden_en_1_2() {
    type Step = fn(&mut Server) -> Result<(), Error>;
    let certificate: Step = |s| s.say(&s.certificate12());
    let exchange: Step = |s| s.say(&s.key_exchange12(&s.parameters12()));
    let done: Step = |s| s.say(&message(14, &[]));
    let change: Step = |s| s.raw(&record(20, &[1]));
    let finished: Step = |s| s.say(&message(20, &[0; 12]));
    let ticket: Step = |s| s.say(&message(4, &[0; 6]));
    let data: Step = |s| s.send(23, b"hola");
    for (what, steps) in [
        ("sin certificado", vec![exchange]),
        ("sin intercambio de claves", vec![certificate, done]),
        ("cifrar demasiado pronto", vec![change]),
        ("cifrar antes de tener claves", vec![certificate, exchange, change]),
        ("acabar sin cifrar", vec![certificate, exchange, done, finished]),
        ("un pase que no se ha pedido", vec![certificate, exchange, done, ticket]),
        ("datos sin cifrar", vec![certificate, exchange, done, data]),
        ("dos avisos", vec![certificate, exchange, done, change, change]),
    ] {
        let mut server = server();
        server.say(&server.server_hello(0xcca9, &[])).unwrap();
        let (last, before) = steps.split_last().unwrap();
        before.iter().for_each(|step| step(&mut server).unwrap());
        let refused = alert(last(&mut server));
        // El segundo aviso llega sin cifrar cuando ya se esperan datos cifrados.
        let expected = if what == "dos avisos" { Alert::BAD_RECORD_MAC } else { Alert::UNEXPECTED_MESSAGE };
        assert_eq!(refused, expected, "{what}");
        assert_dead(&mut server);
    }
}

#[test]
fn intercambios_de_claves_falsos() {
    let with = |build: &dyn Fn(&Server) -> Vec<u8>| {
        let mut server = server();
        server.say(&server.server_hello(0xcca9, &[])).unwrap();
        server.say(&server.certificate12()).unwrap();
        let result = server.say(&build(&server));
        assert_dead(&mut server);
        alert(result)
    };
    // Firmado para otra conexión.
    assert_eq!(
        with(&|s| {
            let parameters = s.parameters12();
            let signed = [&[0; 32][..], &s.server_random, &parameters].concat();
            message(12, &[&parameters[..], &[4, 3], &vec16(&ecdsa(&signed))].concat())
        }),
        Alert::DECRYPT_ERROR
    );
    // Una curva que no se ofrece, una descrita a mano y el híbrido, que en 1.2 no existe.
    for start in [[3, 0, 24], [1, 0, 29], [3, 0x11, 0xec]] {
        let build = |s: &Server| s.key_exchange12(&[&start[..], &s.parameters12()[3..]].concat());
        assert_eq!(with(&build), Alert::ILLEGAL_PARAMETER, "{start:?}");
    }
    // SHA-1.
    assert_eq!(
        with(&|s| message(12, &[&s.parameters12()[..], &[2, 3], &vec16(&[0x30, 0])].concat())),
        Alert::ILLEGAL_PARAMETER
    );
    // Un punto que haría que el secreto fuera cero: se descubre al calcularlo.
    let mut server = server();
    server.say(&server.server_hello(0xcca9, &[])).unwrap();
    server.say(&server.certificate12()).unwrap();
    let zero = [&[3, 0, 29][..], &vec8(&[0; 32])].concat();
    server.say(&server.key_exchange12(&zero)).unwrap();
    assert_eq!(alert(server.say(&message(14, &[]))), Alert::ILLEGAL_PARAMETER);
}

#[test]
fn server_hello_malo_en_1_2() {
    for (what, extensions, expected) in [
        ("renegociación empalmada", extension(0xff01, &[1, 7]), Alert::HANDSHAKE_FAILURE),
        ("un pase que no se ha pedido", extension(35, &[]), Alert::UNSUPPORTED_EXTENSION),
        ("ALPN que no se ha pedido", extension(16, &vec16(&vec8(b"h2"))), Alert::UNSUPPORTED_EXTENSION),
        ("una clave de 1.3", extension(51, &[]), Alert::UNSUPPORTED_EXTENSION),
    ] {
        let mut server = server();
        assert_eq!(alert(server.say(&server.server_hello(0xcca9, &extensions))), expected, "{what}");
    }
    // Un cifrado para RSA con un certificado de curva elíptica.
    let mut server = server();
    server.say(&server.server_hello(0xcca8, &[])).unwrap();
    assert_eq!(alert(server.say(&server.certificate12())), Alert::ILLEGAL_PARAMETER);
}

#[test]
fn un_finished_falso_en_1_2() {
    for len in [0, 11, 12, 32] {
        let mut server = server();
        server.start12(&extension(23, &[])).unwrap();
        server.switch12(true);
        server.raw(&record(20, &[1])).unwrap();
        assert_eq!(alert(server.say(&message(20, &vec![0; len]))), Alert::DECRYPT_ERROR);
        assert_dead(&mut server);
    }
}

#[test]
fn no_se_renegocia() {
    let mut server = server();
    server.handshake12();
    server.send(22, &message(0, &[])).unwrap();
    let output = server.client.take_output();
    assert_eq!(server.read.as_mut().unwrap().open(&output), (21, vec![1, 100]));
    // La conexión sigue.
    server.send(23, b"vale").unwrap();
    assert_eq!(comun::drain(&mut server.client), b"vale");
    assert_eq!(alert(server.send(22, &message(2, &[]))), Alert::UNEXPECTED_MESSAGE);
}

#[test]
fn los_avisos_leves_de_1_2_se_ignoran() {
    let mut server = server();
    // «No conozco ese nombre», pero sigue: lo hacen algunos servidores.
    server.send(21, &[1, 112]).unwrap();
    server.handshake12();
    server.send(21, &[1, 100]).unwrap();
    let flood = (0..100).try_for_each(|_| server.send(21, &[1, 100]));
    assert_eq!(alert(flood), Alert::UNEXPECTED_MESSAGE);
}
