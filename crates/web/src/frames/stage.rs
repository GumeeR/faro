//! La pantalla completa, entre todos los documentos de una pestaña (Fullscreen API).
//!
//! Cada documento lleva la cuenta de sus elementos en JavaScript (`prelude/fullscreen.js`). Aquí se sabe cuántos tiene cada uno, se habla con quien enseña
//! la página y se decide hasta dónde llega entrar o salir: un elemento de un marco se lleva consigo los `<iframe>` que lo contienen, que pueden ser de otros
//! orígenes. Por eso no se hace nada desde dentro de un guion: se apunta, y se atiende en [`Tree::advance`].

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use faro_url::Origin;

use super::policy::Embedding;
use super::{Frame, Tree};

/// En qué punto está.
#[derive(Default)]
pub(crate) struct Stage {
    /// La ventana está entera para esta página.
    is_full: Cell<bool>,
    /// Lo que hay que pedirle a quien la enseña, por orden.
    wanted: RefCell<VecDeque<bool>>,
    /// Se le ha pedido salir y aún no ha contestado.
    is_leaving: Cell<bool>,
    /// Hay que sacar a todos, y si con ellos a los que esperaban: cuando no lo ha pedido la página.
    is_over: Cell<Option<bool>>,
    /// Los documentos en los que espera a entrar algún elemento.
    entering: RefCell<Vec<u32>>,
    /// Los que quieren quitar el último que pusieron, cada uno con los de fuera que lo quitan con él.
    leaving: RefCell<Vec<Vec<u32>>>,
}

impl Stage {
    fn can_let_in(&self) -> bool {
        self.is_full.get() && !self.is_leaving.get()
    }

    /// Hay algo que atender.
    pub fn is_due(&self) -> bool {
        self.is_over.get().is_some()
            || !self.leaving.borrow().is_empty()
            || (self.can_let_in() && !self.entering.borrow().is_empty())
    }

    /// Ya no hace falta la ventana entera.
    fn send_off(&self) {
        if !self.is_leaving.replace(true) {
            self.wanted.borrow_mut().push_back(false);
        }
    }
}

impl Tree {
    /// Lo que rodea a un marco, para saber si su documento puede entrar. El de la pestaña no está dentro de nada.
    pub(super) fn embedding(&self, frame: &Frame) -> Option<Embedding> {
        let outer = self.parent(frame)?.living.borrow().clone()?;
        let (place, core) = (&outer.world.place, outer.world.core.borrow());
        let node = frame.owner.get()?;
        let read = |name: &str| core.document.get_attribute(node, name).map(str::to_owned);
        // Lo que no viene de una dirección es de quien lo ha escrito.
        let source = read("src").filter(|_| read("srcdoc").is_none()).and_then(|src| core.base().join(src.trim()).ok());
        let source = source.map(|url| url.origin()).filter(|origin| matches!(origin, Origin::Tuple(..)));
        Some(Embedding {
            outer: place.filling.clone(),
            origin: place.origin.clone(),
            allow: read("allow"),
            has_flag: read("allowfullscreen").is_some(),
            source: Some(source.unwrap_or_else(|| place.origin.clone())),
        })
    }

    /// Lo siguiente que pide la página: la ventana entera, o que deje de estarlo.
    pub fn take_full_screen(&self) -> Option<bool> {
        self.stage.wanted.borrow_mut().pop_front()
    }

    /// Un elemento de este documento espera a entrar.
    pub fn ask_stage(&self, frame: &Frame) {
        let stage = &self.stage;
        let mut entering = stage.entering.borrow_mut();
        if !entering.contains(&frame.id) {
            entering.push(frame.id);
        }
        if !stage.can_let_in() && stage.wanted.borrow().back() != Some(&true) {
            stage.wanted.borrow_mut().push_back(true);
        }
    }

    /// Este documento quiere quitar el último que puso. Si con eso no queda ninguno en la pestaña, primero encoge la ventana.
    pub fn leave_stage(&self, frame: &Rc<Frame>) {
        let chain = self.leaving_with(frame);
        if chain.last().is_some_and(|last| last.parent.is_none() && last.filled.get() == 1) {
            return self.stage.send_off();
        }
        let mut leaving = self.stage.leaving.borrow_mut();
        if !leaving.iter().any(|chain| chain[0] == frame.id) {
            leaving.push(chain.iter().map(|frame| frame.id).collect());
        }
    }

