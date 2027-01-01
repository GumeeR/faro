//! Las páginas de Faro: la de inicio, el historial y las que explican por qué no se abre otra.

use std::fmt::Write as _;

use faro_url::Url;
use faro_web::Answer;

use crate::tab::Shared;
use crate::text::{escape, file_name};

const STYLE: &str = include_str!("pages.css");

fn internal_url(name: &str) -> Url {
    Url::parse(&format!("faro:{name}")).expect("es una dirección correcta")
}

/// Con la que empieza una pestaña.
pub(crate) fn home() -> Url {
    internal_url("inicio")
}

pub(crate) fn blank() -> Url {
    Url::parse("about:blank").expect("es una dirección correcta")
}

fn page(url: &Url, title: &str, body: &str) -> Answer {
    let html = format!(
        "<!DOCTYPE html><html lang=es><meta charset=utf-8><title>{title}</title><style>{STYLE}</style><body>{body}"
    );
    Answer::local(url.clone(), Some("text/html"), html.into_bytes())
}

/// Las que no vienen de la red.
pub(crate) fn internal(url: &Url, shared: &Shared) -> Option<Answer> {
    match (url.scheme(), url.path().as_str()) {
        ("about", _) => Some(Answer::local(url.clone(), Some("text/html"), Vec::new())),
        ("faro", "interfaz") => Some(crate::interface::page(url)),
        ("faro", "inicio") => Some(start(url, shared)),
        ("faro", "historial") => Some(history(url, shared)),
        ("faro", "acerca") => Some(about(url)),
        ("faro", "fallo") => Some(crashed(url)),
        ("faro", _) => Some(failure(url, "Faro no tiene ninguna página con ese nombre.")),
        _ => None,
    }
}

fn host(url: &str) -> String {
    let bare = url.split("://").last().unwrap_or(url);
    bare.split('/').next().unwrap_or(bare).trim_start_matches("www.").to_owned()
}

fn card(url: &str, title: &str) -> String {
    let host = host(url);
    let letter = host.chars().next().unwrap_or('·').to_uppercase().to_string();
    let hue = host.bytes().fold(7_u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))) % 360;
    let title = if title.is_empty() { &host } else { title };
    format!(
        "<a class=card href=\"{}\"><b style=\"--h:{hue}\">{}</b><span>{}</span></a>",
        escape(url),
        escape(&letter),
        escape(title)
    )
}

fn start(url: &Url, shared: &Shared) -> Answer {
    let profile = shared.profile();
    let mut body = String::from(
        "<main class=start><h1>Faro</h1><form action='https://html.duckduckgo.com/html/'><input name=q autofocus autocomplete=off placeholder='Busca en la web'></form>",
    );
    if !profile.interrupted.is_empty() {
        let cards: String = profile.interrupted.iter().map(|(url, title)| card(url, title)).collect();
        let _ = write!(body, "<h2>Estaban abiertas cuando Faro se cerró de golpe</h2><div class=cards>{cards}</div>");
    }
    if !profile.bookmarks.is_empty() {
        let cards: String = profile.bookmarks.iter().map(|(url, title)| card(url, title)).collect();
        let _ = write!(body, "<h2>Marcadores</h2><div class=cards>{cards}</div>");
    }
    let mut often: Vec<_> = profile.seen.iter().rev().take(500).filter(|s| s.url.starts_with("http")).collect();
    often.sort_by_key(|s| std::cmp::Reverse(s.times));
    let cards: String = often.iter().take(8).map(|s| card(&s.url, &s.title)).collect();
    if !cards.is_empty() {
        let _ = write!(body, "<h2>Lo que más visitas</h2><div class=cards>{cards}</div>");
    }
    page(url, "Pestaña nueva", &body)
}

/// Hace cuánto fue algo, con palabras.
fn ago(seconds: u64) -> String {
    let (n, unit) = match seconds {
        0..60 => return "ahora mismo".to_owned(),
        60..3600 => (seconds / 60, "min"),
        3600..86_400 => (seconds / 3600, "h"),
        _ => (seconds / 86_400, "d"),
    };
    format!("hace {n} {unit}")
}

fn history(url: &Url, shared: &Shared) -> Answer {
    let profile = shared.profile();
    let now = crate::profile::now();
    let mut body = String::from("<main><h1>Historial</h1>");
    if profile.seen.is_empty() {
        body += "<p class=empty>Todavía no has visitado ninguna página.</p>";
    }
    body += "<ul class=list>";
    for seen in profile.seen.iter().rev().take(1000) {
        let title = if seen.title.is_empty() { &seen.url } else { &seen.title };
        let (address, title, host) = (escape(&seen.url), escape(title), escape(&host(&seen.url)));
        let when = ago(now.saturating_sub(seen.when));
        let _ = write!(body, "<li><time>{when}</time><a href=\"{address}\">{title}</a><span>{host}</span></li>");
    }
    page(url, "Historial", &(body + "</ul></main>"))
}

fn about(url: &Url) -> Answer {
    let body = format!(
        "<main class=start><h1>Faro</h1><p>Versión {}</p><p>Un navegador web escrito desde cero en Rust, sin dependencias: su HTML, su CSS, su JavaScript, sus letras, sus imágenes, su HTTPS y esta ventana.</p></main>",
        env!("CARGO_PKG_VERSION")
    );
    page(url, "Acerca de Faro", &body)
}

/// La página que se ve cuando otra no se abre.
pub(crate) fn failure(url: &Url, error: &str) -> Answer {
    let body = format!(
        "<main class=error><h1>No se puede abrir esta página</h1><p>{}</p><p class=address>{}</p><button onclick='location.reload()'>Volver a intentarlo</button></main>",
        escape(error),
        escape(&url.href())
    );
    let mut answer = page(url, "No se puede abrir la página", &body);
    answer.status = 0;
    answer
}

