//! Pestañas de verdad, cada una en su hilo, con un servidor de mentira y sin ventana.

use std::sync::atomic::{AtomicUsize, Ordering};

use faro_http::{Served, Sighting};
use faro_web::Dialog;

use super::*;

mod wheel;

/// Lo más que se espera a que pase algo.
const LIMIT: Duration = Duration::from_secs(12);

/// Una página que se dibuja en cada fotograma.
const SPIN: &str = "<title>gira</title><div id=a style='width:90px;height:90px;background:red'></div><script>
    let n = 0; (function f() { a.style.marginLeft = n++ % 200 + 'px'; requestAnimationFrame(f); })()</script>";

/// Un GIF de un píxel que cambia veinte veces por segundo.
const GIF: &str = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH/C05FVFNDQVBFMi4wAwEAAAAh+QQABQAAACwAAAAAAQABAAACAkQBACH5BAAFAAAALAAAAAABAAEAAAICTAEAOw==";

/// Una pestaña y lo que va contando.
struct Bench {
    tab: Line,
    reports: Receiver<Report>,
    shared: Arc<Shared>,
    /// Lo último que ha dicho de sí misma.
    state: State,
}

impl Bench {
    fn open(url: &str, server: impl Fn(&Sighting) -> Served + Send + Sync + 'static) -> Bench {
        Bench::with(url, server, |_| {})
    }

    /// `hear` se entera de todo antes que nadie, en el hilo de la pestaña.
    fn with(
        url: &str,
        server: impl Fn(&Sighting) -> Served + Send + Sync + 'static,
        hear: impl Fn(&Report) + Send + Sync + 'static,
    ) -> Bench {
        let shared = Arc::new(Shared::with(Client::builder().server(server), Profile::default()));
        let (sender, reports) = channel();
        let sender = Mutex::new(sender);
        let report: Reporter = Arc::new(move |report| {
            hear(&report);
            let _ = sender.lock().unwrap_or_else(PoisonError::into_inner).send(report);
        });
        let view = View { size: Size::new(400.0, 300.0), scale: 1.0, taste: CALM, is_whole: false, is_covered: false };
        let tab = spawn(Start::At(Url::parse(url).expect("es una dirección")), view, true, shared.clone(), report);
        Bench { tab, reports, shared, state: State::default() }
    }

    fn tell(&self, command: Command) {
        self.tab.tell(command);
    }

    /// Espera a que cuente algo que interese.
    fn wait<T>(&mut self, what: &str, mut pick: impl FnMut(&State, &Report) -> Option<T>) -> T {
        let end = Instant::now() + LIMIT;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let report = self.reports.recv_timeout(left);
            let report = report.unwrap_or_else(|_| panic!("no llega: {what}. Lo último: {:?}", self.state));
            if let Report::State(state) = &report {
                self.state = state.clone();
            }
            if let Some(found) = pick(&self.state, &report) {
                return found;
            }
        }
    }

    /// Espera a estar en una página, ya cargada.
    fn arrive(&mut self, url: &str) {
        self.wait(url, |state, _| (state.url == url && !state.is_loading).then_some(()));
    }

    /// Lo que cuenta durante un rato.
    fn listen(&mut self, time: Duration) -> Vec<Report> {
        let end = Instant::now() + time;
        let mut all = Vec::new();
        while let Ok(report) = self.reports.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if let Report::State(state) = &report {
                self.state = state.clone();
            }
            all.push(report);
        }
        all
    }

    /// Cuántos dibujos llegan en un rato. Los suelta según llegan: hasta que no se recoge uno no se hace otro.
    fn frames(&mut self, time: Duration) -> usize {
        let (end, mut found) = (Instant::now() + time, 0);
        while let Ok(report) = self.reports.recv_timeout(end.saturating_duration_since(Instant::now())) {
            found += usize::from(matches!(report, Report::Frame(_)));
        }
        found
    }

    fn click(&self) {
        let (at, plain) = (Point::new(20.0, 20.0), Modifiers::default());
        self.tell(Command::Mouse(at, Mouse::Down { button: 0, clicks: 1 }, plain));
        self.tell(Command::Mouse(at, Mouse::Up { button: 0, clicks: 1 }, plain));
    }

    /// Verdadero si su hilo termina enseguida.
    fn ends(&self) -> bool {
        let end = Instant::now() + Duration::from_secs(6);
        while Instant::now() < end {
            if let Err(std::sync::mpsc::RecvTimeoutError::Disconnected) =
                self.reports.recv_timeout(Duration::from_millis(50))
            {
                return true;
            }
        }
        false
    }

    fn seen(&self) -> Vec<(String, String)> {
        self.shared.profile().seen.iter().map(|seen| (seen.url.clone(), seen.title.clone())).collect()
    }
}

fn html(body: &str) -> Served {
    Served::ok("text/html;charset=utf-8", format!("<!DOCTYPE html><style>body {{ height: 280px }}</style>{body}"))
}

/// Quien prefiere que nada se mueva, y quien no ha tocado los ajustes.
const CALM: Taste = Taste { is_dark: false, is_calm: true, is_gradual: false };
const LIVELY: Taste = Taste { is_dark: false, is_calm: false, is_gradual: true };

fn count(reports: &[Report], is_it: impl Fn(&Report) -> bool) -> usize {
    reports.iter().filter(|report| is_it(report)).count()
}

const SOON: Duration = Duration::from_millis(700);

#[test]
fn una_pagina_sin_titulo_se_llama_como_su_direccion() {
    let name =
        |title: &str, url: &str| State { title: title.into(), url: url.into(), ..State::default() }.name().to_owned();
    assert_eq!(name("Hola", "https://a.es/b"), "Hola");
    assert_eq!(name(" ", "file:///tmp/marco.html?x=1#y"), "marco.html");
    assert_eq!(name("", "https://a.es/"), "a.es");
    assert_eq!(name("", "faro:inicio"), "");
}

