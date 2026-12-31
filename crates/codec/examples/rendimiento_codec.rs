//! Mide lo que cuesta descodificar un archivo: imágenes por segundo, y cuánto procesador gasta este proceso.
//!
//! `cargo run --release -p faro-codec --example rendimiento_codec -- vídeo.mp4…`
//!
//! Lo que hacen el chip de vídeo y el servicio del sistema que lo maneja no es de este proceso y no se cuenta.

use std::time::Instant;

use faro_codec::{AudioDecoder, VideoDecoder};
use faro_media::{Demuxer, Kind, SECOND, Sample, Track};

type Failure = Box<dyn std::error::Error>;

/// Cómo se recogen las imágenes.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Se tiran, como las que llegan tarde.
    Drop,
    /// Se convierten todas a RGBA, cada una en memoria nueva.
    Fresh,
    /// Se convierten todas aprovechando la memoria de la anterior.
    Reuse,
}

fn main() -> Result<(), Failure> {
    for path in std::env::args().skip(1) {
        let mut file = Demuxer::new();
        file.push(&std::fs::read(&path)?)?;
        let tracks = file.header().ok_or("no hay cabecera")?.tracks.clone();
        let samples: Vec<Sample> = std::iter::from_fn(|| file.next_sample()).collect();
        println!("{path}");
        for track in &tracks {
            let samples: Vec<&Sample> = samples.iter().filter(|sample| sample.track == track.id).collect();
            match track.kind {
                Kind::Video { .. } => video(track, &samples)?,
                Kind::Audio { .. } => audio(track, &samples)?,
            }
        }
    }
    Ok(())
}

/// Segundos de procesador que ha gastado este proceso, contados por el sistema.
fn processor() -> f64 {
    let id = std::process::id().to_string();
    let out = std::process::Command::new("/bin/ps").args(["-o", "time=", "-p", &id]).output();
    let text = out.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned()).unwrap_or_default();
    text.split(':').filter_map(|part| part.parse::<f64>().ok()).fold(0.0, |all, part| all * 60.0 + part)
}

fn video(track: &Track, samples: &[&Sample]) -> Result<(), Failure> {
    for (name, way) in
        [("tirarlas", Use::Drop), ("RGBA en memoria nueva", Use::Fresh), ("RGBA reaprovechando", Use::Reuse)]
    {
        let mut decoder = VideoDecoder::new(track)?;
        let (mut count, mut size, mut converting, mut pixels) = (0u32, (0, 0), 0.0, Vec::new());
        let (start, before) = (Instant::now(), processor());
        let mut take = |decoder: &mut VideoDecoder| {
            while let Some(frame) = decoder.next_frame() {
                (count, size) = (count + 1, (frame.width, frame.height));
                let start = Instant::now();
                match way {
                    Use::Drop => {}
                    Use::Fresh => drop(std::hint::black_box(frame.to_rgba())),
                    Use::Reuse => frame.write_rgba(&mut pixels),
                }
                converting += start.elapsed().as_secs_f64();
            }
        };
        for sample in samples {
            decoder.decode(sample)?;
            take(&mut decoder);
        }
        decoder.flush();
        take(&mut decoder);
        let (elapsed, used) = (start.elapsed().as_secs_f64(), processor() - before);
        let each = |seconds: f64| seconds * 1000.0 / f64::from(count.max(1));
        println!(
            "  {:?} {}×{} {name:<22} {count:>4} imágenes a {:>5.0} por segundo; convertir {:>5.2} ms; procesador {:>5.2} ms por imagen ({:.0} % de un núcleo a 60 por segundo)",
            track.codec,
            size.0,
            size.1,
            f64::from(count) / elapsed,
            each(converting),
            each(used),
            each(used) * 6.0,
        );
    }
    Ok(())
}

fn audio(track: &Track, samples: &[&Sample]) -> Result<(), Failure> {
    let mut decoder = AudioDecoder::new(track)?;
    let start = Instant::now();
    let mut lasts = 0;
    for sample in samples {
        lasts += decoder.decode(sample)?.duration();
    }
    let speed = lasts as f64 / SECOND as f64 / start.elapsed().as_secs_f64();
    println!(
        "  {:?} {} canales a {} Hz: {speed:.0} veces más deprisa de lo que suena",
        track.codec,
        decoder.channels(),
        decoder.rate()
    );
    Ok(())
}
