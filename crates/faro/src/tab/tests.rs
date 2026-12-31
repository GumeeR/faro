//! Pestañas de verdad, cada una en su hilo, con un servidor de mentira y sin ventana.

use std::sync::atomic::{AtomicUsize, Ordering};

use faro_http::{Served, Sighting};
use faro_web::Dialog;

use super::*;

/// Lo más que se espera a que pase algo.
const LIMIT: Duration = Duration::from_secs(12);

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
        let client = Client::builder().server(server).build();
        let shared = Arc::new(Shared::with(client, Profile::default()));
        let (sender, reports) = channel();
        let sender = Mutex::new(sender);
        let report: Reporter = Arc::new(move |report| {
            hear(&report);
            let _ = sender.lock().unwrap_or_else(PoisonError::into_inner).send(report);
        });
        let view = View { size: Size::new(400.0, 300.0), scale: 1.0, is_dark: false, is_calm: true };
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
        let (sender, reports) = channel();
        let sender = Mutex::new(sender);
        let report: Reporter = Arc::new(move |report| {
            let _ = sender.lock().unwrap_or_else(PoisonError::into_inner).send(report);
        });
        let view = View { size: Size::new(400.0, 300.0), scale: 1.0, is_dark: false, is_calm: true };
        self.tab = spawn(Start::Again(nap), view, true, self.shared.clone(), report);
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
    bench.tell(Command::Wheel(Point::new(20.0, 20.0), Point::new(0.0, 900.0), Modifiers::default()));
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
            let (is_film, is_paint, is_frame) = bench.wait(title, |_, report| {
                let is_frame = matches!(report, Report::Frame(..));
                Some((matches!(report, Report::Film), is_frame || matches!(report, Report::Films(..)), is_frame))
            });
            films += usize::from(is_film);
            paints += usize::from(is_paint);
            if is_frame {
                // La ventana devuelve el lienzo: sin él no se vuelve a pintar.
                bench.tell(Command::Presented(Sheet::blank()));
            }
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
    // Hasta que no se ha enseñado la página, las imágenes no van por su cuenta.
    bench.tell(Command::Presented(Sheet::blank()));
    bench.wait("que empiece", |_, report| is_film(report).then_some(()));
    bench.tell(Command::Show(false));
    bench.listen(SOON);
    // Nadie lo ve: como mucho prepara la primera de cada vuelta.
    let films = count(&bench.listen(SOON), is_film);
    assert!(films <= 2, "escondida: {films} imágenes");
    bench.tell(Command::Show(true));
    bench.tell(Command::Presented(Sheet::blank()));
    let seen = bench
        .wait("que vuelva", |_, report| if let Report::Frame(.., films) = report { Some(films.len()) } else { None });
    assert_eq!(seen, 1, "la ventana lo había olvidado");
    bench.wait("que siga", |_, report| is_film(report).then_some(()));
}