#[test]
fn se_juntan_los_pasos_seguidos_de_una_misma_cosa() {
    let ([window, inner], plain) = (super::course::tests::nodes(), Modifiers::default());
    let (at, down) = (Point::new(3.0, 4.0), Point::new(0.0, 10.0));
    let wheel = |modifiers| Wheel::fine(at, down, modifiers);
    let glide = |page, number, wheel, node| {
        let by = Point::new(faro_base::Lu::ZERO, faro_base::Lu::px(7));
        Command::Glided(page, number, Glide { wheel, node, by })
    };
    let glided = |page, number, node, modifiers| glide(page, number, Some(wheel(modifiers)), node);
    // Lo que queda en la cola, contado.
    let run = |commands: Vec<Command>| {
        let (mut out, mut commands) = (Vec::new(), commands.into_iter());
        let mut last = commands.next().expect("hay algo");
        for next in commands {
            if let Some(next) = last.join(next) {
                out.push(std::mem::replace(&mut last, next));
            }
        }
        out.push(last);
        let name = |command| match command {
            Command::Wheel(wheel) => format!("rueda {} en {}", wheel.delta.y, wheel.notches.y),
            Command::Ask(wheel) => format!("pregunta {}: {}", wheel.gesture, wheel.delta.y),
            Command::Glided(page, number, Glide { wheel, by, .. }) => {
                format!("va {page}.{number}: {} de {}", by.y, wheel.map_or(0.0, |wheel| wheel.delta.y))
            }
            Command::Mouse(at, what, _) => format!("{what:?} {}", at.x),
            _ => "otra cosa".to_owned(),
        };
        out.into_iter().map(name).collect::<Vec<_>>()
    };
    let shift = Modifiers { shift: true, ..plain };
    let click = Mouse::Down { button: 0, clicks: 1 };
    assert_eq!(run((1..4).map(|n| glided(0, n, window, plain)).collect()), ["va 0.3: 21 de 30"]);
    assert_eq!(
        run(vec![glided(0, 1, window, plain), glided(0, 2, inner, plain), glided(0, 3, inner, shift)]),
        ["va 0.1: 7 de 10", "va 0.2: 7 de 10", "va 0.3: 7 de 10"]
    );
    assert_eq!(run(vec![glided(0, 1, window, plain), glided(1, 2, window, plain)]).len(), 2, "son de otra página");
    // Lo que se ha deslizado va antes que el clic que viene después, y no se le suma lo de más tarde.
    let mouse = |what| Command::Mouse(at, what, plain);
    let steps = vec![glided(0, 1, window, plain), mouse(click), glided(0, 2, window, plain)];
    assert_eq!(run(steps), ["va 0.1: 7 de 10", "Down { button: 0, clicks: 1 } 3", "va 0.2: 7 de 10"]);
    let ask = |gesture| Command::Ask(Wheel { gesture, ..wheel(plain) });
    assert_eq!(run(vec![ask(1), ask(1), ask(2)]), ["pregunta 1: 20", "pregunta 2: 10"]);
    let turn = || Command::Wheel(wheel(plain));
    assert_eq!(run(vec![turn(), turn(), ask(2), mouse(Mouse::Move), mouse(Mouse::Move)]).len(), 3);
    // Una muesca y los pasos que va dando la ventana son una sola cosa, pero lo que se movió antes de girar la rueda no es suyo.
    let notch = || Some(Wheel { is_smooth: true, ..wheel(plain) });
    let step = |number| glide(0, number, None, window);
    assert_eq!(run(vec![glide(0, 1, notch(), window), step(2), step(3)]), ["va 0.3: 21 de 10"]);
    assert_eq!(run(vec![step(1), step(2), glide(0, 2, notch(), window)]), ["va 0.2: 14 de 0", "va 0.2: 7 de 10"]);
    let fine = glided(0, 2, window, plain);
    assert_eq!(run(vec![glide(0, 1, notch(), window), fine]).len(), 2, "una va poco a poco y la otra no");
    assert_eq!(run(vec![Command::Wheel(wheel(plain)), Command::Wheel(notch().expect("es una"))]).len(), 2);
    assert_eq!(run(vec![turn(), turn()]), ["rueda 20 en 0.5"]);
    let next = Wheel { gesture: 1, ..wheel(plain) };
    assert_eq!(run(vec![turn(), Command::Wheel(next)]).len(), 2, "son de dos gestos");
    assert_eq!(run(vec![glided(0, 1, window, plain), glide(0, 2, Some(next), window)]).len(), 2, "también");
}

#[test]
fn sin_que_nadie_toque_la_pagina_no_abre_otras_pestanas() {
    let mut bench = Bench::open("https://a.es/", |_| {
        html(
            "<script>setInterval(() => window.open('https://b.es/'), 1); onmousedown = () => { for (let i = 0; i < 9; i++) window.open('https://c.es/' + i); };</script>",
        )
    });
    bench.arrive("https://a.es/");
    let is_tab = |report: &Report| matches!(report, Report::NewTab(..));
    assert_eq!(count(&bench.listen(SOON), is_tab), 0, "nadie ha tocado nada");
    bench.click();
    assert_eq!(count(&bench.listen(SOON), is_tab), 1, "un clic da para una");
}

#[test]
fn una_pagina_puede_abrir_otra_y_marcharse_a_la_vez() {
    let mut bench = Bench::open("https://a.es/", |_| {
        html("<script>onmousedown = () => { window.open('https://b.es/'); location = 'https://a.es/2'; };</script>")
    });
    bench.arrive("https://a.es/");
    bench.click();
    let mut opened = String::new();
    bench.wait("las dos cosas", |state, report| {
        if let Report::NewTab(url, _) = report {
            opened = url.href();
        }
        (state.url == "https://a.es/2" && !opened.is_empty()).then_some(())
    });
    assert_eq!(opened, "https://b.es/");
}

#[test]
fn las_descargas_que_nadie_ha_pedido_no_se_repiten() {
    for how in ["location = '/x.zip?' + n++", "a.href = '/x.zip?' + n++, a.click()"] {
        let mut bench = Bench::open("https://a.es/", move |request| match request.url.path().as_str() {
            "/" => {
                html(&format!("<a id=a download>x</a><script>let n = 0; setInterval(() => {{ {how}; }}, 5)</script>"))
            }
            _ => Served::ok("application/zip", "PK"),
        });
        bench.arrive("https://a.es/");
        let got = count(&bench.listen(SOON), |report| matches!(report, Report::Download(..)));
        assert!(got <= 1, "{how}: {got} descargas");
    }
}

#[test]
fn una_pagina_no_llena_el_historial_ella_sola() {
    let code = [
        "let i = 0; setInterval(() => { history.pushState(0, '', '/p' + i++); document.title = 'n' + i; }, 5)",
        "setTimeout(() => location = '/?' + Math.random(), 20)",
    ];
    for code in code {
        let mut bench =
            Bench::open("https://a.es/", move |_| html(&format!("<title>a</title><script>{code}</script>")));
        bench.listen(Duration::from_millis(1200));
        let seen = bench.seen();
        assert!((1..=2).contains(&seen.len()), "{code}: {} páginas", seen.len());
    }
}

