//! Lo que cuentan las páginas y la interfaz.

use super::*;

/// Letras del resultado de la consola que se le dan a la interfaz.
const MAX_RESULT: usize = 20_000;
/// Veces que se vuelve a abrir la interfaz si falla. Si falla siempre, insistir no arregla nada.
const MAX_REVIVALS: u32 = 20;
/// Filas del árbol del inspector.
const MAX_ROWS: usize = 5000;

impl Browser {
    pub(super) fn hear(&mut self, window: &Window, id: u64, report: Report) {
        let (is_active, page_top) = (id == self.active, self.top());
        // Una descarga termina aunque se haya cerrado la pestaña desde la que se pidió.
        if let Report::Download(name, body) = &report {
            return self.download(name, body);
        }
        let Some(side) = self.side_mut(id) else { return };
        match report {
            // Venía de camino cuando se cambió de pestaña. Guardar el de cada una que no se ve son quince megas por pestaña.
            Report::Frame(_) if !is_active && id != INTERFACE => {}
            Report::Films(films) => {
                side.films = films;
                self.is_dirty |= is_active;
            }
            Report::Film => self.is_dirty |= is_active,
            Report::Frame(Frame { shown, caret, part, depth, films, delivery }) => {
                // Con esto recogido, el pintor ya puede hacer otro.
                drop(delivery);
                (side.caret, side.part, side.depth, side.films) = (caret, part, depth, films);
                let rows = shown.rows_unlike(side.frame.as_ref());
                side.frame = Some(shown);
                side.is_clear = None;
                (self.is_dirty, self.changed) = (true, self.changed + rows);
                if let Some(Caret { rect, .. }) = caret {
                    let top = if id == INTERFACE { 0.0 } else { page_top };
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
            Report::Wheeled(gesture, reaction) => self.gestures.hear(gesture, reaction),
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
                    self.popup(window, id, popup);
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
                    self.unfill(window);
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
            Report::FullScreen(is_wanted) => self.hear_screen(window, id, is_wanted),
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
        // Si falla hasta la página que lo cuenta no se insiste. La pestaña se queda como esté, y se puede cerrar.
        if Url::parse(url).is_ok_and(|url| pages::is_crash(&url)) {
            return;
        }
        self.dialogs.retain(|(owner, ..)| *owner != id);
        if id == self.active {
            self.unfill(window);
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
        let (x, y) = (Arg::Number(f64::from(at.x)), Arg::Number(f64::from(at.y) + self.top()));
        self.call("faroUI.context", &[Arg::Code(list), x, y]);
    }
}
