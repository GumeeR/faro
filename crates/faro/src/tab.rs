//! Una pestaña: un hilo con su página y su historial, y otro que la dibuja. La interfaz del navegador es otra, con una página propia.
//!
//! La página escribe lo que se ve y lo que hay alrededor, y lo deja en una mesa ([`desk`]). De ahí lo coge el pintor ([`painter`]), y ahí mismo la ventana
//! mueve lo que pida la rueda sin esperar a nadie. Así una web se desplaza igual de bien mientras un guion la tiene ocupada.

mod course;
mod desk;
mod films;
mod host;
mod naps;
mod pace;
mod painter;
mod permits;
mod sheet;
mod trips;
mod writing;

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use faro_base::{Lu, Point, Rect, Size};
use faro_dom::{NodeId, names};
use faro_filter::Blocker;
use faro_http::{Canceller, Client, ClientBuilder, Tally};
use faro_js::ConsoleLevel;
use faro_url::Url;
use faro_web::{
    Answer, Caret, Edit, Glide, Languages, Modifiers, Mouse, Navigation, Online, Options, Outcome, Page, Popup,
    STACK_SIZE, Vault, Wheel,
};
use faro_window::{Shown, system_is_dark, system_reduces_motion, system_scrolls_gradually};

pub(crate) use self::course::Pushed;
use self::desk::{Delivery, Desk};
pub(crate) use self::desk::{Handle, Mover};
pub(crate) use self::films::Floating;
use self::host::Host;
pub(crate) use self::host::{Question, Reply};
pub(crate) use self::naps::{Nap, Start};
use self::pace::Pace;
use self::permits::{Permits, Verdict};
pub(crate) use self::trips::may_follow;
use self::trips::shown_address;
pub(crate) use self::writing::Reaction;
use self::writing::Writing;
use crate::pages;
use crate::profile::{Profile, cookie_key};
use crate::text::{clip, plain};

/// Lo que comparten todas las pestañas.
pub(crate) struct Shared {
    pub client: Client,
    /// Los idiomas en los que la persona quiere las webs.
    pub languages: Languages,
    blocker: Arc<Blocker>,
    profile: Mutex<Profile>,
    /// Las bases de datos de las páginas.
    pub vault: Arc<Vault>,
    /// El ritmo de la pantalla en la que se ven.
    pub pace: Arc<Pace>,
}

impl Shared {
    pub fn new(profile: Profile) -> Shared {
        let languages = Languages::of(&faro_window::system_language());
        let client = Client::builder().languages(&languages.header());
        Shared { languages, ..Shared::with(client, profile) }
    }

    fn with(client: ClientBuilder, profile: Profile) -> Shared {
        let blocker = Arc::new(Blocker::new());
        blocker.choose(profile.shield());
        let client = client.gate(blocker.clone()).build();
        client.cookies().import(&profile.cookies, client.now());
        let vault = profile.vault();
        let (languages, pace) = (Languages::default(), Arc::default());
        Shared { client, languages, blocker, profile: Mutex::new(profile), vault, pace }
    }

    pub fn profile(&self) -> MutexGuard<'_, Profile> {
        self.profile.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Qué se bloquea en la página de esta dirección. `None` en las que son de Faro.
    pub fn shield(&self, url: &str) -> Option<Shield> {
        let url = Url::parse(url).ok().filter(|url| matches!(url.scheme(), "http" | "https" | "file"))?;
        let (site, choice) = (faro_filter::site(&url), self.profile().shield());
        let is_trusted = site.as_ref().is_some_and(|site| choice.trusted.contains(site));
        Some(Shield { site, is_trusted, is_off: choice.is_off })
    }

