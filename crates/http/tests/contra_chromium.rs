//! Repite con Faro lo que hizo Chromium: las mismas peticiones contra servidores que contestan lo mismo. Tiene que coincidir lo que llega a los
//! servidores (método, dirección, cabeceras y cuerpo) y lo que ve el guion. Los casos son de `herramientas/http_chromium.mjs`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use faro_base::Json;
use faro_http::{
    CacheMode, Client, Credentials, Headers, Initiator, Mode, RedirectMode, Referrer, ReferrerPolicy, Request, Served,
    Sighting, Visibility,
};
use faro_url::Url;

const NOW: i64 = 1_800_000_000;

fn text<'a>(json: &'a Json, key: &str) -> Option<&'a str> {
    json.get(key).and_then(Json::as_str)
}

fn origin(label: &str) -> &'static str {
    match label {
        "A" => "http://127.0.0.1:1001",
        "A2" => "http://127.0.0.1:1002",
        _ => "http://localhost:1001",
    }
}

/// `A/x` → la dirección de `x` en la carpeta del caso.
fn address(short: &str, number: usize) -> Url {
    let (label, path) = short.split_once('/').unwrap();
    Url::parse(&format!("{}/c{number}/{path}", origin(label))).unwrap()
}

fn latin1(text: &str) -> String {
    text.bytes().map(char::from).collect()
}

/// Los servidores del caso: contestan según la ruta y, si hay varias respuestas, una detrás de otra.
fn serve(case: &Json, seen: &mut BTreeMap<String, usize>, request: &Sighting) -> Served {
    let host = format!("{}://{}:{}", request.url.scheme(), request.url.host_str(), request.url.port().unwrap());
    let label = ["A", "A2", "B"].into_iter().find(|label| origin(label) == host).unwrap();
    let path = request.url.path();
    let key = format!("{label}/{}", path.split_once('/').and_then(|(_, rest)| rest.split_once('/')).unwrap().1);
    let mut answer = case.get("rutas").unwrap().get(&key).unwrap_or_else(|| panic!("nadie esperaba {key}"));
    if let Some(any) = answer.get("*") {
        answer = answer.get(&request.method).unwrap_or(any);
    }
    if let Some(list) = answer.as_array() {
        let turn = seen.entry(key).or_insert(0);
        answer = &list[(*turn).min(list.len() - 1)];
        *turn += 1;
    }
    let mut served = Served::status(answer.get("status").unwrap().as_f64().unwrap() as u16);
    for (name, value) in answer.get("headers").unwrap().as_object().unwrap() {
        let values = value.as_array().map_or(vec![value], |list| list.iter().collect());
        values.iter().for_each(|value| served.headers.append(name, &latin1(value.as_str().unwrap())));
    }
    served.body = text(answer, "body").unwrap_or_default().into();
    served
}

fn request(address_text: &str, options: Option<&Json>, number: usize, page: &Url) -> Request {
    let mut request = Request::fetch(address(address_text, number), &Initiator::page(page));
    let Some(options) = options else { return request };
    for (name, value) in options.as_object().unwrap() {
        let value_text = value.as_str().unwrap_or_default();
        match name.as_str() {
            "method" => request.method = value_text.into(),
            "body" => request.body = Some(value_text.as_bytes().into()),
            "headers" => {
                value.as_object().unwrap().iter().for_each(|(n, v)| request.headers.append(n, v.as_str().unwrap()))
            }
            "mode" => {
                request.mode = match value_text {
                    "no-cors" => Mode::NoCors,
                    "same-origin" => Mode::SameOrigin,
                    _ => Mode::Cors,
                }
            }
            "credentials" => {
                request.credentials = if value_text == "omit" { Credentials::Omit } else { Credentials::Include };
            }
            "redirect" => {
                request.redirect = if value_text == "manual" { RedirectMode::Manual } else { RedirectMode::Error }
            }
            "cache" => {
                request.cache = match value_text {
                    "no-store" => CacheMode::NoStore,
                    "reload" => CacheMode::Reload,
                    "no-cache" => CacheMode::NoCache,
                    "force-cache" => CacheMode::ForceCache,
                    "only-if-cached" => CacheMode::OnlyIfCached,
                    _ => CacheMode::Default,
                }
            }
            "referrer" => {
                request.referrer =
                    if value_text.is_empty() { Referrer::None } else { Referrer::Url(address(value_text, number)) };
            }
            "referrerPolicy" => request.referrer_policy = ReferrerPolicy::from_name(value_text).unwrap(),
            other => panic!("opción desconocida: {other}"),
        }
    }
    // Esto lo hace el constructor de `Request` en JavaScript, no la red.
    if request.body.is_some() && !request.headers.contains("content-type") {
        request.headers.append("Content-Type", "text/plain;charset=UTF-8");
    }
    request
}

fn is_compared(name: &str) -> bool {
    let exact = [
        "accept",
        "authorization",
        "cookie",
        "content-type",
        "origin",
        "referer",
        "cache-control",
        "pragma",
        "range",
        "sec-fetch-site",
        "sec-fetch-mode",
        "sec-fetch-dest",
    ];
    exact.contains(&name) || ["if-", "access-control-", "x-"].iter().any(|prefix| name.starts_with(prefix))
}

