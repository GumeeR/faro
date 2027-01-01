//! El vídeo de principio a fin: los clips se descodifican y se comparan con lo que da ffmpeg.
//!
//! De cada clip hay dos referencias, hechas con la misma fórmula de color y sin suavizar el color entre píxeles. En `.rgb` está entera la imagen número 7.
//! En `.medias` está la media de cada cuadro de 16×16 de todas: con ella se sabe qué imagen es cada una, y por tanto si van en orden.
#![cfg(target_os = "macos")]

mod comun;

use std::time::{Duration, Instant};

use comun::{Random, data, open};
use faro_codec::{Error, Frame, VideoDecoder, can_decode};
use faro_media::{Codec, Kind, Sample, Time, Track};

const WIDTH: usize = 128;
const HEIGHT: usize = 96;
/// Octetos de `.medias` para cada imagen.
const MEANS: usize = WIDTH / 16 * (HEIGHT / 16) * 3;

const CLIPS: [&str; 9] = [
    "h264_b.mp4",
    "h264_completo.mp4",
    "h264_abierto.mp4",
    // Este no dice con qué fórmula está hecho: se supone BT.601, por su tamaño.
    "h264_10bits.mp4",
    "hevc_b.mp4",
    "hevc_10bits.mp4",
    "vp9.webm",
    "vp9_10bits.webm",
    "av1.mp4",
];

fn reference(clip: &str, kind: &str) -> Vec<u8> {
    data(&format!("{}.{kind}", clip.split('.').next().unwrap()))
}

/// Manda todas las muestras y recoge todas las imágenes.
fn run(decoder: &mut VideoDecoder, samples: &[Sample]) -> Vec<Frame> {
    let mut frames = Vec::new();
    for sample in samples {
        decoder.decode(sample).unwrap();
        frames.extend(std::iter::from_fn(|| decoder.next_frame()));
    }
    decoder.flush();
    frames.extend(std::iter::from_fn(|| decoder.next_frame()));
    frames
}

/// La media de cada cuadro de 16×16, como en la referencia.
fn means(frame: &Frame) -> Vec<u8> {
    let (pixels, width) = (frame.to_rgba(), frame.width as usize);
    let mut out = Vec::new();
    for top in (0..frame.height as usize).step_by(16) {
        for left in (0..width).step_by(16) {
            for channel in 0..3 {
                let row = |y: usize| (0..16).map(move |x| ((y * width + left + x) * 4) + channel);
                let sum: u32 = (top..top + 16).flat_map(row).map(|i| u32::from(pixels[i])).sum();
                out.push(((sum + 128) / 256) as u8);
            }
        }
    }
    out
}

/// Comprueba que la imagen es la número `index` de su clip.
fn check(clip: &str, all: &[u8], frame: &Frame, index: usize) {
    assert_eq!((frame.width as usize, frame.height as usize), (WIDTH, HEIGHT), "{clip}");
    let got = means(frame);
    let distance = |wanted: &[u8]| got.iter().zip(wanted).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    // Un punto por imagen de redondear dos veces.
    let near: Vec<usize> =
        all.chunks(MEANS).enumerate().filter(|(_, one)| distance(one) <= 1).map(|(i, _)| i).collect();
    assert_eq!(near, [index], "{clip}: la de {} se parece a otras", frame.at);
}

#[test]
fn las_imagenes_son_las_de_ffmpeg_y_van_en_orden() {
    for clip in CLIPS {
        let (track, samples) = open(clip);
        let mut decoder = VideoDecoder::new(&track).unwrap();
        let frames = run(&mut decoder, &samples);
        let all = reference(clip, "medias");
        assert_eq!(frames.len() * MEANS, all.len(), "{clip}");
        let mut times: Vec<Time> = samples.iter().map(|sample| sample.at).collect();
        let has_b = !times.is_sorted();
        assert_eq!(has_b, clip.starts_with('h'), "{clip}: tienen imágenes B los H.264 y los HEVC");
        times.sort();
        assert_eq!(frames.iter().map(|frame| frame.at).collect::<Vec<_>>(), times, "{clip}");
        for (i, frame) in frames.iter().enumerate() {
            check(clip, &all, frame, i);
        }
        // Y una, píxel a píxel. Los códecs dan resultados exactos, así que solo puede cambiar el redondeo de pasar a RGB: un punto.
        let (got, wanted) = (frames[7].to_rgba(), reference(clip, "rgb"));
        assert_eq!(got.len(), WIDTH * HEIGHT * 4);
        for (i, (got, wanted)) in got.chunks(4).zip(wanted.chunks(3)).enumerate() {
            let is_near = got[..3].iter().zip(wanted).all(|(a, b)| a.abs_diff(*b) <= 1);
            assert!(is_near && got[3] == 255, "{clip}, píxel {}, {}: {got:?} y no {wanted:?}", i % WIDTH, i / WIDTH);
        }
    }
}

