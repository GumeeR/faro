//! Descodifica vídeo (H.264, HEVC, VP9 y AV1) y audio (AAC, Opus, MP3, Vorbis y FLAC), y hace sonar el resultado.
//!
//! El trabajo lo hacen el chip y los descodificadores que ya trae macOS, a través de VideoToolbox y AudioToolbox. Aquí se les prepara lo que
//! necesitan, se ponen las imágenes en su orden, se pasan a RGBA y se lleva la cuenta de qué está sonando.
//!
//! ```no_run
//! use faro_codec::{AudioDecoder, Speaker, VideoDecoder};
//! use faro_media::{Demuxer, Kind};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut file = Demuxer::new();
//! file.push(&std::fs::read("clip.mp4")?)?;
//! let tracks = file.header().unwrap().tracks.clone();
//! let is_video = |kind: Kind| matches!(kind, Kind::Video { .. });
//! let video = tracks.iter().find(|track| is_video(track.kind)).unwrap();
//! let audio = tracks.iter().find(|track| !is_video(track.kind)).unwrap();
//! let (mut images, mut sounds) = (VideoDecoder::new(video)?, AudioDecoder::new(audio)?);
//! let mut speaker = Speaker::new(48_000, 2)?;
//! speaker.play()?;
//! while let Some(sample) = file.next_sample() {
//!     if sample.track == audio.id {
//!         speaker.push(&sounds.decode(&sample)?)?;
//!     } else {
//!         images.decode(&sample)?;
//!         while let Some(frame) = images.next_frame() {
//!             // Se enseña cuando `speaker.position()` llegue a `frame.at`, y solo entonces se convierte.
//!             let rgba = frame.to_rgba();
//!         }
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Seguridad
//!
//! Junto con `faro-window` es la única crate de Faro con `unsafe`, y está todo en `src/macos`. Lo que se lee aquí de un archivo no puede provocar un pánico ni
//! pedir memoria sin límite: las medidas tienen un tope y las imágenes que esperan también. De lo que hacen por dentro los descodificadores del sistema
//! responde el sistema.
//!
//! # Lo que no hace
//!
//! - Alto rango dinámico: BT.2020 se pasa a RGB con su matriz, pero no se adaptan ni el brillo ni los colores a una pantalla normal.
//! - Sonido envolvente: con más de dos canales, [`Speaker`] los mezcla en dos.
//! - Otros sistemas: todo compila, y todo devuelve [`Error::Unsupported`].

// En otro sistema quedan sin usar, pero se siguen compilando y probando.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod av1;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod bits;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod cookie;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod format;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod h26x;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod mixer;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod order;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod pixels;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod sound;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod vp9;

#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod platform;
#[cfg(not(target_os = "macos"))]
#[path = "other.rs"]
mod platform;

pub use platform::{AudioDecoder, Frame, Speaker, VideoDecoder, can_decode};

use std::fmt;

use faro_media::Time;

/// Por qué no se puede descodificar o hacer sonar algo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Este sistema no sabe, o no con esa variante del códec.
    Unsupported,
    /// Los datos están rotos, y en qué parte.
    Broken(&'static str),
    /// Pide más de lo que se admite.
    TooLarge,
    /// Hay demasiado esperando. No se ha perdido nada: hay que sacar lo que haya y volver a intentarlo.
    Full,
    /// No hay por dónde sonar.
    NoOutput,
    /// Una llamada al sistema ha fallado: cuál, y con qué número.
    System(&'static str, i32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unsupported => f.write_str("este sistema no sabe descodificarlo"),
            Error::Broken(what) => write!(f, "los datos están rotos: {what}"),
            Error::TooLarge => f.write_str("pide demasiada memoria"),
            Error::Full => f.write_str("hay demasiado esperando"),
            Error::NoOutput => f.write_str("no hay salida de sonido"),
            Error::System(what, code) => write!(f, "ha fallado {what} ({code})"),
        }
    }
}

impl std::error::Error for Error {}

/// Un trozo de sonido ya descodificado.
#[derive(Clone, PartialEq, Default)]
pub struct Sound {
    /// Cuándo suena la primera muestra.
    pub at: Time,
    /// Muestras por segundo de cada canal.
    pub rate: u32,
    /// Canales. Con más de dos van en el orden de WAV: izquierda, derecha, centro, graves, y luego los de detrás y los de los lados.
    pub channels: u32,
    /// Las muestras, con los canales entrelazados. Puede no haber ninguna.
    pub samples: Vec<f32>,
}

impl Sound {
    /// Muestras de cada canal.
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }

    /// Cuánto dura.
    pub fn duration(&self) -> Time {
        sound::to_time(self.frames(), self.rate)
    }
}

impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sound({} canales a {} Hz, {} muestras en {})", self.channels, self.rate, self.frames(), self.at)
    }
}
