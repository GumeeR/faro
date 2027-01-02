use super::*;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn ask(address: &str, destination: Destination, page: &str) -> Request {
    Request::subresource(url(address), destination, &Initiator::page(&url(page)))
}

const AD: &str = "https://cdn.taboola.com/a";
const PAGE: &str = "https://www.web.es/noticia";

#[test]
fn solo_lo_de_otros_y_solo_lo_que_esta_en_la_lista() {
    let blocker = Blocker::new();
    let judge = |address: &str, page: &str| blocker.judge(&ask(address, Destination::Image, page));
    for address in [
        AD,
        "wss://ib.adnxs.com/",
        "http://www.google.com.co/pagead/1p-user-list/",
        "https://SB.scorecardresearch.com/p?a",
    ] {
        assert_eq!(judge(address, PAGE), Verdict::Stop, "{address}");
    }
    for address in [
        "https://otra.es/a.png",
        "https://taboola.es/a",
        "https://www.google.com/recaptcha/api.js",
        "http://10.0.0.1/",
        "data:,a",
    ] {
        assert_eq!(judge(address, PAGE), Verdict::Pass, "{address}");
    }
    // Quien los vende también tiene su web.
    assert_eq!(judge(AD, "https://www.taboola.com/"), Verdict::Pass);
    assert_eq!(judge("https://www.youtube.com/pagead/x", "https://m.youtube.com/"), Verdict::Pass);
    assert_eq!(judge("https://www.youtube.com/pagead/x", PAGE), Verdict::Stop);
    assert_eq!(judge(AD, "file:///Users/ana/guardada.html"), Verdict::Stop);
}

#[test]
fn abrir_una_pagina_pasa_siempre_y_un_marco_no() {
    let blocker = Blocker::new();
    assert_eq!(blocker.judge(&Request::navigate(url(AD))), Verdict::Pass);
    for (destination, expected) in [(Destination::Document, Verdict::Pass), (Destination::Iframe, Verdict::Stop)] {
        assert_eq!(blocker.judge(&ask(AD, destination, PAGE)), expected, "{destination:?}");
    }
}

#[test]
fn manda_la_pagina_de_arriba() {
    let blocker = Blocker::new();
    let judge = |from: Initiator| blocker.judge(&Request::subresource(url(AD), Destination::Image, &from));
    let inside = |page: &str, top: &str| Initiator { top_level: Some(url(top)), ..Initiator::page(&url(page)) };
    // Un marco de anuncios no es su casa.
    assert_eq!(judge(inside("https://www.taboola.com/marco", PAGE)), Verdict::Stop);
    assert_eq!(judge(inside("https://otra.es/", "https://www.taboola.com/")), Verdict::Pass);
    // Una ventana en blanco es de quien la ha abierto.
    let blank = Initiator { origin: url("https://www.taboola.com/").origin(), ..Initiator::page(&url("about:blank")) };
    assert_eq!(judge(blank), Verdict::Pass);
}

#[test]
fn los_suplentes_son_para_los_guiones() {
    let blocker = Blocker::new();
    for address in [
        "https://securepubads.g.doubleclick.net/tag/js/gpt.js?network-code=1",
        "https://www.googletagservices.com/tag/js/gpt.js",
        "https://www.googletagmanager.com/gtm.js?id=GTM-1",
        "https://www.googletagmanager.com/gtag/js?id=G-1",
        "https://www.google-analytics.com/analytics.js",
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js?client=ca-pub-1",
        "https://c.amazon-adsystem.com/aax2/apstag.js",
    ] {
        assert!(matches!(blocker.judge(&ask(address, Destination::Script, PAGE)), Verdict::Answer(_)), "{address}");
        assert_eq!(blocker.judge(&ask(address, Destination::Empty, PAGE)), Verdict::Stop, "{address}");
    }
    let player = ask("https://imasdk.googleapis.com/js/sdkloader/ima3.js", Destination::Script, PAGE);
    assert_eq!(blocker.judge(&player), Verdict::Stop, "los reproductores saben seguir sin él");
}

#[test]
fn la_persona_manda() {
    let blocker = Blocker::new();
    let works = |page: &str| {
        let request = ask(AD, Destination::Image, page);
        let is_stopped = blocker.judge(&request) == Verdict::Stop;
        assert_eq!(blocker.wants_privacy(&request), is_stopped, "las dos cosas van juntas");
        is_stopped
    };
    let trust = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    blocker.choose(Choice { is_off: false, trusted: trust(&["web.es", "10.0.0.1"]) });
    let pages = [PAGE, "http://otro.web.es/", "http://10.0.0.1:8080/", "https://miweb.es/", "file:///a.html"];
    assert_eq!(pages.map(works), [false, false, false, true, true]);
    // Al ir a otra página cuenta a dónde se va.
    let to = |address: &str| blocker.wants_privacy(&ask(address, Destination::Document, PAGE));
    assert_eq!([to("https://otra.es/"), to("https://web.es/")], [true, false]);
    assert!(!blocker.wants_privacy(&Request::navigate(url(PAGE))));
    blocker.choose(Choice { is_off: true, trusted: HashSet::new() });
    assert_eq!(pages.map(works), [false; 5]);
    blocker.choose(Choice::default());
    assert_eq!(pages.map(works), [true; 5]);
}

#[test]
fn de_quien_es_una_direccion() {
    for (address, expected) in [
        (PAGE, Some("web.es")),
        ("https://a.b.co.uk/", Some("b.co.uk")),
        ("http://localhost:8000/", Some("localhost")),
        ("http://[::1]/", Some("[::1]")),
        ("file:///a", None),
        ("about:blank", None),
    ] {
        assert_eq!(site(&url(address)).as_deref(), expected, "{address}");
    }
}
