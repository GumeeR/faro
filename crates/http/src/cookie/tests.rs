use super::*;
use crate::Headers;

const NOW: i64 = 1_700_000_000;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

/// Lo que se manda a `to` después de que `from` ponga estas cookies.
fn sent(from: &str, set: &[&str], to: &str) -> String {
    let jar = CookieJar::new();
    set.iter().for_each(|text| jar.receive(text, &url(from), SiteContext::Strict, NOW));
    jar.for_request(&url(to), SiteContext::Strict, NOW)
}

#[test]
fn dominio_y_ruta() {
    for (from, set, to, expected) in [
        ("https://a.b.es/", "x=1", "https://a.b.es/", "x=1"),
        ("https://a.b.es/", "x=1", "https://c.a.b.es/", ""),
        ("https://a.b.es/", "x=1; domain=b.es", "https://c.b.es/", "x=1"),
        ("https://a.b.es/", "x=1; Domain=.B.es", "https://b.es:8443/", "x=1"),
        ("https://a.b.es/", "x=1; domain=b.es", "https://xb.es/", ""),
        ("https://a.b.es/", "x=1; domain=c.b.es", "https://a.b.es/", ""),
        ("https://b.es/", "x=1; domain=a.b.es", "https://a.b.es/", ""),
        ("https://a.b.es/", "x=1; domain=es", "https://a.b.es/", ""),
        // Con el punto final, un sufijo público sigue siéndolo: si no, cualquiera pondría cookies a todos los `.es.`.
        ("https://a.b.es./", "x=1; domain=es.", "https://c.d.es./", ""),
        ("https://a.b.es./", "x=1; domain=b.es.", "https://c.b.es./", "x=1"),
        ("https://ana.github.io/", "x=1; domain=github.io", "https://ana.github.io/", ""),
        ("https://github.io/", "x=1; domain=github.io", "https://ana.github.io/", ""),
        ("https://github.io/", "x=1; domain=github.io", "https://github.io/", "x=1"),
        ("https://a.b.es/", "x=1; domain=", "https://c.a.b.es/", ""),
        ("https://a.b.es/", "x=1; domain=c.es; domain=b.es", "https://b.es/", "x=1"),
        ("https://1.2.3.4/", "x=1; domain=1.2.3.4", "https://1.2.3.4/", "x=1"),
        ("https://1.2.3.4/", "x=1; domain=3.4", "https://1.2.3.4/", ""),
        ("https://b.es/a/b/c", "x=1", "https://b.es/a/b", "x=1"),
        ("https://b.es/a/b/c", "x=1", "https://b.es/a/", ""),
        ("https://b.es/a/b/c", "x=1; path=/a", "https://b.es/a/z", "x=1"),
        ("https://b.es/a/b/c", "x=1; path=/a", "https://b.es/ab", ""),
        ("https://b.es/a/b/c", "x=1; path=/a/", "https://b.es/a", ""),
        ("https://b.es/a/b/c", "x=1; path=raro", "https://b.es/a/b/", "x=1"),
        ("https://b.es/a", "x=1", "https://b.es/", "x=1"),
    ] {
        assert_eq!(sent(from, &[set], to), expected, "{from} pone {set:?} y se pide {to}");
    }
}

#[test]
fn seguridad() {
    assert_eq!(sent("https://b.es/", &["x=1; secure"], "http://b.es/"), "");
    assert_eq!(sent("http://b.es/", &["x=1; secure"], "https://b.es/"), "");
    assert_eq!(sent("http://localhost/", &["x=1; secure"], "http://localhost/"), "x=1");
    // Por HTTP no se puede pisar ni tapar lo que se puso por HTTPS.
    let jar = CookieJar::new();
    jar.receive("x=1; secure; path=/a", &url("https://b.es/"), SiteContext::Strict, NOW);
    jar.receive("x=2; path=/a/b; domain=b.es", &url("http://w.b.es/"), SiteContext::Strict, NOW);
    assert_eq!(jar.list(NOW).len(), 1);
    jar.receive("x=3; path=/", &url("http://b.es/"), SiteContext::Strict, NOW);
    assert_eq!(jar.list(NOW).len(), 2, "otra ruta que no cae dentro sí vale");
}

