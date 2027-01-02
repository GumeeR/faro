//! Una web de mentira para las pruebas: unas cuantas direcciones con su contenido, y lo que se le ha pedido.

#![allow(dead_code, reason = "cada batería usa una parte")]

pub mod servidor;
pub mod ventana;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;
use std::time::Duration;

use faro_base::{Point, Size};
use faro_url::Url;
use faro_web::{
    Answer, Failure, Modifiers, Mouse, Network, Options, Order, Outcome, Page, Reply, STACK_SIZE, read_local,
};

pub const NONE: Modifiers = Modifiers { shift: false, control: false, alt: false, meta: false };

/// Un sitio al que no se deja pedir nada, como si fuera de anuncios.
pub const STOPPED: &str = "anuncios.test";

/// Lo que contesta la web. Lo que no está es un fallo de la red.
#[derive(Default)]
pub struct Web {
    pages: RefCell<HashMap<String, Answer>>,
    pub orders: RefCell<Vec<Order>>,
    /// Mientras sea así no contesta: guarda las peticiones.
    pub is_slow: Cell<bool>,
    waiting: RefCell<Vec<(Order, Reply)>>,
    /// Las cookies que ha escrito la página, como `nombre=valor`.
    written: RefCell<Vec<String>>,
}

impl Web {
    /// Pone una página, con las cabeceras escritas como `nombre: valor`, una por línea.
    pub fn put(&self, url: &str, headers: &str, body: &str) {
        let url = Url::parse(url).expect("es una dirección");
        let path = url.path();
        let mime = match path.rsplit_once('.').map(|(_, extension)| extension) {
            Some("js") => "text/javascript",
            Some("css") => "text/css",
            Some("txt") => "text/plain",
            Some("xml") => "text/xml",
            Some("svg") => "image/svg+xml",
            _ => "text/html",
        };
        let mut answer = Answer::local(url.clone(), Some(mime), body.as_bytes().to_vec());
        answer.charset = Some("utf-8".into());
        for line in headers.lines() {
            let (name, value) = line.split_once(':').expect("nombre: valor");
            if name == "status" {
                answer.status = value.trim().parse().expect("un número");
            }
            answer.headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
        self.pages.borrow_mut().insert(url.href(), answer);
    }

    /// Pone algo que no es texto. No dice de qué tipo es.
    pub fn put_bytes(&self, url: &str, body: Vec<u8>) {
        let url = Url::parse(url).expect("es una dirección");
        self.pages.borrow_mut().insert(url.href(), Answer::local(url, None, body));
    }

    fn find(&self, order: &Order) -> Outcome {
        if matches!(order.url.scheme(), "data" | "file") {
            return read_local(&order.url);
        }
        if order.url.host_str() == STOPPED {
            return Err(Failure { text: "no se deja".into(), is_stopped: true });
        }
        let key = order.url.without_fragment();
        let found = self.pages.borrow().get(&key.href()).cloned();
        found
            .map(|answer| Answer { url: order.url.clone(), ..answer })
            .ok_or_else(|| format!("no hay nada en {}", key.href()).into())
    }

    /// Contesta a todo lo que tenía esperando.
    pub fn catch_up(&self) {
        self.is_slow.set(false);
        for (order, reply) in self.waiting.take() {
            reply.send(self.find(&order));
        }
    }

    /// Las direcciones que se han pedido, seguidas.
    pub fn asked(&self) -> String {
        self.orders.borrow_mut().drain(..).map(|order| order.url.href()).collect::<Vec<_>>().join(" ")
    }
}

pub struct Shared(pub Rc<Web>);

impl Network for Shared {
    fn start(&self, order: Order, reply: Reply) {
        self.0.orders.borrow_mut().push(order.clone());
        if self.0.is_slow.get() {
            self.0.waiting.borrow_mut().push((order, reply));
        } else {
            reply.send(self.0.find(&order));
        }
    }

    fn cookies(&self, page: &Url) -> String {
        let own = format!("de={}", page.host_str());
        std::iter::once(own).chain(self.0.written.borrow().iter().cloned()).collect::<Vec<_>>().join("; ")
    }

