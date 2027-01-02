//! Lo que se ve al deslizar, con la página, el pintor y los gestos de verdad. Aquí la ventana es la propia prueba.

use faro_window::Swipe;

use super::*;
use crate::shell::gestures::{Gestures, Step};

/// Una pestaña de verdad con quien hace de ventana: enseña lo que llega y mueve la rueda.
struct Viewer {
    bench: Bench,
    gestures: Gestures,
    frame: Option<Shown>,
    /// Cuándo ha llegado cada dibujo, y lo que se había bajado en él.
    frames: Vec<(Instant, f32)>,
    /// Dónde está el cursor de escribir en el último, en puntos.
    caret: Option<f32>,
    /// Lo que ha contestado la página cuando se le ha preguntado.
    reactions: Vec<Reaction>,
    /// Dónde está el ratón.
    at: Point,
}

/// Dónde está el ratón mientras no se diga otra cosa.
const HERE: Point = Point::new(60.0, 60.0);

impl Viewer {
    /// Abre una página y espera a que se quede quieta, con el ratón encima.
    fn open(body: &'static str) -> Viewer {
        let bench = Bench::open("https://a.es/", move |_| html(body));
        let (gestures, frame) = (Gestures::default(), None);
        let (frames, reactions) = (Vec::new(), Vec::new());
        let mut viewer = Viewer { bench, gestures, frame, frames, caret: None, reactions, at: HERE };
        viewer.until("https://a.es/", |state, _| (state.url == "https://a.es/" && !state.is_loading).then_some(()));
        viewer.bench.tell(Command::Mouse(HERE, Mouse::Move, Modifiers::default()));
        viewer.watch(SOON);
        viewer
    }

    fn show(&mut self, report: Report) {
        match report {
            Report::State(state) => self.bench.state = state,
            Report::Frame(Frame { shown, caret, depth, .. }) => {
                self.frames.push((Instant::now(), depth));
                self.caret = caret.map(|caret| caret.rect.y);
                self.frame = Some(shown);
            }
            Report::Wheeled(gesture, reaction) => {
                self.gestures.hear(gesture, reaction);
                self.reactions.push(reaction);
            }
            _ => {}
        }
    }

    /// Hace de ventana durante un rato.
    fn watch(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while let Ok(report) = self.bench.reports.recv_timeout(end.saturating_duration_since(Instant::now())) {
            self.show(report);
        }
    }

    /// Hace de ventana hasta que la pestaña cuente algo que interese.
    fn until<T>(&mut self, what: &str, mut pick: impl FnMut(&State, &Report) -> Option<T>) -> T {
        let end = Instant::now() + LIMIT;
        loop {
            let report = self.bench.reports.recv_timeout(end.saturating_duration_since(Instant::now()));
            let report = report.unwrap_or_else(|_| panic!("no llega: {what}. Lo último: {:?}", self.bench.state));
            let state = if let Report::State(state) = &report { state.clone() } else { self.bench.state.clone() };
            let found = pick(&state, &report);
            self.show(report);
            if let Some(found) = found {
                return found;
            }
        }
    }

    /// Un paso de los dedos.
    fn step(&mut self, swipe: Swipe, dy: f32) {
        self.turn(swipe, dy, dy / Wheel::NOTCH, false);
    }

    /// Una muesca de una rueda de las que van a saltos, de tantas líneas.
    fn notch(&mut self, lines: f32) {
        self.turn(Swipe::Notch, lines * Wheel::NOTCH, lines.signum(), true);
    }

    fn turn(&mut self, swipe: Swipe, dy: f32, notches: f32, is_smooth: bool) {
        let (delta, notches) = (Point::new(0.0, dy), Point::new(0.0, notches));
        let modifiers = Modifiers::default();
        let step = Step { at: self.at, delta, notches, is_smooth, modifiers, swipe, time: Instant::now() };
        self.gestures.step(1, &step, |_| Some((&self.bench.tab, Point::default())));
    }

