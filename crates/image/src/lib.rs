//! Decodificadores PNG, JPEG, GIF, WebP, BMP e ICO, y codificador PNG.
//!
//! El formato se reconoce por el contenido: ni la extensión ni el tipo que diga el servidor son de fiar.
//!
//! ```
//! use faro_base::Image;
//! use faro_image::{decode, dimensions, png};
//!
//! let mut picture = Image::new(3, 2);
//! picture.set_pixel(1, 1, [255, 128, 0, 255]);
//! let bytes = png::encode(&picture);
//!
//! // Con los primeros bytes basta para reservar el hueco en la página.
//! assert_eq!(dimensions(&bytes[..40])?, (3, 2));
//! let decoded = decode(&bytes)?;
//! assert_eq!(decoded.frames[0].image, picture);
//! assert!(decoded.complete);
//! # Ok::<(), faro_image::Error>(())
//! ```
//!
//! # Imágenes a medio llegar
//!
//! [`decode`] no exige el archivo entero: devuelve lo que se pueda ver con lo que hay y pone [`Decoded::complete`] a falso. Lo que falta
//! queda transparente. Un archivo dañado se trata igual, porque es lo que hacen los navegadores.
//!
//! # Animaciones
//!
//! [`decode`] da todos los fotogramas ya compuestos, listos para dibujar. Los de una animación larga ocupan mucho, así que
//! también se pueden pedir de uno en uno con [`Animation`].
//!
//! # Color
//!
//! Los píxeles salen siempre en sRGB. Si el archivo trae un perfil ICC de matriz y curvas (los de las cámaras y las pantallas lo son) o los
//! trozos de color de PNG, se convierten. Los perfiles de tablas, propios de la imprenta, se ignoran.
//!
//! # Lo que no hace
//!
//! - JPEG aritmético, sin pérdidas o de 12 bits, que Chromium tampoco enseña.
//! - AVIF, JPEG XL, HEIC y TIFF.
//! - Suavizar los bloques de un JPEG progresivo a medio llegar.

mod animation;
mod bmp;
mod canvas;
mod color;
mod error;
mod exif;
mod gif;
mod ico;
mod jpeg;
pub mod png;
mod reader;
mod webp;

use std::time::Duration;

use faro_base::Image;

pub use animation::Animation;
pub use error::Error;

/// El resultado de decodificar.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Formato de un archivo de imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// PNG, también animado.
    Png,
    /// JPEG.
    Jpeg,
    /// GIF.
    Gif,
    /// WebP, con o sin pérdidas y también animado.
    WebP,
    /// BMP de Windows y OS/2.
    Bmp,
    /// Iconos de Windows (`.ico`).
    Ico,
    /// Cursores de Windows (`.cur`).
    Cur,
}

impl Format {
    /// Lo averigua por los primeros bytes. `None` si no lo reconoce o si aún no hay bastantes.
    pub fn detect(data: &[u8]) -> Option<Format> {
        match data {
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some(Format::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Format::Jpeg),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(Format::Gif),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(Format::WebP),
            [b'B', b'M', ..] => Some(Format::Bmp),
            [0, 0, 1, 0, ..] => Some(Format::Ico),
            [0, 0, 2, 0, ..] => Some(Format::Cur),
            _ => None,
        }
    }

    /// El tipo MIME, como lo escriben los navegadores.
    pub fn mime(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg => "image/jpeg",
            Format::Gif => "image/gif",
            Format::WebP => "image/webp",
            Format::Bmp => "image/bmp",
            Format::Ico | Format::Cur => "image/x-icon",
        }
    }
}

/// Límites y preferencias al decodificar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Píxeles que puede tener la imagen. Cada uno ocupa cuatro bytes.
    pub max_pixels: u64,
    /// Píxeles que pueden sumar los fotogramas que devuelve [`decode`]: de una animación más larga da los primeros.
    pub max_animation_pixels: u64,
    /// De un icono con varios tamaños, elige el menor que llegue a estos píxeles de lado, o el mayor si ninguno llega. Sin indicarlo, el
    /// mayor.
    pub icon_size: Option<u32>,
}

impl Default for Options {
    /// 64 megapíxeles por imagen y otros tantos por animación: 256 MB. Caben las fotos de cualquier teléfono.
    fn default() -> Options {
        Options { max_pixels: 64_000_000, max_animation_pixels: 64_000_000, icon_size: None }
    }
}

