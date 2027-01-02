//! Una respuesta: su cabecera, los sucesos con los que llega y la forma que tiene cuando ya está entera.

use faro_url::Url;

use crate::error::Error;
use crate::fetch::cors;
use crate::headers::Headers;
use crate::mime::Mime;
use crate::syntax;

/// Cuánto puede ver de la respuesta el guion que la pidió.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Visibility {
    /// Todo menos `Set-Cookie`: es del mismo origen.
    #[default]
    Basic,
    /// Es de otro origen que ha dado permiso: el cuerpo y las cabeceras que haya expuesto.
    Cors,
    /// Nada. El navegador la puede usar para pintar o ejecutar, pero el guion solo sabe que ha llegado.
    Opaque,
    /// Nada: es una redirección que se pidió no seguir.
    OpaqueRedirect,
}

/// Por dónde ha llegado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    /// Por HTTP/1.1 (o 1.0).
    #[default]
    Http1,
    /// Por HTTP/2.
    Http2,
    /// De la caché, sin preguntar a nadie.
    Cache,
    /// De la caché, después de que el servidor confirmara que sigue valiendo.
    Revalidated,
    /// De esta máquina: `file:`, `data:`, `blob:` o `about:`.
    Local,
    /// No ha salido: lo que ha llegado es un suplente ([`Verdict::Answer`](crate::Verdict::Answer)).
    Substitute,
}

/// Todo menos el cuerpo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseHead {
    /// Dirección final, después de las redirecciones.
    pub url: Url,
    /// Código de estado.
    pub status: u16,
    /// Texto que lo acompaña. Vacío en HTTP/2, que no lo tiene.
    pub status_text: String,
    /// Cabeceras. `Content-Encoding` y `Content-Length` hablan de lo que viajó: el cuerpo se entrega ya descomprimido.
    pub headers: Headers,
    /// Qué puede ver un guion.
    pub visibility: Visibility,
    /// Nombres de las cabeceras que el servidor deja ver a otro origen, en minúsculas. Solo cuenta con [`Visibility::Cors`].
    pub exposed_headers: Vec<String>,
    /// Direcciones por las que se ha pasado antes de llegar a `url`.
    pub redirects: Vec<Url>,
    /// Por dónde ha llegado.
    pub source: Source,
}

impl ResponseHead {
    pub(crate) fn local(url: Url, content_type: &str) -> ResponseHead {
        ResponseHead {
            url,
            status: 200,
            status_text: "OK".into(),
            headers: Headers::from([("Content-Type", content_type)]),
            visibility: Visibility::Basic,
            exposed_headers: Vec::new(),
            redirects: Vec::new(),
            source: Source::Local,
        }
    }

    /// Si el estado es de éxito (2xx).
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// La cabecera como la ve un guion (`Response` de JavaScript): sin lo que no le corresponde. Una opaca tiene estado 0 y ninguna
    /// cabecera; tampoco hay que enseñarle su dirección.
    pub fn visible_to_script(&self) -> ResponseHead {
        let mut head = self.clone();
        match self.visibility {
            Visibility::Basic => head.headers.retain(|name, _| !cors::is_forbidden_response_header(name)),
            Visibility::Cors => {
                head.headers.retain(|name, _| cors::is_exposed(name, &self.exposed_headers));
            }
            Visibility::Opaque | Visibility::OpaqueRedirect => {
                (head.status, head.status_text, head.headers) = (0, String::new(), Headers::new());
            }
        }
        head
    }

    /// Tipo que declara `Content-Type`. No mira el contenido: adivinarlo es cosa de quien lo vaya a usar.
    pub fn content_type(&self) -> Option<Mime> {
        Mime::from_headers(&self.headers)
    }

    /// Longitud del cuerpo tal como viaja, si se sabe. Sirve para enseñar el progreso, no para reservar memoria: puede ser mentira.
    pub fn content_length(&self) -> Option<u64> {
        syntax::digits(self.headers.get("content-length")?)
    }
}

/// Lo que va pasando con una petición. Primero [`Response`](Self::Response), después los trozos y al final [`End`](Self::End); o
/// [`Failed`](Self::Failed) en cualquier momento, que también es el último.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Ha llegado la cabecera de la respuesta definitiva.
    Response(Box<ResponseHead>),
    /// Otro trozo del cuerpo, ya descomprimido y nunca vacío.
    Data(Vec<u8>),
    /// El cuerpo está completo.
    End,
    /// No hay más. Lo que se hubiera recibido del cuerpo es correcto, pero le falta el final.
    Failed(Error),
}

impl Event {
    /// Si detrás ya no viene nada.
    pub fn is_last(&self) -> bool {
        matches!(self, Event::End | Event::Failed(_))
    }
}

/// Una respuesta entera en memoria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// Todo menos el cuerpo.
    pub head: ResponseHead,
    /// El cuerpo, descomprimido.
    pub body: Vec<u8>,
}

impl Response {
    /// El cuerpo como texto, cambiando lo que no sea UTF-8 por `U+FFFD`. Para HTML, que declara su propia codificación, usa `body`.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}
