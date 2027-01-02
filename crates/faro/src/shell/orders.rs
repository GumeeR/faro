//! Lo que se pide: desde los menús, con el teclado o desde la interfaz.

use faro_base::Image;
use faro_gfx::Surface;

use super::*;

impl Browser {
    pub(super) fn obey(&mut self, window: &Window, order: Order) {
        let edit = |edit| Command::Edit(edit, None);
        // Lo que se hace en la barra o al lado de la página necesita que se vean.
        if matches!(order, Order::Address | Order::Find | Order::Tools) {
            self.unfill(window);
        }
        match order {
            Order::NewTab => self.open(window, pages::home(), true, false),
            Order::CloseTab => self.close(window, self.active),
            Order::ReopenTab => {
                if let Some(url) = self.closed.pop().and_then(|url| Url::parse(&url).ok()) {
                    self.open(window, url, true, true);
                }
            }
            Order::Address => {
                self.focus(Part::Interface);
                self.call("faroUI.focusAddress", &[]);
            }
            Order::Capture => self.capture(window),
            Order::Undo => self.send(self.focus, edit(Edit::Undo)),
            Order::Redo => self.send(self.focus, edit(Edit::Redo)),
            Order::Cut => self.send(self.focus, edit(Edit::Cut)),
            Order::Copy => self.send(self.focus, edit(Edit::Copy)),
            Order::SelectAll => self.send(self.focus, edit(Edit::SelectAll)),
            Order::Paste => self.send(self.focus, Command::Edit(Edit::Paste, clipboard_text())),
            Order::Find => {
                self.focus(Part::Interface);
                self.call("faroUI.openFind", &[]);
            }
            Order::FindNext => self.send(Part::Interface, Command::Run("$('next').click()".to_owned())),
            Order::FindPrevious => self.send(Part::Interface, Command::Run("$('previous').click()".to_owned())),
            Order::Reload => self.drive(Command::Reload),
            Order::Bigger => self.zoom(|zoom| zoom * 1.1),
            Order::Smaller => self.zoom(|zoom| zoom / 1.1),
            Order::NormalSize => self.zoom(|_| 1.0),
            Order::Source => {
                let url = self.tab().map(|tab| format!("view-source:{}", tab.state.url));
                if let Some(url) = url.and_then(|url| Url::parse(&url).ok()) {
                    self.open(window, url, true, true);
                }
            }
            Order::Tools => self.toggle_tools(window),
            Order::FullScreen if self.filled.is_some() => self.unfill(window),
            Order::FullScreen => window.set_full_screen(!window.is_full_screen()),
            Order::Back => self.drive(Command::Go(-1)),
            Order::Forward => self.drive(Command::Go(1)),
            Order::Home => self.drive(Command::Open(pages::home())),
            Order::History => {
                let url = Url::parse("faro:historial").expect("es una dirección correcta");
                self.open(window, url, true, true);
                self.focus(Part::Page);
            }
            Order::Bookmark => self.bookmark(),
            Order::NextTab => self.turn(window, 1),
            Order::PreviousTab => self.turn(window, -1),
        }
    }

    /// Lleva a otro sitio la pestaña que se ve. Lo que estuviera preguntando ya no hace falta.
    pub(super) fn drive(&mut self, command: Command) {
        self.focus(Part::Page);
        if self.dialogs.iter().any(|(owner, ..)| *owner == self.active) {
            self.call("faroUI.clear", &[]);
            self.dialogs.retain(|(owner, ..)| *owner != self.active);
        }
        self.send(Part::Page, command);
    }

    pub(super) fn toggle_tools(&mut self, window: &Window) {
        self.has_tools = !self.has_tools;
        self.call("faroUI.showTools", &[Arg::Flag(self.has_tools)]);
        self.focus(if self.has_tools { Part::Interface } else { Part::Page });
        self.resize(window);
    }

    pub(super) fn bookmark(&mut self) {
        let Some((url, title)) = self.tab().map(|tab| (tab.state.url.clone(), tab.state.title.clone())) else { return };
        let is_marked = {
            let mut profile = self.shared.profile();
            profile.toggle_bookmark(&url, &title);
            profile.is_bookmarked(&url)
        };
        let text = if is_marked { "Marcador añadido" } else { "Marcador quitado" };
        self.call("faroUI.showNotice", &[Arg::Text(text)]);
        self.show_state();
    }

