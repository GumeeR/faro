//! Contenedores de vídeo y audio: qué pistas lleva un archivo y qué trozos hay que descodificar en cada momento.
//!
//! [`Demuxer`] recibe los octetos según llegan y da las pistas y sus [`Sample`]. Vale para un archivo que se está descargando y para los trozos que una
//! página añade por su cuenta (Media Source Extensions), porque en los dos casos los datos llegan en orden y a pedazos.
//!
//! [`Store`] guarda las muestras de una pista y sabe por cuál empezar para enseñar un momento cualquiera.
//!
//! Aquí no se descodifica nada: de una muestra solo se sabe cuándo se enseña y si se puede empezar por ella.
//!
//! # Seguridad
//!
//! Un archivo puede decir cualquier cosa de sí mismo. No se reserva memoria por lo que dice, sino por lo que trae, y las tablas de muestras
//! tienen un tope.
//!
//! # Lo que no hace
//!
//! - Contenidos cifrados (DRM): dan [`Error::Encrypted`].
//! - Ogg, y los archivos de audio sin contenedor.
//! - Subtítulos incrustados.

mod demuxer;
mod error;
mod mp4;
mod reader;
mod store;
mod webm;

pub use demuxer::Demuxer;
pub use error::Error;
pub use store::{Store, intersect};

use std::sync::Arc;

/// Un momento o una duración, en microsegundos. Puede ser negativo: hay sonido que se descodifica para nada, antes del principio.
pub type Time = i64;

/// Microsegundos en un segundo.
pub const SECOND: Time = 1_000_000;

/// Con qué está comprimida una pista.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Codec {
    /// H.264. La configuración es un `avcC`.
    H264,
    /// H.265. La configuración es un `hvcC`.
    Hevc,
    /// VP9. La configuración es un `vpcC`, o nada: entonces hay que mirar la primera imagen.
    Vp9,
    /// AV1. La configuración es un `av1C`.
    Av1,
    /// AAC. La configuración es un `AudioSpecificConfig`.
    Aac,
    /// Opus. La configuración es un `OpusHead`, venga del contenedor que venga.
    Opus,
    /// MP3, sin configuración.
    Mp3,
    /// Vorbis. La configuración son sus tres cabeceras, como las guarda WebM.
    Vorbis,
    /// FLAC. La configuración son sus bloques de metadatos.
    Flac,
}

/// Lo que lleva una pista.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Imágenes, con sus medidas en píxeles.
    Video {
        /// Anchura.
        width: u32,
        /// Altura.
        height: u32,
    },
    /// Sonido.
    Audio {
        /// Muestras por segundo.
        rate: u32,
        /// Canales.
        channels: u32,
    },
}

/// Una pista.
#[derive(Clone, PartialEq, Debug)]
pub struct Track {
    /// El número que la distingue de las demás de su archivo.
    pub id: u32,
    /// Qué lleva.
    pub kind: Kind,
    /// Cómo está comprimida.
    pub codec: Codec,
    /// Lo que el descodificador necesita saber antes de empezar: ver [`Codec`].
    pub config: Arc<[u8]>,
}

/// Lo que se sabe de un archivo antes de llegar a sus muestras.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Header {
    /// Las pistas que se entienden.
    pub tracks: Vec<Track>,
    /// Cuánto dura, si lo dice.
    pub duration: Option<Time>,
}

/// Lo que se descodifica de una vez: una imagen o un paquete de sonido.
#[derive(Clone, PartialEq)]
pub struct Sample {
    /// De qué pista es.
    pub track: u32,
    /// Cuándo se enseña.
    pub at: Time,
    /// Cuándo se descodifica. Van en este orden, que con imágenes que dependen de una posterior no es el de enseñarlas.
    pub order: Time,
    /// Cuánto dura. Cero si no se sabe.
    pub duration: Time,
    /// Se puede empezar por ella.
    pub is_key: bool,
    /// Los datos.
    pub data: Arc<[u8]>,
}

impl std::fmt::Debug for Sample {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mark = if self.is_key { " clave" } else { "" };
        write!(f, "Sample({} a {} dura {}, {} octetos{mark})", self.track, self.at, self.duration, self.data.len())
    }
}