    fn set_cookie(&self, _page: &Url, text: &str) {
        let pair = text.split(';').next().unwrap_or_default();
        let name = pair.split('=').next().unwrap_or_default();
        let mut written = self.0.written.borrow_mut();
        written.retain(|known| known.split('=').next() != Some(name));
        if !text.contains("max-age=0") {
            written.push(pair.to_owned());
        }
    }
}

/// Hace algo en un hilo con pila de sobra.
pub fn spacious(work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work);
    if let Err(panic) = thread.expect("hay memoria").join() {
        std::panic::resume_unwind(panic);
    }
}

thread_local! {
    static WARM: Cell<bool> = const { Cell::new(false) };
}

/// Tres marcos que se abren y se quitan antes de nada: desde ahí, los del mismo origen ya son copias de un mundo preparado.
const WARM_UP: &str = "<script>for (let i = 0; i < 3; i++) { const f = document.createElement('iframe'); document.documentElement.append(f); f.contentDocument; f.remove(); } document.currentScript.remove()</script>";

/// Lo mismo que [`spacious`], dos veces: con los mundos de los marcos recién preparados y con los copiados.
#[allow(dead_code)]
pub fn both_ways(work: fn()) {
    spacious(work);
    spacious(move || {
        WARM.set(true);
        work();
    });
}

/// Abre una página de `https://a.test/` con esa web detrás.
pub fn open(web: &Rc<Web>, html: &str) -> Page {
    open_at(web, "https://a.test/dir/pagina.html", html)
}

pub fn open_at(web: &Rc<Web>, url: &str, html: &str) -> Page {
    let url = Url::parse(url).expect("es una dirección");
    let warm = if WARM.get() { WARM_UP } else { "" };
    let mut answer = Answer::local(url, Some("text/html"), format!("<!DOCTYPE html>{warm}{html}").into_bytes());
    answer.charset = Some("utf-8".into());
    let mut page = Page::open(&answer, Rc::new(Shared(web.clone())), Options::new(Size::new(800.0, 600.0)));
    run(&mut page, 50);
    page
}

/// Deja pasar unos milisegundos.
pub fn run(page: &mut Page, milliseconds: u64) {
    let now: f64 = js(page, "performance.now()").parse().expect("un número");
    page.run_until(Duration::from_secs_f64(now / 1000.0) + Duration::from_millis(milliseconds));
}

pub fn js(page: &mut Page, source: &str) -> String {
    page.evaluate(source).unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// Comprueba unas cuantas expresiones.
pub fn check(page: &mut Page, cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        assert_eq!(js(page, source), *expected, "{source}");
    }
}

/// Los mensajes de la consola, uno por línea.
pub fn console(page: &Page) -> String {
    page.take_console().into_iter().map(|line| line.text).collect::<Vec<_>>().join("\n")
}

pub fn quiet(page: &Page) {
    assert_eq!(console(page), "", "la consola tenía que estar vacía");
}

pub fn click(page: &mut Page, x: f32, y: f32) {
    let at = Point::new(x, y);
    page.mouse(at, Mouse::Move, NONE);
    page.mouse(at, Mouse::Down { button: 0, clicks: 1 }, NONE);
    page.mouse(at, Mouse::Up { button: 0, clicks: 1 }, NONE);
    run(page, 1);
}

/// Un GIF de un píxel que cambia de color cada décima de segundo, sin parar, escrito como una dirección.
pub fn gif() -> String {
    let mut bytes = b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\xff!\xff\x0bNETSCAPE2.0\x03\x01\0\0\0".to_vec();
    for pixel in [0x44, 0x4c] {
        bytes.extend(b"!\xf9\x04\0\x0a\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02");
        bytes.extend([pixel, 1, 0]);
    }
    bytes.push(b';');
    bytes.iter().fold("data:image/gif,".to_owned(), |mut out, byte| {
        let _ = write!(out, "%{byte:02x}");
        out
    })
}
