//! La ventana: reparte lo que hace la persona entre la interfaz y la pestaña que se ve, y junta los dibujos de las dos.

mod compose;
mod menu;
mod naps;
mod orders;
mod popups;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use faro_base::{Point, Size};
use faro_dom::NodeId;
use faro_js::ConsoleLevel;
use faro_url::Url;
use faro_web::{Caret, Dialog, DialogReply, Edit, Modifiers, Mouse, Popup};
use faro_window::{
    App, Cursor, Event, Film, Key, KeyEvent, Menu, MenuItem, MouseButton, Waker, Window, WindowOptions, clipboard_text,
    pick_files, pick_save_path, set_clipboard_text, system_is_dark, system_reduces_motion,
};

use crate::interface::{self, Arg};
use crate::profile::{Profile, default_dir};
use crate::rehearsal::{Rehearsal, Step};
use crate::tab::{
    Command, Line, Nap, Question, Reply, Report, Reporter, Shared, Sheet, Start, State, View, may_follow, spawn,
};
use crate::text::{FIELD, address, clip};
use crate::{Arguments, pages};
use menu::*;

/// Lo que ocupan las pestañas y la barra, en puntos. Es la altura de `header` en la interfaz.
const TOP: f64 = 84.0;
/// Las pestañas, que hacen de barra de título.
const STRIP: f64 = 40.0;
/// Dónde acaban los botones de la ventana.
const BUTTONS: f64 = 78.0;
/// Lo que ocupa el inspector.
const TOOLS: f64 = 280.0;
/// Cada cuánto se enciende y se apaga el cursor de texto.
const BLINK: Duration = Duration::from_millis(530);
/// Cada cuánto se guarda en disco lo que haya cambiado.
const SAVE: Duration = Duration::from_secs(5);

/// Lo que se atiende de las páginas antes de volver a mirar qué hace la persona.
const MAX_HEARD: usize = 500;
/// Letras de una dirección, y del resultado de la consola, que se le dan a la interfaz.
const MAX_SHOWN: usize = 4000;
const MAX_RESULT: usize = 20_000;
/// Veces que se vuelve a abrir la interfaz si falla. Si falla siempre, insistir no arregla nada.
const MAX_REVIVALS: u32 = 20;
/// Filas del árbol del inspector.
const MAX_ROWS: usize = 5000;

/// El número de la interfaz entre los que cuentan cosas. El de las pestañas empieza en uno.
const INTERFACE: u64 = 0;

/// A quién va el teclado, o sobre quién está el ratón.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Interface,
    Page,
}

/// La interfaz o una pestaña, vistas desde fuera.
struct Side {
    id: u64,
    line: Line,
    frame: Option<Sheet>,
    /// Los vídeos que se ven por los huecos de la página.
    films: Vec<Film>,
    caret: Option<Caret>,
    /// Qué parte de la página se ve, si no cabe entera.
    part: Option<(f32, f32)>,
    cursor: String,
    state: State,
    link: Option<String>,
    image: Option<String>,
    /// Desde cuándo no se ve.
    hidden_since: Instant,
    /// Cuándo se le pidió que se durmiera.
    asked: Option<Instant>,
    /// Está dormida, y con esto se despierta. Su hilo ya no existe, así que lo que se le diga se pierde.
    nap: Option<Box<Nap>>,
}

impl Side {
    fn new(id: u64, line: Line) -> Side {
        Side {
            id,
            line,
            frame: None,
            films: Vec::new(),
            caret: None,
            part: None,
            cursor: String::new(),
            state: State { is_loading: true, zoom: 1.0, ..State::default() },
            link: None,
            image: None,
            hidden_since: Instant::now(),
            asked: None,
            nap: None,
        }
    }

    fn tell(&self, command: Command) {
        self.line.tell(command);
    }
}

