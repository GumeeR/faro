//! `file:`: los archivos de este equipo, y sus carpetas como una página con enlaces.

use std::fmt::Write;
use std::fs::{self, File};
use std::io::{self, Read};
use std::time::UNIX_EPOCH;

use faro_url::Url;

use super::{CHUNK, Emit, emit_whole, local_visibility};
use crate::error::{Error, ErrorKind, Result};
use crate::fetch::security;
use crate::request::Request;
use crate::response::{Event, ResponseHead};
use crate::{date, mime};

pub(super) fn load(request: &Request, files_read_files: bool, emit: Emit) -> Result<()> {
    security::check_local_access(request)?;
    let visibility = local_visibility(request, files_read_files)?;
    let path = request.url.to_file_path().ok_or_else(|| {
        Error::new(
            ErrorKind::InvalidRequest,
            format!("«{}» no es la ruta de un archivo de este equipo", request.url.href()),
        )
    })?;
    let failed = |e: io::Error| describe(&path, &e);
    let metadata = fs::metadata(&path).map_err(failed)?;
    if metadata.is_dir() {
        // Con la barra final, los enlaces relativos salen de dentro de la carpeta y no de al lado.
        let url =
            Url::from_file_path(&format!("{}/", path.trim_end_matches('/'))).unwrap_or_else(|| request.url.clone());
        let page = list(&path).map_err(failed)?;
        let head = ResponseHead { visibility, ..ResponseHead::local(url, "text/html;charset=utf-8") };
        return emit_whole(head, page.as_bytes(), emit);
    }
    if !metadata.is_file() {
        // Leer de `/dev/zero` o de una tubería no acabaría nunca.
        return Err(Error::new(ErrorKind::File, format!("«{path}» no es un archivo normal")));
    }
    let mut file = File::open(&path).map_err(failed)?;
    let mut head = ResponseHead { visibility, ..ResponseHead::local(request.url.clone(), mime::from_extension(&path)) };
    head.headers.append("Content-Length", &metadata.len().to_string());
    if let Some(time) = modified(&metadata) {
        head.headers.append("Last-Modified", &date::format(time));
    }
    if !emit(Event::Response(Box::new(head))) {
        return Ok(());
    }
    loop {
        let mut chunk = vec![0; CHUNK];
        match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                chunk.truncate(n);
                if !emit(Event::Data(chunk)) {
                    return Ok(());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(failed(e)),
        }
    }
    emit(Event::End);
    Ok(())
}

fn describe(path: &str, error: &io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            Error::new(ErrorKind::NotFound, format!("no existe «{path}»"))
        }
        io::ErrorKind::PermissionDenied => Error::new(ErrorKind::File, format!("no hay permiso para leer «{path}»")),
        _ => Error::new(ErrorKind::File, format!("no se puede leer «{path}»: {error}")),
    }
}

fn modified(metadata: &fs::Metadata) -> Option<i64> {
    let since = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok()
}

/// Una página con el contenido de una carpeta: primero las carpetas y después los archivos, por nombre.
fn list(path: &str) -> io::Result<String> {
    let mut rows = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        // Un nombre que no es UTF-8 no se puede escribir en una dirección. Y uno que desaparece mientras se lee la carpeta no es un error.
        let (Ok(name), Ok(metadata)) = (entry.file_name().into_string(), fs::metadata(entry.path())) else { continue };
        rows.push((!metadata.is_dir(), name, metadata.len(), modified(&metadata)));
    }
    rows.sort_by(|a, b| (a.0, a.1.to_lowercase(), &a.1).cmp(&(b.0, b.1.to_lowercase(), &b.1)));
    let title = escape(path);
    let mut page = format!(
        "<!DOCTYPE html>\n<html lang=\"es\"><meta charset=\"utf-8\"><title>{title}</title>\n\
         <style>body{{font:14px system-ui;margin:2em}}td{{padding:2px 1.5em 2px 0}}.n{{text-align:right}}</style>\n<h1>{title}</h1>\n<table>\n"
    );
    if !path.trim_end_matches('/').is_empty() {
        page.push_str("<tr><td><a href=\"../\">../</a><td><td>\n");
    }
    for (is_file, name, size, modified) in rows {
        let slash = if is_file { "" } else { "/" };
        // El `./` evita que un nombre como `a:b` se lea como un esquema.
        let href = faro_url::percent::encode(&name, faro_url::percent::is_component);
        let size = if is_file { readable_size(size) } else { String::new() };
        let date = modified.map(date::format).unwrap_or_default();
        let _ = writeln!(
            page,
            "<tr><td><a href=\"./{href}{slash}\">{}{slash}</a><td class=\"n\">{size}<td>{date}",
            escape(&name)
        );
    }
    page.push_str("</table>\n");
    Ok(page)
}

