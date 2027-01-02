//! Lo que una página le pide a quien la aloja: enseñar avisos y guardar sus cosas.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;

use faro_web::{Dialog, DialogReply, Embedder, StorageArea};

use super::{Report, Reporter, Shared};
use crate::text::clip;

/// Letras de un aviso que se enseñan. Con millones, la interfaz tardaría minutos en colocarlas.
const MAX_MESSAGE: usize = 4000;
/// A partir de cuántos avisos de una página se ofrece callarla.
const PATIENT: u32 = 2;

/// Algo que hay que preguntar a la persona.
pub(crate) struct Question {
    pub dialog: Dialog,
    /// Lo pregunta Faro, y no la página.
    pub is_ours: bool,
    /// La página ya ha enseñado varios: se le puede pedir que no enseñe más.
    pub can_silence: bool,
}

/// Lo que contesta.
pub(crate) struct Reply {
    pub reply: DialogReply,
    /// Y que no vuelva a preguntar.
    pub silences: bool,
}

/// Contesta a los avisos de las páginas y guarda sus cosas.
pub(super) struct Host {
    report: Reporter,
    shared: Arc<Shared>,
    /// La persona espera otra cosa de la pestaña. Ver [`Line`](super::Line).
    hurry: Arc<AtomicBool>,
    session: RefCell<HashMap<String, Vec<(String, String)>>>,
    /// Avisos que ha enseñado esta página, y si ya no puede enseñar más.
    asked: Cell<u32>,
    is_silent: Cell<bool>,
}

impl Host {
    pub fn new(report: Reporter, shared: Arc<Shared>, hurry: Arc<AtomicBool>) -> Host {
        let (session, asked, is_silent) = (RefCell::default(), Cell::new(0), Cell::new(false));
        Host { report, shared, hurry, session, asked, is_silent }
    }

    /// Lo que han guardado las páginas en `sessionStorage`.
    pub fn session(&self) -> &RefCell<HashMap<String, Vec<(String, String)>>> {
        &self.session
    }

    /// Hay otra página, que empieza de nuevo.
    pub fn turn_page(&self) {
        self.asked.set(0);
        self.is_silent.set(false);
    }

    /// Pregunta algo en nombre de Faro.
    pub fn confirm(&self, text: String) -> bool {
        let question = Question { dialog: Dialog::Confirm(text), is_ours: true, can_silence: false };
        matches!(self.put(question).reply, DialogReply::Accept(_))
    }

    fn put(&self, question: Question) -> Reply {
        let (sender, answer) = channel();
        (self.report)(Report::Dialog(question, sender));
        // Si la ventana se cierra sin contestar, el canal se rompe.
        answer.recv().unwrap_or(Reply { reply: DialogReply::Cancel, silences: false })
    }
}

impl Embedder for Host {
    fn ask(&self, dialog: Dialog) -> DialogReply {
        if self.is_silent.get() || self.is_waiting() {
            return DialogReply::Cancel;
        }
        let short = |text: String| clip(&text, MAX_MESSAGE);
        let dialog = match dialog {
            Dialog::Alert(text) => Dialog::Alert(short(text)),
            Dialog::Confirm(text) => Dialog::Confirm(short(text)),
            Dialog::Prompt(text, value) => Dialog::Prompt(short(text), short(value)),
        };
        let asked = self.asked.get();
        self.asked.set(asked.saturating_add(1));
        let Reply { reply, silences } = self.put(Question { dialog, is_ours: false, can_silence: asked >= PATIENT });
        self.is_silent.set(silences);
        reply
    }

    fn is_waiting(&self) -> bool {
        self.hurry.load(Ordering::Relaxed)
    }

    fn load_storage(&self, origin: &str, area: StorageArea) -> Vec<(String, String)> {
        match area {
            StorageArea::Local => self.shared.profile().storage(origin),
            StorageArea::Session => self.session.borrow().get(origin).cloned().unwrap_or_default(),
        }
    }

    fn save_storage(&self, origin: &str, area: StorageArea, items: Vec<(String, String)>) {
        match area {
            StorageArea::Local => self.shared.profile().set_storage(origin, items),
            StorageArea::Session => drop(self.session.borrow_mut().insert(origin.to_owned(), items)),
        }
    }

    fn copy(&self, text: &str) {
        (self.report)(Report::Copied(text.to_owned()));
    }

    fn may_persist(&self, origin: &str) -> bool {
        self.shared.profile().has_bookmark_in(origin)
    }
}
