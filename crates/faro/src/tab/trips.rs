//! Ir de una página a otra: lo pide la persona o la propia página, y se apunta en el historial.

use super::*;

/// Páginas a las que se puede volver.
const MAX_STOPS: usize = 100;
/// Lo más larga que puede ser una dirección para apuntarla en el historial.
const MAX_NOTED: usize = 8 << 10;

impl Tab {
    pub(super) fn visit(&mut self, mut visit: Visit) {
        // La interfaz no es una página más: dentro de una pestaña parecería otra ventana de Faro.
        if !self.is_interface && visit.url.scheme() == "faro" && visit.url.path() == "interfaz" {
            visit.url = pages::home();
        }
        self.trip += 1;
        self.is_traveling = true;
        // El anterior ya no hace falta.
        std::mem::take(&mut self.canceller).cancel();
        if visit.is_by_person {
            self.permits.leave();
        }
        let trip = self.trip;
        if let Some(answer) = pages::internal(&visit.url, &self.shared) {
            self.arrive(visit, Ok(answer));
            return;
        }
        let (client, sender, canceller) = (self.shared.client.clone(), self.sender.clone(), self.canceller.clone());
        let body = move || {
            // El código fuente se pide como la página, y se enseña como texto.
            let source = visit.url.href().strip_prefix("view-source:").and_then(|url| Url::parse(url).ok());
            let url = source.unwrap_or_else(|| visit.url.clone());
            let is_back = visit.how == How::Wake;
            let outcome =
                Online::open_unless(&canceller, &client, url, visit.from.as_ref(), visit.post.clone(), is_back);
            let _ = sender.send(Command::Arrived(trip, Box::new(visit), outcome));
        };
        if std::thread::Builder::new().spawn(body).is_err() {
            self.is_traveling = false;
            let text = "No quedan recursos en el equipo para abrir otra página".to_owned();
            (self.report)(Report::Console(ConsoleLevel::Error, text));
        }
    }

    pub(super) fn travel(&mut self, steps: i32) {
        if self.page.go(steps) {
            return;
        }
        let Some(to) = self.at.checked_add_signed(steps as isize).filter(|to| *to < self.stops.len()) else { return };
        let url = self.stops[to].url.clone();
        self.visit(Visit::asked(url, How::Travel(to)));
    }

