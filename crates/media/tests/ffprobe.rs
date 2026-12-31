//! Las muestras de cada archivo tienen que ser las que ve `ffprobe`, llegue de una vez o a pedazos. Y uno roto nunca puede colgar ni reservar de más.
//!
//! Los `.txt` son de `ffprobe -show_entries packet=stream_index,pts_time,dts_time,size,flags -of csv=p=0`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use faro_base::rng::Rng;
use faro_media::{Codec, Demuxer, Error, Kind, SECOND, Sample};

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(name)
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(data(name)).expect("está el archivo")
}

/// Lee un archivo dándoselo en trozos de esas medidas.
fn demux(bytes: &[u8], mut size: impl FnMut() -> usize) -> (Demuxer, Vec<Sample>, Result<(), Error>) {
    let (mut demuxer, mut samples, mut rest) = (Demuxer::new(), Vec::new(), bytes);
    while !rest.is_empty() {
        let (one, after) = rest.split_at(size().clamp(1, rest.len()));
        rest = after;
        let done = demuxer.push(one);
        samples.extend(std::iter::from_fn(|| demuxer.next_sample()));
        if done.is_err() {
            return (demuxer, samples, done);
        }
    }
    (demuxer, samples, Ok(()))
}

const FILES: [(&str, Codec, Codec); 8] = [
    ("h264-final.mp4", Codec::H264, Codec::Aac),
    ("h264-delante.mp4", Codec::H264, Codec::Aac),
    ("h264-trozos.mp4", Codec::H264, Codec::Aac),
    ("hevc-mp3.mp4", Codec::Hevc, Codec::Mp3),
    ("vp9-opus.webm", Codec::Vp9, Codec::Opus),
    ("vp9-opus.mp4", Codec::Vp9, Codec::Opus),
    ("av1-flac.mp4", Codec::Av1, Codec::Flac),
    ("vp9-directo.webm", Codec::Vp9, Codec::Opus),
];

/// Por pista: `(cuándo se enseña, cuándo se descodifica, octetos, clave)`.
type Rows = Vec<(i64, i64, usize, bool)>;

fn expected(name: &str) -> BTreeMap<u32, Rows> {
    let text = std::fs::read_to_string(data(&format!("{}.txt", name.replace('.', "-")))).expect("está la respuesta");
    let mut out: BTreeMap<u32, Rows> = BTreeMap::new();
    for line in text.lines() {
        let cells: Vec<&str> = line.split(',').collect();
        let time = |text: &str| (text.parse::<f64>().expect("una hora") * SECOND as f64).round() as i64;
        let row = (time(cells[1]), time(cells[2]), cells[3].parse().expect("octetos"), cells[4].starts_with('K'));
        out.entry(cells[0].parse().expect("una pista")).or_default().push(row);
    }
    out
}

#[test]
fn las_muestras_son_las_que_ve_ffprobe() {
    for (name, video, audio) in FILES {
        let bytes = read(name);
        let (demuxer, samples, done) = demux(&bytes, || usize::MAX);
        done.unwrap_or_else(|error| panic!("{name}: {error}"));
        let header = demuxer.header().unwrap_or_else(|| panic!("{name}: sin cabecera"));
        assert_eq!(header.tracks.iter().map(|t| t.codec).collect::<Vec<_>>(), [video, audio], "{name}");
        assert_eq!(header.tracks[0].kind, Kind::Video { width: 160, height: 90 }, "{name}");
        assert!(
            matches!(header.tracks[1].kind, Kind::Audio { rate: 48_000, channels: 1 }),
            "{name}: {:?}",
            header.tracks[1]
        );
        for ((_, rows), track) in expected(name).into_iter().zip(&header.tracks) {
            let own: Vec<&Sample> = samples.iter().filter(|s| s.track == track.id).collect();
            assert_eq!(own.len(), rows.len(), "{name}, pista {}", track.id);
            for (i, (sample, (at, order, size, is_key))) in own.iter().zip(&rows).enumerate() {
                let near = |a: i64, b: i64| (a - b).abs() <= 1000;
                assert!(near(sample.at, *at) && near(sample.order, *order), "{name} {i}: {sample:?}, {at} {order}");
                assert_eq!((sample.data.len(), sample.is_key), (*size, *is_key), "{name} {i}: {sample:?}");
            }
        }
    }
}