    /// Desliza los dedos durante ese tiempo, sesenta veces por segundo. Devuelve lo que se ha pedido.
    fn swipe(&mut self, time: Duration, dy: f32) -> f32 {
        let (start, mut total) = (Instant::now(), 0.0);
        while start.elapsed() < time {
            self.step(if total == 0.0 { Swipe::Begin } else { Swipe::Move }, dy);
            total += dy;
            self.watch(Duration::from_millis(16));
        }
        self.step(Swipe::End, 0.0);
        // El último paso se ve con el refresco siguiente.
        self.watch(Duration::from_millis(34));
        total
    }

    fn depth(&self) -> f32 {
        self.frames.last().map_or(0.0, |(_, depth)| *depth)
    }

    /// Lo que dice la página de sí misma, cuando pueda.
    fn ask(&mut self, code: &str) -> String {
        self.bench.tell(Command::Evaluate(code.into()));
        self.until(code, |_, report| if let Report::Evaluated(text) = report { Some(text.clone()) } else { None })
            .expect("no falla")
    }
}

impl Viewer {
    /// Lo mismo que hace la ventana con un dibujo de una pestaña que se ve o que no: ver `Browser::hear`.
    fn hear(&mut self, report: Report, is_active: bool) {
        match report {
            Report::Frame(_) if !is_active => {}
            report => self.show(report),
        }
    }
}

#[test]
fn esconder_y_volver_muchas_veces_no_deja_al_pintor_esperando() {
    let mut viewer = Viewer::open(SPIN);
    // A ratos tan seguidos que lo dibujado llega cuando ya no se ve, o cuando se ha vuelto a ver.
    for round in 0..60_u64 {
        for is_active in [false, true] {
            viewer.bench.tell(Command::Show(is_active));
            if !is_active {
                viewer.frame = None;
            }
            let end = Instant::now() + Duration::from_millis(round * 7 % 23);
            while let Ok(report) = viewer.bench.reports.recv_timeout(end.saturating_duration_since(Instant::now())) {
                viewer.hear(report, is_active);
            }
        }
    }
    viewer.frames.clear();
    viewer.watch(SOON);
    assert!(viewer.frames.len() > 10, "se ha quedado en {} dibujos", viewer.frames.len());
}

#[test]
fn la_que_se_abre_detras_y_la_que_se_despierta_se_dibujan_al_mirarlas() {
    let mut viewer = Viewer::open(SPIN);
    // Dormida no se dibuja nada. Al despertar es otra, con su lienzo.
    viewer.frame = None;
    let nap = viewer.bench.sleep().expect("no hay nada que perder");
    viewer.bench.wake(nap);
    viewer.frames.clear();
    viewer.until("que se dibuje", |state, _| (state.title == "gira").then_some(()));
    viewer.watch(SOON);
    assert!(viewer.frames.len() > 10, "despierta: {} dibujos", viewer.frames.len());
    // Una que se abre detrás de la que se ve no ha dibujado nunca.
    let (sender, reports) = channel();
    let sender = Mutex::new(sender);
    let report: Reporter = Arc::new(move |report| {
        let _ = sender.lock().unwrap_or_else(PoisonError::into_inner).send(report);
    });
    let (view, url) = (
        View { size: Size::new(400.0, 300.0), scale: 1.0, taste: CALM, is_whole: false, is_covered: false },
        "https://a.es/",
    );
    let start = Start::At(Url::parse(url).expect("es una dirección"));
    viewer.bench.tab = spawn(start, view, false, viewer.bench.shared.clone(), report);
    (viewer.bench.reports, viewer.bench.state, viewer.frame) = (reports, State::default(), None);
    viewer.frames.clear();
    viewer.until("que cargue", |state, _| (state.title == "gira" && !state.is_loading).then_some(()));
    viewer.watch(SOON);
    assert_eq!(viewer.frames.len(), 0, "nadie la mira");
    viewer.bench.tell(Command::Show(true));
    viewer.watch(SOON);
    assert!(viewer.frames.len() > 10, "abierta detrás: {} dibujos", viewer.frames.len());
}