struct Browser {
    shared: Arc<Shared>,
    args: Arguments,
    /// Existe desde que se abre la ventana.
    interface: Option<Side>,
    tabs: Vec<Side>,
    active: u64,
    last_id: u64,
    inbox: Receiver<(u64, Report)>,
    outbox: Sender<(u64, Report)>,
    /// Lo que se ve, en píxeles.
    pixels: Vec<u8>,
    /// Lo que miden.
    composed: (usize, usize),
    has_new_films: bool,
    /// Hay que volver a juntar toda la ventana.
    is_dirty: bool,
    /// O solo estas filas de píxeles.
    changed: Range<usize>,
    /// La interfaz tiene algo abierto por encima, y todo es para ella.
    is_modal: bool,
    /// Quién tenía el teclado antes.
    before_modal: Option<Part>,
    has_tools: bool,
    focus: Part,
    is_focused: bool,
    /// Sobre quién está el ratón, y quién tiene un botón pulsado.
    over: Part,
    held: Option<(Part, u32, MouseButton)>,
    /// Hasta dónde llegan las pestañas; más allá, la barra arrastra la ventana.
    strip_end: f64,
    is_dark: bool,
    is_calm: bool,
    blink: Instant,
    is_caret_on: bool,
    last_save: Instant,
    /// Alguna pestaña ha soltado su página, y hay memoria que devolver.
    has_left: bool,
    /// Cuándo se miró a qué pestañas les toca dormirse.
    last_lull: Instant,
    /// El campo que ha abierto lo que hay por encima de la página.
    select: Option<(u64, NodeId)>,
    /// Hay un acento, o una palabra, a medio componer.
    is_composing: bool,
    dialogs: Vec<(u64, Question, Sender<Reply>)>,
    closed: Vec<String>,
    title: String,
    /// Píxeles por punto.
    scale: f64,
    /// La interfaz ya ha cargado, y se le puede hablar.
    is_ready: bool,
    /// Veces que se ha tenido que volver a abrir.
    revivals: u32,
    rehearsal: Option<Rehearsal>,
}

/// Abre el navegador, y vuelve al cerrar su ventana.
pub(crate) fn run(args: Arguments) -> Result<(), String> {
    let dir = if args.is_private { None } else { args.profile.clone().or_else(default_dir) };
    let shared = Arc::new(Shared::new(Profile::open(dir)));
    // Lo que había al cerrarse de golpe está en la página de inicio, y también se puede reabrir como lo cerrado a mano.
    let closed = shared.profile().interrupted.iter().rev().map(|(url, _)| url.clone()).collect();
    let (outbox, inbox) = channel();
    let is_dark = args.is_dark || system_is_dark();
    let now = Instant::now();
    let rehearsal = args.rehearsal.as_deref().map(Rehearsal::open).transpose()?;
    let browser = Browser {
        shared,
        args,
        interface: None,
        tabs: Vec::new(),
        active: 0,
        last_id: INTERFACE,
        inbox,
        outbox,
        pixels: Vec::new(),
        composed: (0, 0),
        has_new_films: false,
        is_dirty: true,
        changed: 0..0,
        is_modal: false,
        before_modal: None,
        has_tools: false,
        focus: Part::Interface,
        is_focused: true,
        over: Part::Page,
        held: None,
        strip_end: f64::MAX,
        is_dark,
        is_calm: system_reduces_motion(),
        blink: now,
        is_caret_on: true,
        last_save: now,
        has_left: false,
        last_lull: now,
        select: None,
        is_composing: false,
        dialogs: Vec::new(),
        closed,
        title: String::new(),
        scale: 1.0,
        is_ready: false,
        revivals: 0,
        rehearsal,
    };
    let options = WindowOptions {
        title: "Faro".to_owned(),
        width: 1240.0,
        height: 820.0,
        min_size: (520.0, 360.0),
        content_under_titlebar: true,
        menus: menus(),
    };
    faro_window::run(options, browser).map_err(|error| error.to_string())
}