#[test]
fn da_igual_en_cuantos_trozos_llegue() {
    let mut rng = Rng::new(7);
    for (name, ..) in FILES {
        let bytes = read(name);
        let whole = demux(&bytes, || usize::MAX).1;
        for most in [1, 7, 300, 5000] {
            let (_, samples, done) = demux(&bytes, || 1 + rng.below(most));
            assert_eq!(done, Ok(()), "{name}");
            assert!(samples == whole, "{name} en trozos de hasta {most}");
        }
    }
}

#[test]
fn despues_de_empezar_de_nuevo_se_puede_seguir_con_otro_trozo() {
    let bytes = read("h264-trozos.mp4");
    let first = bytes.windows(4).position(|w| w == b"moof").expect("hay fragmentos") - 4;
    let mut demuxer = Demuxer::new();
    demuxer.push(&bytes[..first + 40]).expect("va bien");
    demuxer.reset();
    demuxer.push(&bytes[first..]).expect("va bien");
    let samples: Vec<_> = std::iter::from_fn(|| demuxer.next_sample()).collect();
    assert_eq!(samples.len(), demux(&bytes, || usize::MAX).1.len());
}

#[test]
fn un_archivo_roto_no_cuelga() {
    let mut rng = Rng::new(3);
    for (name, ..) in FILES {
        let bytes = read(name);
        for cut in (0..bytes.len()).step_by(bytes.len() / 60) {
            drop(demux(&bytes[..cut], || 4096));
        }
        for _ in 0..400 {
            let mut broken = bytes.clone();
            for _ in 0..1 + rng.below(12) {
                // Casi siempre en las cabeceras, que es donde hace daño.
                let limit = if rng.below(3) == 0 { broken.len() } else { broken.len().min(1500) };
                let at = rng.below(limit);
                broken[at] = [0, 1, 0x7f, 0x80, 0xff, rng.below(256) as u8][rng.below(6)];
            }
            let (_, samples, _) = demux(&broken, || 1 << 16);
            let total: usize = samples.iter().map(|s| s.data.len()).sum();
            assert!(total <= 64 * broken.len(), "{name}: de {} octetos han salido {total}", broken.len());
        }
    }
    assert_eq!(demux(b"<!DOCTYPE html><p>No es un video", || 100).2, Err(Error::Unknown));
}

/// Lo que hace un reproductor cuando puede pedir el archivo por partes: salta a donde le dicen y no se guarda lo demás.
#[test]
fn saltando_se_lee_lo_mismo() {
    let bytes = read("h264-final.mp4");
    let whole = demux(&bytes, || usize::MAX).1;
    let (mut demuxer, mut samples, mut at, mut read) = (Demuxer::new(), Vec::new(), 0, 0);
    while at < bytes.len() {
        let end = (at + 1000).min(bytes.len());
        demuxer.push(&bytes[at..end]).expect("va bien");
        read += end - at;
        at = end;
        samples.extend(std::iter::from_fn(|| demuxer.next_sample()));
        if let Some(place) = demuxer.wants() {
            demuxer.jump(place);
            at = place as usize;
        }
    }
    assert!(samples == whole, "{} de {}", samples.len(), whole.len());
    assert!(read < bytes.len() + 5000, "se han leído {read} de {}", bytes.len());

    // Y para ver un momento no hace falta lo de antes.
    let place = demuxer.locate(SECOND * 9 / 10).expect("tiene tabla");
    demuxer.jump(place);
    demuxer.push(&bytes[place as usize..]).expect("va bien");
    let rest: Vec<Sample> = std::iter::from_fn(|| demuxer.next_sample()).collect();
    assert!(rest.len() < whole.len() / 2 && whole.ends_with(&rest));
    assert!(rest.iter().any(|s| s.track == 1 && s.is_key && s.at <= SECOND * 9 / 10));
}

#[test]
fn webm_se_salta_con_su_indice() {
    let bytes = read("vp9-opus.webm");
    let mut demuxer = demux(&bytes, || usize::MAX).0;
    let place = demuxer.locate(SECOND).expect("lleva índice");
    demuxer.jump(place);
    demuxer.push(&bytes[place as usize..]).expect("va bien");
    assert!(demuxer.next_sample().is_some_and(|s| s.at <= SECOND));
}
