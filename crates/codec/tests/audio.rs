//! El sonido: que cada códec dé el tono que se le metió, en su momento y en su canal.
//!
//! Los clips `tono_*` son una décima de segundo de silencio y luego 440 Hz, a la derecha con la mitad de volumen. Los `tono_seis_*` tienen un tono distinto
//! en cada canal.
#![cfg(target_os = "macos")]

mod comun;

use comun::{Random, open};
use faro_codec::{AudioDecoder, Error, Sound, can_decode};
use faro_media::{Codec, Kind, SECOND, Sample, Time, Track};

const CLIPS: [&str; 9] = [
    "tono_aac.mp4",
    "tono_heaac.mp4",
    "tono_opus.webm",
    "tono_opus.mp4",
    "tono_mp3.mp4",
    "tono_mp3_22k.mp4",
    "tono_vorbis.webm",
    "tono_flac.mp4",
    "tono_flac.mka",
];
const SIX: [&str; 3] = ["tono_seis_aac.mp4", "tono_seis_opus.webm", "tono_seis_flac.mp4"];

fn run(decoder: &mut AudioDecoder, samples: &[Sample]) -> Vec<Sound> {
    let sounds = samples.iter().map(|sample| decoder.decode(sample).unwrap());
    sounds.filter(|sound| !sound.samples.is_empty()).collect()
}

/// Un canal de todos los sonidos seguidos. Comprueba que las horas no dejan huecos.
fn channel(sounds: &[Sound], index: usize) -> Vec<f32> {
    let mut all = Vec::new();
    for sound in sounds {
        let expected = sounds[0].at + (all.len() as i64 * SECOND) / i64::from(sound.rate);
        // Las horas de WebM van en milisegundos.
        assert!((sound.at - expected).abs() <= 1000, "{sound:?} tendría que empezar en {expected}");
        all.extend(sound.samples.iter().skip(index).step_by(sound.channels as usize));
    }
    all
}

/// La frecuencia de un tono, por el tiempo que pasa entre la primera y la última vez que sube por cero.
fn pitch(sound: &[f32], rate: u32) -> f64 {
    let rises = sound.windows(2).enumerate().filter(|(_, two)| two[0] < 0.0 && two[1] >= 0.0);
    let times: Vec<f64> = rises.map(|(i, two)| i as f64 + f64::from(two[0] / (two[0] - two[1]))).collect();
    (times.len() - 1) as f64 * f64::from(rate) / (times[times.len() - 1] - times[0])
}

fn strength(sound: &[f32]) -> f32 {
    (sound.iter().map(|value| value * value).sum::<f32>() / sound.len() as f32).sqrt() * std::f32::consts::SQRT_2
}

#[test]
fn el_tono_sale_a_su_frecuencia_y_en_su_momento() {
    for clip in CLIPS {
        let (track, samples) = open(clip);
        assert!(can_decode(track.codec));
        let mut decoder = AudioDecoder::new(&track).unwrap();
        let rate = decoder.rate();
        let sounds = run(&mut decoder, &samples);
        assert!(sounds[0].at.abs() < 1000, "{clip} empieza en {}", sounds[0].at);
        for (index, volume) in [(0, 0.4), (1, 0.2)] {
            let sound = channel(&sounds, index);
            let start = sound.iter().position(|value| value.abs() > volume / 4.0).unwrap() as f64 / f64::from(rate);
            // El codificador de HE-AAC mete un retraso que no declara: ffmpeg también lo oye a los 0,17 s.
            let wanted = if clip == "tono_heaac.mp4" { 0.1697 } else { 0.1 };
            assert!((start - wanted).abs() < 0.002, "{clip}: el tono empieza en {start}");
            let middle = &sound[sound.len() * 2 / 5..sound.len() * 4 / 5];
            let hz = pitch(middle, rate);
            assert!((hz - 440.0).abs() < 1.0, "{clip}: {hz} Hz");
            assert!((strength(middle) - volume).abs() < 0.03, "{clip}: canal {index} con {}", strength(middle));
        }
    }
}

#[test]
fn los_seis_canales_van_en_el_orden_de_wav() {
    for clip in SIX {
        let (track, samples) = open(clip);
        let mut decoder = AudioDecoder::new(&track).unwrap();
        assert_eq!((decoder.channels(), decoder.rate()), (6, 48_000));
        let sounds = run(&mut decoder, &samples);
        for (index, wanted) in [300.0, 500.0, 700.0, 60.0, 1100.0, 1300.0].into_iter().enumerate() {
            let sound = channel(&sounds, index);
            let hz = pitch(&sound[sound.len() / 4..sound.len() * 3 / 4], 48_000);
            assert!((hz - wanted).abs() < 8.0, "{clip}: el canal {index} suena a {hz} Hz y no a {wanted}");
        }
    }
}

