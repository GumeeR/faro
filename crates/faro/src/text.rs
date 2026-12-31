//! Textos que van de Rust a la interfaz y al revés, y direcciones escritas a mano.

use std::path::{Path, PathBuf};

use faro_url::Url;

/// Separa los campos de un mensaje de la interfaz.
pub(crate) const FIELD: char = '\u{1f}';
/// Separa los mensajes.
pub(crate) const RECORD: char = '\u{1e}';

/// Un texto como lo escribiría JavaScript, entre comillas.
pub(crate) fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            c if c < ' ' || c == '\u{2028}' || c == '\u{2029}' => out += &format!("\\u{:04x}", u32::from(c)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// El nombre del servidor como se enseña en la barra: con sus letras de verdad (`españa.es`), o en Punycode si se parece demasiado a otro.
pub(crate) fn shown_host(url: &str) -> String {
    let Ok(url) = Url::parse(url) else { return String::new() };
    let host = url.host().map(|host| faro_url::domain_to_unicode(&host.to_string())).unwrap_or_default();
    url.port().map_or(host.clone(), |port| format!("{host}:{port}"))
}

/// Un carácter que no se ve, o que cambia el orden de los demás: con ellos un nombre parece otro. Los que unen letras y emojis se quedan.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
        )
        || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}')
        || matches!(c, '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// Como mucho esas letras. Si faltan, acaba en «…».
pub(crate) fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => text[..end].to_owned() + "…",
        None => text.to_owned(),
    }
}

/// Un texto de una página que se enseña fuera de ella: corto y sin nada que engañe.
pub(crate) fn plain(text: &str, max: usize) -> String {
    let clean: String = text.chars().filter(|c| !is_hidden(*c)).take(max + 1).collect();
    clip(&clean, max)
}

/// Para meter un texto en HTML.
pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// Lo que se añade a la dirección del buscador va como en un formulario.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => out.push(char::from(byte)),
            b' ' => out.push('+'),
            _ => out += &format!("%{byte:02X}"),
        }
    }
    out
}

/// Dónde se busca lo que no es una dirección.
pub(crate) fn search(text: &str) -> Url {
    let address = format!("https://html.duckduckgo.com/html/?q={}", encode(text));
    Url::parse(&address).unwrap_or_else(|_| crate::pages::home())
}

/// Un archivo del disco. `~` es la carpeta personal.
fn file(text: &str) -> Option<Url> {
    let path = match text.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME")?).join(rest),
        None => PathBuf::from(text),
    };
    Url::from_file_path(&path.canonicalize().ok().filter(|p| p.is_file())?.to_string_lossy())
}

/// Lo que ha querido decir quien escribe en la barra: una dirección, un archivo o algo que buscar.
pub(crate) fn address(text: &str) -> Url {
    let text = text.trim();
    let is_path = text.starts_with(['/', '~', '.']) || Path::new(text).extension().is_some_and(|e| e == "html");
    if let Some(url) = is_path.then(|| file(text)).flatten() {
        return url;
    }
    let has_spaces = text.contains(char::is_whitespace);
    let host = text.split(['/', '?', '#']).next().unwrap_or("");
    let (name, port) = host.rsplit_once(':').unwrap_or((host, ""));
    let has_port = !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit());
    let is_local = name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok() || name.starts_with('[');
    let looks_like_host = name.contains('.') && !name.starts_with('.') && !name.ends_with('.') || is_local;
    if !has_spaces && looks_like_host && (port.is_empty() || has_port) {
        let scheme = if is_local { "http" } else { "https" };
        if let Ok(url) = Url::parse(&format!("{scheme}://{text}")) {
            return url;
        }
    }
    let known = ["http", "https", "file", "data", "faro", "view-source", "about"];
    match Url::parse(text) {
        Ok(url) if known.contains(&url.scheme()) && (!has_spaces || url.scheme() != "faro") => url,
        _ => search(text),
    }
}

/// Octetos del nombre de una descarga. El disco admite 255, y puede hacer falta añadirle un número.
const MAX_NAME: usize = 200;