    /// Deja de bloquear, o vuelve a hacerlo, en el sitio de esa página o en todos. Devuelve cómo contarlo.
    pub fn turn_shield(&self, url: &str, is_everywhere: bool) -> Option<String> {
        let Shield { site, is_trusted, is_off } = self.shield(url)?;
        let mut profile = self.profile();
        let mut choice = profile.shield();
        let text = if is_everywhere {
            choice.is_off = !is_off;
            if is_off { "Vuelven a bloquearse los anuncios" } else { "Ya no se bloquean los anuncios en ninguna web" }
                .to_owned()
        } else {
            let site = site?;
            let text = if is_trusted { "Vuelven a bloquearse los anuncios" } else { "Ya no se bloquean los anuncios" };
            let text = format!("{text} en {site}");
            if is_trusted {
                choice.trusted.remove(&site)
            } else {
                choice.trusted.insert(site)
            };
            text
        };
        profile.set_shield(&choice);
        self.blocker.choose(choice);
        Some(text)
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
        // Puede haberlo cambiado otra ventana de Faro.
        self.blocker.choose(profile.shield());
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

/// El escudo de una página.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Shield {
    /// De quién es. Sin nada, no se puede elegir solo para ella.
    pub site: Option<String>,
    /// La persona no quiere que se bloquee aquí.
    pub is_trusted: bool,
    /// Ni en ningún sitio.
    pub is_off: bool,
}

/// Lo que la persona ha pedido en los ajustes del equipo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Taste {
    /// Colores oscuros.
    pub is_dark: bool,
    /// Que las cosas se muevan lo menos posible.
    pub is_calm: bool,
    /// Que lo que se desplaza a saltos llegue poco a poco.
    pub is_gradual: bool,
}

impl Taste {
    pub fn read(is_dark: bool) -> Taste {
        let is_calm = system_reduces_motion();
        let (is_dark, is_gradual) = (is_dark || system_is_dark(), !is_calm && system_scrolls_gradually());
        Taste { is_dark, is_calm, is_gradual }
    }
}

/// Cómo se ve una pestaña.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct View {
    /// En puntos.
    pub size: Size,
    /// Píxeles por punto.
    pub scale: f32,
    pub taste: Taste,
    /// La ventana ocupa toda la pantalla.
    pub is_whole: bool,
    /// La ventana entera no se ve: la tapan otras, está minimizada o la pantalla está apagada.
    pub is_covered: bool,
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
    /// La página ya tiene toda la ventana para un elemento suyo, o ha dejado de tenerla.
    Fill(bool),
    /// Se ve, así que hay que dibujarla.
    Show(bool),
    /// La ventana ha dejado de verse, o ha vuelto. Es como estar detrás, pero sin soltar el último dibujo: al destaparla tiene que salir en el acto.
    Cover(bool),
    Mouse(Point, Mouse, Modifiers),
    /// La rueda. Decide la página.
    Wheel(Wheel),
    /// Lo mismo, y que diga con un [`Report::Wheeled`] qué ha hecho.
    Ask(Wheel),
    /// La ventana mueve algo con la rueda: en qué página, qué número de empujón es y qué ha sido.
    Glided(u64, u64, Glide),
    /// La persona ha dejado de mover cosas con la rueda, salvo que antes de esto llegue otro paso.
    Lift(Duration),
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
    /// Nadie la mira desde hace rato: que suelte la página, si no se pierde nada.
    Sleep,
    /// Que suelte ya lo que no usa nadie, y diga en la salida de errores lo que queda. Es para medir.
    Clean,
    /// Ha llegado un documento.
    Arrived(u64, Box<Visit>, Outcome),
    /// Hay algo que atender en la página.
    Wake,
    /// Se acabó. No basta con soltar el canal, porque el propio hilo tiene un extremo.
    Close,
}

/// Un dibujo de la página, y lo que va con él.
pub(crate) struct Frame {
    pub shown: Shown,
    /// El cursor de texto.
    pub caret: Option<Caret>,
    /// Qué parte de la página se ve: por dónde va y cuánto es, de cero a uno.
    pub part: Option<(f32, f32)>,
    /// Lo que han bajado entre todas las cajas con barra, en puntos.
    pub depth: f32,
    pub films: Vec<Floating>,
    /// Hasta que no se suelta no se hace otro.
    pub delivery: Delivery,
}