/// Lo que suena en un momento, si está.
fn at(sounds: &[Sound], time: Time) -> Option<f32> {
    let sound = sounds.iter().rev().find(|sound| sound.at <= time)?;
    let frame = (time - sound.at) * i64::from(sound.rate) / SECOND;
    sound.samples.get(frame as usize * sound.channels as usize).copied()
}

#[test]
fn despues_de_un_salto_suena_lo_mismo() {
    for clip in CLIPS {
        let (track, samples) = open(clip);
        let mut decoder = AudioDecoder::new(&track).unwrap();
        let whole = run(&mut decoder, &samples);
        // Vuelve al principio, y luego al medio.
        decoder.reset();
        assert!(run(&mut decoder, &samples).iter().map(|sound| sound.at).eq(whole.iter().map(|sound| sound.at)));
        decoder.reset();
        let middle = samples.len() / 2;
        let after = run(&mut decoder, &samples[middle..]);
        // Al volver a empezar, la fase tarda un poco en asentarse.
        let start = after[0].at + 90_000;
        let end = after.last().unwrap().at;
        assert!(end - start > 50_000, "{clip}");
        for time in (start..end).step_by(500) {
            // Entre dos trozos puede faltar una muestra por el redondeo de las horas.
            let (Some(a), Some(b)) = (at(&whole, time), at(&after, time)) else { continue };
            // El tono cambia 0,023 de una muestra a la siguiente: esto son dos muestras de margen.
            assert!((a - b).abs() < 0.05, "{clip} en {time}: {a} y {b}");
        }
    }
}

#[test]
fn unos_datos_rotos_no_rompen_nada() {
    let mut random = Random(0x1234_5678_9abc_def1);
    for clip in CLIPS.into_iter().chain(SIX) {
        let (track, samples) = open(clip);
        for round in 0..12 {
            let mut decoder = AudioDecoder::new(&track).unwrap();
            for sample in &samples {
                let mut data = sample.data.to_vec();
                match round % 4 {
                    0 => data[random.below(sample.data.len())] = random.next() as u8,
                    1 => data.truncate(random.below(sample.data.len())),
                    2 => data.iter_mut().for_each(|byte| *byte = random.next() as u8),
                    _ => data = vec![random.next() as u8; random.below(5000)],
                }
                if let Ok(sound) = decoder.decode(&Sample { data: data.into(), ..sample.clone() }) {
                    assert_eq!(sound.samples.len() % sound.channels as usize, 0);
                    assert!(sound.duration() <= 3 * SECOND, "{clip}: {sound:?}");
                }
            }
            // Después de vaciarlo sigue funcionando.
            decoder.reset();
            let sounds: Vec<Sound> = samples.iter().filter_map(|sample| decoder.decode(sample).ok()).collect();
            assert!(sounds.iter().map(Sound::frames).sum::<usize>() > 5_000, "{clip} en la vuelta {round}");
        }
    }
}

#[test]
fn una_configuracion_rota_es_un_error_y_no_un_panico() {
    let mut random = Random(77);
    for clip in CLIPS {
        let (track, samples) = open(clip);
        for i in 0..120 {
            let mut config = track.config.to_vec();
            if config.is_empty() {
                continue;
            }
            // La de Vorbis es larga: se rompe sobre todo por el principio.
            let place = random.below(config.len().min(if i % 2 == 0 { 40 } else { usize::MAX }));
            if i % 3 == 0 {
                config.truncate(place)
            } else {
                config[place] = random.next() as u8
            }
            if let Ok(mut decoder) = AudioDecoder::new(&Track { config: config.into(), ..track.clone() }) {
                samples[..4].iter().for_each(|sample| drop(decoder.decode(sample)));
            }
        }
    }
}

#[test]
fn lo_que_no_se_puede_se_dice() {
    let (track, _) = open("tono_mp3.mp4");
    let make = |track: Track| AudioDecoder::new(&track).unwrap_err();
    let with = |rate, channels| Track { kind: Kind::Audio { rate, channels }, ..track.clone() };
    assert_eq!(make(Track { codec: Codec::H264, ..track.clone() }), Error::Unsupported);
    assert_eq!(make(Track { kind: Kind::Video { width: 1, height: 1 }, ..track.clone() }), Error::Unsupported);
    assert_eq!(make(with(44_100, 64)), Error::Unsupported);
    assert_eq!(make(with(1, 2)), Error::Unsupported);
    assert_eq!(make(Track { codec: Codec::Aac, ..track.clone() }), Error::Broken("la configuración del sonido"));
}
