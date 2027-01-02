//! El idioma de la persona llega a todo lo que lo usa: `navigator`, `Intl`, los campos de fecha, los marcos y los `Worker`.

use std::rc::Rc;
use std::time::Duration;

use faro_base::Size;
use faro_url::Url;
use faro_web::{Answer, Languages, Offline, Options, Page, STACK_SIZE};

/// Lo que da `expression` en una página que se abre con ese idioma, cuando `isDone` es verdad.
fn ask(languages: Languages, html: &'static str, expression: &'static str) -> String {
    let work = move || {
        let url = Url::parse("https://faro.test/").expect("es una dirección");
        let answer = Answer::local(url, Some("text/html"), html.as_bytes().to_vec());
        let options = Options { languages, ..Options::new(Size::new(400.0, 300.0)) };
        let mut page = Page::open(&answer, Rc::new(Offline), options);
        // Un `Worker` va en otro hilo, con el reloj de verdad.
        for n in 1..500 {
            page.run_until(Duration::from_millis(10 * n));
            if page.evaluate("isDone").is_ok_and(|done| done == "true") {
                return page.evaluate(expression).expect("se ejecuta");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no acaba");
    };
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay hilos");
    thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

const HTML: &str = "<!DOCTYPE html><meta charset=utf-8><input id=d type=date value=2027-01-31><iframe id=f srcdoc='<p>a'></iframe>
<script>
  let isDone = false, theirs;
  const say = `(n) => [n.language, n.languages.join(' '), new Intl.NumberFormat().resolvedOptions().locale, (1234567.5).toLocaleString()].join(' | ')`;
  const worker = new Worker(URL.createObjectURL(new Blob([`postMessage((${say})(navigator))`])));
  worker.onmessage = (event) => { theirs = event.data; isDone = document.readyState === 'complete'; };
  onload = () => { isDone = theirs !== undefined; };
  const mine = eval(say)(navigator);
</script>";

#[test]
fn llega_a_todas_partes() {
    for (system, expected) in [
        ("es-CO", "es-CO | es-CO es-419 es | es-CO | 1.234.567,5"),
        ("es-MX", "es-MX | es-MX es-419 es | es-MX | 1,234,567.5"),
        ("en-US", "en-US | en-US en | en-US | 1,234,567.5"),
        ("de-DE", "de-DE | de-DE de | de-DE | 1.234.567,5"),
    ] {
        let all = "[mine, theirs, f.contentWindow.eval(say)(f.contentWindow.navigator)].join('\\n')";
        assert_eq!(ask(Languages::of(system), HTML, all), [expected; 3].join("\n"), "{system}");
    }
    let usual = ask(Languages::default(), HTML, "mine");
    assert_eq!(usual, "es-ES | es-ES es en | es-ES | 1.234.567,5", "si nadie dice nada, el de siempre");
}

#[test]
fn la_lista_no_se_puede_tocar() {
    let check = "[Object.isFrozen(navigator.languages), navigator.languages === navigator.languages].join()";
    assert_eq!(ask(Languages::of("en-US"), HTML, check), "true,true");
}