/// Al pulsar, la página se queda parada tres segundos.
const LONG: &str = "<title>larga</title><div style='height:9000px;background:linear-gradient(red, blue)'></div><script>
    onmousedown = () => {
        for (const start = performance.now(); performance.now() - start < 3000;);
        document.title = 'libre';
    };</script>";

#[test]
fn con_la_pagina_parada_se_sigue_bajando() {
    let mut viewer = Viewer::open(LONG);
    viewer.bench.click();
    viewer.watch(Duration::from_millis(100));
    viewer.frames.clear();
    let start = Instant::now();
    let total = viewer.swipe(Duration::from_millis(1800), 15.0);
    viewer.watch(Duration::from_millis(100));
    assert!(viewer.bench.state.title == "larga", "se ha soltado antes de tiempo: no se ha probado nada");
    let frames = std::mem::take(&mut viewer.frames);
    // Llegan sin parar, y cada uno más abajo que el anterior.
    assert!(frames.len() > 40, "{} dibujos", frames.len());
    assert!(frames.windows(2).all(|pair| pair[0].1 < pair[1].1), "{frames:?}");
    let times = std::iter::once(start).chain(frames.iter().map(|frame| frame.0));
    let gap = times.clone().zip(times.skip(1)).map(|(a, b)| b - a).max().expect("hay dos");
    assert!(gap < Duration::from_millis(300), "un hueco de {gap:?}");
    assert_eq!(frames.last().map(|frame| frame.1), Some(total));
    // Al soltarse, la página está donde se ve, y no hay que dibujar nada más.
    viewer.until("que se suelte", |state, _| (state.title == "libre").then_some(()));
    viewer.watch(SOON);
    assert_eq!(viewer.ask("String(scrollY)"), total.to_string());
    assert!(viewer.frames.iter().all(|frame| frame.1 == total), "ha dado un salto: {:?}", viewer.frames);
}

#[test]
fn un_clic_llega_con_todo_lo_deslizado_ya_hecho() {
    let mut viewer = Viewer::open(
        "<div style='height:9000px'></div><script>onmousedown = () => document.title = 'por ' + scrollY</script>",
    );
    for round in 1..=5 {
        for i in 0..7 {
            viewer.step(if i == 0 { Swipe::Begin } else { Swipe::Move }, 10.0);
        }
        viewer.bench.click();
        let title = format!("por {}", round * 70);
        viewer.until(&title, |state, _| (state.title == title).then_some(()));
        viewer.watch(Duration::from_millis(150));
    }
}

#[test]
fn si_la_pagina_se_queda_la_rueda_no_se_mueve_nada() {
    let mut viewer = Viewer::open(
        "<div style='height:9000px'></div><script>let n = 0; addEventListener('wheel', (e) => { n += e.deltaY; if (n < 95) e.preventDefault(); }, { passive: false })</script>",
    );
    for i in 0..6 {
        viewer.step(if i == 0 { Swipe::Begin } else { Swipe::Move }, 10.0);
        viewer.watch(Duration::from_millis(60));
    }
    assert_eq!((viewer.depth(), viewer.ask("scrollY + ' ' + n").as_str()), (0.0, "0 60"));
    assert!(viewer.reactions.iter().all(|reaction| *reaction == Reaction::Taken), "{:?}", viewer.reactions);
    // En cuanto deja pasar uno, el resto del gesto es de la ventana, y a la página solo se le cuenta.
    for _ in 0..10 {
        viewer.step(Swipe::Move, 10.0);
        viewer.watch(Duration::from_millis(60));
    }
    assert_eq!(viewer.reactions.iter().filter(|reaction| **reaction != Reaction::Taken).count(), 1);
    assert_eq!((viewer.depth(), viewer.ask("scrollY + ' ' + n").as_str()), (70.0, "70 160"));
}

