//! A qué marco va lo que hace la persona.
//!
//! Cada documento solo se entera de lo que pasa dentro de él: del ratón, el de fuera ve que ha entrado en su `<iframe>` y nada más; del teclado, nada.

use std::rc::Rc;
use std::time::Duration;

use faro_base::Point;
use faro_dom::NodeId;
use faro_js::{Context, Value};

use super::{Frame, Tree};
use crate::input::{Caret, Modifiers, Mouse};
use crate::js::{self, Hand, World};

/// Un cambio de foco que hay que contar a un documento.
pub(super) struct FocusNews {
    frame: u32,
    hook: &'static str,
    /// El marco de dentro que lo recibe.
    child: u32,
    /// Lo que tenía enfocado entonces.
    focused: Option<NodeId>,
    is_told: bool,
}

impl Tree {
    /// Llama a uno de los avisos de la parte escrita en JavaScript de un documento. Lo que devuelve es siempre algo sencillo, nunca un objeto suyo.
    pub fn tell(&self, frame: &Frame, name: &str, args: &[Value]) -> Value {
        self.tell_with(frame, name, |_, _| args.to_vec())
    }

    /// Lo mismo, si lo que hay que contar se saca del documento.
    pub(super) fn tell_with(
        &self,
        frame: &Frame,
        name: &str,
        args: impl FnOnce(&mut Context, &World) -> Vec<Value>,
    ) -> Value {
        let Some(living) = frame.living.borrow().clone() else { return Value::Undefined };
        let result = self.enter(&living, |ctx, world| {
            let args = args(ctx, world);
            let result = world.run(ctx, |ctx| world.hook(ctx, name, &args));
            js::pump(ctx);
            result
        });
        result.flatten().filter(|value| !value.is_object()).unwrap_or(Value::Undefined)
    }

    /// El marco más interior que hay en un punto de la pestaña, y el punto en sus coordenadas.
    pub(super) fn under(&self, at: Point) -> (Rc<Frame>, Point) {
        let (mut frame, mut at) = (self.top(), at);
        loop {
            let children = frame.children.borrow().clone();
            let Some(living) = frame.living.borrow().clone().filter(|_| !children.is_empty()) else { break };
            // Lo que tapa un diálogo no se puede tocar, tampoco si es un marco.
            let touched = living.world.core.borrow_mut().touched(at);
            let first = touched.element.filter(|_| touched.hit.is_some());
            let child = children
                .into_iter()
                .find(|child| child.living.borrow().is_some() && first.is_some() && child.owner.get() == first);
            let Some(child) = child else { break };
            let Some(local) = self.inside(&child, at) else { break };
            // En el borde y en el relleno manda el de fuera.
            let size = child.size.get();
            if local.x < 0.0 || local.y < 0.0 || local.x >= size.width || local.y >= size.height {
                break;
            }
            (frame, at) = (child, local);
        }
        (frame, at)
    }

    pub fn mouse(&self, at: Point, what: Mouse, modifiers: Modifiers) -> bool {
        let send = |frame: &Rc<Frame>, kind: &str, at: Point, button: u8, clicks: u32| {
            let args = [
                kind.into(),
                f64::from(at.x).into(),
                f64::from(at.y).into(),
                u32::from(button).into(),
                modifiers.bits().into(),
                clicks.into(),
            ];
            self.tell(frame, "mouse", &args).to_boolean()
        };
        let old = self.frame(self.hovered.get()).unwrap_or_else(|| self.top());
        if what == Mouse::Leave {
            for frame in self.lineage(&old) {
                send(&frame, "leave", at, 0, 0);
            }
            self.hovered.set(0);
            self.held.set(None);
            return false;
        }
        // Mientras haya un botón pulsado, todo es para el marco en el que se pulsó.
        let held = self.held.get().and_then(|(id, _)| self.frame(id));
        let (frame, local) = match held {
            Some(frame) => {
                let local = self.local(&frame, at);
                (frame, local)
            }
            None => self.under(at),
        };
        if frame.id != old.id {
            let chain = self.lineage(&frame);
            for left in self.lineage(&old) {
                if !chain.iter().any(|f| f.id == left.id) {
                    send(&left, "leave", at, 0, 0);
                }
            }
            for outer in chain.iter().skip(1).rev() {
                send(outer, "enter", self.local(outer, at), 0, 0);
            }
            self.hovered.set(frame.id);
        }
        match what {
            Mouse::Down { button, clicks } => {
                self.note_activation();
                let buttons = self.held.get().map_or(0, |(_, buttons)| buttons);
                self.held.set(Some((frame.id, buttons | 1 << button.min(7))));
                self.take_focus(&frame);
                let is_done = send(&frame, "down", local, button, clicks);
                self.tell_focus();
                is_done
            }
            Mouse::Up { button, clicks } => {
                let left = self.held.get().map(|(id, buttons)| (id, buttons & !(1 << button.min(7))));
                self.held.set(left.filter(|(_, buttons)| *buttons != 0));
                send(&frame, "up", local, button, clicks)
            }
            Mouse::Move | Mouse::Leave => send(&frame, "move", local, 0, 0),
        }
    }

    /// El marco que recibe el teclado.
    pub fn focused_frame(&self) -> Rc<Frame> {
        self.frame(self.focused.get()).filter(|frame| frame.living.borrow().is_some()).unwrap_or_else(|| self.top())
    }