    /// Bloquea o deja de bloquear los anuncios en este sitio o en todos, y vuelve a pedir la página.
    fn turn_shield(&mut self, is_everywhere: bool) {
        let Some(url) = self.tab().map(|tab| tab.state.url.clone()) else { return };
        let Some(text) = self.shared.turn_shield(&url, is_everywhere) else { return };
        self.drive(Command::Reload);
        self.call("faroUI.showNotice", &[Arg::Text(&text)]);
        self.show_state();
    }

    /// Lo que se ve de la página, con sus vídeos y sin la interfaz.
    pub(super) fn page_picture(&self) -> Option<Image> {
        let tab = self.tab()?;
        let shown = tab.frame.as_ref()?;
        let (width, height) = shown.size();
        let mut page = Surface::new(width as u32, height as u32);
        page.pixels_mut().copy_from_slice(&shown.pixels());
        let films = tab.films.iter().filter_map(|film| film.now(0.0));
        films.for_each(|film| film.lay_under(page.pixels_mut().as_flattened_mut(), width));
        Some(page.to_image())
    }

    /// Guarda lo que se ve de la página en una imagen.
    pub(super) fn capture(&mut self, window: &Window) {
        let Some(image) = self.page_picture() else { return };
        self.outside(window, move |browser| {
            let Some(path) = pick_save_path("captura.png") else { return };
            let done = std::fs::write(&path, faro_image::png::encode(&image));
            browser.saved(&path, done);
        });
    }

    pub(super) fn saved(&self, path: &std::path::Path, done: std::io::Result<()>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let text = match done {
            Ok(()) => format!("Se ha guardado «{name}»"),
            Err(error) => format!("No se ha podido guardar «{name}»: {error}"),
        };
        self.call("faroUI.showNotice", &[Arg::Text(&text)]);
    }

    /// Deja una descarga en la carpeta de siempre, sin pisar nada.
    pub(super) fn download(&self, name: &str, body: &[u8]) {
        let Some(home) = std::env::var_os("HOME") else { return };
        let dir = PathBuf::from(home).join("Downloads");
        match crate::downloads::save(&dir, name, body) {
            Ok(path) => self.saved(&path, Ok(())),
            Err(error) => self.saved(&dir.join(name), Err(error)),
        }
    }

    /// Olvida lo que se ha visitado, las cookies, la caché y lo que han guardado las páginas.
    pub(super) fn forget(&mut self) {
        self.shared.client.cookies().retain(|_| false);
        self.shared.client.clear_cache();
        self.shared.profile().forget();
        self.shared.vault.clear();
        self.shared.save();
        self.keep_session();
        self.closed.clear();
        self.call(
            "faroUI.showNotice",
            &[Arg::Text("Se han borrado el historial, las cookies y los datos de las páginas")],
        );
    }

    /// Enseña el siguiente aviso de la pestaña que se ve.
    pub(super) fn ask_next(&self) {
        let Some((_, question, _)) = self.dialogs.iter().find(|(owner, ..)| *owner == self.active) else { return };
        let (kind, message, value) = match &question.dialog {
            Dialog::Alert(message) => ("alert", message, ""),
            Dialog::Confirm(message) => ("confirm", message, ""),
            Dialog::Prompt(message, value) => ("prompt", message, value.as_str()),
        };
        let host = self.tab().map(|tab| crate::text::shown_host(&tab.state.url)).unwrap_or_default();
        let who = match host.as_str() {
            _ if question.is_ours => "Faro pregunta".to_owned(),
            "" => "Esta página dice".to_owned(),
            host => format!("{host} dice"),
        };
        let can_silence = Arg::Flag(question.can_silence);
        let texts = [kind, &who, message, value].map(Arg::Text);
        self.call("faroUI.openDialog", &texts.into_iter().chain([can_silence]).collect::<Vec<_>>());
    }