/// Una función que deja la página parada los milisegundos que se le digan.
macro_rules! busy {
    ($body:literal) => {
        concat!(
            $body,
            "<script>function stop(ms) { for (const start = performance.now(); performance.now() - start < ms;); }</script>"
        )
    };
}

#[test]
fn solo_se_pregunta_encima_de_lo_que_escucha() {
    let mut viewer = Viewer::open(busy!(
        "<style>body{margin:0} #a{height:150px;background:teal}</style><div id=a></div><div style='height:5000px'></div><script>
        let n = 0; a.addEventListener('wheel', (e) => { n++; e.preventDefault(); }, { passive: false });</script>"
    ));
    viewer.bench.tell(Command::Run("stop(600)".into()));
    viewer.watch(Duration::from_millis(50));
    viewer.swipe(Duration::from_millis(150), 10.0);
    viewer.watch(SOON);
    assert_eq!((viewer.depth(), viewer.ask("n > 0").as_str()), (0.0, "true"), "encima espera a lo que diga");
    // La página no ha dicho nada de lo que hay más abajo, y no puede.
    viewer.bench.tell(Command::Run("n = 0; stop(1500)".into()));
    viewer.watch(Duration::from_millis(50));
    viewer.at = Point::new(60.0, 250.0);
    let total = viewer.swipe(Duration::from_millis(300), 10.0);
    assert_eq!(viewer.depth(), total, "fuera, no");
    assert_eq!(viewer.ask("scrollY + ' ' + n"), format!("{total} 0"));
}

#[test]
fn una_caja_de_dentro_tambien_se_mueve_con_la_pagina_parada() {
    let mut viewer = Viewer::open(
        "<div id=a style='height:200px;overflow:auto'><div style='height:900px;background:linear-gradient(red, blue)'></div></div><div style='height:3000px'></div><script>
        onmousedown = () => { for (const start = performance.now(); performance.now() - start < 1500;); };</script>",
    );
    viewer.bench.click();
    viewer.watch(Duration::from_millis(50));
    // Más de lo que da de sí: lo que sobra no mueve la página.
    viewer.swipe(Duration::from_millis(1000), 20.0);
    assert_eq!(viewer.depth(), 700.0);
    assert_eq!(viewer.ask("a.scrollTop + ' ' + scrollY"), "700 0");
    viewer.watch(SOON);
    viewer.swipe(Duration::from_millis(100), 20.0);
    viewer.watch(SOON);
    assert_eq!(viewer.ask("a.scrollTop + ' ' + (scrollY > 60)"), "700 true", "otro gesto sí");
}

#[test]
fn un_guion_puede_mover_la_pagina_a_la_vez_que_los_dedos() {
    let mut viewer = Viewer::open(
        "<div style='height:90000px'></div><script>let n = 0; function jump() { scrollBy(0, 1000); n += 1000; }</script>",
    );
    let mut total = 0.0;
    for _ in 0..5 {
        viewer.bench.tell(Command::Run("jump()".into()));
        total += viewer.swipe(Duration::from_millis(150), 10.0);
    }
    viewer.watch(SOON);
    let want = 5000.0 + total;
    assert_eq!(viewer.ask("String(scrollY)"), want.to_string());
    assert_eq!(viewer.depth(), want);
    // Nunca ha ido hacia atrás.
    assert!(viewer.frames.windows(2).all(|pair| pair[0].1 <= pair[1].1), "{:?}", viewer.frames);
}

#[test]
fn con_la_pagina_parada_se_busca_en_el_dibujo_lo_que_hay_bajo_el_raton() {
    let mut viewer = Viewer::open(busy!(
        "<style>body{margin:0} section{height:120px;overflow:auto} p{height:700px;margin:0;background:linear-gradient(red, blue)}</style>
        <section id=a><p></section><section id=b><p></section><div style='height:3000px'></div>"
    ));
    viewer.bench.tell(Command::Run("stop(1500)".into()));
    viewer.watch(Duration::from_millis(50));
    // La página solo ha contado lo que hay donde estaba el ratón, en la primera.
    viewer.at = Point::new(60.0, 180.0);
    viewer.swipe(Duration::from_millis(300), 5.0);
    let first = viewer.depth();
    assert!(first >= 50.0, "{first}");
    viewer.at = Point::new(60.0, 270.0);
    let total = viewer.swipe(Duration::from_millis(300), 5.0);
    assert_eq!(viewer.depth(), first + total, "todo ha pasado con la página parada");
    assert_eq!(viewer.ask("[a.scrollTop, b.scrollTop, scrollY].join(' ')"), format!("0 {first} {total}"));
}

