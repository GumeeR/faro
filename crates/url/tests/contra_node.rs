//! El analizador y los *setters* contra los de Node, caso a caso (`herramientas/url-casos.mjs` genera los datos).

use faro_base::Json;
use faro_url::Url;

/// Diferencias conocidas, con su motivo. Se comparan por la dirección de entrada.
const KNOWN: &[(&str, &str)] = &[];

fn parts(url: &Url) -> Vec<String> {
    let port = url.port().map(|p| p.to_string()).unwrap_or_default();
    let prefixed = |prefix: &str, part: Option<&str>| match part {
        Some(text) if !text.is_empty() => format!("{prefix}{text}"),
        _ => String::new(),
    };
    vec![
        url.href(),
        url.origin().to_string(),
        url.username().into(),
        url.password().into(),
        url.host_str(),
        port,
        url.path(),
        prefixed("?", url.query()),
        prefixed("#", url.fragment()),
    ]
}

fn expected(json: &Json) -> Option<Vec<String>> {
    json.as_array().map(|parts| parts.iter().map(|p| p.as_str().unwrap().to_owned()).collect())
}

fn check(kind: &str, results: Vec<(String, Option<Vec<String>>, Option<Vec<String>>)>) {
    let total = results.len();
    let wrong: Vec<_> = results
        .into_iter()
        .filter(|(input, got, want)| got != want && !KNOWN.iter().any(|k| input.contains(k.0)))
        .collect();
    for (input, got, want) in wrong.iter().take(25) {
        eprintln!("{input}\n  esperado {want:?}\n  obtenido {got:?}");
    }
    assert!(wrong.is_empty(), "{kind}: {} de {total} casos no coinciden con Node", wrong.len());
}

#[test]
fn analizar() {
    let cases = Json::parse(include_str!("datos/analizar.json")).unwrap();
    let results = cases.as_array().unwrap().iter().map(|case| {
        let case = case.as_array().unwrap();
        let (input, base) = (case[0].as_str().unwrap(), case[1].as_str());
        let url = match base {
            Some(base) => Url::parse(base).unwrap().join(input),
            None => Url::parse(input),
        };
        (format!("{input:?} sobre {base:?}"), url.ok().as_ref().map(parts), expected(&case[2]))
    });
    check("analizar", results.collect());
}

#[test]
fn cambiar_una_parte() {
    let cases = Json::parse(include_str!("datos/cambiar.json")).unwrap();
    let results = cases.as_array().unwrap().iter().map(|case| {
        let case = case.as_array().unwrap();
        let [start, part, value] = [0, 1, 2].map(|i| case[i].as_str().unwrap());
        let mut url = Url::parse(start).unwrap();
        match part {
            "protocol" => url.set_protocol(value),
            "username" => url.set_username(value),
            "password" => url.set_password(value),
            "host" => url.set_host(value),
            "hostname" => url.set_hostname(value),
            "port" => url.set_port(value),
            "pathname" => url.set_pathname(value),
            "search" => url.set_search(value),
            "hash" => url.set_hash(value),
            _ => unreachable!(),
        }
        (format!("{start:?}.{part} = {value:?}"), Some(parts(&url)), expected(&case[3]))
    });
    check("cambiar", results.collect());
}

#[test]
fn volver_a_analizar_no_cambia_nada() {
    let cases = Json::parse(include_str!("datos/analizar.json")).unwrap();
    for case in cases.as_array().unwrap() {
        if let Some(href) = case.as_array().unwrap()[2].as_array().map(|parts| parts[0].as_str().unwrap()) {
            assert_eq!(Url::parse(href).unwrap().href(), href);
        }
    }
}

#[test]
fn ni_panicos_ni_cuelgues_con_basura() {
    faro_base::rng::check("url", 20_000, |rng| {
        let pool: Vec<char> = "http:/file@#?[]%2e.\\ \t|C:ñ\u{0}😀0x".chars().collect();
        let text: String = (0..rng.below(24)).map(|_| *rng.pick(&pool)).collect();
        let base = Url::parse(rng.pick(&["http://a/b/c?d#e", "file:///C:/x", "data:,x", "web+a:/.//p"])).unwrap();
        if let Ok(url) = base.join(&text) {
            assert_eq!(Url::parse(&url.href()).map(|u| u.href()), Ok(url.href()), "{text:?}");
        }
    });
}

#[test]
fn archivos() {
    let url = Url::from_file_path("/Volumes/Mi disco/a%b#c?.html").unwrap();
    assert_eq!(url.href(), "file:///Volumes/Mi%20disco/a%25b%23c%3F.html");
    assert_eq!(url.to_file_path().as_deref(), Some("/Volumes/Mi disco/a%b#c?.html"));
    assert_eq!(Url::parse("file://servidor/a").unwrap().to_file_path(), None);
    assert_eq!(Url::parse("file:///a%00b").unwrap().to_file_path(), None);
}