#[test]
fn aprovechar_la_memoria_da_los_mismos_pixeles() {
    let (track, samples) = open("h264_b.mp4");
    let frames = run(&mut VideoDecoder::new(&track).unwrap(), &samples);
    let mut pixels = vec![9; 5];
    for frame in &frames[..4] {
        frame.write_rgba(&mut pixels);
        assert!(pixels == frame.to_rgba());
    }
}

#[test]
fn se_puede_saltar_a_cualquier_imagen_clave() {
    for clip in CLIPS {
        let (track, samples) = open(clip);
        let all = reference(clip, "medias");
        let mut times: Vec<Time> = samples.iter().map(|sample| sample.at).collect();
        times.sort();
        let mut decoder = VideoDecoder::new(&track).unwrap();
        // Primero se queda a medias, con imágenes sin recoger.
        for sample in &samples[..6] {
            decoder.decode(sample).unwrap();
        }
        let keys = (0..samples.len()).filter(|i| samples[*i].is_key).rev();
        for key in keys {
            decoder.reset();
            assert!(decoder.next_frame().is_none(), "{clip}");
            // Se manda también la anterior, que no se puede usar.
            let frames = run(&mut decoder, &samples[key.saturating_sub(1).max(usize::from(key == 1))..]);
            let first = if key == 0 { 0 } else { times.iter().position(|at| *at == samples[key].at).unwrap() };
            let first = if key == 1 { 0 } else { first };
            assert_eq!(frames.len(), times.len() - first, "{clip} desde {key}");
            for (i, frame) in frames.iter().enumerate() {
                assert_eq!(frame.at, times[first + i], "{clip} desde {key}");
                check(clip, &all, frame, first + i);
            }
        }
    }
}

/// Los juegos de parámetros de un `avcC` o un `hvcC`, con la medida delante como van en una muestra.
fn parameters(track: &Track) -> Vec<u8> {
    let config = &*track.config;
    // En los dos, delante de cada grupo va cuántos hay, y delante de cada juego, lo que mide.
    let (mut rest, groups, head) =
        if track.codec == Codec::Hevc { (&config[23..], usize::from(config[22]), 3) } else { (&config[5..], 2, 1) };
    let mut out = Vec::new();
    for _ in 0..groups {
        for _ in 0..rest[head - 1] & 31 {
            let len = usize::from(u16::from_be_bytes([rest[head], rest[head + 1]]));
            out.extend((len as u32).to_be_bytes());
            out.extend(&rest[head + 2..head + 2 + len]);
            rest = &rest[2 + len..];
        }
        rest = &rest[head..];
    }
    out
}

fn with_data(sample: &Sample, data: Vec<u8>) -> Sample {
    Sample { data: data.into(), ..sample.clone() }
}