#[test]
fn con_la_pagina_ampliada_tambien_se_sigue_bajando() {
    let mut viewer = Viewer::open(busy!("<div style='height:9000px;background:linear-gradient(red, blue)'></div>"));
    viewer.bench.tell(Command::Zoom(2.0));
    viewer.watch(SOON);
    viewer.bench.tell(Command::Run("stop(1000)".into()));
    viewer.watch(Duration::from_millis(50));
    viewer.frames.clear();
    let total = viewer.swipe(Duration::from_millis(500), 12.0);
    assert!(viewer.frames.len() > 10 && viewer.depth() == total, "{:?} de {total}", viewer.frames.last());
    assert_eq!(viewer.ask("String(scrollY)"), (total / 2.0).to_string(), "en píxeles de la página es la mitad");
    viewer.watch(SOON);
    assert_eq!(viewer.depth(), total, "ha dado un salto");
}

#[test]
fn ir_a_otra_pagina_a_mitad_de_un_gesto_no_mueve_la_nueva() {
    // Las dos son iguales, así que sus nodos también.
    let mut viewer = Viewer::open("<div style='height:9000px;background:linear-gradient(red, blue)'></div>");
    viewer.swipe(Duration::from_millis(150), 10.0);
    viewer.bench.tell(Command::Open(Url::parse("https://b.es/").expect("es una dirección")));
    let start = Instant::now();
    while start.elapsed() < SOON || viewer.bench.state.url != "https://b.es/" {
        viewer.step(Swipe::Coast, 10.0);
        viewer.watch(Duration::from_millis(5));
        assert!(start.elapsed() < LIMIT, "no llega: {:?}", viewer.bench.state);
    }
    viewer.step(Swipe::Rest, 0.0);
    assert_eq!(viewer.ask("location.host + ' ' + scrollY"), "b.es 0");
    viewer.watch(SOON);
    assert_eq!(viewer.depth(), 0.0);
    // El gesto siguiente ya es suyo.
    let total = viewer.swipe(Duration::from_millis(100), 10.0);
    viewer.watch(SOON);
    assert_eq!((viewer.depth(), viewer.ask("String(scrollY)")), (total, total.to_string()));
}

#[test]
fn el_cursor_de_escribir_se_mueve_con_su_caja_y_no_se_sale_de_ella() {
    let mut viewer = Viewer::open(busy!(
        "<style>body{margin:0} section{height:120px;overflow:auto;margin-top:20px}</style>
        <section><div style='height:30px'></div><input id=i><div style='height:900px'></div></section>"
    ));
    for what in [Mouse::Down { button: 0, clicks: 1 }, Mouse::Up { button: 0, clicks: 1 }] {
        viewer.bench.tell(Command::Mouse(HERE, what, Modifiers::default()));
    }
    viewer.watch(SOON);
    let start = viewer.caret.expect("se está escribiendo en el campo");
    viewer.bench.tell(Command::Run("stop(1500)".into()));
    viewer.watch(Duration::from_millis(50));
    viewer.step(Swipe::Begin, 15.0);
    viewer.watch(Duration::from_millis(100));
    assert_eq!(viewer.caret, Some(start - 15.0));
    // Por encima de la caja no se ve, aunque la página siga ahí.
    viewer.step(Swipe::Move, 60.0);
    viewer.watch(Duration::from_millis(100));
    assert_eq!((viewer.caret, viewer.depth()), (None, 75.0));
    viewer.step(Swipe::Move, -75.0);
    viewer.watch(Duration::from_millis(100));
    assert_eq!((viewer.caret, viewer.depth()), (Some(start), 0.0));
}