impl App for Browser {
    fn event(&mut self, window: &Window, event: Event) {
        match event {
            Event::Resized => self.resize(window),
            Event::CloseRequested => self.quit(window),
            Event::Focused(is_focused) => {
                (self.is_focused, self.is_dirty) = (is_focused, true);
                let is_dark = self.args.is_dark || system_is_dark();
                let is_calm = system_reduces_motion();
                if (is_dark, is_calm) != (self.is_dark, self.is_calm) {
                    (self.is_dark, self.is_calm) = (is_dark, is_calm);
                    self.call("faroUI.dark", &[Arg::Flag(is_dark)]);
                    self.resize(window);
                }
            }
            Event::MouseMoved { x, y, modifiers } => {
                self.over(x, y, modifiers);
                self.mouse(self.over, x, y, Mouse::Move, modifiers);
                self.point(window);
            }
            Event::MouseLeft => self.mouse(self.over, -1.0, -1.0, Mouse::Leave, PLAIN),
            Event::MouseDown { button, x, y, clicks, modifiers } => self.press(window, button, x, y, clicks, modifiers),
            Event::MouseUp { button, x, y, modifiers } => {
                let (part, clicks, pressed) = self.held.take().unwrap_or((self.over, 1, button));
                // Con ⌃ se pulsó como secundario, y así se suelta aunque ya no esté ⌃.
                let button = if button == MouseButton::Left { pressed } else { button };
                self.mouse(part, x, y, Mouse::Up { button: number(button), clicks }, modifiers);
                self.over(x, y, modifiers);
            }
            Event::Scroll { x, y, dx, dy, modifiers } => {
                self.over(x, y, modifiers);
                let command = Command::Wheel(self.place(self.over, x, y), point(dx, dy), convert(modifiers));
                self.send(self.over, command);
            }
            Event::Magnify { amount, .. } => self.zoom(|zoom| zoom * (1.0 + amount as f32)),
            Event::KeyDown(key) => self.key(window, true, &key),
            Event::KeyUp(key) => self.key(window, false, &key),
            Event::Text(text) => {
                self.is_composing = false;
                self.send(self.focus, Command::Text(text));
            }
            Event::Composing(text) => {
                self.is_composing = !text.is_empty();
                self.blink = Instant::now();
                self.send(self.focus, Command::Compose(text));
            }
            Event::Menu(id) => {
                if let Some(order) = order(id) {
                    self.obey(window, order);
                }
            }
            Event::Woken => {}
        }
    }

    fn idle(&mut self, window: &Window) -> Option<Instant> {
        // Una página que no para de contar cosas no deja sin turno a lo demás.
        let mut heard = 0;
        while heard < MAX_HEARD
            && let Ok((id, report)) = self.inbox.try_recv()
        {
            heard += 1;
            self.hear(window, id, report);
        }
        self.rehearse(window);
        let now = Instant::now();
        self.lull(now);
        if now >= self.last_save + SAVE {
            self.last_save = now;
            self.shared.save();
            self.keep_session();
        }
        let has_caret = self.is_focused && self.side(self.focus).is_some_and(|side| side.caret.is_some());
        let turns = now.saturating_duration_since(self.blink).as_millis() / BLINK.as_millis();
        let is_on = turns.is_multiple_of(2);
        if has_caret && is_on != self.is_caret_on {
            self.is_caret_on = is_on;
            self.touch_caret();
        }
        self.refresh(window);
        let next = self.blink + BLINK * (turns as u32 + 1);
        let next = if has_caret { next.min(self.last_save + SAVE) } else { self.last_save + SAVE };
        let next = if heard == MAX_HEARD { now } else { next };
        Some(self.rehearsal.as_ref().map_or(next, |rehearsal| rehearsal.until.min(next)))
    }
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x as f32, y as f32)
}

fn number(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    }
}

fn save_photo(path: &str, (pixels, width, height): (Vec<u8>, usize, usize)) {
    let image = faro_base::Image::from_rgba(width as u32, height as u32, pixels);
    if let Some(Err(error)) = image.map(|image| std::fs::write(path, faro_image::png::encode(&image))) {
        eprintln!("faro: no se puede guardar {path}: {error}");
    }
}

fn convert(m: faro_window::Modifiers) -> Modifiers {
    Modifiers { shift: m.shift, control: m.control, alt: m.option, meta: m.command }
}

fn cursor(name: &str) -> Cursor {
    match name {
        "pointer" => Cursor::Pointer,
        "text" | "vertical-text" => Cursor::Text,
        "crosshair" | "cell" => Cursor::Crosshair,
        "grab" | "move" | "all-scroll" => Cursor::Grab,
        "grabbing" => Cursor::Grabbing,
        "not-allowed" | "no-drop" => Cursor::NotAllowed,
        "col-resize" | "ew-resize" | "e-resize" | "w-resize" => Cursor::ResizeHorizontal,
        "row-resize" | "ns-resize" | "n-resize" | "s-resize" => Cursor::ResizeVertical,
        "none" => Cursor::Hidden,
        _ => Cursor::Arrow,
    }
}

// ---------------------------------------------------------------------- las partes de la ventana

impl Browser {
    fn tab(&self) -> Option<&Side> {
        self.tabs.iter().find(|tab| tab.id == self.active)
    }

    fn side(&self, part: Part) -> Option<&Side> {
        match part {
            Part::Interface => self.interface.as_ref(),
            Part::Page => self.tab(),
        }
    }

    fn side_mut(&mut self, id: u64) -> Option<&mut Side> {
        self.interface.iter_mut().chain(&mut self.tabs).find(|side| side.id == id)
    }

    fn send(&self, part: Part, command: Command) {
        if let Some(side) = self.side(part) {
            side.tell(command);
        }
    }