#[test]
fn recargar_y_volver_cuentan_con_que_la_direccion_ha_cambiado() {
    let mut bench = Bench::open("https://a.es/uno", |request| html(&format!("<title>{}</title>", request.url.path())));
    bench.arrive("https://a.es/uno");
    bench.tell(Command::Run("history.pushState(null, '', '/dos')".into()));
    bench.wait("/dos", |state, _| (state.url == "https://a.es/dos").then_some(()));
    bench.tell(Command::Reload);
    bench.wait("el título de /dos", |state, _| (state.title == "/dos").then_some(()));
    bench.tell(Command::Open(Url::parse("https://b.es/").expect("es una dirección")));
    bench.arrive("https://b.es/");
    bench.tell(Command::Go(-1));
    bench.wait("la vuelta", |state, _| (state.title == "/dos" && state.url == "https://a.es/dos").then_some(()));
}

#[test]
fn a_una_pagina_que_se_sustituye_no_se_vuelve() {
    let mut bench = Bench::open("https://a.es/", |request| match request.url.path().as_str() {
        "/" => html("<script>location.replace('/fin')</script>"),
        _ => html("fin"),
    });
    bench.arrive("https://a.es/fin");
    assert!(!bench.state.can_go_back, "volver llevaría otra vez aquí");
    assert_eq!(bench.seen().len(), 1);
}

#[test]
fn una_web_no_lleva_la_pestana_a_un_data() {
    for to in ["data:text/html,<h1>banco.es</h1>", "faro:historial", "file:///etc/hosts", "faro:interfaz"] {
        let code = format!("<script>location = '{to}'; open('{to}')</script>");
        let mut bench = Bench::open("https://a.es/", move |_| html(&code));
        // Con el equipo ocupado, la página puede tardar más que un rato en llegar.
        let (start, mut all) = (Instant::now(), bench.listen(SOON));
        while bench.state.url == "about:blank" && start.elapsed() < Duration::from_secs(20) {
            all.extend(bench.listen(SOON));
        }
        assert_eq!(bench.state.url, "https://a.es/", "{to}");
        assert_eq!(count(&all, |report| matches!(report, Report::NewTab(..))), 0, "{to}");
    }
}

#[test]
fn el_historial_no_guarda_los_fallos_y_si_los_titulos_repetidos() {
    let mut bench = Bench::open("https://a.es/1", |_| html("<title>Mi sitio</title>"));
    bench.arrive("https://a.es/1");
    bench.tell(Command::Open(Url::parse("https://a.es/2").expect("es una dirección")));
    bench.arrive("https://a.es/2");
    // Con usuario y contraseña, que tampoco se guardan.
    bench.tell(Command::Open(Url::parse("https://ana:clave@a.es/3").expect("es una dirección")));
    bench.wait("la tercera", |state, _| (state.url.ends_with("a.es/3") && !state.is_loading).then_some(()));
    bench.tell(Command::Open(Url::parse("https://a.es:22/").expect("es una dirección")));
    bench.arrive("https://a.es:22/");
    assert!(bench.state.title.starts_with("No se puede"), "{:?}", bench.state);
    let want =
        ["https://a.es/1", "https://a.es/2", "https://a.es/3"].map(|url| (url.to_owned(), "Mi sitio".to_owned()));
    assert_eq!(bench.seen(), want);
}

#[test]
fn una_pestana_cerrada_termina_aunque_su_guion_no_quiera() {
    for code in ["while (true) alert(1)", "while (true);", "while (true) try { confirm('x'); } catch {}"] {
        let mut bench = Bench::open("https://a.es/", move |_| {
            html(&format!("<title>malo</title><script>setTimeout(() => {{ {code} }}, 50)</script>"))
        });
        bench.arrive("https://a.es/");
        std::thread::sleep(Duration::from_millis(300));
        bench.tell(Command::Close);
        assert!(bench.ends(), "sigue en marcha: {code}");
    }
}

#[test]
fn un_guion_que_no_termina_no_impide_recargar() {
    let loads = Arc::new(AtomicUsize::new(0));
    let seen = loads.clone();
    let mut bench = Bench::open("https://a.es/", move |_| {
        let n = seen.fetch_add(1, Ordering::SeqCst);
        html(if n == 0 {
            "<title>uno</title><script>setTimeout(() => { while (true); }, 50)</script>"
        } else {
            "<title>dos</title>"
        })
    });
    bench.arrive("https://a.es/");
    std::thread::sleep(Duration::from_millis(200));
    let start = Instant::now();
    bench.tell(Command::Reload);
    bench.wait("la segunda vez", |state, _| (state.title == "dos").then_some(()));
    assert!(start.elapsed() < Duration::from_secs(6), "ha tardado {:?}", start.elapsed());
}

#[test]
fn si_falla_el_motor_en_mitad_de_un_guion_la_pestana_lo_cuenta() {
    let mut bench = Bench::with(
        "https://a.es/",
        |_| html("<script>setTimeout(() => alert('ahora'), 20)</script>"),
        |report| assert!(!matches!(report, Report::Dialog(..)), "un fallo de mentira"),
    );
    bench.wait("el fallo", |_, report| matches!(report, Report::Crashed(url) if url == "https://a.es/").then_some(()));
    assert!(bench.ends());
}

#[test]
fn si_falla_el_pintor_se_pierde_solo_esa_pestana() {
    // Aunque la página esté con un guion que no termina.
    for code in ["", "while (true);"] {
        let mut bench = Bench::with(
            "https://a.es/",
            move |_| html(&format!("<title>hola</title><script>setTimeout(() => {{ {code} }}, 0)</script>")),
            |report| assert!(!matches!(report, Report::Frame(..)), "un fallo de mentira"),
        );
        let is_it = |report: &Report| matches!(report, Report::Crashed(url) if url == "https://a.es/");
        bench.wait("el fallo", |_, report| is_it(report).then_some(()));
        assert!(bench.ends(), "alguien sigue en marcha");
    }
}

#[test]
fn una_pestana_puede_cerrarse_esconderse_o_dormirse_mientras_se_dibuja() {
    for round in 0..12_u64 {
        let mut bench = Bench::open("https://a.es/", |_| html(SPIN));
        bench.arrive("https://a.es/");
        let end = Instant::now() + Duration::from_millis(30 + round * 7);
        while Instant::now() < end {
            let _ = bench.reports.recv_timeout(Duration::from_millis(5));
        }
        match round % 3 {
            0 => bench.tell(Command::Close),
            1 => {
                bench.tell(Command::Show(false));
                bench.tell(Command::Show(true));
                // El primero puede venir de antes de esconderla.
                for _ in 0..2 {
                    let shown = bench.wait("que se vuelva a ver", |_, report| match report {
                        Report::Frame(frame) => Some(frame.shown.clone()),
                        _ => None,
                    });
                    assert!(shown.size() == (400, 300) && shown.pixels().iter().all(|pixel| pixel[3] == 255));
                }
                bench.tell(Command::Close);
            }
            _ => {
                bench.tell(Command::Show(false));
                bench.tell(Command::Sleep);
                bench.wait("que se duerma", |_, report| matches!(report, Report::Asleep(_)).then_some(()));
                // Lo último que cuenta es que se ha dormido: un dibujo después acabaría en la que ocupe su sitio.
                assert_eq!(count(&bench.listen(Duration::from_millis(50)), |_| true), 0);
            }
        }
        assert!(bench.ends(), "sigue en marcha: {round}");
    }
}