#[test]
fn se_adapta_si_cambian_las_medidas() {
    let pairs = [
        ("h264_b.mp4", "h264_grande.mp4"),
        ("hevc_b.mp4", "hevc_grande.mp4"),
        ("vp9.webm", "vp9_grande.webm"),
        ("av1.mp4", "av1_grande.mp4"),
    ];
    for (clip, large) in pairs {
        let ((track, mut samples), (other, mut more)) = (open(clip), open(large));
        let (count, extra, shift) = (samples.len(), more.len(), 10_000_000);
        for sample in &mut more {
            sample.at += shift;
        }
        // En estos dos, los parámetros nuevos vienen con la imagen clave.
        if matches!(track.codec, Codec::H264 | Codec::Hevc) {
            more[0] = with_data(&more[0], [parameters(&other), more[0].data.to_vec()].concat());
        }
        samples.extend(more);
        let frames = run(&mut VideoDecoder::new(&track).unwrap(), &samples);
        assert_eq!(frames.len(), count + extra, "{clip}");
        assert!(frames.is_sorted_by_key(|frame| frame.at));
        assert!(frames[..count].iter().all(|frame| (frame.width, frame.height) == (128, 96)), "{clip}");
        assert!(frames[count..].iter().all(|frame| (frame.width, frame.height) == (176, 144)), "{clip}");
        check(clip, &reference(clip, "medias"), &frames[count - 1], count - 1);
        // Lo mismo que da un descodificador que empiece por ahí.
        let (track, samples) = open(large);
        let alone = run(&mut VideoDecoder::new(&track).unwrap(), &samples);
        assert!(alone.iter().zip(&frames[count..]).all(|(a, b)| a.to_rgba() == b.to_rgba()), "{clip}");
    }
}

#[test]
fn la_configuracion_puede_venir_con_las_imagenes() {
    for clip in ["h264_b.mp4", "hevc_b.mp4"] {
        let (track, mut samples) = open(clip);
        samples[0] = with_data(&samples[0], [parameters(&track), samples[0].data.to_vec()].concat());
        let mut decoder = VideoDecoder::new(&Track { config: [].into(), ..track }).unwrap();
        assert_eq!(run(&mut decoder, &samples).len(), samples.len());
    }

    // El `av1C` puede traer solo sus cuatro primeros octetos.
    let (track, samples) = open("av1.mp4");
    let mut decoder = VideoDecoder::new(&Track { config: track.config[..4].into(), ..track }).unwrap();
    assert_eq!(run(&mut decoder, &samples).len(), samples.len());
}

/// Separa las imágenes de un paquete de VP9 que acaba con el índice de lo que miden.
fn split(data: &[u8]) -> Vec<Vec<u8>> {
    let last = *data.last().unwrap();
    if last >> 5 != 0b110 {
        return vec![data.to_vec()];
    }
    let (count, size) = (usize::from(last & 7) + 1, usize::from(last >> 3 & 3) + 1);
    let index = &data[data.len() - 1 - count * size..data.len() - 1];
    let sizes = index.chunks(size).map(|len| len.iter().rev().fold(0, |n, byte| n << 8 | usize::from(*byte)));
    let mut rest = data;
    sizes.map(|len| rest.split_off(..len).unwrap().to_vec()).collect()
}

#[test]
fn las_imagenes_escondidas_de_vp9_pueden_venir_aparte() {
    let (track, samples) = open("vp9.webm");
    let each =
        |sample: &Sample| split(&sample.data).into_iter().map(|data| with_data(sample, data)).collect::<Vec<_>>();
    let samples: Vec<Sample> = samples.iter().flat_map(each).collect();
    let all = reference("vp9.webm", "medias");
    assert!(samples.len() * MEANS > all.len(), "tiene que haber alguna escondida");
    let frames = run(&mut VideoDecoder::new(&track).unwrap(), &samples);
    assert_eq!(frames.len() * MEANS, all.len());
    for (i, frame) in frames.iter().enumerate() {
        check("vp9.webm", &all, frame, i);
    }
}

#[test]
fn sin_recoger_imagenes_se_llena_y_luego_sigue() {
    let (track, samples) = open("h264_b.mp4");
    let mut decoder = VideoDecoder::new(&track).unwrap();
    let mut sent = 0;
    let full = samples.iter().cycle().take(500).find_map(|sample| {
        sent += 1;
        decoder.decode(sample).err()
    });
    assert_eq!((full, sent), (Some(Error::Full), 65));
    decoder.flush();
    assert_eq!(std::iter::from_fn(|| decoder.next_frame()).count(), 64);
    decoder.reset();
    assert_eq!(run(&mut decoder, &samples).len(), samples.len());
}