    /// Llama a una función de la interfaz.
    fn call(&self, name: &str, args: &[Arg<'_>]) {
        // Al terminar de cargar se le cuenta todo.
        if !self.is_ready {
            return;
        }
        self.send(Part::Interface, Command::Run(interface::call(name, args)));
    }

    fn reporter(&self, window: &Window, id: u64) -> Reporter {
        let (outbox, waker): (_, Waker) = (std::sync::Mutex::new(self.outbox.clone()), window.waker());
        Arc::new(move |report| {
            let outbox = outbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if outbox.send((id, report)).is_ok() {
                waker.wake();
            }
        })
    }

    fn view(&self, window: &Window, part: Part) -> View {
        let ((width, height), scale) = (window.size(), window.scale() as f32);
        let height = match part {
            Part::Interface => height,
            Part::Page => height - TOP - if self.has_tools { TOOLS } else { 0.0 },
        };
        View {
            size: Size::new(width as f32, height.max(1.0) as f32),
            scale,
            is_dark: self.is_dark,
            is_calm: self.is_calm,
        }
    }

    fn resize(&mut self, window: &Window) {
        (self.is_dirty, self.scale) = (true, window.scale());
        if self.interface.is_none() {
            let view = self.view(window, Part::Interface);
            let reporter = self.reporter(window, INTERFACE);
            let line = spawn(Start::At(interface::url()), view, true, self.shared.clone(), reporter);
            self.interface = Some(Side::new(INTERFACE, line));
            let words = std::mem::take(&mut self.args.words);
            for word in &words {
                self.open(window, address(word), true, false);
            }
            if words.is_empty() {
                self.open(window, pages::home(), true, false);
            }
            return;
        }
        self.send(Part::Interface, Command::View(self.view(window, Part::Interface)));
        let view = self.view(window, Part::Page);
        self.tabs.iter().for_each(|tab| tab.tell(Command::View(view)));
    }

    /// Hace lo que toque del guion, si hay.
    fn rehearse(&mut self, window: &Window) {
        while let Some(step) = self.rehearsal.as_mut().and_then(Rehearsal::next) {
            match step {
                Step::Event(event) => self.event(window, event),
                Step::Photo(path) => {
                    self.refresh(window);
                    // Lo que enseña el sistema, y no lo que se le ha dado: así también se ve si se ha perdido algo por el camino.
                    let Some((pixels, width, height)) = window.picture() else { continue };
                    let mut expected = self.pixels.clone();
                    self.films().iter().for_each(|film| film.lay_under(&mut expected, width));
                    if pixels != expected {
                        eprintln!("faro: la ventana no enseña lo que se ha dibujado");
                    }
                    save_photo(&path, (pixels, width, height));
                }
                Step::Portrait(path) => match window.photograph() {
                    Some(photo) => save_photo(&path, photo),
                    None => eprintln!("faro: el sistema no deja fotografiar la ventana"),
                },
                Step::Sleep => {
                    let hidden = self.tabs.iter().filter(|tab| tab.id != self.active).map(|tab| tab.id);
                    for id in hidden.collect::<Vec<_>>() {
                        self.ask_to_sleep(id, Instant::now());
                    }
                }
                Step::Close => {
                    self.rehearsal = None;
                    self.quit(window);
                }
            }
        }
    }

    fn keep_session(&self) {
        let is_page = |state: &&State| ["http:", "https:", "file:"].iter().any(|scheme| state.url.starts_with(scheme));
        let tabs = self.tabs.iter().map(|tab| &tab.state).filter(is_page).filter(|state| state.url.len() < 8192);
        let tabs: Vec<_> = tabs.map(|state| (state.url.clone(), state.title.clone())).collect();
        self.shared.profile().keep_session(&tabs);
    }

    fn quit(&mut self, window: &Window) {
        self.shared.save();
        self.shared.profile().end_session();
        self.dialogs.clear();
        self.interface.iter().chain(&self.tabs).for_each(|side| side.tell(Command::Close));
        window.close();
    }

    // ------------------------------------------------------------------ pestañas

    /// Abre una pestaña, delante o detrás, al final o junto a la que se ve.
    fn open(&mut self, window: &Window, url: Url, is_front: bool, is_beside: bool) {
        // La interfaz no es una página más: escrita en la barra, no hay nada que enseñar.
        let url = if url == interface::url() { pages::home() } else { url };
        self.last_id += 1;
        let id = self.last_id;
        let is_home = url == pages::home();
        let first = Start::At(url);
        let line =
            spawn(first, self.view(window, Part::Page), is_front, self.shared.clone(), self.reporter(window, id));
        let at = self.tabs.iter().position(|tab| tab.id == self.active).filter(|_| is_beside);
        self.tabs.insert(at.map_or(self.tabs.len(), |at| at + 1), Side::new(id, line));
        if is_front {
            self.activate(window, id);
            self.focus(if is_home { Part::Interface } else { Part::Page });
            if is_home {
                self.call("faroUI.focusAddress", &[]);
            }
        }
        self.show_tabs();
    }

    fn activate(&mut self, window: &Window, id: u64) {
        if id == self.active || !self.tabs.iter().any(|tab| tab.id == id) {
            return;
        }
        // Lo que se estuviera escribiendo en la barra era para la otra.
        self.focus(Part::Page);
        let old = self.active;
        self.active = id;
        // La que está esperando una respuesta no podrá volver a dibujarse hasta que la tenga.
        let is_stuck = self.dialogs.iter().any(|(owner, ..)| *owner == old);
        if let Some(old) = self.side_mut(old).filter(|side| side.id != INTERFACE) {
            old.tell(Command::Show(false));
            old.hidden_since = Instant::now();
            if !is_stuck {
                old.frame = None;
                old.films.clear();
            }
        }
        self.wake(window, id);
        self.send(Part::Page, Command::Show(true));
        self.is_dirty = true;
        self.select = None;
        self.call("faroUI.clear", &[]);
        self.call("faroUI.clearLog", &[]);
        self.show_state();
        self.show_tabs();
        self.ask_next();
    }

    fn close(&mut self, window: &Window, id: u64) {
        let Some(at) = self.tabs.iter().position(|tab| tab.id == id) else { return };
        let tab = self.tabs.remove(at);
        tab.tell(Command::Close);
        self.has_left = true;
        self.dialogs.retain(|(owner, ..)| *owner != id);
        if !tab.state.url.is_empty() {
            self.closed.push(tab.state.url);
        }
        if self.tabs.is_empty() {
            self.quit(window);
            return;
        }
        if id == self.active {
            let next = self.tabs[at.min(self.tabs.len() - 1)].id;
            self.active = INTERFACE;
            self.activate(window, next);
        }
        self.show_tabs();
    }

    /// Pasa a la pestaña que está a esa distancia, dando la vuelta.
    fn turn(&mut self, window: &Window, steps: isize) {
        let Some(at) = self.tabs.iter().position(|tab| tab.id == self.active) else { return };
        let to = (at as isize + steps).rem_euclid(self.tabs.len() as isize) as usize;
        self.activate(window, self.tabs[to].id);
    }

    fn show_tabs(&self) {
        let tabs = self.tabs.iter().map(|tab| {
            let state = &tab.state;
            let texts = [clip(state.name(), 300).as_str(), state.icon.as_str()].map(crate::text::quote).join(",");
            format!("[{},{texts},{},{}]", tab.id, state.is_loading, tab.nap.is_some())
        });
        let list = format!("[{}]", tabs.collect::<Vec<_>>().join(","));
        self.call("faroUI.showTabs", &[Arg::Code(list), Arg::Number(self.active as f64)]);
    }

    fn show_state(&mut self) {
        let Some(state) = self.tab().map(|tab| tab.state.clone()) else { return };
        let is_marked = self.shared.profile().is_bookmarked(&state.url);
        let code = format!(
            "{{url:{},host:{},isFailed:{},isLoading:{},back:{},forward:{},marked:{is_marked}}}",
            crate::text::quote(&clip(&state.url, MAX_SHOWN)),
            crate::text::quote(&crate::text::shown_host(&state.url)),
            state.is_failed,
            state.is_loading,
            state.can_go_back,
            state.can_go_forward
        );
        self.call("faroUI.showState", &[Arg::Code(code)]);
        self.title = state.title;
    }

    fn zoom(&mut self, change: impl Fn(f32) -> f32) {
        let active = self.active;
        let Some(tab) = self.side_mut(active) else { return };
        let zoom = (change(tab.state.zoom).clamp(0.3, 5.0) * 100.0).round() / 100.0;
        if (zoom - tab.state.zoom).abs() < 0.001 {
            return;
        }
        tab.state.zoom = zoom;
        tab.tell(Command::Zoom(zoom));
        let text = format!("{} %", (zoom * 100.0).round());
        self.call("faroUI.showNotice", &[Arg::Text(&text)]);
    }

    // ------------------------------------------------------------------ ratón y teclado

    /// Un punto de la ventana en las coordenadas de una parte.
    fn place(&self, part: Part, x: f64, y: f64) -> Point {
        point(x, if part == Part::Page { y - TOP } else { y })
    }

    fn mouse(&self, part: Part, x: f64, y: f64, what: Mouse, modifiers: faro_window::Modifiers) {
        self.send(part, Command::Mouse(self.place(part, x, y), what, convert(modifiers)));
    }

    /// Qué hay en un punto: la interfaz donde haya dibujado algo y, donde no, la página.
    fn part_at(&self, x: f64, y: f64) -> Part {
        if self.is_modal || y < TOP {
            return Part::Interface;
        }
        let frame = self.interface.as_ref().and_then(|side| side.frame.as_ref()).map(|sheet| &sheet.surface);
        let is_covered = frame.is_some_and(|frame| {
            let scale = self.scale;
            frame.pixel((x * scale) as u32, (y * scale) as u32).is_some_and(|pixel| pixel[3] > 128)
        });
        if is_covered { Part::Interface } else { Part::Page }
    }

    /// El ratón está en otro sitio. Con un botón pulsado sigue siendo de quien lo tenía.
    fn over(&mut self, x: f64, y: f64, modifiers: faro_window::Modifiers) {
        let part = self.held.map_or_else(|| self.part_at(x, y), |(part, ..)| part);
        if part != self.over {
            self.mouse(self.over, x, y, Mouse::Leave, modifiers);
            self.over = part;
        }
    }

    fn point(&self, window: &Window) {
        window.set_cursor(self.side(self.over).map_or(Cursor::Arrow, |side| cursor(&side.cursor)));
    }

    fn press(
        &mut self,
        window: &Window,
        button: MouseButton,
        x: f64,
        y: f64,
        clicks: u32,
        modifiers: faro_window::Modifiers,
    ) {
        // Pulsar en otro sitio deja como esté lo que se estuviera componiendo.
        if std::mem::take(&mut self.is_composing) {
            window.stop_composing();
            self.send(self.focus, Command::Settle);
        }
        // Una ventana del sistema se puede haber quedado con el momento de soltar el botón de antes.
        self.held = None;
        self.over(x, y, modifiers);
        let part = self.over;
        let is_title = part == Part::Interface && y < STRIP && (x > self.strip_end || x < BUTTONS) && !self.is_modal;
        if is_title && button == MouseButton::Left {
            if clicks == 2 {
                window.toggle_zoom()
            } else {
                window.start_drag()
            }
            return;
        }
        // Con ⌃ el botón principal hace de secundario.
        let button = if modifiers.control && button == MouseButton::Left { MouseButton::Right } else { button };
        self.held = Some((part, clicks, button));
        self.focus(part);
        self.mouse(part, x, y, Mouse::Down { button: number(button), clicks }, modifiers);
    }

    fn focus(&mut self, part: Part) {
        self.blink = Instant::now();
        if part != self.focus {
            self.focus = part;
            self.is_dirty = true;
            if part == Part::Page {
                self.call("faroUI.leave", &[]);
            }
        }
    }

    fn key(&mut self, window: &Window, is_down: bool, event: &KeyEvent) {
        self.blink = Instant::now();
        let key = match event.key {
            Key::Char(c) => c.to_string(),
            Key::Dead => "Dead".to_owned(),
            Key::Named(name) => name.to_owned(),
        };
        // ⌃⇥ cambia de pestaña.
        if is_down && key == "Tab" && event.modifiers.control {
            self.turn(window, if event.modifiers.shift { -1 } else { 1 });
            return;
        }
        // ⌘1 a ⌘9 van a una pestaña; el nueve, a la última.
        if is_down
            && event.modifiers.command
            && let Some(n @ 1..=9) = key.parse::<usize>().ok()
        {
            let at = if n == 9 { self.tabs.len() } else { n };
            if let Some(tab) = self.tabs.get(at.wrapping_sub(1)) {
                self.activate(window, tab.id);
            }
            return;
        }
        if is_down && key == "Escape" && self.focus == Part::Page && self.tab().is_some_and(|tab| tab.state.is_loading)
        {
            self.send(Part::Page, Command::Stop);
        }
        self.send(self.focus, Command::Key(is_down, key, event.code, convert(event.modifiers), event.repeat));
    }

    // ------------------------------------------------------------------ lo que cuentan las páginas

    fn hear(&mut self, window: &Window, id: u64, report: Report) {
        let is_active = id == self.active;
        // Una descarga termina aunque se haya cerrado la pestaña desde la que se pidió.
        if let Report::Download(name, body) = &report {
            return self.download(name, body);
        }
        let Some(side) = self.side_mut(id) else { return };
        match report {
            // Venía de camino cuando se cambió de pestaña. Guardar el de cada una que no se ve son quince megas por pestaña.
            Report::Frame(..) if !is_active && id != INTERFACE => side.tell(Command::Presented(Sheet::blank())),
            Report::Films(films) => {
                side.films = films;
                self.has_new_films |= is_active;
            }
            Report::Frame(sheet, changed, caret, part, films) => {
                self.has_new_films |= is_active && side.films != films;
                let Some(side) = self.side_mut(id) else { return };
                side.films = films;
                let size = |sheet: &Sheet| (sheet.surface.width(), sheet.surface.height());
                let is_other = (side.caret, side.part) != (caret, part)
                    || side.frame.as_ref().is_none_or(|old| size(old) != size(&sheet));
                (side.caret, side.part) = (caret, part);
                let old = side.frame.replace(sheet);
                side.tell(Command::Presented(old.unwrap_or_else(Sheet::blank)));
                self.is_dirty |= is_other;
                if let Some(area) = changed {
                    let top = if id == INTERFACE { 0 } else { self.top_row() };
                    self.touch(top + area.y as usize..top + area.bottom() as usize);
                }
                if let Some(Caret { rect, .. }) = caret {
                    let top = if id == INTERFACE { 0.0 } else { TOP };
                    window.set_caret(f64::from(rect.x), f64::from(rect.y) + top, f64::from(rect.height));
                }
            }
            Report::State(state) => {
                let zoom = side.state.zoom;
                side.state = State { zoom, ..state };
                self.show_tabs();
                if is_active {
                    self.show_state();
                    window.set_title(if self.title.is_empty() { "Faro" } else { &self.title });
                }
            }
            Report::Cursor(cursor) => {
                side.cursor = cursor;
                self.point(window);
            }
            Report::Hovered(link, image) => {
                (side.link, side.image) = (link.clone(), image);
                if is_active {
                    self.call("faroUI.showStatus", &[Arg::Text(&clip(&link.unwrap_or_default(), MAX_SHOWN))]);
                }
            }
            // Una pestaña que no se ve abriría sus listas, o la ventana de elegir archivos, encima de otra página.
            Report::Popup(popup) => {
                if is_active {
                    self.popup(id, popup);
                }
            }
            Report::NewTab(url, is_front) => self.open(window, url, is_front && is_active, true),
            Report::Blocked(url) => {
                if is_active {
                    let host = self.tab().map(|tab| crate::text::shown_host(&tab.state.url)).unwrap_or_default();
                    let who = if host.is_empty() { "Esta página" } else { &host };
                    let text = format!("{who} quería abrir otra pestaña");
                    self.call("faroUI.showNotice", &[Arg::Text(&text), Arg::Text(&url.href())]);
                }
            }
            Report::Dialog(dialog, reply) => {
                let is_first = !self.dialogs.iter().any(|(owner, ..)| *owner == id);
                self.dialogs.push((id, dialog, reply));
                if is_active && is_first {
                    self.focus(Part::Interface);
                    self.ask_next();
                }
            }
            Report::Console(level, text) => {
                if is_active {
                    let level = match level {
                        ConsoleLevel::Error => "error",
                        ConsoleLevel::Warn => "warn",
                        _ => "",
                    };
                    self.call("faroUI.line", &[Arg::Text(level), Arg::Text(&text)]);
                }
            }
            Report::Evaluated(result) => {
                let (level, text) = match &result {
                    Ok(text) => ("", text),
                    Err(text) => ("error", text),
                };
                self.call("faroUI.line", &[Arg::Text(level), Arg::Text(&clip(text, MAX_RESULT))]);
            }
            Report::Document(text) => {
                let rows = interface::orders(&text).take(MAX_ROWS).map(interface::list).collect::<Vec<_>>().join(",");
                self.call("faroUI.showTree", &[Arg::Code(format!("[{rows}]"))]);
            }
            Report::Copied(text) => set_clipboard_text(&text),
            Report::Found(which, count) => {
                self.call("faroUI.found", &[Arg::Number(which as f64), Arg::Number(count as f64)]);
            }
            Report::Download(..) => {}
            // Solo manda la interfaz.
            Report::Orders(_) if id != INTERFACE => {}
            Report::Orders(text) => {
                for order in interface::orders(&text) {
                    self.ask(window, &order);
                }
            }
            Report::ContextMenu(at) => {
                if is_active {
                    self.context_menu(at);
                }
            }
            Report::Asleep(nap) => {
                side.nap = Some(nap);
                self.has_left = true;
                // Se ha vuelto a mirar justo cuando se dormía.
                if is_active {
                    self.wake(window, id);
                }
                self.show_tabs();
            }
            Report::Crashed(url) => {
                eprintln!("faro: el motor ha fallado con {url}");
                self.revive(window, id, &url);
            }
        }
    }

    /// Pone una pestaña vacía en el sitio de una que ha fallado.
    fn revive(&mut self, window: &Window, id: u64, url: &str) {
        let reporter = self.reporter(window, id);
        if id == INTERFACE {
            // Sin ella no hay ventana que valga. Al terminar de cargar pide que se le cuente todo.
            self.revivals += 1;
            if self.revivals <= MAX_REVIVALS {
                (self.is_ready, self.is_modal, self.before_modal, self.select) = (false, false, None, None);
                let view = self.view(window, Part::Interface);
                self.interface =
                    Some(Side::new(id, spawn(Start::At(interface::url()), view, true, self.shared.clone(), reporter)));
            }
            return;
        }
        self.dialogs.retain(|(owner, ..)| *owner != id);
        if id == self.active {
            self.call("faroUI.clear", &[]);
        }
        let view = self.view(window, Part::Page);
        let line = spawn(Start::At(pages::crash(url)), view, id == self.active, self.shared.clone(), reporter);
        if let Some(side) = self.side_mut(id) {
            *side = Side::new(id, line);
        }
    }

    fn context_menu(&self, at: Point) {
        let Some(tab) = self.tab() else { return };
        let item = |id: String, text: &str, is_off: bool| {
            format!("{{id:{},text:{},off:{is_off}}}", crate::text::quote(&id), crate::text::quote(text))
        };
        let with = |order: &str, value: &str| format!("{order}{FIELD}{value}");
        let mut items = Vec::new();
        // Lo mismo que se podría abrir pulsándolo.
        let from = Url::parse(&tab.state.url).ok();
        let is_good = |to: &&String| {
            from.as_ref().zip(Url::parse(to).ok()).is_some_and(|(from, to)| may_follow(from, &to, false))
        };
        if let Some(link) = tab.link.as_ref().filter(is_good) {
            items.push(item(with("openbehind", link), "Abrir el enlace en otra pestaña", false));
            items.push(item(with("copytext", link), "Copiar la dirección del enlace", false));
            items.push("null".to_owned());
        }
        if let Some(image) = tab.image.as_ref().filter(is_good) {
            items.push(item(with("openbehind", image), "Abrir la imagen en otra pestaña", false));
            items.push(item(with("copytext", image), "Copiar la dirección de la imagen", false));
            items.push("null".to_owned());
        }
        items.push(item("copy".to_owned(), "Copiar", false));
        items.push("null".to_owned());
        items.push(item(with("go", "-1"), "Atrás", !tab.state.can_go_back));
        items.push(item(with("go", "1"), "Adelante", !tab.state.can_go_forward));
        items.push(item("reload".to_owned(), "Recargar", false));
        items.push("null".to_owned());
        let host = crate::text::shown_host(&tab.state.url);
        if !host.is_empty() {
            let text = if self.is_sleepless(&tab.state.url) { "Dejar que se duerma" } else { "No dormir nunca" };
            items.push(item(with("sleepless", &host), &format!("{text} {host}"), false));
        }
        items.push(item("source".to_owned(), "Ver el código fuente", false));
        items.push(item("tools".to_owned(), "Inspector", false));
        let list = format!("[{}]", items.join(","));
        let (x, y) = (Arg::Number(f64::from(at.x)), Arg::Number(f64::from(at.y) + TOP));
        self.call("faroUI.context", &[Arg::Code(list), x, y]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_orden_del_menu_tiene_su_numero_y_su_atajo() {
        let all: Vec<_> = MENUS.iter().flat_map(|(_, items)| items.iter().flatten()).collect();
        for (i, item) in all.iter().enumerate() {
            assert_eq!(order(item.1 as u32), Some(item.1));
            let is_repeated = all[..i].iter().any(|other| other.1 == item.1 || (other.2, other.3) == (item.2, item.3));
            assert!(!is_repeated, "{} se repite", item.0);
        }
    }
}
