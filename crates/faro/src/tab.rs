//! Una pestaña: un hilo con su página, su historial y su lienzo. La interfaz del navegador es otra, con una página propia.

mod films;
mod host;
mod naps;
mod permits;
mod sheet;
mod trips;

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use faro_base::{Point, Rect, Size};
use faro_dom::{NodeId, names};
use faro_http::{Canceller, Client};
use faro_js::ConsoleLevel;
use faro_paint::Rasterizer;
use faro_url::Url;
use faro_web::{
    Answer, Caret, Edit, Modifiers, Mouse, Navigation, Online, Options, Outcome, Page, Popup, STACK_SIZE, Vault,
};

pub(crate) use self::films::Floating;
use self::host::Host;
pub(crate) use self::host::{Question, Reply};
pub(crate) use self::naps::{Nap, Start};
use self::permits::{Permits, Verdict};
use self::sheet::Drawing;
pub(crate) use self::sheet::Sheet;
pub(crate) use self::trips::may_follow;
use self::trips::shown_address;
use crate::pages;
use crate::profile::{Profile, cookie_key};
use crate::text::{clip, plain};

/// Lo que comparten todas las pestañas.
pub(crate) struct Shared {
    pub client: Client,
    profile: Mutex<Profile>,
    /// Las bases de datos de las páginas.
    pub vault: Arc<Vault>,
}

impl Shared {
    pub fn new(profile: Profile) -> Shared {
        Shared::with(Client::new(), profile)
    }

    fn with(client: Client, profile: Profile) -> Shared {
        client.cookies().import(&profile.cookies, client.now());
        let vault = profile.vault();
        Shared { client, profile: Mutex::new(profile), vault }
    }

    pub fn profile(&self) -> MutexGuard<'_, Profile> {
        self.profile.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Guarda en disco lo que haya cambiado.
    pub fn save(&self) {
        let cookies = self.client.cookies().export(self.client.now());
        let mut profile = self.profile();
        if profile.cookies != cookies {
            profile.cookies = cookies;
            profile.touch();
        }
        let news = profile.save();
        drop(profile);
        if !news.is_empty() {
            let is_in = |line: &str, c: &faro_http::Cookie| {
                cookie_key(line).is_some_and(|key| key == [c.domain.as_str(), c.path.as_str(), c.name.as_str()])
            };
            self.client.cookies().retain(|cookie| !news.lines().any(|line| is_in(line, cookie)));
            self.client.cookies().import(&news, self.client.now());
        }
    }
}

/// Cómo se ve una pestaña.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct View {
    /// En puntos.
    pub size: Size,
    /// Píxeles por punto.
    pub scale: f32,
    pub is_dark: bool,
    /// La persona prefiere que las cosas se muevan lo menos posible.
    pub is_calm: bool,
}