#[test]
fn unos_datos_rotos_no_rompen_nada() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let start = Instant::now();
    for clip in CLIPS {
        let (track, samples) = open(clip);
        for round in 0..6 {
            let Ok(mut decoder) = VideoDecoder::new(&track) else { panic!("{clip}") };
            for sample in &samples {
                let mut data = sample.data.to_vec();
                match round {
                    // Unos octetos cambiados, un trozo cortado, basura entera, y muestras perdidas.
                    0 | 1 => (0..3).for_each(|_| data[random.below(sample.data.len())] = random.next() as u8),
                    2 | 3 if random.below(4) == 0 => data.truncate(random.below(sample.data.len())),
                    4 => data.iter_mut().for_each(|byte| *byte = random.next() as u8),
                    5 if random.below(4) == 0 => continue,
                    _ => {}
                }
                let _ = decoder.decode(&with_data(sample, data));
                if let Some(frame) = decoder.next_frame() {
                    assert_eq!(frame.to_rgba().len(), (frame.width * frame.height * 4) as usize);
                }
            }
            decoder.flush();
            while decoder.next_frame().is_some() {}
            // Y después sigue funcionando.
            decoder.reset();
            let _ = decoder.decode(&samples[0]);
        }
    }
    assert!(start.elapsed() < Duration::from_secs(40), "{:?}", start.elapsed());
}

#[test]
fn si_no_sale_bien_ninguna_se_avisa() {
    for clip in CLIPS {
        let (track, samples) = open(clip);
        let mut decoder = VideoDecoder::new(&track).unwrap();
        let spoil = |sample: &Sample| {
            // Se deja el principio, para que no sea por la cabecera.
            let mut data = sample.data.to_vec();
            data.iter_mut().skip(48).for_each(|byte| *byte = 0xa5);
            with_data(&Sample { is_key: true, ..sample.clone() }, data)
        };
        // VP9 no lleva nada que compruebe los datos: a veces el chip da por buena una imagen hecha de basura, y entonces hacen falta treinta fallos
        // seguidos. Por eso se le da mucho más de lo que suele necesitar; casi siempre avisa a la cuarta.
        let mut all = samples.iter().cycle().take(3000);
        assert!(all.any(|sample| matches!(decoder.decode(&spoil(sample)), Err(Error::System(..)))), "{clip}");
    }
}

#[test]
fn una_configuracion_rota_es_un_error_y_no_un_panico() {
    let mut random = Random(42);
    for clip in ["h264_b.mp4", "hevc_b.mp4", "av1.mp4"] {
        let (track, samples) = open(clip);
        for len in 1..track.config.len() {
            let config = track.config[..len].into();
            if let Ok(mut decoder) = VideoDecoder::new(&Track { config, ..track.clone() }) {
                let _ = decoder.decode(&samples[0]);
            }
        }
        for _ in 0..60 {
            let mut config = track.config.to_vec();
            config[random.below(track.config.len())] = random.next() as u8;
            if let Ok(mut decoder) = VideoDecoder::new(&Track { config: config.into(), ..track.clone() }) {
                let _ = samples[..3].iter().try_for_each(|sample| decoder.decode(sample));
                decoder.flush();
                while decoder.next_frame().is_some() {}
            }
        }
    }
}

#[test]
fn lo_que_no_se_puede_se_dice() {
    let (track, _) = open("h264_b.mp4");
    let sound = Kind::Audio { rate: 48_000, channels: 2 };
    assert_eq!(VideoDecoder::new(&Track { kind: sound, ..track.clone() }).unwrap_err(), Error::Unsupported);
    assert_eq!(VideoDecoder::new(&Track { codec: Codec::Aac, ..track }).unwrap_err(), Error::Unsupported);
    assert!([Codec::H264, Codec::Hevc].into_iter().all(can_decode));

    // Una imagen clave de VP9 que dice medir 65.536×65.536.
    let (track, samples) = open("vp9.webm");
    let huge = [0x82, 0x49, 0x83, 0x42, 0x4f, 0xff, 0xff, 0xff, 0xf0, 0, 0, 0].to_vec();
    let mut decoder = VideoDecoder::new(&track).unwrap();
    assert_eq!(decoder.decode(&with_data(&samples[0], huge)), Err(Error::TooLarge));
    assert_eq!(decoder.decode(&with_data(&samples[0], Vec::new())), Err(Error::Broken("una imagen vacía")));
    assert_eq!(run(&mut decoder, &samples).len(), samples.len());
}
