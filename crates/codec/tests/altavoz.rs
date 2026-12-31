//! El altavoz de verdad, siempre con el volumen a cero. Si el equipo no tiene por dónde sonar, no se prueba nada.
#![cfg(target_os = "macos")]

use std::thread::sleep;
use std::time::{Duration, Instant};

use faro_codec::{Error, Sound, Speaker};
use faro_media::{SECOND, Time};

const TENTH: Time = SECOND / 10;

fn silent(rate: u32, channels: u32) -> Option<Speaker> {
    match Speaker::new(rate, channels) {
        Ok(mut speaker) => {
            speaker.set_volume(0.0);
            Some(speaker)
        }
        Err(Error::NoOutput) => {
            println!("sin salida de sonido: no se prueba");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn tone(at: Time, rate: u32, channels: u32, lasts: Time) -> Sound {
    let frames = lasts * i64::from(rate) / SECOND;
    let wave = |i: i64| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3;
    let samples = (0..frames).flat_map(|i| std::iter::repeat_n(wave(i), channels as usize)).collect();
    Sound { at, rate, channels, samples }
}

fn fill(speaker: &mut Speaker, at: Time, count: i64) {
    for i in 0..count {
        speaker.push(&tone(at + i * TENTH, 48_000, 2, TENTH)).unwrap();
    }
}

/// Espera a que llegue a un momento. Falla si tarda demasiado.
fn wait_for(speaker: &mut Speaker, time: Time) -> Instant {
    let start = Instant::now();
    while speaker.position() < time {
        assert!(start.elapsed() < Duration::from_secs(5), "{speaker:?} no llega a {time}");
        sleep(Duration::from_millis(2));
    }
    Instant::now()
}

/// Cuánto avanza en un rato, en segundos por segundo.
fn speed(speaker: &mut Speaker, millis: u64) -> f64 {
    let (start, from) = (Instant::now(), speaker.position());
    sleep(Duration::from_millis(millis));
    let advance = speaker.position() - from;
    advance as f64 / start.elapsed().as_micros() as f64
}

#[test]
fn el_reloj_va_con_lo_que_suena() {
    let Some(mut speaker) = silent(48_000, 2) else { return };
    fill(&mut speaker, 5 * SECOND, 30);
    assert_eq!((speaker.position(), speaker.queued()), (5 * SECOND, 3 * SECOND));
    // Hasta que no se le dice, no suena.
    sleep(Duration::from_millis(50));
    assert_eq!(speaker.position(), 5 * SECOND);
    speaker.play().unwrap();
    wait_for(&mut speaker, 5 * SECOND + TENTH / 2);
    let normal = speed(&mut speaker, 400);
    assert!((normal - 1.0).abs() < 0.15, "a velocidad normal avanza {normal}");
    // Lo que falta y lo que ha sonado suman siempre lo mismo.
    let total = speaker.position() + speaker.queued();
    assert!((total - 8 * SECOND).abs() < TENTH / 2, "{total}");

    speaker.pause();
    let stopped = speaker.position();
    sleep(Duration::from_millis(100));
    assert_eq!(speaker.position(), stopped);

    speaker.set_rate(2.0);
    speaker.play().unwrap();
    wait_for(&mut speaker, stopped + 3 * TENTH);
    let double = speed(&mut speaker, 300);
    assert!((double - 2.0).abs() < 0.35, "al doble avanza {double}");
}

#[test]
fn saltar_olvida_lo_anterior() {
    let Some(mut speaker) = silent(48_000, 2) else { return };
    fill(&mut speaker, 0, 20);
    speaker.play().unwrap();
    wait_for(&mut speaker, TENTH);
    speaker.clear();
    let before = speaker.position();
    assert_eq!(speaker.queued(), 0);
    assert!((TENTH..4 * TENTH).contains(&before), "{before}");
    sleep(Duration::from_millis(60));
    assert_eq!(speaker.position(), before, "sin nada que sonar, se queda donde estaba");
    fill(&mut speaker, 90 * SECOND, 3);
    wait_for(&mut speaker, 90 * SECOND + TENTH);
    // Al acabarse, el reloj se para justo al final.
    wait_for(&mut speaker, 90 * SECOND + 3 * TENTH);
    sleep(Duration::from_millis(80));
    assert_eq!((speaker.position(), speaker.queued()), (90 * SECOND + 3 * TENTH, 0));
    // Y hacia atrás, en pausa.
    speaker.pause();
    speaker.clear();
    fill(&mut speaker, SECOND, 3);
    assert_eq!(speaker.position(), SECOND);
    speaker.play().unwrap();
    wait_for(&mut speaker, SECOND + TENTH);
    assert!(speaker.position() < 2 * SECOND);
}

#[test]
fn admite_otra_frecuencia_y_mas_canales() {
    let Some(mut speaker) = silent(44_100, 6) else { return };
    for i in 0..5 {
        speaker.push(&tone(i * TENTH, 44_100, 6, TENTH)).unwrap();
    }
    for i in 5..10 {
        speaker.push(&tone(i * TENTH, 48_000, 1, TENTH)).unwrap();
    }
    assert!((speaker.queued() - SECOND).abs() < 200, "{}", speaker.queued());
    speaker.set_rate(4.0);
    speaker.play().unwrap();
    wait_for(&mut speaker, SECOND - TENTH / 10);
}

#[test]
fn se_puede_saltar_muchas_veces_seguidas() {
    let Some(mut speaker) = silent(48_000, 2) else { return };
    speaker.play().unwrap();
    for i in 0..30 {
        fill(&mut speaker, i * SECOND, 2);
        // Unas veces ya ha empezado a sonar y otras no.
        sleep(Duration::from_millis(i as u64 * 7 % 40));
        speaker.clear();
    }
    fill(&mut speaker, 50 * SECOND, 3);
    wait_for(&mut speaker, 50 * SECOND + TENTH);
}

#[test]
fn no_se_acumula_sin_limite() {
    let Some(mut speaker) = silent(48_000, 2) else { return };
    let long = tone(0, 48_000, 2, 10 * SECOND);
    let error = (0..100).find_map(|i| speaker.push(&Sound { at: i * 10 * SECOND, ..long.clone() }).err());
    assert_eq!(error, Some(Error::Full));
    assert_eq!(speaker.queued(), 60 * SECOND);
    speaker.clear();
    // Valores absurdos: ni ruido ni pánico.
    speaker.set_volume(f32::NAN);
    speaker.set_rate(f32::INFINITY);
    speaker.push(&Sound::default()).unwrap();
    speaker.push(&Sound { at: Time::MAX, rate: 0, channels: 0, samples: vec![1.0; 9] }).unwrap();
    speaker.push(&Sound { at: Time::MIN, rate: 1, channels: 1, samples: vec![f32::NAN; 9] }).unwrap();
    speaker.play().unwrap();
    sleep(Duration::from_millis(100));
    speaker.position();
}

#[test]
fn un_formato_imposible_es_un_error() {
    for (rate, channels) in [(0, 2), (48_000, 0), (48_000, 99), (u32::MAX, 2)] {
        assert_eq!(Speaker::new(rate, channels).unwrap_err(), Error::Unsupported);
    }
}