    pub(super) fn arrive(&mut self, visit: Visit, outcome: Outcome) {
        self.is_traveling = false;
        let mut answer = outcome.unwrap_or_else(|error| pages::failure(&visit.url, &error.text));
        if visit.url.scheme() == "view-source" && answer.status != 0 {
            (answer.mime, answer.url) = (Some("text/plain".to_owned()), visit.url.clone());
        }
        if let Some(name) = pages::download_name(&answer) {
            if self.may_download(visit.is_by_person) {
                (self.report)(Report::Download(name, std::mem::take(&mut answer.body)));
            }
            return;
        }
        if let Some(stop) = self.stops.get_mut(self.at).filter(|_| visit.how != How::Wake) {
            // La página puede haber cambiado su dirección con `history.pushState`.
            (stop.url, stop.scroll) = (self.page.url(), self.page.scroll_position());
        }
        let mut url = answer.url.clone();
        // El fragmento no viaja al servidor, así que hay que volver a ponerlo.
        if url.fragment().is_none()
            && let Some(fragment) = visit.url.fragment()
        {
            url.set_hash(fragment);
            answer.url = url.clone();
        }
        self.scroll = None;
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) = visit.url.href();
        self.is_failed = answer.status == 0;
        self.is_answer = visit.post.is_some();
        self.is_touched = false;
        self.host.turn_page();
        match visit.how {
            How::New => {
                self.stops.truncate(self.at + 1);
                self.stops.push(Stop { url: url.clone(), scroll: Point::default() });
                if self.stops.len() > MAX_STOPS {
                    self.stops.remove(0);
                }
                self.at = self.stops.len() - 1;
            }
            How::Instead => {
                if let Some(stop) = self.stops.get_mut(self.at) {
                    *stop = Stop { url: url.clone(), scroll: Point::default() };
                }
            }
            How::Again => self.scroll = self.stops.get(self.at).map(|stop| stop.scroll),
            How::Wake => self.scroll = self.nap.as_ref().map(|nap| nap.scroll),
            How::Travel(to) => {
                self.at = to;
                self.scroll = Some(self.stops[to].scroll);
            }
        }
        if self.stops.is_empty() {
            self.stops.push(Stop { url: url.clone(), scroll: Point::default() });
        }
        // Si no se ha podido abrir, se guarda para cuando se vuelva a intentar.
        let is_same = matches!(visit.how, How::Wake | How::Again);
        let rest = if is_same && self.is_failed { None } else { self.nap.take().filter(|_| is_same) };
        let options = Options {
            scale: self.view.scale * self.zoom,
            languages: self.shared.languages.clone(),
            dark: self.view.taste.is_dark,
            reduced_motion: self.view.taste.is_calm,
            smooth_scroll: self.view.taste.is_gradual,
            is_window_full: self.view.is_whole,
            full_screen: !self.is_interface,
            is_live: true,
            moves_alone: true,
            reads_apart: true,
            has_sound: true,
            is_transparent: self.is_interface,
            embedder: Some(self.host.clone()),
            rest,
            vault: Some(self.shared.vault.clone()),
            wake: waker(&self.sender),
            ..Options::new(self.page_size())
        };
        // Antes de abrirla: sus guiones ya miran la hora.
        self.opened = Instant::now();
        self.tally = Tally::default();
        let client = self.shared.client.counting(self.tally.clone());
        self.page = Page::open(&answer, Rc::new(Online::new(client)), options);
        self.page.set_hidden(!self.is_seen());
        // Lo que estuviera a pantalla completa era de la otra.
        if std::mem::take(&mut self.is_filled) {
            (self.report)(Report::FullScreen(false));
        }
        // Hasta aquí se ha podido seguir moviendo la de antes.
        self.writing.turn(self.desk.turn_page());
        self.is_stale = true;
        self.hovered = (None, None);
        self.is_fresh |= visit.is_by_person;
        if matches!(visit.how, How::New | How::Instead) {
            self.note(&url, "", true);
        }
    }

    /// Apunta una dirección en el historial. Las que una página va poniendo sin que nadie la toque ocupan todas el mismo sitio: si no, en un minuto
    /// echaría fuera todas las demás.
    pub(super) fn note(&mut self, url: &Url, title: &str, is_new: bool) {
        let href = shown_address(url);
        if self.is_failed || !matches!(url.scheme(), "http" | "https" | "file") || href.len() > MAX_NOTED {
            return;
        }
        let mut profile = self.shared.profile();
        if href != self.noted {
            if !self.is_fresh {
                profile.unvisit(&self.noted);
            }
            self.is_fresh = false;
        }
        profile.visit(&href, title, is_new);
        drop(profile);
        self.noted = href;
    }

    pub(super) fn touch(&mut self) {
        self.permits.touch();
        (self.is_touched, self.is_fresh) = (true, true);
    }

    pub(super) fn place(&self) -> String {
        self.place.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn may_download(&mut self, is_by_person: bool) -> bool {
        match self.permits.may_download(is_by_person) {
            Verdict::Yes => true,
            Verdict::No => false,
            Verdict::Ask => {
                let host = crate::text::shown_host(&self.page.url().href());
                let who = if host.is_empty() { "Esta página" } else { &host };
                let is_allowed = self.host.confirm(format!("{who} quiere descargar más archivos. ¿Se lo permites?"));
                self.permits.answer(is_allowed);
                is_allowed
            }
        }
    }

    /// A dónde quiere ir la página.
    pub(super) fn follow(&mut self) {
        let steps = self.page.take_travel();
        if steps != 0 {
            self.travel(steps);
        }
        while let Some(to) = self.page.take_navigation() {
            self.leave(to);
        }
    }

    fn leave(&mut self, to: Navigation) {
        let Ok(url) = Url::parse(&to.url) else { return };
        let from = self.page.url();
        let is_saved = to.download.is_some();
        if !may_follow(&from, &url, is_saved) {
            let text = format!("Faro no abre {} desde esta página", clip(&url.href(), 200));
            (self.report)(Report::Console(ConsoleLevel::Warn, text));
            return;
        }
        if let Some(name) = to.download {
            if !self.may_download(to.is_by_person) {
                return;
            }
            let (client, report) = (self.shared.client.clone(), self.report.clone());
            let body = move || match Online::open(&client, url, Some(&from), None) {
                Ok(answer) => {
                    let name = crate::text::file_name(&name, &answer.url);
                    report(Report::Download(name, answer.body));
                }
                Err(error) => {
                    report(Report::Console(ConsoleLevel::Error, format!("No se ha podido descargar: {error}")))
                }
            };
            // Sin hilos no hay descarga, como sin red.
            drop(std::thread::Builder::new().spawn(body));
        } else if to.in_new_tab {
            if self.permits.may_open(to.is_by_person) {
                (self.report)(Report::NewTab(url, true));
            } else if self.permits.should_warn() {
                (self.report)(Report::Blocked(url));
            }
        } else if self.permits.may_travel(to.is_by_person, Instant::now()) {
            // De donde nadie ha tocado nada no se vuelve: si no, el botón de atrás llevaría siempre a la que manda aquí.
            let is_skipped = to.replaces || !to.is_by_person && !self.is_touched;
            let how = match url == from {
                true => How::Again,
                false if is_skipped => How::Instead,
                false => How::New,
            };
            // Lo que se abre desde una página de Faro lo abre la persona, y nadie tiene por qué saber desde cuál.
            let from = Some(from).filter(|from| from.scheme() != "faro");
            self.visit(Visit { url, from, post: to.post, how, is_by_person: to.is_by_person });
        }
    }
}

/// Una dirección como se enseña y se guarda: el usuario y la contraseña que lleve no son de nadie más.
pub(super) fn shown_address(url: &Url) -> String {
    if url.username().is_empty() && url.password().is_empty() {
        return url.href();
    }
    let mut url = url.clone();
    url.set_username("");
    url.set_password("");
    url.href()
}

/// Si desde una página se puede ir a esa dirección. A los archivos del disco solo llevan otros archivos, y a las páginas de Faro, ellas mismas. Un
/// `data:` puede enseñar cualquier cosa sin decir de quién es, así que solo se puede guardar.
pub(crate) fn may_follow(from: &Url, to: &Url, is_saved: bool) -> bool {
    let is_ours = from.scheme() == "faro";
    match to.scheme() {
        "http" | "https" | "about" => true,
        "file" => is_ours || from.scheme() == "file",
        "data" => is_ours || is_saved,
        "faro" => is_ours,
        _ => false,
    }
}
