//! Tipos MIME (MIME Sniffing §4): leerlos, escribirlos y sacarlos de `Content-Type`.

use std::fmt;

use crate::headers::Headers;
use crate::syntax;

/// Un tipo MIME con sus parámetros.
///
/// ```
/// use faro_http::Mime;
///
/// let mime = Mime::parse("Text/HTML; Charset=\"utf-8\"").unwrap();
/// assert_eq!((mime.essence(), mime.parameter("charset")), ("text/html", Some("utf-8")));
/// assert_eq!(mime.to_string(), "text/html;charset=utf-8");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mime {
    essence: String,
    parameters: Vec<(String, String)>,
}

/// Espacio según HTTP: el del MIME incluye los saltos de línea.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// Parámetros que se leen. Los de verdad tienen dos o tres. Como los repetidos no cuentan hay que compararlos entre sí, y una dirección
/// `data:` de unos megabytes podría traer cientos de miles.
const MAX_PARAMETERS: usize = 256;

impl Mime {
    /// Lee un tipo MIME. `None` si no lo es.
    pub fn parse(text: &str) -> Option<Mime> {
        let text = text.trim_matches(is_space);
        let (essence, mut rest) = text.split_once(';').map_or((text, None), |(a, b)| (a, Some(b)));
        let essence = essence.trim_end_matches(is_space);
        let (kind, subtype) = essence.split_once('/')?;
        if !syntax::is_token(kind) || !syntax::is_token(subtype) {
            return None;
        }
        let mut mime = Mime { essence: essence.to_ascii_lowercase(), parameters: Vec::new() };
        while let Some(text) = rest.filter(|_| mime.parameters.len() < MAX_PARAMETERS) {
            let text = text.trim_start_matches(is_space);
            let end = text.find([';', '=']).unwrap_or(text.len());
            let name = text[..end].to_ascii_lowercase();
            if !text[end..].starts_with('=') {
                rest = text[end..].strip_prefix(';');
                continue;
            }
            let after = &text[end + 1..];
            let value;
            if after.starts_with('"') {
                let close = closing_quote(after);
                value = syntax::unquote(&after[..close]);
                // Lo que haya entre las comillas y el siguiente `;` no significa nada.
                rest = after[close..].split_once(';').map(|(_, next)| next);
            } else {
                let (text, next) = after.split_once(';').map_or((after, None), |(a, b)| (a, Some(b)));
                value = text.trim_end_matches(is_space).to_owned();
                rest = next;
                if value.is_empty() {
                    continue;
                }
            }
            let is_valid = |c: char| c == '\t' || (' '..='~').contains(&c) || ('\u{80}'..='\u{ff}').contains(&c);
            if syntax::is_token(&name) && value.chars().all(is_valid) && mime.parameter(&name).is_none() {
                mime.parameters.push((name, value));
            }
        }
        Some(mime)
    }

    /// Tipo y subtipo, en minúsculas y sin parámetros.
    pub fn essence(&self) -> &str {
        &self.essence
    }

    /// Valor de un parámetro, por su nombre en minúsculas.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        self.parameters.iter().find(|(n, _)| n == name).map(|(_, value)| value.as_str())
    }

    /// El que declaran unas cabeceras (Fetch §2.2.2, «extract a MIME type»). Si hay varios, manda el último que se entienda, y hereda el
    /// juego de caracteres del anterior si es del mismo tipo.
    pub fn from_headers(headers: &Headers) -> Option<Mime> {
        let mut found: Option<Mime> = None;
        for mime in headers.list("content-type").filter_map(Mime::parse).filter(|mime| mime.essence != "*/*") {
            let mut mime = mime;
            if let Some(previous) = found.filter(|previous| previous.essence == mime.essence)
                && let (Some(charset), None) = (previous.parameter("charset"), mime.parameter("charset"))
            {
                mime.parameters.push(("charset".into(), charset.to_owned()));
            }
            found = Some(mime);
        }
        found
    }
}

/// Dónde acaba un texto que empieza por comillas, contando con la de cierre.
fn closing_quote(text: &str) -> usize {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return at + 1,
            _ => {}
        }
    }
    text.len()
}

impl fmt::Display for Mime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.essence)?;
        for (name, value) in &self.parameters {
            if syntax::is_token(value) {
                write!(f, ";{name}={value}")?;
            } else {
                write!(f, ";{name}=\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))?;
            }
        }
        Ok(())
    }
}

/// El que corresponde a un archivo por su nombre. Solo los que una página puede necesitar.
pub(crate) fn from_extension(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = name.rsplit_once('.').map_or(String::new(), |(_, extension)| extension.to_ascii_lowercase());
    match extension.as_str() {
        "html" | "htm" => "text/html",
        "xhtml" | "xht" => "application/xhtml+xml",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" | "map" => "application/json",
        "xml" => "text/xml",
        "txt" | "text" | "md" | "rs" | "py" | "c" | "h" | "sh" | "toml" | "log" => "text/plain",
        "csv" => "text/csv",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lectura_y_escritura() {
        for (text, expected) in [
            ("text/html;charset=\"shift_jis\"iso-2022-jp", "text/html;charset=shift_jis"),
            ("text/html;charset=gbk;charset=windows-1255", "text/html;charset=gbk"),
            ("text/html;charset= \"gbk\"", "text/html;charset=\" \\\"gbk\\\"\""),
            ("text/html ;x=\"a;b\\\"\" ; y ; =1; Z=2 ", "text/html;x=\"a;b\\\"\";z=2"),
            ("x/x;a=\"\";b=", "x/x;a=\"\""),
            ("x/x;\nx=x\t", "x/x;x=x"),
        ] {
            assert_eq!(Mime::parse(text).map(|m| m.to_string()).as_deref(), Some(expected), "{text}");
        }
        for bad in ["", "text", "/x", "text/", "te xt/x", "text/html,x", "bogus;charset=utf-8"] {
            assert_eq!(Mime::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn cientos_de_miles_de_parametros() {
        let start = std::time::Instant::now();
        let text: String = (0..300_000).map(|i| format!(";p{i}=1")).collect();
        let mime = Mime::parse(&format!("text/plain{text}")).unwrap();
        assert_eq!((mime.parameter("p0"), mime.parameters.len()), (Some("1"), MAX_PARAMETERS));
        assert!(start.elapsed() < std::time::Duration::from_secs(1), "{:?}", start.elapsed());
    }

    #[test]
    fn el_ultimo_content_type_valido_manda() {
        // Ejemplos del estándar Fetch.
        for (values, expected) in [
            (&["text/plain;charset=gbk, text/html"][..], Some("text/html")),
            (&["text/html;charset=gbk;a=b, text/html;x=y"], Some("text/html;x=y;charset=gbk")),
            (&["text/html;charset=gbk", "x/x", "text/html;x=y"], Some("text/html;x=y")),
            (&["text/html", "cannot-parse"], Some("text/html")),
            (&["text/html", "*/*"], Some("text/html")),
            (&["text/html", ""], Some("text/html")),
            (&[""], None),
        ] {
            let headers: Headers = values.iter().map(|value| ("content-type", value)).collect();
            assert_eq!(Mime::from_headers(&headers).map(|m| m.to_string()).as_deref(), expected, "{values:?}");
        }
    }
}