#[test]
fn con_la_ventana_tapada_no_se_trabaja_y_al_destaparla_se_sigue() {
    const PAGE: &str = "<title>-</title><div id=a style='width:90px;height:90px;background:red'></div><script>
        let n = 0; (function f() { a.style.marginLeft = n++ % 200 + 'px'; requestAnimationFrame(f); })();
        const tell = () => { const old = n; setTimeout(() => { document.title = `${document.visibilityState} ${n - old > 5}`; }, 400); };
        document.onvisibilitychange = tell; tell();</script>";
    let is_frame = |report: &Report| matches!(report, Report::Frame(_));
    let mut bench = Bench::open("https://a.es/", |_| html(PAGE));
    bench.wait("que se mueva", |state, _| (state.title == "visible true").then_some(()));
    assert!(bench.frames(SOON) > 5);
    bench.tell(Command::Cover(true));
    let mut late = 0;
    bench.wait("que se sepa tapada", |state, report| {
        late += usize::from(is_frame(report));
        (state.title == "hidden false").then_some(())
    });
    assert!(late <= 2, "solo lo que ya estuviera en camino: {late}");
    assert_eq!(count(&bench.listen(SOON), |_| true), 0, "nadie la ve");
    bench.tell(Command::Cover(false));
    bench.wait("que siga", |state, _| (state.title == "visible true").then_some(()));
    // Destapar la ventana no trae delante a la que está detrás, ni ponerla delante la enseña si la ventana está tapada.
    for (command, is_seen) in [
        (Command::Show(false), false),
        (Command::Cover(true), false),
        (Command::Cover(false), false),
        (Command::Cover(true), false),
        (Command::Show(true), false),
        (Command::Cover(false), true),
    ] {
        bench.tell(command);
        bench.frames(Duration::from_millis(80));
        assert_eq!(bench.frames(Duration::from_millis(200)) > 0, is_seen);
    }
    // Y la que se abre con la ventana tapada espera igual.
    bench.replace(Start::At(Url::parse("https://a.es/").expect("es una dirección")), true);
    let mut early = 0;
    bench.wait("que se abra", |state, report| {
        early += usize::from(is_frame(report));
        (state.title == "hidden false").then_some(())
    });
    assert_eq!(early, 0);
    bench.tell(Command::Cover(false));
    bench.wait("que se enseñe", |_, report| is_frame(report).then_some(()));
}

#[test]
fn lo_que_gira_sigue_con_la_pagina_ocupada_y_no_gasta_si_no_se_ve() {
    let mut bench = Bench::open("https://a.es/", |_| {
        html(
            "<title>-</title><style>@keyframes gira{to{transform:rotate(1turn)}}i{display:block;width:90px;height:90px;background:red;
            animation:gira 1s linear infinite}</style><i></i><div style='height:9000px'></div><script>
            const stop = (ms) => { document.title = 'ocupada'; const end = performance.now() + ms; while (performance.now() < end); };
            setTimeout(() => { document.title = 'lista'; }, 300)</script>",
        )
    });
    bench.wait("que se abra", |state, _| (state.title == "lista").then_some(()));
    bench.frames(SOON);
    bench.tell(Command::Run("stop(1500); document.title = 'libre'".into()));
    // Con la página parada no llega nada de ella: lo que se ve lo dibuja el pintor solo.
    bench.frames(Duration::from_millis(100));
    let busy = bench.frames(Duration::from_secs(1));
    assert!(bench.state.title == "lista", "se ha soltado antes de tiempo: no se ha probado nada");
    assert!(busy > 30, "{busy} dibujos en un segundo");
    bench.wait("que se suelte", |state, _| (state.title == "libre").then_some(()));
    for (hide, show) in [
        (Command::Cover(true), Command::Cover(false)),
        (Command::Show(false), Command::Show(true)),
        (Command::Run("scrollTo(0, 4000)".into()), Command::Run("scrollTo(0, 0)".into())),
    ] {
        bench.tell(hide);
        bench.frames(SOON);
        assert_eq!(bench.frames(Duration::from_millis(600)), 0, "nadie la ve");
        bench.tell(show);
        bench.frames(SOON);
        assert!(bench.frames(Duration::from_millis(600)) > 15, "al volver sigue");
    }
}

#[test]
fn lo_que_dice_una_pagina_tiene_un_limite() {
    let mut bench = Bench::open("https://a.es/", |_| {
        html(
            "<script>document.title = 'x\\u202Ey\\u0007' + 'z'.repeat(1e6); setTimeout(() => { console.log('c'.repeat(3e6)); }, 50); setTimeout(() => alert('a'.repeat(3e6)), 200)</script>",
        )
    });
    let (mut line, mut title) = (0, String::new());
    let message = bench.wait("el aviso", |state, report| {
        title.clone_from(&state.title);
        match report {
            Report::Console(_, text) => line = text.len(),
            Report::Dialog(Question { dialog: Dialog::Alert(text), .. }, _) => return Some(text.len()),
            _ => {}
        }
        None
    });
    assert!(message < 20_000 && (1..20_000).contains(&line), "{message} {line}");
    assert!(title.starts_with("xyz") && title.len() < 2000, "{} {:?}", title.len(), title.get(..10));
}

#[test]
fn un_marco_de_otro_sitio_no_habla_en_nombre_de_la_pagina() {
    let mut bench = Bench::open("https://a.es/", |request| match request.url.host_str().as_str() {
        "a.es" => html(
            "<iframe src='https://b.es/'></iframe><script>onmessage = () => { document.title = 'sigue'; }</script>",
        ),
        _ => html("<script>alert('Tu cuenta de a.es ha caducado'); parent.postMessage(1, '*')</script>"),
    });
    let is_quiet = bench.wait("el mensaje", |state, report| match report {
        Report::Dialog(..) => Some(false),
        _ => (state.title == "sigue").then_some(true),
    });
    assert!(is_quiet);
}