/// Lo que se le pide a una pestaña. Las posiciones van en puntos desde su esquina.
pub(crate) enum Command {
    Open(Url),
    Reload,
    Stop,
    /// Avanza o retrocede en el historial.
    Go(i32),
    View(View),
    Zoom(f32),
    /// Se ve, así que hay que dibujarla.
    Show(bool),
    Mouse(Point, Mouse, Modifiers),
    Wheel(Point, Point, Modifiers),
    /// Pulsada o soltada, `key`, `code`, modificadores y si se repite.
    Key(bool, String, &'static str, Modifiers, bool),
    Text(String),
    /// Lo que se está componiendo; vacío si ya no hay nada.
    Compose(String),
    /// Deja como está lo que se estuviera componiendo.
    Settle,
    Edit(Edit, Option<String>),
    Find(String, bool),
    Choose(NodeId, usize),
    /// El valor elegido en un campo, y si ya es el definitivo.
    Pick(NodeId, String, bool),
    Files(NodeId, Vec<std::path::PathBuf>),
    /// Ejecuta código sin enseñar el resultado.
    Run(String),
    /// Lo escrito en la consola.
    Evaluate(String),
    /// Hace falta el árbol del documento para el inspector.
    Inspect,
    /// Ya se ha enseñado un fotograma: devuelve el lienzo para el siguiente.
    Presented(Sheet),
    /// Nadie la mira desde hace rato: que suelte la página, si no se pierde nada.
    Sleep,
    /// Ha llegado un documento.
    Arrived(u64, Box<Visit>, Outcome),
    /// Hay algo que atender en la página.
    Wake,
    /// Se acabó. No basta con soltar el canal, porque el propio hilo tiene un extremo.
    Close,
}

/// Lo que cuenta una pestaña.
pub(crate) enum Report {
    State(State),
    /// Lo dibujado, qué píxeles cambian respecto a lo anterior, el cursor de texto y qué parte de la página se ve: por dónde va y cuánto es, de cero
    /// a uno.
    Frame(Sheet, Option<Rect<i32>>, Option<Caret>, Option<(f32, f32)>, Vec<Floating>),
    /// La página está igual, pero ya no tiene los mismos vídeos en los mismos sitios.
    Films(Vec<Floating>),
    /// Alguno de los vídeos que se ven tiene otra imagen. Lo cuenta su hilo, y no el de la página, que puede estar ocupada.
    Film,
    Cursor(String),
    /// El enlace y la imagen que hay bajo el ratón.
    Hovered(Option<String>, Option<String>),
    Popup(Popup),
    /// Una pestaña nueva, delante o detrás de esta.
    NewTab(Url, bool),
    /// La página quería abrir otra sin que nadie se lo pidiera.
    Blocked(Url),
    Dialog(Question, Sender<Reply>),
    Console(ConsoleLevel, String),
    /// El resultado de lo escrito en la consola.
    Evaluated(Result<String, String>),
    Document(String),
    Copied(String),
    Found(usize, usize),
    Download(String, Vec<u8>),
    /// Lo que pide la interfaz.
    Orders(String),
    /// Hay que enseñar el menú del botón secundario.
    ContextMenu(Point),
    /// Ha soltado la página, y su hilo ha terminado. Con esto se vuelve a abrir.
    Asleep(Box<Nap>),
    /// El motor ha fallado con la página de esta dirección, y su hilo ha terminado.
    Crashed(String),
}

/// Lo que se enseña de una pestaña fuera de ella.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct State {
    pub title: String,
    /// Sin usuario ni contraseña.
    pub url: String,
    pub icon: String,
    /// Lo que se ve lo pone Faro, porque la página no se ha podido abrir.
    pub is_failed: bool,
    pub is_loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f32,
}

impl State {
    /// Cómo se llama en la tira de pestañas: su título o, si la página no tiene, el final de su dirección.
    pub fn name(&self) -> &str {
        let title = self.title.trim();
        if !title.is_empty() || self.url.starts_with("faro:") || self.url == "about:blank" {
            return title;
        }
        let place = self.url.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
        place.rsplit('/').next().unwrap_or(place)
    }
}

/// Por dónde cuenta las cosas una pestaña.
pub(crate) type Reporter = Arc<dyn Fn(Report) + Send + Sync>;

/// Un viaje a una página.
pub(crate) struct Visit {
    url: Url,
    from: Option<Url>,
    post: Option<(Vec<u8>, String)>,
    how: How,
    /// La persona ha hecho algo para ir.
    is_by_person: bool,
}