/// Lo que cuenta una pestaña.
pub(crate) enum Report {
    State(State),
    Frame(Frame),
    /// La página está igual, pero ya no tiene los mismos vídeos en los mismos sitios.
    Films(Vec<Floating>),
    /// Alguno de los vídeos que se ven tiene otra imagen. Lo cuenta su hilo, y no el de la página, que puede estar ocupada.
    Film,
    /// Lo que ha pasado con el paso de la rueda por el que se preguntaba, y de qué gesto era.
    Wheeled(u64, Reaction),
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
    /// La página quiere toda la ventana para un elemento suyo, o ya no la quiere.
    FullScreen(bool),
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
    /// Los anuncios y rastreadores que no se han dejado salir.
    pub blocked: usize,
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
    /// Lo que la página ha pedido y no ha salido.
    tally: Tally,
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
    /// Tiene toda la ventana, o la ha pedido.
    is_filled: bool,
    /// Desde cuándo no la ve nadie.
    unseen_since: Option<Instant>,
    /// Donde se deja lo que hay que dibujar.
    desk: Arc<Desk>,
    writing: Writing,
    /// Hay que dibujar aunque la página no haya cambiado.
    is_stale: bool,
    state: State,
    /// El título y el icono de la página, con la versión del documento y la dirección de cuando se buscaron.
    card: Option<((u64, String), String, String)>,
    cursor: String,
    hovered: (Option<String>, Option<String>),
    /// La última posición del ratón, en puntos: al desplazarse, cambia lo que tiene debajo.
    mouse: Option<(Point, Modifiers)>,
    is_interface: bool,
    is_closed: bool,
    /// Se cierra porque se ha dormido, y esto es lo que queda de ella.
    left: Option<Box<Nap>>,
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
    /// La de [`Line::told`].
    told: Arc<AtomicBool>,
    host: Rc<Host>,
    report: Reporter,
    sender: Sender<Command>,
    shared: Arc<Shared>,
}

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
    /// Se le ha dicho algo que aún no ha leído. Lo que le llega por otros lados, como lo que contesta la red, no cuenta: esto es lo que hace la persona.
    told: Arc<AtomicBool>,
    desk: Arc<Desk>,
}

impl Line {
    pub fn tell(&self, command: Command) {
        if command.is_leaving() {
            self.hurry.store(true, Ordering::Relaxed);
        }
        // Lo que le importa al pintor no espera a que la página lo lea.
        match command {
            Command::Show(is_shown) => self.desk.show(is_shown),
            Command::Cover(is_covered) => self.desk.cover(is_covered),
            Command::Close => self.desk.close(),
            _ => {}
        }
        // Si su hilo ya no está, no hay a quién decírselo.
        let _ = self.sender.send(command);
        // Después de mandarlo: así, quien vea la cola vacía sabe que de lo que llegue se enterará (ver [`Tab::peek`]).
        self.told.store(true, Ordering::SeqCst);
    }

    /// Quién mueve lo que pide la rueda en un punto de la pestaña. Con `is_asked`, a la página ya se le ha preguntado en este gesto.
    pub fn mover(&self, at: Point, delta: Point, is_asked: bool) -> Mover {
        self.desk.mover(at, delta, is_asked)
    }

    /// Mueve una caja sin esperar a la página, y se lo cuenta. De lo que ha dicho la rueda, solo `kept` sirve para moverla.
    pub fn slide(&self, handle: Handle, wheel: &Wheel, kept: Point) -> Pushed {
        let tell = |handle: Handle, number: u64, by: Point<Lu>| {
            self.tell(Command::Glided(handle.page, number, Glide { wheel: Some(*wheel), node: handle.node, by }));
        };
        if wheel.is_smooth { self.desk.ride(handle, kept, &tell) } else { self.desk.push(handle, kept, &tell) }
    }
}

impl Command {
    /// Deja lo que se esté haciendo.
    pub fn is_leaving(&self) -> bool {
        matches!(self, Command::Open(_) | Command::Reload | Command::Stop | Command::Go(_) | Command::Close)
    }

