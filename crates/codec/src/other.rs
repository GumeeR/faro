//! Sistemas sin descodificadores: todo compila y todo dice que no puede.

use faro_media::{Codec, Sample, Time, Track};

use crate::{Error, Sound};

/// Nada se puede descodificar.
pub fn can_decode(_codec: Codec) -> bool {
    false
}

/// Una imagen. En este sistema no llega a existir ninguna.
#[derive(Debug)]
#[allow(missing_docs)]
pub struct Frame {
    pub at: Time,
    pub duration: Time,
    pub width: u32,
    pub height: u32,
}

#[allow(missing_docs)]
impl Frame {
    pub fn to_rgba(&self) -> Vec<u8> {
        Vec::new()
    }
    pub fn write_rgba(&self, out: &mut Vec<u8>) {
        out.clear();
    }
    pub fn layer_contents(&self) -> *const std::ffi::c_void {
        std::ptr::null()
    }
}

/// Descodificador de vídeo que no existe.
#[derive(Debug)]
pub struct VideoDecoder(());

#[allow(missing_docs, clippy::missing_errors_doc)]
impl VideoDecoder {
    pub fn new(_track: &Track) -> Result<VideoDecoder, Error> {
        Err(Error::Unsupported)
    }
    pub fn decode(&mut self, _sample: &Sample) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    pub fn next_frame(&mut self) -> Option<Frame> {
        None
    }
    pub fn flush(&mut self) {}
    pub fn reset(&mut self) {}
}

/// Descodificador de sonido que no existe.
#[derive(Debug)]
pub struct AudioDecoder(());

#[allow(missing_docs, clippy::missing_errors_doc)]
impl AudioDecoder {
    pub fn new(_track: &Track) -> Result<AudioDecoder, Error> {
        Err(Error::Unsupported)
    }
    pub fn rate(&self) -> u32 {
        0
    }
    pub fn channels(&self) -> u32 {
        0
    }
    pub fn decode(&mut self, _sample: &Sample) -> Result<Sound, Error> {
        Err(Error::Unsupported)
    }
    pub fn reset(&mut self) {}
}

/// Altavoz que no existe.
#[derive(Debug)]
pub struct Speaker(());

#[allow(missing_docs, clippy::missing_errors_doc)]
impl Speaker {
    pub fn new(_rate: u32, _channels: u32) -> Result<Speaker, Error> {
        Err(Error::Unsupported)
    }
    pub fn push(&mut self, _sound: &Sound) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    pub fn play(&mut self) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    pub fn pause(&mut self) {}
    pub fn clear(&mut self) {}
    pub fn set_volume(&mut self, _volume: f32) {}
    pub fn set_rate(&mut self, _rate: f32) {}
    pub fn position(&mut self) -> Time {
        0
    }
    pub fn queued(&mut self) -> Time {
        0
    }
}
