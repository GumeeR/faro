//! Lo que usan todas las pruebas: abrir un clip y separar sus pistas.
#![allow(dead_code)]

use std::path::PathBuf;

use faro_media::{Demuxer, Kind, Sample, Track};

/// Un archivo de la carpeta de datos.
pub fn data(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// La primera pista de un clip que sea de vídeo, o de sonido, y sus muestras.
pub fn open(name: &str) -> (Track, Vec<Sample>) {
    let mut file = Demuxer::new();
    file.push(&data(name)).unwrap();
    let is_audio = name.contains("tono");
    let mut tracks = file.header().unwrap().tracks.iter();
    let track = tracks.find(|track| matches!(track.kind, Kind::Audio { .. }) == is_audio).unwrap().clone();
    let samples = std::iter::from_fn(|| file.next_sample()).filter(|sample| sample.track == track.id).collect();
    (track, samples)
}

/// Números al azar que son siempre los mismos.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
}