    /// Lo que pide la interfaz.
    pub(super) fn ask(&mut self, window: &Window, order: &[&str]) {
        let text = order.get(1).copied().unwrap_or("");
        let id = || text.parse::<u64>().unwrap_or(INTERFACE);
        match order[0] {
            "ready" => {
                self.is_ready = true;
                self.call("faroUI.whole", &[Arg::Flag(window.is_full_screen())]);
                self.call("faroUI.showTools", &[Arg::Flag(self.has_tools)]);
                self.call("faroUI.dark", &[Arg::Flag(self.taste.is_dark)]);
                self.show_tabs();
                self.show_state();
                if self.focus == Part::Interface {
                    self.call("faroUI.focusAddress", &[]);
                }
                self.ask_next();
            }
            "strip" => self.strip_end = text.parse().unwrap_or(f64::MAX),
            "modal" => {
                self.is_modal = text == "1";
                // Mientras haya algo abierto el teclado es suyo, y después vuelve a quien lo tenía.
                if self.is_modal {
                    self.before_modal = self.before_modal.or(Some(self.focus));
                    self.focus(Part::Interface);
                } else if let Some(part) = self.before_modal.take() {
                    self.focus(part);
                }
            }
            "page" => self.focus(Part::Page),
            "activate" => {
                self.activate(window, id());
                self.focus(Part::Page);
            }
            "sleepless" => self.toggle_sleepless(text),
            "close" => self.close(window, id()),
            "order" => {
                let place = |tab: &Side| order[1..].iter().position(|id| id.parse() == Ok(tab.id));
                self.tabs.sort_by_key(|tab| place(tab).unwrap_or(usize::MAX));
            }
            "new" => self.obey(window, Order::NewTab),
            "open" => self.drive(Command::Open(address(text))),
            "opennew" => self.open(window, address(text), true, true),
            "openbehind" => self.open(window, address(text), false, true),
            "copytext" => set_clipboard_text(text),
            "go" => self.drive(Command::Go(text.parse().unwrap_or(0))),
            "reload" => self.drive(Command::Reload),
            "stop" => self.drive(Command::Stop),
            "mark" => self.bookmark(),
            "shield" => self.turn_shield(text == "all"),
            "copy" => self.send(Part::Page, Command::Edit(Edit::Copy, None)),
            "suggest" => {
                let found = self.shared.profile().suggest(text, 8);
                let pairs = found.iter().map(|(url, title)| interface::list([url.as_str(), title.as_str()]));
                let list = format!("[{}]", pairs.collect::<Vec<_>>().join(","));
                self.call("faroUI.offer", &[Arg::Code(list)]);
            }
            "search" => self.send(Part::Page, Command::Find(text.to_owned(), order.get(2) == Some(&"1"))),
            "choose" => {
                if let Some((owner, node)) = self.select.take()
                    && let (Some(tab), Ok(index)) = (self.side_mut(owner), text.parse())
                {
                    tab.tell(Command::Choose(node, index));
                }
            }
            "pick" => {
                let is_done = order.get(2) == Some(&"1");
                let chosen = if is_done { self.select.take() } else { self.select };
                if let Some((owner, node)) = chosen
                    && let Some(tab) = self.side_mut(owner)
                {
                    tab.tell(Command::Pick(node, text.to_owned(), is_done));
                }
            }
            "answer" => {
                let at = self.dialogs.iter().position(|(owner, ..)| *owner == self.active);
                if let Some(at) = at {
                    let (_, _, reply) = self.dialogs.remove(at);
                    let value = order.get(2).copied().unwrap_or("").to_owned();
                    let silences = order.get(3) == Some(&"1");
                    let answer = if text == "1" { DialogReply::Accept(value) } else { DialogReply::Cancel };
                    let _ = reply.send(Reply { reply: answer, silences });
                    self.ask_next();
                }
            }
            // La pregunta de una página, si la había, ha quedado tapada por una de la interfaz.
            "unanswered" => self.ask_next(),
            "evaluate" => self.send(Part::Page, Command::Evaluate(text.to_owned())),
            "inspect" => self.send(Part::Page, Command::Inspect),
            "forget" => self.forget(),
            "history" => self.obey(window, Order::History),
            "find" => self.obey(window, Order::Find),
            "capture" => self.capture(window),
            "bigger" => self.obey(window, Order::Bigger),
            "smaller" => self.obey(window, Order::Smaller),
            "normal" => self.obey(window, Order::NormalSize),
            "source" => self.obey(window, Order::Source),
            "tools" => self.toggle_tools(window),
            "about" => self.open(window, Url::parse("faro:acerca").expect("es una dirección correcta"), true, true),
            other => eprintln!("faro: la interfaz pide algo que no existe: {other}"),
        }
    }
}
