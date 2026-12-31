//! `data:`: el contenido va dentro de la propia dirección (Fetch §6).

use faro_url::{Url, percent};

use crate::error::{Error, ErrorKind, Result};
use crate::mime::Mime;
use crate::syntax;

/// Tipo y contenido.
pub(super) fn decode(url: &Url) -> Result<(String, Vec<u8>)> {
    let error = |what| Error::new(ErrorKind::InvalidRequest, format!("la dirección «data:» no es válida: {what}"));
    let href = url.without_fragment().href();
    let text = href.strip_prefix("data:").unwrap_or(&href);
    let (kind, body) = text.split_once(',').ok_or_else(|| error("le falta la coma"))?;
    let kind = kind.trim_matches(|c: char| c.is_ascii_whitespace());
    let mut body = percent::decode(body.as_bytes());
    let without_mark = without_base64_mark(kind);
    if without_mark.is_some() {
        body = syntax::base64_decode(&body).ok_or_else(|| error("el contenido no es base64"))?;
    }
    let kind = without_mark.unwrap_or(kind);
    let kind = if kind.starts_with(';') { format!("text/plain{kind}") } else { kind.to_owned() };
    let mime = Mime::parse(&kind).map_or("text/plain;charset=US-ASCII".into(), |mime| mime.to_string());
    Ok((mime, body))
}

/// El tipo sin el `;base64` del final, si lo lleva.
fn without_base64_mark(kind: &str) -> Option<&str> {
    let start = kind.len().checked_sub("base64".len())?;
    let is_mark = kind.get(start..)?.eq_ignore_ascii_case("base64");
    kind[..start].trim_end_matches(' ').strip_suffix(';').filter(|_| is_mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los casos los ha contestado `fetch` de Node: `herramientas/http_casos.mjs`.
    #[test]
    fn como_node() {
        let cases = faro_base::Json::parse(include_str!("../../tests/datos/data.json")).unwrap();
        for case in cases.as_array().unwrap() {
            let [url, kind, body] = [0, 1, 2].map(|i| case.as_array().unwrap()[i].as_str());
            let got = Url::parse(url.unwrap()).ok().and_then(|url| decode(&url).ok());
            let got = got.as_ref().map(|(kind, body)| (kind.as_str(), syntax::base64_encode(body)));
            assert_eq!(got, kind.map(|kind| (kind, body.unwrap().to_owned())), "{}", url.unwrap());
        }
    }
}
