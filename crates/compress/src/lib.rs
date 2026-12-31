//! Descompresores DEFLATE, zlib, gzip y Brotli, y un compresor DEFLATE, que también puede ir según llegan los datos ([`Encoder`]).
//!
//! Se puede descomprimir de una vez, con [`decompress`] o la función de cada módulo, o según llegan los datos, con [`Decoder`]. Las dos
//! formas usan el mismo código: un descompresor que se detiene donde se acaben los datos o el sitio, y que sigue desde ahí.
//!
//! ```
//! use faro_compress::{Decoder, Format, gzip};
//!
//! let packed = gzip::compress(b"<p>Hola</p>", Default::default());
//! assert_eq!(gzip::decompress(&packed, 1 << 20)?, b"<p>Hola</p>");
//!
//! let format = Format::from_content_encoding("gzip").unwrap();
//! let (mut decoder, mut html) = (Decoder::new(format, 1 << 20), Vec::new());
//! decoder.push(&packed[..15], &mut html)?;
//! decoder.push(&packed[15..], &mut html)?;
//! decoder.finish()?;
//! assert_eq!(html, b"<p>Hola</p>");
//! # Ok::<(), faro_compress::Error>(())
//! ```
//!
//! # Seguridad
//!
//! Todo lo que descomprime recibe un límite de salida, porque unos pocos kilobytes se pueden convertir en gigabytes. La memoria crece con
//! lo que se va escribiendo, nunca con lo que el archivo dice que va a ocupar.
//!
//! # Más estricto que un navegador
//!
//! Chromium no mira la suma de comprobación de un gzip, da por buena una respuesta cortada y, si hay varios miembros, solo lee el primero.
//! Aquí se leen todos y los otros dos casos son errores. Quien reciba una página debe usar [`Decoder`], que entrega lo descomprimido antes
//! de saber si el final está bien, y quedarse con ello aunque [`Decoder::finish`] falle.
//!
//! # Lo que no hace
//!
//! - Diccionarios acordados de antemano (`FDICT` de zlib, diccionarios compartidos de Brotli): dan un error claro.
//! - Brotli de ventana grande (más de 24 bits), que la web no usa.
//! - Comprimir en Brotli.
//! - `zstd`: [`Format::from_content_encoding`] no lo reconoce, así que no hay que anunciarlo en `Accept-Encoding`.

mod bits;
pub mod brotli;
mod checksum;
pub mod deflate;
mod encoder;
mod error;
pub mod gzip;
pub mod inflate;
mod output;
pub mod prefix;
mod stream;
pub mod zlib;

pub use checksum::{Crc32, crc32};
pub use encoder::Encoder;
pub use error::Error;
pub use stream::{Decoder, Format, decompress};

/// El resultado de descomprimir.
pub type Result<T, E = Error> = std::result::Result<T, E>;