impl Options {
    /// Comprueba unas medidas antes de reservar memoria para ellas.
    pub(crate) fn check(&self, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 {
            Err(Error::Invalid("mide cero píxeles"))
        } else if u64::from(width) * u64::from(height) > self.max_pixels {
            Err(Error::TooLarge { width, height })
        } else {
            Ok(())
        }
    }
}

/// Un rectángulo de la imagen, en píxeles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Area {
    /// Distancia al borde izquierdo.
    pub x: u32,
    /// Distancia al borde de arriba.
    pub y: u32,
    /// Ancho.
    pub width: u32,
    /// Alto.
    pub height: u32,
}

/// Un fotograma ya compuesto con los anteriores: ocupa siempre la imagen entera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Los píxeles.
    pub image: Image,
    /// Cuánto tiempo se ve. Las duraciones de 10 ms o menos pasan a 100 ms, como en todos los navegadores. En una imagen fija es cero.
    pub duration: Duration,
    /// El rectángulo que dibuja este fotograma. Lo de fuera puede cambiar también si el anterior se borraba al terminar.
    pub area: Area,
}

/// Una imagen decodificada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// De qué formato era.
    pub format: Format,
    /// Uno, o varios si es una animación. Nunca está vacío.
    pub frames: Vec<Frame>,
    /// Cuántas veces se reproduce una animación; `None` si no para nunca.
    pub plays: Option<u32>,
    /// Falso si faltan datos, si están dañados o si no cabían más fotogramas en el límite.
    pub complete: bool,
    /// El punto de un cursor que señala, desde la esquina de arriba a la izquierda.
    pub hotspot: Option<(u16, u16)>,
}

impl Decoded {
    /// El primer fotograma.
    pub fn image(&self) -> &Image {
        &self.frames[0].image
    }

    /// Verdadero si hay más de un fotograma.
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    fn still(format: Format, image: Image, complete: bool) -> Decoded {
        let area = Area { x: 0, y: 0, width: image.width(), height: image.height() };
        let frame = Frame { image, duration: Duration::ZERO, area };
        Decoded { format, frames: vec![frame], plays: Some(1), complete, hotspot: None }
    }
}

/// Decodifica una imagen de cualquier formato con los límites normales.
pub fn decode(data: &[u8]) -> Result<Decoded> {
    decode_with(data, &Options::default())
}

/// Decodifica una imagen de cualquier formato.
pub fn decode_with(data: &[u8], options: &Options) -> Result<Decoded> {
    let format = Format::detect(data).ok_or(Error::UnknownFormat)?;
    match format {
        Format::Png | Format::Gif | Format::WebP => animation::decode_all(data, format, options),
        Format::Jpeg => jpeg::decode(data, options).map(|(image, complete)| Decoded::still(format, image, complete)),
        Format::Bmp => bmp::decode(data, options).map(|(image, complete)| Decoded::still(format, image, complete)),
        Format::Ico | Format::Cur => ico::decode(data, options),
    }
}

/// Ancho y alto de lo que dará [`decode`], si es seguro que va a dar algo. Lee muy poco más que la cabecera: sirve para dejar los píxeles para cuando hagan
/// falta. Con `None` no se sabe: puede estar cortada o dañada, o ser de un formato en el que hay que leerla entera para saberlo (ICO y WebP sin pérdidas).
pub fn foresee(data: &[u8]) -> Option<(u32, u32)> {
    let options = Options::default();
    match Format::detect(data)? {
        format @ (Format::Png | Format::Gif | Format::WebP) => animation::foresee(data, format, &options),
        Format::Jpeg => jpeg::foresee(data, &options),
        Format::Bmp => bmp::foresee(data, &options),
        Format::Ico | Format::Cur => None,
    }
}

/// Ancho y alto, leyendo solo la cabecera. Son los de la imagen como se ve, ya girada si es un JPEG que lo pide.
///
/// Con [`Error::Truncated`] hay que volver a intentarlo cuando lleguen más datos.
pub fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    match Format::detect(data) {
        Some(Format::Png) => png::dimensions(data),
        Some(Format::Jpeg) => jpeg::dimensions(data),
        Some(Format::Gif) => gif::dimensions(data),
        Some(Format::WebP) => webp::dimensions(data),
        Some(Format::Bmp) => bmp::dimensions(data),
        Some(Format::Ico | Format::Cur) => ico::dimensions(data, &Options::default()),
        // Doce bytes bastan para reconocer cualquiera.
        None if data.len() < 12 => Err(Error::Truncated),
        None => Err(Error::UnknownFormat),
    }
}