#[test]
fn prefijos() {
    let good = [
        "__Secure-a=1; secure",
        "__Host-a=1; secure; path=/",
        "__host-a=1; Secure; Path=/",
        "__Http-a=1; secure; httponly",
        "__Host-Http-a=1; secure; httponly; path=/",
    ];
    let bad = [
        "__Secure-a=1",
        "__Host-a=1; secure",
        "__Host-a=1; path=/",
        "__Host-a=1; secure; path=/; domain=b.es",
        "__HOST-a=1",
        "=__Host-a=1",
        "__Host-a",
        "__Http-a=1; secure",
        "__Host-Http-a=1; secure; httponly",
    ];
    for text in good {
        assert_ne!(sent("https://b.es/", &[text], "https://b.es/"), "", "{text}");
    }
    for text in bad {
        assert_eq!(sent("https://b.es/", &[text], "https://b.es/"), "", "{text}");
    }
}

#[test]
fn mismo_sitio() {
    let jar = CookieJar::new();
    for text in [
        "normal=1",
        "estricta=1; samesite=strict",
        "libre=1; samesite=none; secure",
        "mala=1; samesite=none",
        "rara=1; samesite=x",
    ] {
        jar.receive(text, &url("https://b.es/"), SiteContext::Strict, NOW);
    }
    let to = |context| jar.for_request(&url("https://b.es/"), context, NOW);
    assert_eq!(to(SiteContext::Strict), "normal=1; estricta=1; libre=1; rara=1");
    assert_eq!(to(SiteContext::Lax), "normal=1; libre=1; rara=1");
    assert_eq!(to(SiteContext::CrossSite), "libre=1");
    jar.receive("ajena=1", &url("https://b.es/"), SiteContext::CrossSite, NOW);
    assert!(!to(SiteContext::Strict).contains("ajena"));
    assert_eq!(jar.document_cookie(&url("https://b.es/"), &url("https://otro.es/"), NOW), "libre=1");
}

#[test]
fn caducidad_y_orden() {
    let jar = CookieJar::new();
    let page = url("https://b.es/a/b");
    let set = |text| jar.receive(text, &page, SiteContext::Strict, NOW);
    let get = |now| jar.for_request(&page, SiteContext::Strict, now);
    set("vieja=1; path=/");
    set("larga=1");
    set("breve=1; max-age=10; path=/; expires=Thu, 01 Jan 1970 00:00:00 GMT");
    set("nunca=1; max-age=0");
    set("vieja=2; path=/");
    assert_eq!(get(NOW), "larga=1; vieja=2; breve=1");
    assert_eq!(get(NOW + 10), "larga=1; vieja=2");
    set("vieja=; path=/; expires=Thu, 01 Jan 1970 00:00:00 GMT");
    assert_eq!(get(NOW), "larga=1");
    set("eterna=1; expires=Fri, 31 Dec 9999 23:59:59 GMT");
    assert_eq!(jar.list(NOW).last().unwrap().expires, Some(NOW + 400 * 86_400));
}

#[test]
fn guiones() {
    let jar = CookieJar::new();
    let page = url("https://b.es/");
    jar.receive("oculta=1; httponly", &page, SiteContext::Strict, NOW);
    jar.set_document_cookie(&page, &page, "oculta=2", NOW);
    jar.set_document_cookie(&page, &page, "otra=1; httponly", NOW);
    jar.set_document_cookie(&page, &page, "ñ=水", NOW);
    assert_eq!(jar.document_cookie(&page, &page, NOW), "ñ=水");
    assert_eq!(
        jar.for_request(&page, SiteContext::Strict, NOW),
        format!("oculta=1; {}", headers::from_bytes("ñ=水".as_bytes()))
    );
}

