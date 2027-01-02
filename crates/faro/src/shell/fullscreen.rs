//! Una página tiene toda la ventana para uno de sus elementos: se quitan la barra y las herramientas, se dice de quién es lo que se ve y se sale cuando
//! quiera la persona, lo quiera o no la página.
//!
//! Que la ventana ocupe la pantalla es otra cosa: la persona puede ponerla así con la barra, y entonces al salir una página se queda.

use super::*;

/// La pestaña que la tiene.
pub(super) struct Filled {
    id: u64,
    /// La ventana ya ocupaba la pantalla, y al salir se queda.
    was_full: bool,
    /// La ventana ya está lista, y se le ha dicho a la página.
    is_told: bool,
}

/// Qué hacer con lo que pide una pestaña.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Enter,
    Leave,
    /// Ya lo tiene.
    Confirm,
    Refuse,
    Nothing,
}

/// `filled` es quién la tiene, y si ya lo sabe; `may_enter`, si la que lo pide es la que se está mirando y no hay nada por encima.
fn answer(id: u64, is_wanted: bool, filled: Option<(u64, bool)>, may_enter: bool) -> Answer {
    match (is_wanted, filled) {
        (true, Some((owner, is_told))) if owner == id => {
            if is_told {
                Answer::Confirm
            } else {
                Answer::Nothing
            }
        }
        (true, None) if may_enter => Answer::Enter,
        (true, _) => Answer::Refuse,
        (false, Some((owner, _))) if owner == id => Answer::Leave,
        (false, _) => Answer::Nothing,
    }
}

impl Browser {
    /// Dónde empieza la página, en puntos.
    pub(super) fn top(&self) -> f64 {
        if self.filled.is_some() { 0.0 } else { TOP }
    }

    /// Lo que pide una pestaña.
    pub(super) fn hear_screen(&mut self, window: &Window, id: u64, is_wanted: bool) {
        let may_enter = id == self.active && !self.is_modal && !self.dialogs.iter().any(|(owner, ..)| *owner == id);
        let filled = self.filled.as_ref().map(|filled| (filled.id, filled.is_told));
        match answer(id, is_wanted, filled, may_enter) {
            Answer::Enter => self.fill(window, id),
            Answer::Leave => self.unfill(window),
            Answer::Confirm => self.tell_screen(id, true),
            Answer::Refuse => self.tell_screen(id, false),
            Answer::Nothing => {}
        }
    }

    fn tell_screen(&self, id: u64, is_full: bool) {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) {
            tab.tell(Command::Fill(is_full));
        }
    }

    fn fill(&mut self, window: &Window, id: u64) {
        let was_full = window.is_full_screen();
        self.filled = Some(Filled { id, was_full, is_told: false });
        self.focus(Part::Page);
        let host = self.tab().map(|tab| crate::text::shown_host(&tab.state.url)).unwrap_or_default();
        self.call("faroUI.fill", &[Arg::Text(&host)]);
        self.resize(window);
        if was_full { self.settle_screen() } else { window.set_full_screen(true) }
    }

    /// La ventana ya ocupa la pantalla. El aviso empieza a contar ahora: durante el cambio no se puede leer.
    fn settle_screen(&mut self) {
        if let Some(filled) = self.filled.as_mut().filter(|filled| !filled.is_told) {
            filled.is_told = true;
            let id = filled.id;
            self.call("faroUI.settle", &[]);
            self.tell_screen(id, true);
        }
    }

    /// Vuelve la barra, y la ventana a como estuviera. La página se entera después de saber su nuevo tamaño.
    pub(super) fn unfill(&mut self, window: &Window) {
        let Some(Filled { id, was_full, .. }) = self.filled.take() else { return };
        self.call("faroUI.unfill", &[]);
        self.resize(window);
        self.tell_screen(id, false);
        if !was_full {
            window.set_full_screen(false);
        }
    }

    /// La ventana ha terminado de ponerse a pantalla completa o de dejar de estarlo.
    pub(super) fn turned(&mut self, window: &Window, is_full: bool) {
        self.call("faroUI.whole", &[Arg::Flag(is_full)]);
        self.resize(window);
        if is_full {
            self.settle_screen();
        } else {
            // Lo ha hecho la persona con el botón verde, o el sistema no ha podido.
            self.unfill(window);
        }
        if self.filled.is_none() {
            std::mem::take(&mut self.waiting).into_iter().for_each(|work| work(self));
        }
    }

    /// Hace algo fuera de la pantalla completa de una página: un diálogo del sistema se abriría encima de ella, sin que se supiera quién pregunta.
    pub(super) fn outside(&mut self, window: &Window, work: impl FnOnce(&mut Browser) + 'static) {
        let is_turning = self.filled.as_ref().is_some_and(|filled| !filled.was_full);
        self.unfill(window);
        if is_turning { self.waiting.push(Box::new(work)) } else { work(self) }
    }

    /// Mira, una vez por dibujo, si la interfaz tiene algo que enseñar encima de la página.
    pub(super) fn look_through(&mut self) {
        let is_filled = self.filled.is_some();
        if let Some(side) = self.interface.as_mut().filter(|side| is_filled && side.is_clear.is_none()) {
            side.is_clear = side.frame.as_ref().map(Shown::is_clear);
        }
    }

    /// La interfaz no enseña nada.
    pub(super) fn is_clear(&self) -> bool {
        self.filled.is_some() && self.interface.as_ref().is_some_and(|side| side.is_clear == Some(true))
    }

    /// Escape sale siempre, y la página no se entera. Devuelve si la tecla era para eso.
    pub(super) fn escape(&mut self, window: &Window, is_down: bool) -> bool {
        // Lo que tuviera abierto la interfaz se cierra con la misma tecla.
        let is_ours = (self.filled.is_some() && is_down) || self.is_escaping;
        self.is_escaping = is_ours && is_down;
        if is_down {
            self.unfill(window);
        }
        is_ours && !self.is_modal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_entra_la_pestana_que_se_mira() {
        assert_eq!(answer(1, true, None, true), Answer::Enter);
        assert_eq!(answer(1, true, None, false), Answer::Refuse);
        assert_eq!(answer(1, true, Some((1, true)), true), Answer::Confirm);
        assert_eq!(answer(1, true, Some((1, false)), true), Answer::Nothing, "contestará la ventana");
        assert_eq!(answer(2, true, Some((1, true)), true), Answer::Refuse);
    }

    #[test]
    fn solo_sale_la_que_la_tiene() {
        assert_eq!(answer(1, false, Some((1, false)), true), Answer::Leave);
        assert_eq!(answer(2, false, Some((1, true)), true), Answer::Nothing);
        assert_eq!(answer(1, false, None, true), Answer::Nothing, "ya había salido la persona");
    }
}