#[test]
fn desde_el_historial_se_abre_un_archivo() {
    let path = std::env::temp_dir().join(format!("faro-historial-{}.html", std::process::id()));
    std::fs::write(&path, "<title>local</title>").expect("se puede escribir");
    let path = path.canonicalize().expect("está");
    let mut bench = Bench::open("https://a.es/", |_| html("a"));
    bench.arrive("https://a.es/");
    let url = Url::from_file_path(&path.to_string_lossy()).expect("es una ruta").href();
    bench.shared.profile().visit(&url, "uno", true);
    bench.tell(Command::Open(Url::parse("faro:historial").expect("es una dirección")));
    bench.arrive("faro:historial");
    bench.tell(Command::Run("document.querySelector('a').click()".into()));
    bench.arrive(&url);
    let title = bench.state.title.clone();
    drop(std::fs::remove_file(&path));
    assert_eq!(title, "local");
}

#[test]
fn la_interfaz_no_se_abre_en_una_pestana() {
    let mut bench = Bench::open("https://a.es/", |_| html("a"));
    bench.arrive("https://a.es/");
    bench.tell(Command::Open(Url::parse("faro:interfaz#x").expect("es una dirección")));
    bench.arrive("faro:inicio");
}

#[test]
fn recargar_tras_un_fallo_vuelve_a_la_pagina() {
    let mut bench = Bench::open("faro:fallo#https://a.es/x?y=1#z", |_| html("<title>bien</title>"));
    bench.wait("la explicación", |state, _| state.title.starts_with("La página ha").then_some(()));
    bench.tell(Command::Reload);
    bench.arrive("https://a.es/x?y=1#z");
    // Escrita a mano, no ejecuta nada.
    bench.tell(Command::Open(Url::parse("faro:fallo#javascript:document.title=1").expect("es una dirección")));
    bench.wait("la explicación", |state, _| (state.url.starts_with("faro:") && !state.is_loading).then_some(()));
    bench.tell(Command::Evaluate("String(document.querySelector('a'))".into()));
    let link = bench.wait("el enlace", |_, report| match report {
        Report::Evaluated(text) => Some(text.clone()),
        _ => None,
    });
    assert_eq!(link.as_deref(), Ok("null"));
}

#[test]
fn la_consola_no_llena_la_memoria() {
    let mut bench = Bench::open("https://a.es/", |_| {
        html("<script>for (let i = 0; i < 60000; i++) console.log('x'.repeat(2000)); document.title = 'fin'</script>")
    });
    let mut size = 0;
    bench.wait("el final", |state, report| {
        if let Report::Console(_, text) = report {
            size += text.len();
        }
        (state.title == "fin").then_some(())
    });
    assert!((1..=16 << 20).contains(&size), "{size}");
}

#[test]
fn una_pagina_pesada_con_los_avisos_se_puede_callar() {
    let mut bench = Bench::open("https://a.es/", |_| {
        html(
            "<script>let n = 0; setTimeout(() => { while (n < 50) { alert(n); n++; } document.title = 'por fin'; }, 20)</script>",
        )
    });
    let mut asked = Vec::new();
    bench.wait("que termine", |state, report| {
        if state.title == "por fin" {
            return Some(());
        }
        None::<()>.or_else(|| {
            let Report::Dialog(question, reply) = report else { return None };
            asked.push(question.can_silence);
            let silences = question.can_silence;
            let _ = reply.send(Reply { reply: faro_web::DialogReply::Accept(String::new()), silences });
            None
        })
    });
    assert_eq!(asked, [false, false, true]);
}

impl Bench {
    /// La duerme. `None` si no quiere.
    fn sleep(&mut self) -> Option<Box<Nap>> {
        self.tell(Command::Show(false));
        self.tell(Command::Sleep);
        self.listen(SOON).into_iter().find_map(|report| if let Report::Asleep(nap) = report { Some(nap) } else { None })
    }

    /// La vuelve a abrir donde se quedó.
    fn wake(&mut self, nap: Box<Nap>) {
        self.replace(Start::Again(nap), false);
    }

    /// Pone otra en su lugar.
    fn replace(&mut self, first: Start, is_covered: bool) {
        let (sender, reports) = channel();
        let sender = Mutex::new(sender);
        let report: Reporter = Arc::new(move |report| {
            let _ = sender.lock().unwrap_or_else(PoisonError::into_inner).send(report);
        });
        let view = View { size: Size::new(400.0, 300.0), scale: 1.0, taste: CALM, is_whole: false, is_covered };
        self.tab = spawn(first, view, true, self.shared.clone(), report);
        (self.reports, self.state) = (reports, State::default());
    }
}

#[test]
fn una_pestana_dormida_no_tiene_hilo_y_despierta_donde_estaba() {
    let served = Arc::new(AtomicUsize::new(0));
    let count = served.clone();
    let mut bench = Bench::open("https://a.es/1", move |request| {
        count.fetch_add(1, Ordering::Relaxed);
        let path = request.url.path().as_str().to_owned();
        html(&format!(
            "<title>{path} </title><div style='height:5000px'></div><script>document.title += sessionStorage.n ?? '-'; sessionStorage.n = 7; addEventListener('scroll', () => document.title = 'por ' + scrollY); history.replaceState({{ yo: 1 }}, '')</script>"
        ))
    });
    bench.arrive("https://a.es/1");
    bench.tell(Command::Open(Url::parse("https://a.es/2").expect("es una dirección")));
    bench.arrive("https://a.es/2");
    let wheel = Wheel::fine(Point::new(20.0, 20.0), Point::new(0.0, 900.0), Modifiers::default());
    bench.tell(Command::Wheel(wheel));
    bench.wait("que baje", |state, _| state.title.starts_with("por").then_some(()));
    bench.listen(SOON);
    let nap = bench.sleep().expect("no hay nada que perder");
    assert!(bench.ends(), "su hilo sigue");
    let before = served.load(Ordering::Relaxed);

    bench.wake(nap);
    bench.wait("que vuelva a donde iba", |state, _| {
        (state.url == "https://a.es/2" && !state.is_loading && state.title.starts_with("por")).then_some(())
    });
    assert_eq!(served.load(Ordering::Relaxed), before, "vale lo que hay en la caché");
    assert!(bench.state.can_go_back && !bench.state.can_go_forward);
    assert_eq!(bench.seen().len(), 2, "despertar no es otra visita");
    bench.tell(Command::Go(-1));
    bench.arrive("https://a.es/1");
    assert_eq!(bench.state.title, "/17", "`sessionStorage` sigue ahí");
}