    /// Añade a esta lo que se pide después, si hacer las dos es lo mismo que hacer una. Si no, lo devuelve: de varios movimientos seguidos basta con el
    /// último, y lo que pide la rueda se suma.
    fn join(&mut self, next: Command) -> Option<Command> {
        match (&mut *self, next) {
            (Command::Mouse(_, Mouse::Move, _), next @ Command::Mouse(_, Mouse::Move, _)) => *self = next,
            (Command::Wheel(wheel), Command::Wheel(more)) | (Command::Ask(wheel), Command::Ask(more))
                if can_join(Some(*wheel), Some(more)) =>
            {
                add(wheel, &more);
            }
            (Command::Glided(page, number, glide), Command::Glided(other, last, more))
                if (*page, glide.node) == (other, more.node) && can_join(glide.wheel, more.wheel) =>
            {
                (*number, glide.by) = (last, glide.by + more.by);
                match (&mut glide.wheel, more.wheel) {
                    (Some(wheel), Some(more)) => {
                        add(wheel, &more);
                        wheel.at = more.at;
                    }
                    (wheel, more) => *wheel = wheel.or(more),
                }
            }
            (_, next) => return Some(next),
        }
        None
    }
}

/// Suma a un paso de la rueda el siguiente.
fn add(wheel: &mut Wheel, more: &Wheel) {
    (wheel.delta, wheel.notches, wheel.pause) = (wheel.delta + more.delta, wheel.notches + more.notches, more.pause);
}

/// Contarle dos pasos a la página de una vez es lo mismo que contárselos por separado.
fn can_join(first: Option<Wheel>, second: Option<Wheel>) -> bool {
    match (first, second) {
        (Some(first), Some(second)) => {
            let kind = |wheel: Wheel| (wheel.gesture, wheel.modifiers, wheel.is_smooth);
            kind(first) == kind(second)
        }
        // Lo que se movió antes de girar la rueda tiene que llegar antes.
        (None, Some(_)) => false,
        (_, None) => true,
    }
}

fn is_interface(url: &Url) -> bool {
    url.scheme() == "faro" && url.path() == "interfaz"
}