impl Visit {
    /// Lo pide la persona desde fuera de la página.
    fn asked(url: Url, how: How) -> Visit {
        Visit { url, from: None, post: None, how, is_by_person: true }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// A una nueva.
    New,
    /// A una nueva que ocupa el sitio de esta en el historial.
    Instead,
    /// A la misma otra vez.
    Again,
    /// A una del historial.
    Travel(usize),
    /// A la que se soltó mientras nadie la miraba.
    Wake,
}

/// Una página por la que se ha pasado.
struct Stop {
    url: Url,
    scroll: Point,
}

struct Tab {
    page: Page,
    /// Desde cuándo cuenta su reloj.
    opened: Instant,
    stops: Vec<Stop>,
    at: usize,
    /// El viaje en marcha. Los que contestan con otro número llegan tarde.
    trip: u64,
    /// Para dejarlo a medias.
    canceller: Canceller,
    is_traveling: bool,
    /// Dónde hay que ponerse en cuanto la página sea bastante larga.
    scroll: Option<Point>,
    view: View,
    zoom: f32,
    is_shown: bool,
    /// El lienzo, si no lo está enseñando la ventana.
    sheet: Option<Sheet>,
    /// Lo que está enseñando la ventana, con el cursor y la parte de la página que se ve.
    shown: Option<(Arc<Drawing>, Option<Caret>, Option<(f32, f32)>)>,
    /// Los vídeos que tiene puestos la ventana.
    films: Vec<Floating>,
    /// Hay que dibujar aunque la página no haya cambiado.
    is_stale: bool,
    state: State,
    /// El título y el icono de la página, con la versión del documento y la dirección de cuando se buscaron.
    card: Option<((u64, String), String, String)>,
    cursor: String,
    hovered: (Option<String>, Option<String>),
    caret: Option<Caret>,
    /// La última posición del ratón: al desplazarse, cambia lo que tiene debajo.
    mouse: Option<(Point, Modifiers)>,
    is_interface: bool,
    is_closed: bool,
    /// La página no se ha podido abrir, y lo que se ve es el porqué.
    is_failed: bool,
    /// La página es la respuesta a un formulario: pedirla otra vez sería mandarlo otra vez.
    is_answer: bool,
    /// El título que tenía al dejar de verse.
    hidden_title: Option<String>,
    /// La página que hay que dejar como estaba en cuanto llegue.
    nap: Option<faro_web::Rest>,
    permits: Permits,
    /// La persona ha tocado esta página.
    is_touched: bool,
    /// La persona ha hecho algo desde que se apuntó la última dirección en el historial.
    is_fresh: bool,
    /// La última dirección apuntada.
    noted: String,
    /// Por dónde se va, para contarlo si algo falla.
    place: Arc<Mutex<String>>,
    hurry: Arc<AtomicBool>,
    host: Rc<Host>,
    rasterizer: Rasterizer,
    report: Reporter,
    sender: Sender<Command>,
    shared: Arc<Shared>,
}

/// Lo que se espera a las hojas de estilos y a las fuentes antes de enseñar la página sin ellas.
const PATIENCE: Duration = Duration::from_millis(1500);
/// Letras de un título, y de una línea de la consola.
const MAX_TITLE: usize = 300;
const MAX_LINE: usize = 4000;
/// Lo más larga que puede ser la dirección de un icono, que a veces lleva el dibujo dentro.
const MAX_ICON: usize = 64 << 10;

/// El hilo con una pestaña.
pub(crate) struct Line {
    sender: Sender<Command>,
    /// Se le ha pedido que se vaya a otro sitio o que se cierre y aún no lo ha hecho. Un guion que no termina no la deja enterarse de otro modo.
    hurry: Arc<AtomicBool>,
}

impl Line {
    pub fn tell(&self, command: Command) {
        if command.is_leaving() {
            self.hurry.store(true, Ordering::Relaxed);
        }
        // Si su hilo ya no está, no hay a quién decírselo.
        let _ = self.sender.send(command);
    }
}

impl Command {
    /// Deja lo que se esté haciendo.
    pub fn is_leaving(&self) -> bool {
        matches!(self, Command::Open(_) | Command::Reload | Command::Stop | Command::Go(_) | Command::Close)
    }
}

/// Abre una pestaña en su propio hilo. Se cierra con [`Command::Close`].
pub(crate) fn spawn(first: Start, view: View, is_shown: bool, shared: Arc<Shared>, report: Reporter) -> Line {
    let (sender, commands) = channel();
    let line = Line { sender: sender.clone(), hurry: Arc::default() };
    let (failed, hurry) = (report.clone(), line.hurry.clone());
    let place = Arc::new(Mutex::new(first.url().href()));
    let body = move || {
        let known = place.clone();
        let work = std::panic::AssertUnwindSafe(|| {
            Tab::new(first, view, is_shown, shared, report, sender, hurry, place).run(&commands);
        });
        // Si falla el motor se pierde esta página, y no las demás.
        if std::panic::catch_unwind(work).is_err() {
            failed(Report::Crashed(known.lock().unwrap_or_else(PoisonError::into_inner).clone()));
        }
    };
    let body = || faro_window::with_own_memory(body);
    if let Err(error) = std::thread::Builder::new().name("página".into()).stack_size(STACK_SIZE).spawn(body) {
        eprintln!("faro: no se puede abrir otra pestaña: {error}");
    }
    line
}

impl Tab {
    fn new(
        first: Start,
        view: View,
        is_shown: bool,
        shared: Arc<Shared>,
        report: Reporter,
        sender: Sender<Command>,
        hurry: Arc<AtomicBool>,
        place: Arc<Mutex<String>>,
    ) -> Tab {
        let host = Rc::new(Host::new(report.clone(), shared.clone(), hurry.clone()));
        let is_interface = first.url().scheme() == "faro" && first.url().path() == "interfaz";
        let blank = Answer::local(pages::blank(), Some("text/html"), Vec::new());
        let options = Options {
            scale: view.scale,
            dark: view.is_dark,
            reduced_motion: view.is_calm,
            is_live: true,
            has_sound: true,
            is_transparent: is_interface,
            embedder: Some(host.clone()),
            vault: Some(shared.vault.clone()),
            wake: waker(&sender),
            ..Options::new(view.size)
        };
        let mut tab = Tab {
            opened: Instant::now(),
            page: Page::open(&blank, Rc::new(Online::new(shared.client.clone())), options),
            stops: Vec::new(),
            at: 0,
            trip: 0,
            canceller: Canceller::default(),
            is_traveling: false,
            scroll: None,
            view,
            zoom: 1.0,
            is_shown,
            sheet: Some(Sheet::blank()),
            shown: None,
            films: Vec::new(),
            is_stale: true,
            state: State::default(),
            card: None,
            cursor: String::new(),
            hovered: (None, None),
            caret: None,
            mouse: None,
            is_interface,
            is_closed: false,
            is_failed: false,
            is_answer: false,
            hidden_title: None,
            nap: None,
            permits: Permits::default(),
            is_touched: false,
            is_fresh: false,
            noted: String::new(),
            place,
            hurry,
            host,
            rasterizer: Rasterizer::new(),
            report,
            sender,
            shared,
        };
        match first {
            Start::At(url) => tab.visit(Visit::asked(url, How::New)),
            Start::Again(nap) => tab.wake(*nap),
        }
        tab
    }