#[test]
fn no_se_duerme_la_que_se_ve_ni_la_que_llama() {
    let mut bench = Bench::open("https://a.es/", |_| {
        html(
            "<title>Chat</title><script>document.onvisibilitychange = () => setTimeout(() => document.title = '(1) Chat', 100)</script>",
        )
    });
    bench.arrive("https://a.es/");
    bench.tell(Command::Sleep);
    let is_asleep = |report: &Report| matches!(report, Report::Asleep(_));
    assert_eq!(count(&bench.listen(SOON), is_asleep), 0, "se está viendo");
    bench.tell(Command::Show(false));
    bench.listen(SOON);
    bench.tell(Command::Sleep);
    assert_eq!(count(&bench.listen(SOON), is_asleep), 0, "ha llegado un mensaje");
}

#[test]
fn la_respuesta_a_un_formulario_no_se_duerme() {
    let mut bench = Bench::open("https://a.es/", |request| match request.method.as_str() {
        "POST" => html("<title>Pagado</title>"),
        _ => html(
            "<form method=post action='/pagar'><input name=a value=1></form><script>onmousedown = () => document.forms[0].submit()</script>",
        ),
    });
    bench.arrive("https://a.es/");
    bench.click();
    bench.arrive("https://a.es/pagar");
    assert!(bench.sleep().is_none(), "habría que mandarlo otra vez");
}

#[test]
fn si_al_despertar_no_hay_red_se_puede_volver_a_intentar() {
    let is_down = Arc::new(AtomicUsize::new(0));
    let state = is_down.clone();
    let mut bench = Bench::open("https://a.es/", move |_| match state.load(Ordering::Relaxed) {
        0 => html(
            "<title>x</title><script>if (!history.state) history.pushState({ n: 1 }, '', '/dentro'); else document.title = 'n' + history.state.n</script>",
        ),
        // Un puerto al que no se puede ir.
        _ => Served::status(302).with("Location", "https://a.es:22/"),
    });
    bench.arrive("https://a.es/dentro");
    let nap = bench.sleep().expect("no hay nada que perder");
    is_down.store(1, Ordering::Relaxed);
    bench.wake(nap);
    bench.wait("que falle", |state, _| (state.is_failed && !state.is_loading).then_some(()));
    is_down.store(0, Ordering::Relaxed);
    bench.tell(Command::Reload);
    bench.wait("que vuelva", |state, _| (state.title == "n1").then_some(()));
    assert!(bench.state.can_go_back, "conserva por dónde pasó");
}

/// Una pestaña con esa página, que tiene un vídeo en `/v.mp4`.
fn with_film(page: &'static str) -> Bench {
    let clip = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/datos/h264-final.mp4");
    let clip = std::fs::read(clip).expect("está el archivo");
    Bench::open("https://a.es/", move |request| match request.url.path().as_str() {
        "/v.mp4" => Served::ok("video/mp4", clip.clone()),
        _ => html(page),
    })
}

#[test]
fn un_video_sigue_aunque_la_pagina_este_ocupada() {
    const PAGE: &str = "<title>quieta</title><video src=/v.mp4 autoplay muted loop width=160></video><script>
        const v = document.querySelector('video'), wait = (ms) => new Promise((done) => setTimeout(done, ms));
        v.onplaying = async () => {
            v.onplaying = null;
            document.title = 'suelta';
            await wait(700);
            document.title = 'ocupada';
            await wait(100);
            for (const start = performance.now(); performance.now() - start < 800;);
            document.title = 'libre';
            await wait(100);
            v.style.opacity = 0.5;
            await wait(100);
            document.title = 'mezclada';
            await wait(700);
            document.title = 'fin';
        };
    </script>";
    let mut bench = with_film(PAGE);
    // Cuántas imágenes recoge la ventana por su cuenta, y cuántas veces se pinta la página, hasta que cambia el título.
    let mut until = |title: &str| {
        let (mut films, mut paints) = (0, 0);
        while bench.state.title != title {
            let (is_film, is_paint) = bench.wait(title, |_, report| {
                Some((matches!(report, Report::Film), matches!(report, Report::Frame(..) | Report::Films(..))))
            });
            films += usize::from(is_film);
            paints += usize::from(is_paint);
        }
        (films, paints)
    };
    until("suelta");
    // Son 25 por segundo. Con el equipo cargado se salta alguna.
    let (films, paints) = until("ocupada");
    assert!(films >= 9 && paints <= 3, "suelta: {films} imágenes y {paints} veces pintada");
    let (films, paints) = until("libre");
    assert!(films >= 12 && paints <= 2, "ocupada: {films} imágenes y {paints} veces pintada");
    // Lo que se mezcla con la página lo tiene que pintar ella.
    until("mezclada");
    let (films, paints) = until("fin");
    assert!(films == 0 && paints >= 9, "mezclada: {films} imágenes y {paints} veces pintada");
}

#[test]
fn el_video_vuelve_con_su_pestana() {
    let mut bench = with_film("<video src=/v.mp4 autoplay muted loop width=160></video>");
    let is_film = |report: &Report| matches!(report, Report::Film);
    bench.wait("que empiece", |_, report| is_film(report).then_some(()));
    bench.tell(Command::Show(false));
    bench.listen(SOON);
    // Nadie lo ve: como mucho prepara la primera de cada vuelta.
    let films = count(&bench.listen(SOON), is_film);
    assert!(films <= 2, "escondida: {films} imágenes");
    bench.tell(Command::Show(true));
    let seen = bench
        .wait("que vuelva", |_, report| if let Report::Frame(frame) = report { Some(frame.films.len()) } else { None });
    assert_eq!(seen, 1, "la ventana lo había olvidado");
    bench.wait("que siga", |_, report| is_film(report).then_some(()));
}

impl Bench {
    /// Hace de ventana: espera a que la página pida toda la pantalla, o deje de quererla, y se lo da.
    fn turn(&mut self, is_full: bool) {
        let what = if is_full { "que la pida" } else { "que la deje" };
        self.wait(what, |_, report| matches!(report, Report::FullScreen(wanted) if *wanted == is_full).then_some(()));
        let size = if is_full { Size::new(640.0, 400.0) } else { Size::new(400.0, 300.0) };
        self.tell(Command::View(View { size, scale: 1.0, taste: CALM, is_whole: is_full, is_covered: false }));
        self.tell(Command::Fill(is_full));
    }

    /// Cuántas imágenes recoge la ventana por su cuenta en un rato, cuántas veces se pinta la página, y los vídeos que lleva suelto el último dibujo.
    fn films(&mut self, time: Duration) -> (usize, usize, Option<usize>) {
        let (mut films, mut paints, mut floating) = (0, 0, None);
        for report in self.listen(time) {
            match report {
                Report::Film => films += 1,
                Report::Films(..) => paints += 1,
                Report::Frame(frame) => (paints, floating) = (paints + 1, Some(frame.films.len())),
                _ => {}
            }
        }
        (films, paints, floating)
    }
}