/// Un nombre de archivo sin nada raro, para guardar una descarga.
pub(crate) fn file_name(wanted: &str, url: &Url) -> String {
    let is_place = matches!(url.scheme(), "http" | "https" | "file");
    let from_url = || faro_url::percent::decode_lossy(url.path().rsplit('/').next().filter(|_| is_place).unwrap_or(""));
    let name = if wanted.trim().is_empty() { from_url() } else { wanted.to_owned() };
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = name.chars().filter(|c| !is_hidden(*c) && *c != ':').take(4 * MAX_NAME).collect();
    // Con un punto delante no se vería en la carpeta.
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    // Si hay que acortarlo, que no pierda la extensión: es lo que dice qué es.
    let end = clean.rfind('.').filter(|at| clean.len() - at <= 20).unwrap_or(clean.len());
    let (stem, end) = clean.split_at(end);
    let stem = stem[..stem.floor_char_boundary(MAX_NAME - end.len())].trim_end();
    if stem.is_empty() { "descarga".to_owned() } else { format!("{stem}{end}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_distingue_una_direccion_de_una_busqueda() {
        let of = |text: &str| address(text).href();
        assert_eq!(of("rust-lang.org"), "https://rust-lang.org/");
        assert_eq!(of("localhost:8000/a?b"), "http://localhost:8000/a?b");
        assert_eq!(of("127.0.0.1"), "http://127.0.0.1/");
        assert_eq!(of("HTTP://ejemplo.es"), "http://ejemplo.es/");
        assert_eq!(of("qué es un faro"), "https://html.duckduckgo.com/html/?q=qu%C3%A9+es+un+faro");
        assert_eq!(of("std::vec"), "https://html.duckduckgo.com/html/?q=std%3A%3Avec");
        assert_eq!(of("javascript:alert(1)"), "https://html.duckduckgo.com/html/?q=javascript%3Aalert%281%29");
        assert_eq!(of("faro:historial"), "faro:historial");
    }

    #[test]
    fn el_nombre_de_una_descarga_no_sale_de_su_carpeta() {
        let url = Url::parse("https://a.es/b/informe.pdf?x=1").expect("es una dirección");
        assert_eq!(file_name("", &url), "informe.pdf");
        assert_eq!(file_name("../../.bashrc", &url), "bashrc");
        assert_eq!(file_name("..", &url), "descarga");
        for bad in ["/etc/passwd", "..\\..\\passwd", "a/../passwd", "\u{0}pass\u{7f}wd", "passwd. . ", ":pass:wd"] {
            assert_eq!(file_name(bad, &url), "passwd", "{bad:?}");
        }
        // «informeexe.pdf» al revés: se vería como un PDF.
        assert_eq!(file_name("informe\u{202e}fdp.exe", &url), "informefdp.exe");
        let url = |text: &str| Url::parse(text).expect("es una dirección");
        assert_eq!(file_name("", &url("https://a.es/mi%20informe%E2%80%AE.pdf")), "mi informe.pdf");
        assert_eq!(file_name("", &url("https://a.es/..%2F..%2Fx.sh")), "x.sh");
        assert_eq!(file_name("", &url("data:text/plain,uno/dos")), "descarga");
        let long = file_name(&format!("{}.pdf", "ñ".repeat(500)), &url("https://a.es/"));
        assert!(long.len() <= MAX_NAME && long.ends_with("ñ.pdf"), "{long}");
        assert!(file_name(&"x.".repeat(500), &url("https://a.es/")).len() <= MAX_NAME);
    }

    #[test]
    fn un_titulo_no_lleva_nada_que_engane() {
        assert_eq!(plain("Ban\u{200b}co\u{202e} \u{7}👩\u{200d}🚀", 50), "Banco 👩\u{200d}🚀");
        assert_eq!(plain("áéíóú", 3), "áéí…");
        assert_eq!([clip("áé", 2), clip("áéí", 2)], ["áé", "áé…"]);
    }

    #[test]
    fn un_texto_entre_comillas_no_se_sale_de_ellas() {
        assert_eq!(quote("a\"b\\\n\u{2028}"), "\"a\\\"b\\\\\\n\\u2028\"");
    }

    #[test]
    fn el_nombre_del_servidor_no_engana() {
        assert_eq!(shown_host("https://xn--espaa-rta.es/a"), "españa.es");
        assert_eq!(shown_host("https://xn--80ak6aa92e.com/"), "xn--80ak6aa92e.com");
        assert_eq!(shown_host("http://localhost:8000/x"), "localhost:8000");
        assert_eq!(shown_host("faro:inicio"), "");
    }
}
