//! macOS: VideoToolbox para el vídeo, AudioToolbox para el sonido.

mod audio;
mod cf;
mod device;
mod picture;
mod session;
mod speaker;
mod video;

pub use audio::AudioDecoder;
pub use speaker::Speaker;
pub use video::{Frame, VideoDecoder};

use faro_media::Codec;

/// Si este equipo sabe descodificar algo comprimido así.
///
/// Que sepa del códec no quiere decir que sepa de todas sus variantes: una pista concreta puede dar un error al empezar.
pub fn can_decode(codec: Codec) -> bool {
    match codec {
        // Si el chip no pudiera, el sistema lo hace con el procesador.
        Codec::H264 | Codec::Hevc => true,
        Codec::Vp9 | Codec::Av1 => session::has_hardware(codec),
        Codec::Aac | Codec::Opus | Codec::Mp3 | Codec::Vorbis | Codec::Flac => audio::is_known(codec),
    }
}