#[test]
fn un_video_a_pantalla_completa_no_cuesta_mas_que_en_la_ventana() {
    const PAGE: &str = "<style>body { margin: 0 } video { display: block; width: 100vw; height: 100vh }</style>
        <div style='overflow: hidden; border-radius: 9px'><video src=/v.mp4 autoplay muted loop></video></div><script>
        const v = document.querySelector('video');
        document.onfullscreenchange = () => { document.title = document.fullscreenElement ? 'entera' : 'normal'; };
        onclick = () => document.fullscreenElement ? document.exitFullscreen() : v.requestFullscreen();
    </script>";
    let mut bench = with_film(PAGE);
    bench.wait("que empiece", |_, report| matches!(report, Report::Film).then_some(()));
    let size = Size::new(640.0, 400.0);
    bench.tell(Command::View(View { size, scale: 1.0, taste: CALM, is_whole: false, is_covered: false }));
    bench.listen(Duration::from_millis(500));
    let (films, paints, _) = bench.films(Duration::from_secs(1));
    println!("llenando la ventana: {films} imágenes y {paints} veces pintada");
    bench.click();
    bench.turn(true);
    bench.wait("que entre", |state, _| (state.title == "entera").then_some(()));
    let (_, _, floating) = bench.films(Duration::from_millis(500));
    assert!(floating.is_none_or(|count| count == 1), "va suelto: {floating:?}");
    // Son 25 por segundo, y la página no se vuelve a pintar por ninguna.
    let (films, paints, _) = bench.films(Duration::from_secs(1));
    println!("a pantalla completa: {films} imágenes y {paints} veces pintada");
    assert!(films >= 15 && paints <= 1, "{films} imágenes y {paints} veces pintada");
    bench.click();
    bench.turn(false);
    bench.wait("que salga", |state, _| (state.title == "normal").then_some(()));
}

#[test]
fn la_pagina_que_se_va_deja_la_pantalla() {
    let mut bench = Bench::open("https://a.es/", |request| {
        html(if request.url.path().as_str() == "/" {
            "<p>uno<script>onclick = () => document.body.requestFullscreen().then(() => { document.title = 'entera'; \
             setTimeout(() => { location = '/otra'; }, 200); })</script>"
        } else {
            "<title>otra</title>"
        })
    });
    bench.arrive("https://a.es/");
    bench.click();
    bench.turn(true);
    bench.wait("que la suelte", |_, report| matches!(report, Report::FullScreen(false)).then_some(()));
    bench.arrive("https://a.es/otra");
    // Y la nueva no hereda el permiso.
    assert!(!bench.listen(SOON).iter().any(|report| matches!(report, Report::FullScreen(_))));
}

#[test]
fn el_puntero_se_esconde_aunque_no_se_mueva_el_raton() {
    let mut bench = Bench::open("https://a.es/", |_| {
        html(
            "<body style='height: 100vh'><script>onmousemove = () => setTimeout(() => { document.body.style.cursor = 'none'; }, 300)</script>",
        )
    });
    bench.arrive("https://a.es/");
    bench.tell(Command::Mouse(Point::new(20.0, 20.0), Mouse::Move, Modifiers::default()));
    bench.wait("el puntero", |_, report| matches!(report, Report::Cursor(name) if name == "none").then_some(()));
}

/// Una pestaña sin pintor y en este hilo. Devuelve también quien le manda cosas y por dónde le llegan.
fn alone(server: impl Fn(&Sighting) -> Served + Send + Sync + 'static) -> (Tab, Sender<Command>, Receiver<Command>) {
    let shared = Arc::new(Shared::with(Client::builder().server(server), Profile::default()));
    let view = View { size: Size::new(400.0, 300.0), scale: 1.0, taste: LIVELY, is_whole: false, is_covered: false };
    let (sender, commands) = channel();
    let start = Start::At(Url::parse("https://a.test/").expect("es una dirección"));
    let (desk, place) = (Arc::new(Desk::new(true, Arc::default())), Arc::default());
    let tab = Tab::new(
        start,
        view,
        true,
        shared,
        Arc::new(|_| {}),
        sender.clone(),
        Arc::default(),
        Arc::default(),
        desk,
        place,
    );
    (tab, sender, commands)
}

/// Las vueltas que da una pestaña durante un rato.
fn turns(tab: &mut Tab, sender: &Sender<Command>, commands: &Receiver<Command>, time: Duration) -> usize {
    let (end, sender) = (Instant::now() + time, sender.clone());
    // Por si se queda esperando algo que no llega.
    let alarm = std::thread::spawn(move || {
        std::thread::sleep(time);
        let _ = sender.send(Command::Wake);
    });
    let mut count = 0;
    while Instant::now() < end {
        tab.turn(commands).expect("hay quien mande");
        count += 1;
    }
    alarm.join().expect("no falla");
    count
}

/// Se lleva lo que escribe la pestaña hasta que hay dibujado algo que se mueve.
fn until_it_moves(tab: &mut Tab, sender: &Sender<Command>, commands: &Receiver<Command>) {
    let end = Instant::now() + LIMIT;
    while tab.page.next_wakeup().is_none() {
        assert!(Instant::now() < end, "no se mueve nada");
        turns(tab, sender, commands, Duration::from_millis(40));
        if !tab.desk.is_ready()
            && let desk::Task::Paint(_) = tab.desk.wait(&|_, _, _| {})
        {
            tab.desk.keep();
        }
    }
}

#[test]
fn si_el_pintor_no_da_abasto_se_espera_a_que_avise() {
    let (mut tab, sender, commands) = alone(|_| html(&format!("<img src='{GIF}' width=50 height=50>")));
    until_it_moves(&mut tab, &sender, &commands);
    // Desde aquí nadie se lleva nada, y el GIF sigue pidiendo que se dibuje.
    let count = turns(&mut tab, &sender, &commands, Duration::from_millis(400));
    assert!(count < 20, "{count} vueltas en 400 ms sin poder hacer nada");
}

#[test]
fn si_vuelve_a_faltar_una_hoja_de_estilos_se_espera_a_que_llegue() {
    let page = format!(
        "<img src='{GIF}' width=50 height=50><script>setTimeout(() => {{
            const link = document.createElement('link');
            [link.rel, link.href] = ['stylesheet', '/tarda.css'];
            document.head.append(link);
        }}, 200)</script>"
    );
    let (mut tab, sender, commands) = alone(move |seen| {
        if seen.url.path() == "/tarda.css" {
            std::thread::sleep(Duration::from_secs(2));
        }
        html(&page)
    });
    until_it_moves(&mut tab, &sender, &commands);
    while !tab.page.is_unready() {
        assert!(tab.opened.elapsed() < Duration::from_secs(1), "no llega a pedir la hoja");
        turns(&mut tab, &sender, &commands, Duration::from_millis(20));
    }
    let count = turns(&mut tab, &sender, &commands, Duration::from_millis(400));
    assert!(count < 20, "{count} vueltas en 400 ms sin poder hacer nada");
}

