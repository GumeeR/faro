use faro_paint::Film as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use faro_media::{SECOND, Time};

use super::{Download, Feed, News, Placing, Player, Screen};

fn clip(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/datos").join(name))
        .expect("está el archivo")
}

/// Un reproductor con un clip de 1,2 segundos a 25 imágenes por segundo, y lo que va contando.
struct Bench {
    player: Player,
    news: Vec<News>,
    frames: usize,
    started: Instant,
}

impl Bench {
    fn new(name: &str) -> Bench {
        let player = Player::new(Arc::new(|| {}), false);
        let mut bench = Bench { player, news: Vec::new(), frames: 0, started: Instant::now() };
        let download = Download::new();
        download.fill(bench.player.shared(), &clip(name));
        bench.player.download = Some(download);
        bench
    }

    /// Espera a que se cuente algo que cumpla eso.
    fn wait(&mut self, what: &str, is_it: impl Fn(&News) -> bool) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            while let Some(news) = self.player.next() {
                self.frames += usize::from(news == News::Frame);
                self.news.push(news.clone());
                if is_it(&news) {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no llega {what}. Ha contado {:?} en {:?}", self.news, self.started.elapsed());
    }

    fn play(&self, is_playing: bool) {
        self.player.shared().change(|state| state.set_playing(is_playing));
    }

    fn now(&self) -> Time {
        self.player.shared().lock().now()
    }

    /// Lo que se ve: el color medio de cada cuarto de la imagen.
    fn picture(&self) -> Vec<u32> {
        let picture = self.player.picture().and_then(|shown| shown.bitmap()).expect("hay imagen");
        assert_eq!((picture.width(), picture.height()), (160, 90));
        picture
            .pixels()
            .chunks(160 * 9)
            .map(|row| row.iter().map(|p| u32::from(p[0]) + u32::from(p[1])).sum())
            .collect()
    }
}

const CLIPS: [&str; 5] = ["h264-final.mp4", "h264-trozos.mp4", "hevc-mp3.mp4", "vp9-opus.webm", "av1-flac.mp4"];

#[test]
fn se_reproduce_hasta_el_final_a_su_velocidad() {
    std::thread::scope(|scope| {
        for name in CLIPS {
            scope.spawn(move || {
                let mut bench = Bench::new(name);
                bench.wait("la primera imagen", |news| *news == News::Frame);
                bench.wait("que se pueda ver", |news| *news == News::Ready(4));
                bench.play(true);
                let start = Instant::now();
                bench.wait("el final", |news| *news == News::Ended);
                let took = start.elapsed().as_secs_f64();
                let when: Vec<_> = bench.news.iter().filter(|news| !matches!(news, News::Frame | News::Tick)).collect();
                assert!((1.1..1.7).contains(&took), "{name} ha tardado {took}: {when:?}");
                // Si el equipo va cargado puede saltarse alguna, pero no muchas.
                assert!((20..=31).contains(&bench.frames), "{name}: {} imágenes", bench.frames);
                assert!(!bench.news.iter().any(|news| matches!(news, News::Failed(..))), "{name}: {:?}", bench.news);
                assert!((bench.now() - SECOND * 6 / 5).abs() < SECOND / 10, "{name} acaba en {}", bench.now());
            });
        }
    });
}

#[test]
fn parado_no_se_mueve_y_al_saltar_se_ve_ese_momento() {
    let mut bench = Bench::new("h264-delante.mp4");
    bench.wait("que se pueda ver", |news| *news == News::Ready(4));
    let first = bench.picture();
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(bench.now(), 0);
    let mut seen = Vec::new();
    for at in [SECOND, SECOND / 2, SECOND * 7 / 10, 0] {
        bench.player.seek(at);
        assert_eq!(bench.now(), at, "la posición cambia ya");
        bench.wait("haber llegado", |news| *news == News::Seeked);
        seen.push(bench.picture());
        assert_eq!(bench.now(), at);
    }
    assert_eq!(seen[3], first, "volver al principio enseña lo mismo que al abrirlo");
    assert!(seen[0] != seen[1] && seen[1] != seen[2] && seen[2] != seen[3]);

    // Saltar mientras se ve sigue desde allí, y después del final también.
    bench.play(true);
    bench.player.seek(SECOND);
    bench.wait("el final", |news| *news == News::Ended);
    bench.player.seek(SECOND * 9 / 10);
    bench.wait("el final otra vez", |news| *news == News::Ended);
}

#[test]
fn al_pararlo_el_tiempo_se_queda_quieto_ya() {
    let mut bench = Bench::new("h264-final.mp4");
    bench.wait("lo que hace falta", |news| *news == News::Ready(4));
    for _ in 0..20 {
        bench.play(true);
        std::thread::sleep(Duration::from_millis(12));
        bench.play(false);
        let at = bench.now();
        std::thread::sleep(Duration::from_millis(8));
        assert_eq!(bench.now(), at);
    }
}

#[test]
fn si_falta_lo_siguiente_se_para_y_sigue_cuando_llega() {
    let bytes = clip("h264-trozos.mp4");
    let second =
        bytes.windows(4).enumerate().filter(|(_, w)| w == b"moof").nth(1).expect("hay varios fragmentos").0 - 4;
    let player = Player::new(Arc::new(|| {}), false);
    let mut bench = Bench { player, news: Vec::new(), frames: 0, started: Instant::now() };
    let (mut download, shared) = (Download::new(), bench.player.shared().clone());
    let mut sink = download.restart(&shared, 0);
    bench.player.download = Some(download);
    bench.play(true);
    sink(faro_http::Event::Data(bytes[..second].to_vec()));
    bench.wait("ponerse en marcha", |news| matches!(news, News::Ready(3 | 4)));
    bench.wait("quedarse sin nada", |news| matches!(news, News::Ready(1 | 2)));
    let stopped = bench.now();
    std::thread::sleep(Duration::from_millis(120));
    assert!(bench.now() - stopped < SECOND / 20, "esperando no avanza: de {stopped} a {}", bench.now());
    assert!(stopped > SECOND / 4 && stopped < SECOND * 6 / 10, "se ha parado en {stopped}");
    sink(faro_http::Event::Data(bytes[second..].to_vec()));
    sink(faro_http::Event::End);
    bench.wait("el final", |news| *news == News::Ended);
}

#[test]
fn lo_que_no_es_un_video_se_dice() {
    let mut bench = Bench::new("h264-final-mp4.txt");
    bench.wait("el fallo", |news| matches!(news, News::Failed(4, _)));
}

/// Los clips de `tests/video/clips.js`, que son de dos segundos.
fn fragments(name: &str) -> Vec<Vec<u8>> {
    let text =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/video/clips.js")).expect("está");
    let start = text.find(&format!("  {name}: '")).expect("está el clip") + name.len() + 5;
    let data = text[start..].split('\'').next().expect("se cierra");
    let bytes = crate::base64::decode(data.as_bytes()).expect("es base64");
    let mut cuts: Vec<usize> = bytes.windows(4).enumerate().filter(|(_, w)| w == b"moof").map(|(i, _)| i - 4).collect();
    cuts.insert(0, 0);
    cuts.push(bytes.len());
    cuts.windows(2).map(|cut| bytes[cut[0]..cut[1]].to_vec()).collect()
}

#[test]
fn se_cambia_de_calidad_sin_parar() {
    let (small, big) = (fragments("v1"), fragments("v2"));
    let player = Player::new(Arc::new(|| {}), false);
    let mut bench = Bench { player, news: Vec::new(), frames: 0, started: Instant::now() };
    let shared = bench.player.shared().clone();
    let placing = Placing { offset: 0, window: 0..Time::MAX / 4, is_sequence: false };
    let mut feed = Feed::default();
    // Lo pequeño entero, y encima, lo grande a partir del tercer trozo: tiene que sustituirlo.
    for part in small.iter().chain([&big[0]]).chain(&big[3..]) {
        feed.append(&shared, part, &placing).expect("va bien");
    }
    shared.change(|state| state.is_complete = true);
    assert_eq!(shared.lock().buffered().len(), 1, "{:?}", shared.lock().buffered());
    assert_eq!(shared.lock().lanes[super::VIDEO].as_ref().map(|lane| lane.tracks.len()), Some(2));
    bench.play(true);
    let (start, mut widths) = (Instant::now(), Vec::new());
    while !bench.news.contains(&News::Ended) && start.elapsed() < Duration::from_secs(5) {
        while let Some(news) = bench.player.next() {
            if news == News::Frame {
                widths.push(bench.player.size.map_or(0, |size| size.0));
            }
            bench.news.push(news);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(bench.news.contains(&News::Ended), "{:?}", bench.news);
    let small = widths.iter().take_while(|width| **width == 160).count();
    assert!(widths[small..].iter().all(|width| *width == 320), "{widths:?}");
    assert!((1..=20).contains(&small), "{small} pequeñas de {}", widths.len());
    // Con el equipo cargado se salta alguna, pero no se pierde ninguna.
    let state = shared.lock();
    let (seen, skipped) = (state.shown_frames, state.dropped_frames);
    assert_eq!(seen + skipped, 50, "{seen} vistas y {skipped} saltadas");
}

#[test]
fn quien_pone_la_imagen_no_pasa_por_la_pagina() {
    let mut bench = Bench::new("h264-final.mp4");
    bench.wait("la primera imagen", |news| *news == News::Frame);
    let picture: Arc<dyn faro_paint::Film> = bench.player.picture().expect("hay imagen");
    let screen = Screen::of(&picture).expect("es de un vídeo");
    let first = screen.latest().expect("hay imagen");
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    screen.watch(move || {
        count.fetch_add(1, Ordering::Relaxed);
    });

    bench.play(true);
    bench.wait("el final", |news| *news == News::Ended);
    let shown = bench.player.shared().lock().shown_frames as usize;
    assert!(shown > 10, "solo {shown}");
    // La primera ya estaba, y a la página no se le ha contado ninguna más.
    assert_eq!((seen.load(Ordering::Relaxed), bench.frames), (shown - 1, 1));
    let last = screen.latest().expect("hay imagen");
    assert!(!Arc::ptr_eq(&first, &last), "no ha cambiado");

    // Si encima hay controles, la página se entera también; y al dejar de mirar, vuelve a encargarse ella, empezando por la que hay.
    bench.player.shared().lock().is_followed = true;
    bench.player.seek(0);
    bench.wait("el salto", |news| *news == News::Seeked);
    assert_eq!((seen.load(Ordering::Relaxed), bench.frames), (shown, 2));
    screen.unwatch();
    bench.wait("la que hay", |news| *news == News::Frame);
    screen.unwatch();
    assert!(!bench.player.has_news(), "solo lo cuenta una vez");
}