fn describe(headers: &Headers) -> BTreeMap<String, String> {
    headers.iter().map(|(name, _)| (name.to_ascii_lowercase(), headers.get_joined(name).unwrap())).collect()
}

/// Lo que vería el guion, con la misma forma que lo apuntado de Chromium.
fn observe(client: &Client, request: Request) -> String {
    let address = request.url.without_fragment().href();
    let Ok(response) = client.load(request) else { return "error".into() };
    let head = response.head.visible_to_script();
    let kind = match head.visibility {
        Visibility::Basic => "basic",
        Visibility::Cors => "cors",
        Visibility::Opaque => "opaque",
        Visibility::OpaqueRedirect => "opaqueredirect",
    };
    let is_readable = matches!(head.visibility, Visibility::Basic | Visibility::Cors);
    let url = match head.visibility {
        Visibility::Opaque => String::new(),
        Visibility::OpaqueRedirect => address,
        _ => head.url.without_fragment().href(),
    };
    let was_redirected = is_readable && !head.redirects.is_empty();
    let body = if is_readable { response.text() } else { String::new() };
    format!("{kind} {} {url} {was_redirected} {:?} {body}", head.status, describe(&head.headers))
}

fn expected_observation(json: &Json) -> String {
    if let Some(text) = json.as_str() {
        return text.to_owned();
    }
    let headers: BTreeMap<_, _> = json
        .get("cabeceras")
        .unwrap()
        .as_object()
        .unwrap()
        .iter()
        .map(|(n, v)| (n.clone(), v.as_str().unwrap().to_owned()))
        .collect();
    let status = json.get("estado").unwrap().as_f64().unwrap();
    let was_redirected = json.get("redirigida").unwrap().as_bool().unwrap();
    format!(
        "{} {status} {} {was_redirected} {headers:?} {}",
        text(json, "tipo").unwrap(),
        text(json, "url").unwrap(),
        text(json, "cuerpo").unwrap()
    )
}

/// Diferencias que se conocen y se aceptan, con su motivo.
const KNOWN: &[(&str, &str)] = &[
    (
        "referencia no-referrer-when-downgrade",
        "el Chromium de referencia es Brave, que a otros orígenes nunca les manda más que el origen",
    ),
    ("referencia unsafe-url", "lo mismo"),
    ("Range no usa la caché", "Chromium corta el trozo de la respuesta guardada; Faro se lo pide al servidor"),
];

fn run(number: usize, case: &Arc<Json>) -> (Vec<String>, Vec<String>) {
    let received = Arc::new(Mutex::new(Vec::new()));
    let (log, theirs, counts) = (received.clone(), case.clone(), Mutex::new(BTreeMap::new()));
    let client = Client::builder()
        .clock(|| NOW)
        .server(move |request| {
            let mut headers = describe(&request.headers);
            headers.retain(|name, _| is_compared(name));
            let body = String::from_utf8_lossy(&request.body);
            log.lock().unwrap().push(format!("{} {} {headers:?} {body}", request.method, request.url.href()));
            serve(&theirs, &mut counts.lock().unwrap(), request)
        })
        .build();
    let page = Url::parse(&format!("http://127.0.0.1:1001/c{number}/pagina?q#f")).unwrap();
    let mut seen = Vec::new();
    for step in case.get("pasos").unwrap().as_array().unwrap() {
        if let Some(cookie) = text(step, "cookie") {
            client.cookies().set_document_cookie(&page, &page, cookie, NOW);
        } else if step.get("leer").is_some() {
            seen.push(client.cookies().document_cookie(&page, &page, NOW));
        } else {
            let step = step.as_array().unwrap();
            seen.push(observe(&client, request(step[0].as_str().unwrap(), step.get(1), number, &page)));
        }
    }
    let received = received.lock().unwrap().clone();
    (seen, received)
}

#[test]
fn mismas_peticiones_y_mismas_respuestas() {
    let cases = Json::parse(include_str!("datos/chromium.json")).unwrap();
    let mut wrong = Vec::new();
    for (number, case) in cases.as_array().unwrap().iter().enumerate() {
        let name = text(case, "nombre").unwrap();
        let expected_seen: Vec<String> =
            case.get("visto").unwrap().as_array().unwrap().iter().map(expected_observation).collect();
        let expected_received: Vec<String> = case
            .get("recibido")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let headers: BTreeMap<_, _> = r
                    .get("cabeceras")
                    .unwrap()
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(n, _)| is_compared(n))
                    .map(|(n, v)| (n.clone(), v.as_str().unwrap().to_owned()))
                    .collect();
                format!(
                    "{} {} {headers:?} {}",
                    text(r, "metodo").unwrap(),
                    text(r, "url").unwrap(),
                    text(r, "cuerpo").unwrap()
                )
            })
            .collect();
        let (seen, received) = run(number, &Arc::new(case.clone()));
        let is_same = seen == expected_seen && received == expected_received;
        let is_known = KNOWN.iter().any(|(known, _)| *known == name);
        if is_known && is_same {
            wrong.push(format!("«{name}» ya coincide: quítalo de la lista"));
        } else if !is_known && !is_same {
            wrong.push(format!(
                "«{name}»\n  Chromium ve    {expected_seen:#?}\n  Faro ve        {seen:#?}\n  a Chromium le llega {expected_received:#?}\n  con Faro llega {received:#?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{} casos distintos:\n{}", wrong.len(), wrong.join("\n\n"));
}
