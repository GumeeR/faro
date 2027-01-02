//! Una página que no para deja que se dibuje y que pase todo lo demás.
//!
//! Aquí el reloj es de verdad: lo que se mira es que, con tareas que tardan, nada se quede esperando. Cuántas veces pasa cada cosa depende del equipo.

mod comun;

use std::rc::Rc;
use std::time::{Duration, Instant};

use faro_base::Size;
use faro_url::Url;
use faro_web::{Answer, Options, Page};

use comun::{Shared, Web, spacious};

/// Lo que usan todas: gastar un rato, y una cuenta por cada clase de cosa.
const START: &str = "<!DOCTYPE html><script>
    const spend = (ms) => { const from = performance.now(); while (performance.now() - from < ms); };
    const n = new Proxy({}, { get: (all, key) => all[key] ?? 0 });
    (function f() { n.frame++; requestAnimationFrame(f); })();
</script>";

fn open(web: &Rc<Web>, body: &str, is_live: bool) -> Page {
    let url = Url::parse("https://a.es/").expect("es una dirección");
    let mut answer = Answer::local(url, Some("text/html"), format!("{START}{body}").into_bytes());
    answer.charset = Some("utf-8".into());
    let options = Options { is_live, ..Options::new(Size::new(400.0, 300.0)) };
    Page::open(&answer, Rc::new(Shared(web.clone())), options)
}

/// Abre una página y la deja vivir un rato, como lo hace una pestaña.
fn live(web: &Rc<Web>, body: &str, time: Duration) -> Page {
    live_until(web, body, time, |_| true)
}

/// Lo mismo, y si aún no ha pasado lo que se espera, otro rato igual: con el equipo ocupado en otras cosas, todo tarda más. Hasta diez.
fn live_until(web: &Rc<Web>, body: &str, time: Duration, is_done: impl Fn(&mut Page) -> bool) -> Page {
    let mut page = open(web, body, true);
    let start = Instant::now();
    for turn in 1..=10 {
        while start.elapsed() < time * turn {
            page.advance(start.elapsed());
            let wait = page.next_wakeup().map_or(Duration::MAX, |at| at.saturating_sub(start.elapsed()));
            std::thread::sleep(wait.min(Duration::from_millis(5)));
        }
        if is_done(&mut page) {
            break;
        }
    }
    page
}

/// Lo que da cada una de unas expresiones, que son números.
fn counts<const N: usize>(page: &mut Page, names: [&str; N]) -> [f64; N] {
    names.map(|name| {
        let value = page.evaluate(name).expect("no falla");
        value.parse().unwrap_or_else(|_| panic!("{name}: {value}"))
    })
}

#[test]
fn entre_tarea_y_tarea_se_dibuja() {
    spacious(|| {
        let chains = [
            "const go = () => { n.task++; spend(2); scheduler.postTask(go); }; go();",
            "(async () => { for (;;) { n.task++; spend(2); await scheduler.yield(); } })();",
            "setInterval(() => { for (let i = 0; i < 400; i++) setTimeout(() => { n.task++; spend(2); }); }, 100);",
            "const all = () => Promise.all(Array.from({ length: 200 }, () => fetch('data:,').then(() => { n.task++; spend(2); }))).then(all); all();",
        ];
        for chain in chains {
            let web = Rc::new(Web::default());
            let mut page = live(&web, &format!("<script>{chain}</script>"), Duration::from_millis(600));
            let [frames, tasks] = counts(&mut page, ["n.frame", "n.task"]);
            // Seguidas, no habría ninguno hasta hacer cientos.
            assert!(frames > 5.0 && tasks > frames, "{frames} fotogramas y {tasks} tareas: {chain}");
        }
    });
}

#[test]
fn nadie_se_queda_sin_turno() {
    spacious(|| {
        let web = Rc::new(Web::default());
        // Cada clase de cosa tiene de sobra para no acabar nunca, y cada documento también.
        let busy = "<script>
            for (let i = 0; i < 12; i++) { const go = () => { n.task++; spend(2); scheduler.postTask(go); }; go(); }
            for (let i = 0; i < 12; i++) setInterval(() => { n.timer++; spend(2); });
            const channel = new MessageChannel();
            channel.port1.onmessage = () => { n.message++; spend(2); channel.port2.postMessage(0); };
            channel.port2.postMessage(0);
            for (let i = 0; i < 12; i++) { const ask = () => fetch('data:,').then(() => { n.answer++; spend(2); ask(); }); ask(); }
        </script>";
        web.put("https://a.es/dentro", "", &format!("{START}{busy}"));
        let inside = "<iframe id=x src=dentro></iframe><iframe id=y src=dentro></iframe>";
        // Lo que no le toca nunca a nadie no llega ni con más tiempo.
        let late = |page: &mut Page| {
            let places = ["", "x.contentWindow.eval('", "y.contentWindow.eval('"];
            let all = places.iter().flat_map(|place| {
                let end = if place.is_empty() { "" } else { "')" };
                ["n.task", "n.timer", "n.message", "n.answer", "n.frame"].map(|what| format!("{place}{what}{end}"))
            });
            all.map(|what| (counts(page, [&what])[0], what)).find(|(count, _)| *count <= 3.0)
        };
        let time = Duration::from_millis(2500);
        let mut page = live_until(&web, &format!("{busy}{inside}"), time, |page| late(page).is_none());
        assert_eq!(late(&mut page), None);
    });
}

#[test]
fn load_espera_a_lo_que_ha_llegado_y_no_se_ha_repartido() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut body = "<script>onload = () => { n.seen = n.script; n.loads++; };</script>".to_owned();
        for i in 0..40 {
            web.put(&format!("https://a.es/{i}.js"), "", "n.script++; spend(3);");
            let kind = if i % 2 == 0 { "async" } else { "type=module" };
            body += &format!("<script {kind} src={i}.js></script>");
        }
        let mut page = live(&web, &body, Duration::from_millis(900));
        assert_eq!(counts(&mut page, ["n.loads", "n.seen", "n.script"]), [1.0, 40.0, 40.0]);
    });
}

#[test]
fn sin_nadie_mirando_se_hace_todo_de_una_vez() {
    spacious(|| {
        let body = "<script>const go = () => { for (let i = 0; i < 40; i++) scheduler.postTask(() => { n.task++; spend(2); }); };</script>";
        for is_shown in [true, false] {
            let mut page = live(&Rc::default(), body, Duration::from_millis(50));
            page.set_hidden(!is_shown);
            page.evaluate("go()").expect("no falla");
            page.advance(Duration::from_millis(100));
            let [tasks] = counts(&mut page, ["n.task"]);
            assert_eq!(tasks < 40.0, is_shown, "{tasks}");
        }
    });
}

#[test]
fn con_un_reloj_de_mentira_se_hace_todo_de_una_vez() {
    spacious(|| {
        let body = "<script>for (let i = 0; i < 300; i++) scheduler.postTask(() => n.task++);</script>";
        let mut page = open(&Rc::default(), body, false);
        page.advance(Duration::from_millis(1));
        assert_eq!(counts(&mut page, ["n.task"]), [300.0]);
    });
}