#[test]
fn con_una_animacion_a_la_vez_no_se_dibuja_el_doble() {
    let mut viewer = Viewer::open(
        "<div id=a style='position:fixed;width:90px;height:90px;background:red'></div><div style='height:90000px'></div><script>
        let n = 0; (function f() { a.style.left = n++ % 200 + 'px'; requestAnimationFrame(f); })()</script>",
    );
    viewer.swipe(Duration::from_millis(200), 10.0);
    viewer.frames.clear();
    let steps = viewer.swipe(Duration::from_secs(1), 10.0) / 10.0;
    let count = viewer.frames.len() as f32;
    assert!(count >= steps * 0.8 && count <= steps * 1.3, "{count} dibujos en {steps} pasos");
}

/// Lo que tarda en llegar una muesca, de sobra.
const ARRIVAL: Duration = Duration::from_millis(400);

#[test]
fn una_muesca_llega_poco_a_poco_aunque_la_pagina_este_parada() {
    let mut viewer = Viewer::open(busy!(
        "<div style='height:9000px;background:linear-gradient(red, blue)'></div><script>let all = [];
        addEventListener('wheel', (e) => all.push(e.deltaY, e.wheelDeltaY)); addEventListener('scroll', () => all.push(scrollY));</script>"
    ));
    for (round, is_busy) in [false, true].into_iter().enumerate() {
        if is_busy {
            viewer.bench.tell(Command::Run("all = []; stop(1200)".into()));
            viewer.watch(Duration::from_millis(50));
        }
        viewer.frames.clear();
        let top = round as f32 * 120.0;
        viewer.notch(3.0);
        viewer.watch(ARRIVAL);
        let depths: Vec<f32> = viewer.frames.iter().map(|frame| frame.1).collect();
        assert!(depths.len() > 6 && depths.windows(2).all(|pair| pair[0] < pair[1]), "{depths:?}");
        assert_eq!(depths.last(), Some(&(top + 120.0)));
        assert_eq!(viewer.ask("String(scrollY)"), (top + 120.0).to_string());
        // El `scroll` llega con el fotograma siguiente.
        viewer.watch(Duration::from_millis(100));
        let heard = viewer.ask("all.join()");
        assert!(heard.starts_with("120,-120,") && heard.ends_with(&format!(",{}", top + 120.0)), "{heard}");
        assert!(!is_busy || heard.split(',').count() == 3, "lo que pasó con la página parada se junta: {heard}");
    }
    viewer.frames.clear();
    viewer.watch(SOON);
    assert!(viewer.frames.len() <= 1, "ya no hay nada que dibujar: {:?}", viewer.frames);
}

#[test]
fn la_web_se_entera_de_cuando_se_deja_de_deslizar() {
    let mut viewer = Viewer::open(
        "<div style='height:9000px;background:linear-gradient(red, blue)'></div><script>let all = [];
        addEventListener('scrollend', () => all.push(scrollY));</script>",
    );
    for i in 0..5 {
        viewer.step(if i == 0 { Swipe::Begin } else { Swipe::Move }, 10.0);
        viewer.watch(Duration::from_millis(30));
    }
    viewer.watch(SOON);
    assert_eq!(viewer.ask("all.join()"), "", "los dedos siguen ahí");
    viewer.step(Swipe::End, 0.0);
    viewer.step(Swipe::Coast, 20.0);
    viewer.watch(SOON);
    assert_eq!(viewer.ask("all.join()"), "", "sigue la inercia");
    viewer.step(Swipe::Rest, 0.0);
    viewer.watch(Duration::from_millis(100));
    assert_eq!(viewer.ask("all.join()"), "70");
    // Sin inercia, al rato de levantarlos.
    viewer.step(Swipe::Begin, 10.0);
    viewer.step(Swipe::End, 0.0);
    viewer.watch(Duration::from_millis(300));
    assert_eq!(viewer.ask("all.join()"), "70,80");
    // Y una rueda de muescas, medio segundo después de la última.
    viewer.notch(1.0);
    viewer.watch(ARRIVAL);
    assert_eq!(viewer.ask("all.join()"), "70,80");
    viewer.watch(Duration::from_millis(300));
    assert_eq!(viewer.ask("all.join()"), "70,80,120");
}