    fn run(mut self, commands: &Receiver<Command>) {
        loop {
            self.page.advance(self.opened.elapsed());
            self.follow();
            self.tell();
            self.draw();
            let now = self.opened.elapsed();
            let next = self.page.next_wakeup().map(|at| at.saturating_sub(now));
            // Con la pestaña detrás no hay prisa.
            let next = if self.is_shown { next } else { next.map(|wait| wait.max(Duration::from_millis(250))) };
            let first = match next {
                Some(wait) => commands.recv_timeout(wait),
                None => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match first {
                Ok(command) => self.obey_all(command, commands),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.is_closed {
                return;
            }
        }
    }

    /// Atiende todo lo que haya en la cola. De varios movimientos seguidos basta con el último.
    fn obey_all(&mut self, first: Command, commands: &Receiver<Command>) {
        let mut pending = Some(first);
        while let Some(command) = pending.take().or_else(|| commands.try_recv().ok()) {
            let command = match command {
                Command::Mouse(_, Mouse::Move, _) => match commands.try_recv() {
                    Ok(next @ Command::Mouse(_, Mouse::Move, _)) => {
                        pending = Some(next);
                        continue;
                    }
                    Ok(next) => {
                        pending = Some(next);
                        command
                    }
                    Err(_) => command,
                },
                Command::Wheel(at, mut delta, modifiers) => {
                    while let Ok(next) = commands.try_recv() {
                        match next {
                            Command::Wheel(_, more, _) => delta = Point::new(delta.x + more.x, delta.y + more.y),
                            other => {
                                pending = Some(other);
                                break;
                            }
                        }
                    }
                    Command::Wheel(at, delta, modifiers)
                }
                other => other,
            };
            self.obey(command);
        }
    }

    fn obey(&mut self, command: Command) {
        if command.is_leaving() {
            self.hurry.store(false, Ordering::Relaxed);
        }
        match command {
            Command::Wake => {}
            Command::Close => self.is_closed = true,
            Command::Open(url) => self.visit(Visit::asked(url, How::New)),
            Command::Reload => {
                // Si aún no ha llegado a ninguna página, a la que iba. La de un fallo recarga la que falló.
                let known = if self.stops.is_empty() { Url::parse(&self.place()).ok() } else { None };
                let url = known.unwrap_or_else(|| self.page.url());
                let url = pages::crashed_address(&url).unwrap_or(url);
                self.visit(Visit::asked(url, How::Again));
            }
            Command::Stop => {
                self.canceller.cancel();
                (self.trip, self.is_traveling) = (self.trip + 1, false);
            }
            Command::Go(steps) => self.travel(steps),
            Command::View(view) => {
                self.view = view;
                self.resize();
            }
            Command::Zoom(zoom) => {
                self.zoom = zoom;
                self.resize();
            }
            Command::Show(is_shown) => {
                (self.is_shown, self.is_stale) = (is_shown, true);
                self.page.set_hidden(!is_shown);
                self.hidden_title = (!is_shown).then(|| self.state.title.clone());
                // Lo que no se ve no ocupa memoria.
                if let Some(sheet) = self.sheet.as_mut().filter(|_| !is_shown) {
                    *sheet = Sheet::blank();
                }
                self.shown = None;
            }
            Command::Mouse(at, what, modifiers) => self.mouse(at, what, modifiers),
            Command::Wheel(at, delta, modifiers) => {
                let (at, delta) = (self.to_page(at), self.to_page(delta));
                self.page.wheel(at, delta, modifiers);
                self.look_under_mouse();
            }
            Command::Key(is_down, key, code, modifiers, is_repeat) => {
                if is_down && !matches!(key.as_str(), "Escape" | "Shift" | "Control" | "Alt" | "Meta") {
                    self.touch();
                }
                self.page.key(is_down, &key, code, modifiers, is_repeat);
                self.is_stale = true;
            }
            Command::Text(text) => drop(self.page.text(&text)),
            Command::Edit(edit, text) => {
                if let Some(text) = self.page.edit(edit, text.as_deref()) {
                    (self.report)(Report::Copied(text));
                }
            }
            Command::Find(text, is_backwards) => {
                let (which, count) = self.page.find(&text, is_backwards);
                (self.report)(Report::Found(which, count));
            }
            Command::Choose(node, index) => self.page.choose(node, index),
            Command::Pick(node, value, is_done) => self.page.pick(node, &value, is_done),
            Command::Settle => {
                self.page.settle();
                self.is_stale = true;
            }
            Command::Compose(text) => {
                self.page.compose(&text);
                self.is_stale = true;
            }
            Command::Files(node, paths) => {
                let files: Vec<_> = paths.iter().filter_map(|path| read_file(path)).collect();
                self.page.give_files(node, &files);
            }
            Command::Run(code) => {
                if let Err(error) = self.page.evaluate(&code) {
                    eprintln!("faro: {error}");
                }
            }
            Command::Evaluate(code) => {
                let result = self.page.evaluate(&code);
                (self.report)(Report::Evaluated(result));
            }
            Command::Inspect => {
                let text = self.page.evaluate(include_str!("inspect.js"));
                (self.report)(Report::Document(text.unwrap_or_default()));
            }
            Command::Presented(sheet) => {
                self.sheet = Some(if self.is_shown { sheet } else { Sheet::blank() });
            }
            Command::Sleep => {
                if let Some(nap) = self.fall_asleep() {
                    self.is_closed = true;
                    (self.report)(Report::Asleep(Box::new(nap)));
                }
            }
            Command::Arrived(trip, visit, outcome) => {
                if trip == self.trip {
                    self.arrive(*visit, outcome);
                }
            }
        }
    }

    // ------------------------------------------------------------------ lo que hace la persona

    fn page_size(&self) -> Size {
        Size::new((self.view.size.width / self.zoom).max(1.0), (self.view.size.height / self.zoom).max(1.0))
    }

    fn resize(&mut self) {
        self.page.set_dark(self.view.is_dark);
        self.page.set_reduced_motion(self.view.is_calm);
        self.page.resize(self.page_size(), self.view.scale * self.zoom);
        self.is_stale = true;
    }

    fn to_page(&self, at: Point) -> Point {
        Point::new(at.x / self.zoom, at.y / self.zoom)
    }

    fn mouse(&mut self, at: Point, what: Mouse, modifiers: Modifiers) {
        let place = self.to_page(at);
        if matches!(what, Mouse::Down { .. }) {
            self.touch();
        }
        self.mouse = if what == Mouse::Leave { None } else { Some((place, modifiers)) };
        let is_taken = self.page.mouse(place, what, modifiers);
        if matches!(what, Mouse::Down { button: 2, .. }) && !is_taken {
            self.look_at_pointer();
            (self.report)(Report::ContextMenu(at));
        }
        self.look_at_pointer();
    }

    /// Al moverse la página, el ratón está sobre otra cosa.
    fn look_under_mouse(&mut self) {
        if let Some((at, modifiers)) = self.mouse {
            self.page.mouse(at, Mouse::Move, modifiers);
            self.look_at_pointer();
        }
    }

    fn look_at_pointer(&mut self) {
        let cursor = self.page.cursor();
        if cursor != self.cursor {
            self.cursor.clone_from(&cursor);
            (self.report)(Report::Cursor(cursor));
        }
        let hovered = (self.page.hovered_link(), self.page.hovered_image());
        if hovered != self.hovered {
            self.hovered.clone_from(&hovered);
            (self.report)(Report::Hovered(hovered.0, hovered.1));
        }
    }

    // ------------------------------------------------------------------ lo que se cuenta

    fn tell(&mut self) {
        for line in self.page.take_console() {
            if self.is_interface {
                eprintln!("faro, interfaz: {}", line.text);
            }
            (self.report)(Report::Console(line.level, clip(&line.text, MAX_LINE)));
        }
        if let Some(popup) = self.page.take_popup() {
            (self.report)(Report::Popup(self.placed(popup)));
        }
        if self.is_interface {
            let orders = self.page.evaluate("typeof pedidos === 'object' ? pedidos.splice(0).join('\\x1e') : ''");
            if let Ok(orders) = orders
                && !orders.is_empty()
            {
                (self.report)(Report::Orders(orders));
            }
            return;
        }
        let (behind, ahead) = self.page.depth();
        let url = self.page.url();
        // Buscarlos es recorrer el documento, y por aquí se pasa en cada fotograma.
        let now = (self.page.read(|document| document.version()), url.href());
        if self.card.as_ref().is_none_or(|card| card.0 != now) {
            self.card = Some((now, plain(&self.page.title(), MAX_TITLE), self.icon(&url)));
        }
        let (title, icon) = self.card.as_ref().map(|card| (card.1.clone(), card.2.clone())).unwrap_or_default();
        let state = State {
            title,
            icon,
            url: shown_address(&url),
            is_failed: self.is_failed,
            is_loading: self.is_traveling || self.page.is_loading(),
            can_go_back: behind > 0 || self.at > 0,
            can_go_forward: ahead > 0 || self.at + 1 < self.stops.len(),
            zoom: self.zoom,
        };
        // Lo que diga al terminar de cargar no es una llamada.
        if state.is_loading && self.hidden_title.is_some() {
            self.hidden_title = Some(state.title.clone());
        }
        if state == self.state {
            return;
        }
        if (&state.title, &state.url) != (&self.state.title, &self.state.url) {
            self.note(&url, &state.title, false);
        }
        self.state = state.clone();
        (self.report)(Report::State(state));
    }

    /// Las listas se colocan en puntos de la pestaña.
    fn placed(&self, popup: Popup) -> Popup {
        match popup {
            Popup::Options { node, rect, options, selected } => {
                Popup::Options { node, rect: scaled(rect, self.zoom), options, selected }
            }
            Popup::Date { node, rect, calendar, suggestions } => {
                Popup::Date { node, rect: scaled(rect, self.zoom), calendar, suggestions }
            }
            Popup::Color { node, rect, value, suggestions } => {
                Popup::Color { node, rect: scaled(rect, self.zoom), value, suggestions }
            }
            Popup::Suggestions { node, rect, suggestions, selected } => {
                Popup::Suggestions { node, rect: scaled(rect, self.zoom), suggestions, selected }
            }
            files @ Popup::Files { .. } => files,
        }
    }

    /// El dibujo que representa al sitio: el que diga la página o, si no dice nada, el de siempre.
    fn icon(&self, url: &Url) -> String {
        let own = self.page.read(|document| {
            let links = document.descendants(document.root()).filter(|n| document.is_html(*n, &names::LINK));
            let is_icon = |n: &NodeId| {
                let rel = document.attr(*n, &names::REL).unwrap_or("");
                rel.split_ascii_whitespace().any(|word| word.eq_ignore_ascii_case("icon"))
            };
            links.filter(is_icon).find_map(|n| document.attr(n, &names::HREF).map(str::to_owned))
        });
        // Lo pide la interfaz, así que no vale cualquier cosa.
        let is_good = |icon: &Url| match icon.scheme() {
            "http" | "https" => true,
            "data" => icon.href().len() < MAX_ICON,
            scheme => scheme == "file" && url.scheme() == "file",
        };
        match own.filter(|href| href.len() < MAX_ICON).and_then(|href| url.join(&href).ok()).filter(is_good) {
            Some(icon) => icon.href(),
            None if matches!(url.scheme(), "http" | "https") => {
                url.join("/favicon.ico").map(|icon| icon.href()).unwrap_or_default()
            }
            None => String::new(),
        }
    }

    // ------------------------------------------------------------------ dibujar

    fn draw(&mut self) {
        if let Some(to) = self.scroll {
            self.page.scroll_to(to);
            if self.page.scroll_position() == to || !self.page.is_loading() {
                self.scroll = None;
            }
        }
        let is_early = self.page.is_unready() && self.opened.elapsed() < PATIENCE;
        let is_needed = self.is_stale || self.page.needs_paint();
        if !self.is_shown || self.sheet.is_none() || !is_needed || is_early {
            return;
        }
        let scale = self.view.scale * self.zoom;
        let pixels = |points: f32| ((points * self.view.scale).round() as u32).clamp(1, 16_384);
        let size = (pixels(self.view.size.width), pixels(self.view.size.height));
        let mut list = self.page.paint();
        if !self.is_interface {
            list.float();
        }
        let films: Vec<Floating> = list.floating().filter_map(|(film, at)| Floating::new(film, at, scale)).collect();
        self.show_films(&films);
        let drawing = Arc::new(Drawing { list, scale, size });
        self.caret = self.page.caret().map(|caret| Caret { rect: scaled(caret.rect, self.zoom), ..caret });
        self.is_stale = false;
        let (whole, seen) = (self.page.size().height, self.page_size().height);
        let part =
            (whole > seen + 1.0 && !self.is_interface).then(|| (self.page.scroll_position().y / whole, seen / whole));
        let old = self.shown.as_ref();
        let changed = drawing.changes_since(old.map(|(drawing, ..)| &**drawing));
        if changed.is_none() && old.is_some_and(|(_, caret, old)| (*caret, *old) == (self.caret, part)) {
            if self.films != films {
                self.films.clone_from(&films);
                (self.report)(Report::Films(films));
            }
            return;
        }
        let Some(mut sheet) = self.sheet.take() else { return };
        sheet.draw(&drawing, &self.rasterizer, self.is_interface);
        self.shown = Some((drawing, self.caret, part));
        self.films.clone_from(&films);
        (self.report)(Report::Frame(sheet, changed, self.caret, part, films));
    }

    /// De las imágenes de estos vídeos se entera la ventana sin pasar por la página. De los que ya no van por su cuenta, vuelve a encargarse ella.
    fn show_films(&self, films: &[Floating]) {
        let has = |films: &[Floating], film: &Floating| films.iter().any(|other| other.screen == film.screen);
        for old in self.films.iter().filter(|old| !has(films, old)) {
            old.screen.unwatch();
        }
        for new in films.iter().filter(|new| !has(&self.films, new)) {
            let report = self.report.clone();
            new.screen.watch(move || report(Report::Film));
        }
    }
}

fn scaled(r: Rect, by: f32) -> Rect {
    Rect::new(r.x * by, r.y * by, r.width * by, r.height * by)
}

fn waker(sender: &Sender<Command>) -> Arc<dyn Fn() + Send + Sync> {
    let sender = Mutex::new(sender.clone());
    Arc::new(move || {
        let _ = sender.lock().unwrap_or_else(PoisonError::into_inner).send(Command::Wake);
    })
}

/// Un archivo para un formulario: nombre, contenido, tipo y cuándo se cambió.
fn read_file(path: &std::path::Path) -> Option<(String, Vec<u8>, String, f64)> {
    let body = std::fs::read(path).ok()?;
    let changed = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let changed = changed.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let kind = faro_web::mime_for(&path.to_string_lossy()).unwrap_or("application/octet-stream");
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some((name, body, kind.to_owned(), changed.map_or(0.0, |t| t.as_millis() as f64)))
}

#[cfg(test)]
mod tests;