/// La dirección que ocupa el sitio de una página que ha hecho fallar al motor.
pub(crate) fn crash(address: &str) -> Url {
    let mut url = internal_url("fallo");
    url.set_hash(address);
    url
}

/// Es la página que cuenta que otra ha fallado.
pub(crate) fn is_crash(url: &Url) -> bool {
    url.scheme() == "faro" && url.path() == "fallo"
}

/// La que ha fallado, si esta es la página que lo cuenta.
pub(crate) fn crashed_address(url: &Url) -> Option<Url> {
    // Escrita a mano puede traer cualquier cosa.
    let is_page = |url: &Url| matches!(url.scheme(), "http" | "https" | "file" | "data" | "about");
    url.fragment().filter(|_| is_crash(url)).and_then(|address| Url::parse(address).ok()).filter(is_page)
}

fn crashed(url: &Url) -> Answer {
    let address = crashed_address(url).map(|url| escape(&url.href())).unwrap_or_default();
    let again = if address.is_empty() {
        String::new()
    } else {
        format!("<p class=address>{address}</p><p><a class=again href=\"{address}\">Volver a intentarlo</a>")
    };
    let body = format!(
        "<main class=error><h1>Esta página ha hecho fallar a Faro</h1><p>Las demás pestañas siguen como estaban.</p>{again}</main>"
    );
    page(url, "La página ha fallado", &body)
}

/// Con qué nombre hay que guardar lo que ha llegado, si no es algo que se pueda enseñar.
pub(crate) fn download_name(answer: &Answer) -> Option<String> {
    let disposition = answer.headers.iter().find(|(name, _)| name == "content-disposition");
    let (is_attachment, named) = disposition.map(|(_, value)| read_disposition(value)).unwrap_or_default();
    let mime = answer.mime.as_deref().unwrap_or("text/html");
    let is_shown = mime.starts_with("text/")
        || mime.starts_with("image/")
        || mime.ends_with("+xml")
        || mime.ends_with("json")
        || matches!(mime, "application/xml" | "application/javascript");
    if !is_attachment && is_shown {
        return None;
    }
    Some(file_name(named.trim(), &answer.url))
}

/// `Content-Disposition` (RFC 6266): si es para guardarlo, y el nombre que propone, que puede venir de dos maneras.
fn read_disposition(value: &str) -> (bool, String) {
    let (mut plain, mut encoded) = (String::new(), None);
    let mut parts = split_parameters(value).into_iter();
    let is_attachment = parts.next().is_some_and(|kind| kind.trim().eq_ignore_ascii_case("attachment"));
    for part in parts {
        let Some((name, value)) = part.split_once('=') else { continue };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "filename" if plain.is_empty() => {
                let quoted = value.strip_prefix('"').map(|rest| rest.strip_suffix('"').unwrap_or(rest));
                plain = quoted.map_or_else(|| value.to_owned(), |text| text.replace("\\\"", "\""));
            }
            // `UTF-8'es'mi%20informe.pdf`
            "filename*" => encoded = value.splitn(3, '\'').nth(2).map(faro_url::percent::decode_lossy),
            _ => {}
        }
    }
    (is_attachment, encoded.unwrap_or(plain))
}

/// Lo que hay entre los `;` que no están entre comillas.
fn split_parameters(value: &str) -> Vec<&str> {
    let (mut out, mut start, mut is_quoted, mut is_escaped) = (Vec::new(), 0, false, false);
    for (at, c) in value.char_indices() {
        match c {
            _ if is_escaped => is_escaped = false,
            '\\' if is_quoted => is_escaped = true,
            '"' => is_quoted = !is_quoted,
            ';' if !is_quoted => {
                out.push(&value[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    out.push(&value[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_sabe_que_se_descarga_y_con_que_nombre() {
        let url = Url::parse("https://a.es/x/datos.zip").expect("es una dirección");
        let mut answer = Answer::local(url, Some("application/zip"), Vec::new());
        assert_eq!(download_name(&answer).as_deref(), Some("datos.zip"));
        answer.mime = Some("text/html".to_owned());
        assert_eq!(download_name(&answer), None);
        let header = "attachment; filename=\"../mi informe.html\"; size=3";
        answer.headers.push(("content-disposition".to_owned(), header.to_owned()));
        assert_eq!(download_name(&answer).as_deref(), Some("mi informe.html"));
        let mut named = |header: &str| {
            answer.headers[0].1 = header.to_owned();
            download_name(&answer)
        };
        let name = |text: &str| Some(text.to_owned());
        assert_eq!(named("ATTACHMENT; FileName=a.txt"), name("a.txt"));
        assert_eq!(named("attachment; filename=\"x\"; filename*=UTF-8''a%C3%B1o%2F..%2Fdos.txt"), name("dos.txt"));
        assert_eq!(named("attachment; filename=\"a; filename=b\\\"c.txt\""), name("a; filename=b\"c.txt"));
        assert_eq!(named("attachment; x-filename=malo.sh"), name("datos.zip"));
        assert_eq!([named("inline; filename=a.txt"), named("")], [None, None]);
    }

    #[test]
    fn lo_que_viene_de_fuera_no_se_convierte_en_html() {
        let url = Url::parse("https://a.es/?<script>").expect("es una dirección");
        let answer = failure(&url, "<img src=x>");
        let html = String::from_utf8(answer.body).expect("es texto");
        assert!(!html.contains("<img") && !html.contains("<script>"));
    }
}