    pub fn key(&self, is_down: bool, key: &str, code: &str, modifiers: Modifiers, is_repeat: bool) -> bool {
        if is_down && !matches!(key, "Escape" | "Shift" | "Control" | "Alt" | "Meta") {
            self.note_activation();
        }
        let kind = if is_down { "keydown" } else { "keyup" };
        let args = [kind.into(), key.into(), code.into(), modifiers.bits().into(), is_repeat.into()];
        let frame = self.focused_frame();
        let mut is_done = self.tell(&frame, "key", &args).to_boolean();
        if !is_down {
            self.lift(Hand::Key, Duration::ZERO);
        }
        if is_down && key == "Tab" && !modifiers.control && !modifiers.alt && !modifiers.meta {
            let back = [modifiers.shift.into()];
            // Al salir por el final de un marco se sigue por el de fuera, desde su `<iframe>`.
            let mut from = frame;
            while !is_done && let Some(outer) = self.parent(&from) {
                self.take_focus(&outer);
                is_done = self.tell(&outer, "tab", &back).to_boolean();
                from = outer;
            }
            // Y al llegar a un `<iframe>`, por lo que tiene dentro.
            let mut now = self.focused_frame();
            while now.id != from.id && self.lineage(&now).iter().any(|frame| frame.id == from.id) {
                self.tell(&now, "tab", &[modifiers.shift.into(), true.into()]);
                from = now;
                now = self.focused_frame();
            }
        }
        self.tell_focus();
        is_done
    }

    /// Da el teclado a un marco y se lo cuenta a los que cambian por ello.
    pub fn take_focus(&self, to: &Rc<Frame>) {
        self.move_focus(to, false);
    }

    /// Con `is_told`, a lo que esté enfocado dentro ya se le cuenta por otro lado.
    fn move_focus(&self, to: &Rc<Frame>, is_told: bool) {
        let old = self.focused.replace(to.id);
        if old == to.id {
            return;
        }
        let mut news = self.focus_news.borrow_mut();
        let focused = |frame: &Frame| frame.living.borrow().as_ref().and_then(|living| living.world.focused.get());
        news.push_back(FocusNews { frame: old, hook: "frameBlur", child: 0, focused: None, is_told });
        for pair in self.lineage(to).windows(2).rev() {
            news.push_back(FocusNews {
                frame: pair[1].id,
                hook: "frameFocus",
                child: pair[0].id,
                focused: None,
                is_told,
            });
        }
        news.push_back(FocusNews { frame: to.id, hook: "frameEntered", child: 0, focused: focused(to), is_told });
    }

    /// Cuenta los cambios de foco que haya apuntados, en el orden en que han pasado. Al que esté ocupado, y a los de detrás, más tarde.
    pub(super) fn tell_focus(&self) {
        // Solo los que hay ahora: dos marcos que se devuelven el foco sin parar no pueden dejar a los demás sin turno.
        let count = self.focus_news.borrow().len();
        for _ in 0..count {
            let next = self.focus_news.borrow_mut().pop_front();
            let Some(news) = next else { return };
            let Some(living) = self.frame(news.frame).and_then(|frame| frame.living.borrow().clone()) else { continue };
            let told = self.enter(&living, |ctx, world| {
                let is_new = news.is_told || world.focused.get() != news.focused;
                world.run(ctx, |ctx| world.hook(ctx, news.hook, &[news.child.into(), is_new.into()]));
                js::pump(ctx);
            });
            if told.is_none() {
                self.focus_news.borrow_mut().push_front(news);
                return;
            }
        }
    }

    /// Un guion quiere el teclado para su marco. Uno de otro origen no se lo puede quitar a la página en la que está.
    pub fn ask_focus(&self, from: &js::World, to: &Rc<Frame>, is_told: bool) {
        let Some(now) = self.frame(self.focused.get()) else { return self.move_focus(to, is_told) };
        let own = &from.place.frame;
        let has = |frame: &Rc<Frame>, id: u32| self.lineage(frame).iter().any(|f| f.id == id);
        let is_near = has(&now, own.id) || self.origin_of(&now).is_some_and(|origin| origin == from.place.origin);
        // Si ya lo tiene, o lo tiene uno de los de dentro, no hay nada que hacer.
        if is_near && !(to.id != own.id && has(&now, to.id)) {
            self.move_focus(to, is_told);
        }
    }

    /// Dónde se escribe, en las coordenadas de la pestaña.
    pub fn caret(&self) -> Option<Caret> {
        let frame = self.focused_frame();
        let living = frame.living.borrow().clone()?;
        let caret = {
            let focused = living.world.focused.get();
            living.world.core.borrow_mut().caret(focused)?
        };
        let rect = self.global_visible(&frame, caret.rect)?;
        // Quien lo mueve es la página de la pestaña, y lo de un marco va con su `<iframe>`.
        let outermost = self.lineage(&frame).into_iter().rev().nth(1).and_then(|child| child.owner.get());
        let scroller = match outermost {
            Some(owner) => self.top().living.borrow().as_ref()?.world.core.borrow().carrier(owner),
            None => caret.scroller,
        };
        Some(Caret { rect, scroller, ..caret })
    }

    /// El marco que está bajo el ratón.
    pub fn hovered_frame(&self) -> Rc<Frame> {
        self.frame(self.hovered.get()).filter(|frame| frame.living.borrow().is_some()).unwrap_or_else(|| self.top())
    }
}