fn readable_size(bytes: u64) -> String {
    let (mut size, mut unit) = (bytes as f64, "B");
    for next in ["kB", "MB", "GB", "TB"] {
        if size < 1000.0 {
            break;
        }
        (size, unit) = (size / 1000.0, next);
    }
    if unit == "B" { format!("{bytes} B") } else { format!("{size:.1} {unit}").replace('.', ",") }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::{Destination, Initiator};
    use std::path::PathBuf;

    /// Una carpeta que se borra al acabar la prueba.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("faro-http-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn url(&self, name: &str) -> Url {
            Url::from_file_path(self.0.join(name).to_str().unwrap()).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn read(request: &Request) -> Result<(ResponseHead, Vec<u8>)> {
        let (mut head, mut body, mut ended) = (None, Vec::new(), false);
        load(request, false, &mut |event| {
            match event {
                Event::Response(h) => head = Some(*h),
                Event::Data(data) => body.extend(data),
                Event::End => ended = true,
                Event::Failed(e) => panic!("{e}"),
            }
            true
        })?;
        assert!(ended);
        Ok((head.unwrap(), body))
    }

    #[test]
    fn archivos_y_carpetas() {
        let folder = Folder::new("carpetas");
        let big = vec![b'x'; CHUNK * 2 + 5];
        fs::write(folder.0.join("a <b>&c.txt"), "hola").unwrap();
        fs::write(folder.0.join("grande.PNG"), &big).unwrap();
        fs::create_dir(folder.0.join("z#carpeta")).unwrap();
        let (head, body) = read(&Request::navigate(folder.url("grande.PNG"))).unwrap();
        assert_eq!(
            (head.headers.get("content-type"), head.content_length(), body),
            (Some("image/png"), Some(big.len() as u64), big)
        );

        let (head, body) = read(&Request::navigate(folder.url(""))).unwrap();
        assert!(head.url.href().ends_with('/'));
        let page = String::from_utf8(body).unwrap();
        let positions =
            ["./z%23carpeta/", "./a%20%3Cb%3E%26c.txt\">a &lt;b&gt;&amp;c.txt", "131,1 kB"].map(|text| page.find(text));
        assert!(positions.is_sorted() && positions.iter().all(Option::is_some), "{positions:?}\n{page}");

        assert_eq!(read(&Request::navigate(folder.url("no está"))).unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(
            read(&Request::navigate(Url::parse("file:///dev/null").unwrap())).unwrap_err().kind(),
            ErrorKind::File
        );
        assert_eq!(
            read(&Request::navigate(Url::parse("file://servidor/x").unwrap())).unwrap_err().kind(),
            ErrorKind::InvalidRequest
        );
    }

    #[test]
    fn quien_puede_leer() {
        let folder = Folder::new("permisos");
        fs::write(folder.0.join("a.css"), "x").unwrap();
        let target = folder.url("a.css");
        let from = |page: &str| Initiator::page(&Url::parse(page).unwrap());
        let style = |page: &str| read(&Request::subresource(target.clone(), Destination::Style, &from(page)));
        assert_eq!(style("https://a.es/").unwrap_err().kind(), ErrorKind::Blocked);
        assert_eq!(style("file:///b.html").unwrap().0.visibility, crate::Visibility::Opaque);
        let mut script = Request::fetch(target.clone(), &from("file:///b.html"));
        assert_eq!(read(&script).unwrap_err().kind(), ErrorKind::Cors);
        assert!(load(&script, true, &mut |_| true).is_ok());
        script.destination = Destination::Font;
        assert!(read(&script).is_ok());
    }
}