    /// Se cierra el documento de este marco. Lo que tuviera a pantalla completa se va con él, y el `<iframe>` deja de estarlo si solo lo estaba por eso.
    pub(super) fn clear_stage(&self, frame: &Frame) {
        if frame.filled.take() > 0
            && !frame.is_asked.get()
            && let Some(parent) = self.parent(frame)
        {
            self.leave_stage(&parent);
        }
    }

    /// Los documentos en los que hay que quitar algo al salir de uno, de dentro afuera: los de fuera en los que no hay más que el `<iframe>`, y que no
    /// lo habían pedido ellos («collect documents to unfullscreen»).
    fn leaving_with(&self, frame: &Rc<Frame>) -> Vec<Rc<Frame>> {
        let mut out = vec![frame.clone()];
        while let Some(last) = out.last().filter(|last| last.filled.get() == 1 && !last.is_asked.get()) {
            let Some(parent) = self.parent(last) else { break };
            out.push(parent);
        }
        out
    }

    /// Quien enseña la página ya le ha dado la ventana entera, o se la ha quitado. Los documentos se enteran después de que se les cuente su nuevo tamaño.
    pub fn set_full_screen(&self, is_full: bool) {
        let stage = &self.stage;
        stage.is_full.set(is_full);
        if !is_full {
            let was_leaving = stage.is_leaving.replace(false);
            stage.is_over.set(Some(!was_leaving || stage.is_over.get() == Some(true)));
            stage.wanted.borrow_mut().retain(|wanted| *wanted);
        }
    }

    /// Atiende lo que se haya apuntado.
    pub(super) fn tend_stage(&self) {
        let stage = &self.stage;
        if let Some(is_refused) = stage.is_over.take() {
            stage.leaving.take();
            self.all().iter().for_each(|frame| drop(self.tell(frame, "screenPop", &[true.into()])));
            let refused = if is_refused { stage.entering.take() } else { Vec::new() };
            let refused = refused.into_iter().filter_map(|id| self.frame(id));
            refused.for_each(|frame| drop(self.tell(&frame, "screenShut", &[])));
        }
        if stage.can_let_in() {
            let entering = stage.entering.take();
            entering.into_iter().filter_map(|id| self.frame(id)).for_each(|frame| self.let_in(&frame));
        }
        stage.leaving.take().iter().for_each(|chain| self.step_back(chain));
        // Puede no quedar nada sin que nadie haya pedido salir: han quitado el marco, o lo que iba a entrar ya no puede.
        if stage.can_let_in() && self.top().filled.get() == 0 {
            stage.send_off();
        }
    }

    /// Pone lo que esperaba en un documento, y antes, en los de fuera, los `<iframe>` que llevan hasta él.
    fn let_in(&self, frame: &Rc<Frame>) {
        // Cero si ya no hay nada que poner; dos si se pidió con los nombres de antes.
        let ready = self.tell(frame, "screenReady", &[]);
        let Some(kind) = ready.as_number().filter(|kind| *kind > 0.0) else { return };
        let lineage = self.lineage(frame);
        for pair in lineage.windows(2).rev() {
            self.tell(&pair[1], "screenAround", &[pair[0].id.into(), (kind > 1.0).into()]);
        }
        self.tell(frame, "screenOpen", &[]);
    }

    /// Vuelve a lo que hubiera antes en un documento. Lo que haya dentro de sus marcos sale del todo.
    fn step_back(&self, chain: &[u32]) {
        let is_inside = |frame: &Rc<Frame>| self.lineage(frame).iter().skip(1).any(|outer| outer.id == chain[0]);
        for frame in self.all() {
            let is_inside = frame.filled.get() > 0 && is_inside(&frame);
            if is_inside || chain.contains(&frame.id) {
                self.tell(&frame, "screenPop", &[is_inside.into()]);
            }
        }
    }
}