#[test]
fn limites() {
    let jar = CookieJar::new();
    let page = url("https://b.es/");
    for i in 0..200 {
        jar.receive(&format!("c{i}=1"), &page, SiteContext::Strict, NOW);
    }
    let names: Vec<String> = jar.list(NOW).into_iter().map(|c| c.name).collect();
    assert_eq!((names.len(), names[0].as_str()), (MAX_PER_SITE, "c20"), "se van las más antiguas");
    for i in 0..4000 {
        jar.receive("x=1", &url(&format!("https://s{i}.es/")), SiteContext::Strict, NOW);
    }
    assert_eq!(jar.list(NOW).len(), MAX_TOTAL);
    assert_eq!(sent("https://b.es/", &[&format!("a={}", "x".repeat(4095))], "https://b.es/").len(), 4097);
    assert_eq!(sent("https://b.es/", &[&format!("a={}", "x".repeat(4096))], "https://b.es/"), "");
}

#[test]
fn textos_al_azar() {
    let pieces = [
        "a",
        "=",
        ";",
        " ",
        "\t",
        "domain",
        "path",
        "=/",
        "secure",
        "expires",
        "max-age",
        "-",
        "9",
        "\u{0}",
        "\r",
        "b.es",
        ".",
        "\"",
        "ñ",
        "__Host-",
        "samesite",
        "none",
        ",",
        "Sun, 06 Nov 2094 08:49:37 GMT",
    ];
    faro_base::rng::check("cookies al azar", 20_000, |rng| {
        let text: String = (0..rng.below(14)).map(|_| *rng.pick(&pieces)).collect();
        let jar = CookieJar::new();
        jar.set_document_cookie(&url("https://a.b.es/x/"), &url("https://b.es/"), &text, NOW);
        let sent = jar.for_request(&url("https://a.b.es/x/"), SiteContext::Strict, NOW);
        assert!(Headers::is_valid_value(&sent), "{text:?} → {sent:?}");
    });
}

/// Lo que guardó Chromium con cada texto, puesto por un guion o por el servidor. Los casos son de `herramientas/http_cookies.mjs`.
#[test]
fn como_chromium() {
    let data = faro_base::Json::parse(include_str!("../../tests/datos/cookies.json")).unwrap();
    let now = data.get("ahora").unwrap().as_f64().unwrap() as i64;
    let page = url("http://127.0.0.1:1001/");
    let mut wrong = Vec::new();
    for case in data.get("casos").unwrap().as_array().unwrap() {
        let case = case.as_array().unwrap();
        let (text, by_http) = (case[0].as_str().unwrap(), case[1].as_bool().unwrap());
        let jar = CookieJar::new();
        if by_http {
            jar.receive(&headers::from_bytes(text.as_bytes()), &page, SiteContext::Strict, now);
        } else {
            jar.set_document_cookie(&page, &page, text, now);
        }
        let expected = (case[2].as_str().unwrap(), case[3].as_f64().map(|time| time as i64));
        let read = jar.document_cookie(&page, &page, now);
        let expires = jar.list(now).first().filter(|_| !read.is_empty()).and_then(|cookie| cookie.expires);
        // Lo más que dura una cookie en Brave, el Chromium de referencia. En los demás, y en Faro, son cuatrocientos días.
        let expires = expires.map(|time| time.min(now + 180 * 86_400));
        // Lo que se cuenta desde ahora depende de cuándo se preguntó.
        let is_close = |a: Option<i64>, b: Option<i64>| {
            a == b
                || a.zip(b)
                    .is_some_and(|(a, b)| (text.contains("max-age") || a == now + 180 * 86_400) && (a - b).abs() < 120)
        };
        if read != expected.0 || !is_close(expires, expected.1) {
            let short: String = text.chars().take(80).collect();
            wrong.push(format!(
                "{short:?} (HTTP: {by_http})\n   Chromium {expected:.60?}\n   Faro     {:.60?}",
                (read, expires)
            ));
        }
    }
    assert!(wrong.is_empty(), "{} distintos:\n{}", wrong.len(), wrong.join("\n"));
}