/// Abre una pestaña en su propio hilo. Se cierra con [`Command::Close`].
pub(crate) fn spawn(first: Start, view: View, is_shown: bool, shared: Arc<Shared>, report: Reporter) -> Line {
    let (sender, commands) = channel();
    let desk = Arc::new(Desk::new(is_shown, shared.pace.clone()));
    desk.cover(view.is_covered);
    let line = Line { sender: sender.clone(), hurry: Arc::default(), told: Arc::default(), desk };
    let (hurry, told, desk) = (line.hurry.clone(), line.told.clone(), line.desk.clone());
    let place = Arc::new(Mutex::new(first.url().href()));
    let body = move || {
        let (known, table, last) = (place.clone(), desk.clone(), report.clone());
        let painter =
            painter::spawn(desk.clone(), report.clone(), sender.clone(), hurry.clone(), is_interface(first.url()));
        let work = std::panic::AssertUnwindSafe(|| {
            Tab::new(first, view, is_shown, shared, report, sender, hurry, told, desk, place).run(&commands)
        });
        // Si falla el motor se pierde esta página, y no las demás.
        let end = std::panic::catch_unwind(work);
        // La pestaña que ocupe el sitio de esta llevará su número: un dibujo que llegara tarde acabaría en ella.
        table.close();
        if let Some(painter) = painter {
            let _ = painter.join();
        }
        match end {
            Ok(Some(nap)) => last(Report::Asleep(nap)),
            Ok(None) if !table.is_broken() => {}
            _ => last(Report::Crashed(known.lock().unwrap_or_else(PoisonError::into_inner).clone())),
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
        told: Arc<AtomicBool>,
        desk: Arc<Desk>,
        place: Arc<Mutex<String>>,
    ) -> Tab {
        let host = Rc::new(Host::new(report.clone(), shared.clone(), hurry.clone()));
        let is_interface = is_interface(first.url());
        let blank = Answer::local(pages::blank(), Some("text/html"), Vec::new());
        let options = Options {
            scale: view.scale,
            languages: shared.languages.clone(),
            dark: view.taste.is_dark,
            reduced_motion: view.taste.is_calm,
            smooth_scroll: view.taste.is_gradual,
            is_window_full: view.is_whole,
            is_live: true,
            moves_alone: true,
            reads_apart: true,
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
            tally: Tally::default(),
            stops: Vec::new(),
            at: 0,
            trip: 0,
            canceller: Canceller::default(),
            is_traveling: false,
            scroll: None,
            view,
            zoom: 1.0,
            is_shown,
            is_filled: false,
            unseen_since: (!is_shown || view.is_covered).then(Instant::now),
            desk,
            writing: Writing::default(),
            is_stale: true,
            state: State::default(),
            card: None,
            cursor: String::new(),
            hovered: (None, None),
            mouse: None,
            is_interface,
            is_closed: false,
            left: None,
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
            told,
            host,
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

    /// Vive hasta que se cierra. Si es porque se ha dormido, devuelve lo que queda de ella.
    fn run(mut self, commands: &Receiver<Command>) -> Option<Box<Nap>> {
        faro_window::put_thread_first(self.is_seen());
        while !self.is_closed {
            self.turn(commands)?;
        }
        self.left
    }

    /// Hace lo que toque, espera a lo siguiente y lo atiende. `None` si ya no queda quien mande nada.
    fn turn(&mut self, commands: &Receiver<Command>) -> Option<()> {
        self.glance();
        if let Some((every, last)) = self.shared.pace.since(self.opened) {
            self.page.set_refresh(every, last);
        }
        self.page.advance(self.opened.elapsed());
        self.follow();
        self.tell();
        self.draw();
        self.publish();
        let waiting = self.peek(commands);
        self.page.keep_up(self.opened.elapsed(), || self.told.load(Ordering::Relaxed));
        let first = match (waiting, self.patience()) {
            (Some(command), _) => Ok(command),
            (None, Some(wait)) => commands.recv_timeout(wait),
            (None, None) => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match first {
            Ok(command) => self.obey_all(command, commands),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
        Some(())
    }

    /// Lo primero de la cola, sin esperar. Si no hay nada, la ventana tampoco espera nada.
    ///
    /// La señal se apaga **antes** de mirar y se enciende después de mandar, así que nunca se pierde. Sí puede encenderse por algo que ya se ha leído; aquí se
    /// descubre, y no dura más que una vuelta: si se quedara encendida no se limpiaría nunca a tiempo.
    fn peek(&self, commands: &Receiver<Command>) -> Option<Command> {
        let was_told = self.told.swap(false, Ordering::SeqCst);
        let first = commands.try_recv().ok();
        if was_told && first.is_some() {
            self.told.store(true, Ordering::SeqCst);
        }
        first
    }

    /// Atiende todo lo que haya en la cola, juntando lo que se puede dar de una vez.
    fn obey_all(&mut self, first: Command, commands: &Receiver<Command>) {
        let mut pending = Some(first);
        let told = self.told.clone();
        let next = || {
            told.store(false, Ordering::SeqCst);
            commands.try_recv().ok()
        };
        while let Some(mut command) = pending.take().or_else(next) {
            while let Ok(next) = commands.try_recv() {
                pending = command.join(next);
                if pending.is_some() {
                    break;
                }
            }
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
            Command::Fill(is_full) => {
                self.is_filled = is_full;
                self.page.set_full_screen(is_full);
            }
            Command::Show(is_shown) => {
                self.is_shown = is_shown;
                self.look();
                self.hidden_title = (!is_shown).then(|| self.state.title.clone());
                self.writing.rest();
            }
            Command::Cover(is_covered) => {
                self.view.is_covered = is_covered;
                self.look();
            }
            Command::Mouse(at, what, modifiers) => self.mouse(at, what, modifiers),
            Command::Wheel(wheel) => {
                self.wheel(&wheel);
            }
            Command::Ask(wheel) => {
                let reaction = self.wheel(&wheel);
                (self.report)(Report::Wheeled(wheel.gesture, reaction));
            }
            Command::Glided(page, number, glide) => {
                self.writing.heard = number;
                // Los nodos de otra página no significan nada en esta.
                if page == self.writing.page {
                    let wheel = glide.wheel.map(|wheel| self.on_page(&wheel));
                    if !self.page.glide(&Glide { wheel, ..glide }) {
                        self.desk.halt(Handle { page, node: glide.node });
                    }
                    self.writing.slide(glide.wheel.map(|wheel| wheel.at));
                    // Si la persona se mueve, ya no quiere volver a donde estaba.
                    self.scroll = self.scroll.filter(|_| glide.by == Point::default());
                }
            }
            Command::Lift(after) => self.page.lift(after),
            Command::Key(is_down, key, code, modifiers, is_repeat) => {
                if is_down && !matches!(key.as_str(), "Escape" | "Shift" | "Control" | "Alt" | "Meta") {
                    self.touch();
                }
                self.page.key(is_down, &key, code, modifiers, is_repeat);
                self.writing.is_caret_stale = true;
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
                self.writing.is_caret_stale = true;
            }
            Command::Compose(text) => {
                self.page.compose(&text);
                self.writing.is_caret_stale = true;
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
            Command::Sleep => {
                self.left = self.fall_asleep().map(Box::new);
                self.is_closed |= self.left.is_some();
            }
            Command::Clean => {
                self.page.clean();
                let (nodes, objects) = self.page.counts();
                eprintln!("faro: quedan {nodes} nodos y {objects} objetos");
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

    /// La persona la tiene delante.
    fn is_seen(&self) -> bool {
        self.is_shown && !self.view.is_covered
    }

    /// Ha cambiado si se ve.
    fn look(&mut self) {
        let is_seen = self.is_seen();
        self.is_stale = true;
        self.unseen_since = if is_seen { None } else { self.unseen_since.or_else(|| Some(Instant::now())) };
        faro_window::put_thread_first(is_seen);
        self.page.set_hidden(!is_seen);
    }

    fn resize(&mut self) {
        let Taste { is_dark, is_calm, is_gradual } = self.view.taste;
        self.page.set_dark(is_dark);
        self.page.set_reduced_motion(is_calm);
        self.page.set_smooth_scroll(is_gradual);
        self.page.set_window_full(self.view.is_whole);
        self.page.resize(self.page_size(), self.view.scale * self.zoom);
        self.is_stale = true;
    }

    fn to_page(&self, at: Point) -> Point {
        Point::new(at.x / self.zoom, at.y / self.zoom)
    }

    /// Un paso de la rueda, en las medidas de la página.
    fn on_page(&self, wheel: &Wheel) -> Wheel {
        Wheel { at: self.to_page(wheel.at), delta: self.to_page(wheel.delta), ..*wheel }
    }

    fn mouse(&mut self, at: Point, what: Mouse, modifiers: Modifiers) {
        let place = self.to_page(at);
        if matches!(what, Mouse::Down { .. }) {
            self.touch();
        }
        self.mouse = if what == Mouse::Leave { None } else { Some((at, modifiers)) };
        if self.mouse.is_some() {
            self.writing.point(at);
        }
        self.writing.is_caret_stale |= what != Mouse::Move;
        let is_taken = self.page.mouse(place, what, modifiers);
        if matches!(what, Mouse::Down { button: 2, .. }) && !is_taken {
            self.look_at_pointer();
            (self.report)(Report::ContextMenu(at));
        }
        self.look_at_pointer();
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
        while let Some(is_full) = self.page.take_full_screen() {
            self.is_filled = is_full;
            (self.report)(Report::FullScreen(is_full));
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
            if self.mouse.is_some() {
                self.writing.change();
            }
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
            blocked: self.tally.count(),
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
pub(crate) use self::desk::tests::Still;
#[cfg(test)]
mod tests;
