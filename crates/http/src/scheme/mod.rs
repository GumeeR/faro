//! Direcciones que se resuelven sin salir de esta máquina: `about:`, `data:`, `blob:` y `file:`.

mod blob;
mod data;
mod file;

pub use blob::BlobStore;

use crate::error::{Error, ErrorKind, Result};
use crate::request::{Destination, Mode, Request};
use crate::response::{Event, ResponseHead, Visibility};

/// A quién se le da cada suceso. Devuelve falso si ya no los quiere.
pub(crate) type Emit<'a> = &'a mut dyn FnMut(Event) -> bool;

/// Contesta a una petición local. `None` si el esquema no es de aquí. `files_read_files`: los guiones de una página `file:` pueden leer otros.
pub(crate) fn load(request: &Request, blobs: &BlobStore, files_read_files: bool, emit: Emit) -> Option<Result<()>> {
    let is_ours = matches!(request.url.scheme(), "about" | "data" | "blob" | "file");
    is_ours.then(|| {
        if request.method != "GET" && request.url.scheme() != "about" && request.url.scheme() != "data" {
            return Err(Error::new(ErrorKind::InvalidRequest, "las direcciones locales solo se pueden leer (GET)"));
        }
        match request.url.scheme() {
            "about" if request.url.path() == "blank" => {
                emit_whole(ResponseHead::local(request.url.clone(), "text/html;charset=utf-8"), &[], emit)
            }
            "about" => Err(Error::new(ErrorKind::NotFound, format!("«{}» no existe", request.url.href()))),
            "data" => {
                let (content_type, body) = data::decode(&request.url)?;
                emit_whole(ResponseHead::local(request.url.clone(), &content_type), &body, emit)
            }
            "blob" => blobs.load(request, emit),
            _ => file::load(request, files_read_files, emit),
        }
    })
}

/// Tamaño de los trozos en los que se entrega lo que ya está en memoria.
pub(crate) const CHUNK: usize = 64 * 1024;

/// Entrega una respuesta cuyo cuerpo ya se tiene.
pub(crate) fn emit_whole(head: ResponseHead, body: &[u8], emit: Emit) -> Result<()> {
    let is_alive =
        emit(Event::Response(Box::new(head))) && body.chunks(CHUNK).all(|chunk| emit(Event::Data(chunk.to_vec())));
    if is_alive {
        emit(Event::End);
    }
    Ok(())
}

/// Una página de `file:` puede mostrar otro archivo, pero que un guion lo lea depende de si es una navegación o de si lo pidió con CORS. Como
/// Chromium, cada archivo es de un origen distinto.
fn local_visibility(request: &Request, files_read_files: bool) -> Result<Visibility> {
    match request.mode {
        _ if request.initiator.is_none() => Ok(Visibility::Basic),
        // Las fuentes se piden siempre con CORS, pero ningún guion llega a leerlas.
        Mode::Navigate => Ok(Visibility::Basic),
        Mode::Cors | Mode::SameOrigin if files_read_files || request.destination == Destination::Font => {
            Ok(Visibility::Basic)
        }
        Mode::NoCors => Ok(Visibility::Opaque),
        Mode::Cors | Mode::SameOrigin => Err(Error::new(
            ErrorKind::Cors,
            "un guion no puede leer archivos, ni siquiera desde una página guardada en este equipo",
        )),
    }
}