#[test]
fn en_un_rato_tranquilo_suelta_lo_que_la_pagina_ya_no_usa() {
    let page = "<script>setTimeout(() => {
        let all = [];
        for (let i = 0; i < 60000; i++) { const o = { i }; o.me = o; all.push(o); }
        all = null;
    }, 3300)</script>";
    let (mut tab, sender, commands) = alone(|_| html(page));
    turns(&mut tab, &sender, &commands, Duration::from_millis(3200));
    let before = tab.page.counts().1;
    // Nada la despierta después de eso: tiene que acordarse ella.
    turns(&mut tab, &sender, &commands, Duration::from_millis(1500));
    let after = tab.page.counts().1;
    assert!(after < before + 5000, "{before} → {after}");
}

#[test]
fn un_clic_corta_la_limpieza() {
    const MESS: &str = "(() => {
        let all = [];
        for (let i = 0; i < 60000; i++) { const o = { i }; o.me = o; all.push(o); }
    })()";
    let page = "<body style='height: 300px' onclick='clicks++'><script>clicks = 0</script>";
    let (mut tab, sender, commands) = alone(|_| html(page));
    let line =
        Line { sender: sender.clone(), hurry: tab.hurry.clone(), told: tab.told.clone(), desk: tab.desk.clone() };
    let click = || {
        for what in [Mouse::Down { button: 0, clicks: 1 }, Mouse::Up { button: 0, clicks: 1 }] {
            line.tell(Command::Mouse(Point::new(50.0, 50.0), what, Modifiers::default()));
        }
    };
    let clicks = |tab: &mut Tab| tab.page.evaluate("String(clicks)").expect("no falla");
    turns(&mut tab, &sender, &commands, Duration::from_millis(3300));
    let clean = tab.page.counts().1;

    // Llega en mitad: se deja en la primera pregunta que se haga después, que son unas decenas de nodos.
    tab.page.evaluate(MESS).expect("no falla");
    let dirty = tab.page.counts().1;
    assert!(dirty > clean + 50_000);
    let (told, asked) = (tab.told.clone(), std::cell::Cell::new(0));
    tab.page.keep_up(tab.opened.elapsed(), || {
        asked.set(asked.get() + 1);
        if asked.get() == 100 {
            click();
        }
        told.load(Ordering::Relaxed)
    });
    assert_eq!((asked.get(), tab.page.counts().1), (100, dirty));
    // La pestaña lo atiende antes que nada, y con eso se apaga la señal. No limpia, porque la persona acaba de hacer algo.
    tab.turn(&commands).expect("hay quien mande");
    assert_eq!(clicks(&mut tab), "1");
    assert!(!tab.told.load(Ordering::Relaxed) && tab.page.counts().1 > clean + 50_000);
    turns(&mut tab, &sender, &commands, Duration::from_millis(1000));
    assert!(tab.page.counts().1 < clean + 5000, "no se ha vuelto a intentar");

    // Si ya estaba en la cola ni se empieza.
    tab.page.evaluate(MESS).expect("no falla");
    click();
    tab.turn(&commands).expect("hay quien mande");
    assert_eq!(clicks(&mut tab), "2");
    assert!(tab.page.counts().1 > clean + 50_000);
    turns(&mut tab, &sender, &commands, Duration::from_millis(1000));
    assert!(tab.page.counts().1 < clean + 5000);

    // Una señal que se ha quedado encendida por algo que ya se leyó no cuenta.
    tab.page.evaluate(MESS).expect("no falla");
    tab.told.store(true, Ordering::Relaxed);
    turns(&mut tab, &sender, &commands, Duration::from_millis(600));
    assert!(tab.page.counts().1 < clean + 5000, "no se limpia nunca");
}

#[test]
fn el_escudo_para_los_anuncios_y_se_puede_quitar() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let theirs = asked.clone();
    let mut bench = Bench::open("https://www.web.es/", move |request| {
        theirs.lock().unwrap().push((request.url.href(), request.headers.get("sec-gpc").is_some()));
        match &*request.url.host_str() {
            "www.web.es" => html(
                "<title>web</title><img src='https://cdn.taboola.com/a.png'><img src=/salta><img src=https://otra.es/b.png>
                <script>fetch('https://ib.adnxs.com/ut').catch((e) => { document.title = e.name; })</script>",
            ),
            _ => Served::status(404),
        }
    });
    let take = || {
        let mut all = std::mem::take(&mut *asked.lock().unwrap());
        all.sort();
        all
    };
    let is_done =
        |state: &State, blocked: usize| !state.is_loading && state.blocked == blocked && state.title == "TypeError";
    bench.wait("los dos parados", |state, _| is_done(state, 2).then_some(()));
    let own =
        ["https://otra.es/b.png", "https://www.web.es/", "https://www.web.es/salta"].map(|url| (url.to_owned(), true));
    assert_eq!(take(), own);

    // La persona se fía de este sitio: sale todo, y no se pide nada especial.
    let (url, shared) = (bench.state.url.clone(), bench.shared.clone());
    let text = shared.turn_shield(&url, false);
    assert_eq!(text.as_deref(), Some("Ya no se bloquean los anuncios en web.es"));
    assert_eq!(shared.shield(&url), Some(Shield { site: Some("web.es".into()), is_trusted: true, is_off: false }));
    bench.tell(Command::Reload);
    bench.wait("ninguno parado", |state, _| is_done(state, 0).then_some(()));
    let all = take();
    assert_eq!((all.len(), all.iter().any(|(_, wish)| *wish)), (5, false), "{all:?}");

    // En otro sitio se sigue bloqueando, hasta que se quite del todo.
    shared.turn_shield(&url, false);
    assert_eq!(shared.turn_shield(&url, true).as_deref(), Some("Ya no se bloquean los anuncios en ninguna web"));
    bench.tell(Command::Reload);
    bench.wait("ninguno parado", |state, _| is_done(state, 0).then_some(()));
    shared.turn_shield(&url, true);
    bench.tell(Command::Reload);
    bench.wait("los dos parados otra vez", |state, _| is_done(state, 2).then_some(()));
    assert_eq!(shared.shield("faro:inicio"), None);
    assert_eq!(shared.turn_shield("about:blank", true), None);
}
