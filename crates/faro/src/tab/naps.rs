//! Pestañas dormidas: sueltan la página mientras nadie la mira, y al volver la abren como estaba.
//!
//! Dormida, una pestaña no tiene ni hilo. Solo queda su [`Nap`], que ocupa unos kilooctetos.

use std::collections::HashMap;

use super::*;

/// Cómo empieza una pestaña.
pub(crate) enum Start {
    /// En una página nueva.
    At(Url),
    /// Donde se quedó dormida.
    Again(Box<Nap>),
}

impl Start {
    pub(super) fn url(&self) -> &Url {
        match self {
            Start::At(url) => url,
            Start::Again(nap) => &nap.url,
        }
    }
}

/// Lo que queda de una pestaña dormida.
pub(crate) struct Nap {
    url: Url,
    stops: Vec<Stop>,
    at: usize,
    page: faro_web::Rest,
    /// Lo que han guardado sus páginas en `sessionStorage`.
    session: HashMap<String, Vec<(String, String)>>,
    zoom: f32,
    noted: String,
}

impl Tab {
    /// Suelta la página si no se pierde nada. `None` si tiene que seguir despierta.
    pub(super) fn fall_asleep(&mut self) -> Option<Nap> {
        // Si ha cambiado de título mientras nadie la miraba es que quiere contar algo: que ha llegado un mensaje, por ejemplo.
        let is_calling = self.hidden_title.as_ref().is_some_and(|title| *title != self.state.title);
        if self.is_shown || self.is_interface || self.is_traveling || self.is_answer || is_calling {
            return None;
        }
        // Lo que una página se ha hecho para sí misma desaparece con ella.
        if self.page.url().scheme() == "blob" {
            return None;
        }
        let page = self.page.rest().ok()?;
        self.page.leave();
        let url = self.page.url();
        if let Some(stop) = self.stops.get_mut(self.at) {
            (stop.url, stop.scroll) = (url.clone(), page.scroll);
        }
        let (stops, session) = (std::mem::take(&mut self.stops), self.host.session().take());
        let noted = std::mem::take(&mut self.noted);
        Some(Nap { url, stops, at: self.at, page, session, zoom: self.zoom, noted })
    }

    /// Vuelve a donde se quedó.
    pub(super) fn wake(&mut self, nap: Nap) {
        let Nap { url, stops, at, page, session, zoom, noted } = nap;
        (self.stops, self.at, self.zoom, self.noted) = (stops, at, zoom, noted);
        self.nap = Some(page);
        self.host.session().replace(session);
        self.visit(Visit { url, from: None, post: None, how: How::Wake, is_by_person: false });
    }
}