#[test]
fn si_la_web_escucha_las_muescas_sin_quedarselas_llegan_igual() {
    let mut viewer = Viewer::open(
        "<div style='height:9000px;background:linear-gradient(red, blue)'></div><script>let n = 0;
        addEventListener('wheel', () => n++, { passive: false });</script>",
    );
    for gap in [0, 40, 100, 0, 250] {
        viewer.notch(2.0);
        viewer.watch(Duration::from_millis(gap));
    }
    viewer.watch(ARRIVAL);
    // La primera la mueve la página. Las demás, la ventana, sin esperar a que acabe aquella.
    assert!(matches!(viewer.reactions[0], Reaction::Moved(_)), "{:?}", viewer.reactions);
    assert_eq!((viewer.depth(), viewer.ask("scrollY + ' ' + (n > 1)").as_str()), (400.0, "400 true"));
    assert!(viewer.frames.windows(2).all(|pair| pair[0].1 <= pair[1].1), "ha ido hacia atrás: {:?}", viewer.frames);
}

#[test]
fn si_la_pagina_contesta_a_una_muesca_yendo_a_otro_sitio_va_alli() {
    let mut viewer = Viewer::open(
        "<div style='height:9000px;background:linear-gradient(red, blue)'></div><script>
        addEventListener('wheel', () => scrollTo({ top: 900, behavior: 'smooth' }));</script>",
    );
    let view = View { size: Size::new(400.0, 300.0), scale: 1.0, taste: LIVELY, is_whole: false, is_covered: false };
    viewer.bench.tell(Command::View(view));
    viewer.watch(SOON);
    viewer.notch(3.0);
    viewer.watch(Duration::from_millis(1500));
    assert_eq!((viewer.depth(), viewer.ask("String(scrollY)").as_str()), (900.0, "900"));
}

#[test]
fn con_muescas_dedos_y_guiones_a_la_vez_se_acaba_donde_dice_la_pagina() {
    let mut viewer = Viewer::open(busy!(
        "<div style='height:900000px;background:repeating-linear-gradient(red, blue 100px)'></div>"
    ));
    let (mut rng, mut total) = (faro_base::Rng::new(3), 0.0);
    for round in 0..40 {
        match rng.below(5) {
            0 | 1 => {
                let lines = 1.0 + rng.below(4) as f32;
                viewer.notch(lines);
                // Solo llega entera si nadie la para.
                viewer.watch(ARRIVAL);
                total += lines * 40.0;
            }
            2 => total += viewer.swipe(Duration::from_millis(60), 9.0),
            3 => {
                viewer.bench.tell(Command::Run("scrollBy(0, 300)".into()));
                total += 300.0;
            }
            _ => viewer.bench.tell(Command::Run("stop(90)".into())),
        }
        viewer.watch(Duration::from_millis(rng.below(30) as u64));
        if round % 8 == 7 {
            viewer.watch(ARRIVAL);
            assert_eq!((viewer.depth(), viewer.ask("String(scrollY)")), (total, total.to_string()), "vuelta {round}");
        }
    }
    // Y unas encima de otras, sin esperar a que lleguen.
    for _ in 0..30 {
        viewer.notch(2.0);
        viewer.watch(Duration::from_millis(rng.below(60) as u64));
        total += 80.0;
    }
    viewer.watch(ARRIVAL);
    assert_eq!((viewer.depth(), viewer.ask("String(scrollY)")), (total, total.to_string()));
    assert!(viewer.frames.windows(2).all(|pair| pair[0].1 <= pair[1].1), "ha ido hacia atrás: {:?}", viewer.frames);
}
