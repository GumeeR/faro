//! Los viajes: qué documento se pide para cada marco, quién puede pedirlo y qué se hace con lo que llega.

use std::rc::Rc;

use faro_base::Rect;
use faro_css::ElementState;
use faro_js::ConsoleLevel;
use faro_url::{Origin, Url};

use super::policy::{may_embed, own_sandbox};
use super::{Frame, Fresh, How, Sandbox, Step, Tree, Visit, may_open};
use crate::js::{Navigation, World};
use crate::network::{Answer, Arrival, Order, Outcome, Purpose, Reply};
use crate::page::message;

/// A qué distancia de lo que se ve se empieza a cargar un marco con `loading=lazy`, que es la de Chromium con buena conexión.
const LAZY_DISTANCE: f32 = 1250.0;

/// Lo que un guion puede pedir de una vez fuera de su pestaña. Lo que pase de aquí se olvida.
const MAX_PENDING: usize = 16;

/// Lo que pide un enlace, un formulario o un guion.
#[derive(Default)]
pub(crate) struct Request {
    /// La dirección, ya completa.
    pub url: String,
    pub post: Option<(Vec<u8>, String)>,
    /// `_self`, `_top`, `_blank`, el nombre de un marco… Vacío es el propio.
    pub target: String,
    /// El marco, si ya se sabe cuál es: `target` no cuenta.
    pub frame: Option<Rc<Frame>>,
    pub download: Option<String>,
    /// No añade nada al historial.
    pub replaces: bool,
}

/// Un documento que hay que conseguir, con lo que hace falta saber de quien lo pide.
pub(super) struct Trip {
    frame: u32,
    how: How,
    visit: Visit,
    /// La página que lo pide, para la cabecera `Referer`.
    page: Url,
    base: Url,
    /// Lo heredan los documentos que no tienen dirección propia.
    origin: Origin,
}

impl Tree {
    /// Lleva a otro sitio la pestaña, uno de sus marcos u otra pestaña. Devuelve el marco que se va a mover, si es uno de aquí.
    pub fn go(self: &Rc<Tree>, from: &World, to: Request) -> Option<Rc<Frame>> {
        let place = &from.place;
        let own = &place.frame;
        let refuse = |why: &str| {
            from.log(ConsoleLevel::Error, format!("No se puede ir a {}: {why}", to.url));
            None
        };
        if let Some(name) = &to.download {
            if place.sandbox.forbids(Sandbox::DOWNLOADS) {
                return refuse("el marco no puede descargar nada");
            }
            self.leave(Navigation { download: Some(name.clone()), ..self.outing(to.url) });
            return None;
        }
        let Ok(url) = Url::parse(&to.url) else { return None };
        if !may_open(from.core.borrow().address(), &url) {
            return refuse("una página no puede abrir archivos de este equipo ni páginas del navegador");
        }
        let target = match to.target.to_ascii_lowercase().as_str() {
            "" | "_self" => Some(own.clone()),
            "_parent" => Some(self.parent(own).unwrap_or_else(|| own.clone())),
            "_top" => Some(self.top()),
            "_blank" => None,
            _ => self.named(own, &to.target),
        };
        let target = to.frame.clone().or(target);
        let Some(target) = target else {
            if place.sandbox.forbids(Sandbox::POPUPS) {
                return refuse("el marco no puede abrir otras ventanas");
            }
            self.leave(Navigation { in_new_tab: true, post: to.post, ..self.outing(to.url) });
            return None;
        };
        if let Err(why) = self.may_move(from, &target) {
            return refuse(why);
        }
        if target.parent.is_none() {
            // Lo que aún no ha acabado de cargar no merece un sitio en el historial, salvo que se vaya la persona.
            let replaces = to.replaces || self.is_loading(&target) && !self.is_activated();
            self.leave(Navigation { post: to.post, replaces, ..self.outing(to.url) });
            return Some(target);
        }
        // Lo que aún no ha acabado de cargar no merece un sitio en el historial.
        let how = if to.replaces || self.is_loading(&target) { How::Replace } else { How::New };
        self.set_out(from, &target, Visit::Url(url.href(), to.post), how);
        Some(target)
    }

    fn outing(&self, url: String) -> Navigation {
        let is_by_person = self.is_activated();
        Navigation { url, in_new_tab: false, download: None, post: None, replaces: false, is_by_person }
    }

    /// Un guion puede abrir una pestaña, guardar algo e irse, todo de una vez. De los sitios a los que irse cuenta el último.
    fn leave(&self, to: Navigation) {
        let is_leaving = |to: &Navigation| !to.in_new_tab && to.download.is_none();
        let mut pending = self.navigation.borrow_mut();
        if is_leaving(&to) {
            pending.retain(|other| !is_leaving(other));
        } else if pending.len() >= MAX_PENDING {
            return;
        }
        pending.push_back(to);
    }

    /// El marco con ese nombre: primero entre los de dentro de quien pregunta, y luego en toda la pestaña.
    pub fn named(&self, from: &Rc<Frame>, name: &str) -> Option<Rc<Frame>> {
        let is_named = |frame: &Rc<Frame>| *frame.name.borrow() == name;
        let mut pending = vec![from.clone()];
        while let Some(frame) = pending.pop() {
            if is_named(&frame) {
                return Some(frame);
            }
            pending.extend(frame.children.borrow().iter().rev().cloned());
        }
        self.all().into_iter().find(is_named)
    }

    /// Si un documento puede llevar un marco a otro sitio (HTML §7.4.2.1, «allowed by sandboxing to navigate», y la regla de los descendientes).
    fn may_move(&self, from: &World, target: &Rc<Frame>) -> Result<(), &'static str> {
        let own = &from.place.frame;
        if own.id == target.id || self.lineage(target).iter().any(|frame| frame.id == own.id) {
            return Ok(());
        }
        let sandbox = from.place.sandbox;
        if target.parent.is_none() {
            let is_allowed =
                !sandbox.forbids(Sandbox::TOP) || (!sandbox.forbids(Sandbox::TOP_BY_USER) && self.is_activated());
            if !is_allowed {
                return Err("el marco no puede llevarse la página entera");
            }
            // Un anuncio no puede llevarse la página sin que nadie lo haya tocado.
            let is_own = self.origin_of(target).is_some_and(|origin| origin == from.place.origin);
            return if is_own || self.is_activated() {
                Ok(())
            } else {
                Err("un marco de otro origen no puede llevarse la página si la persona no ha hecho nada")
            };
        }
        if sandbox != Sandbox::default() {
            return Err("el marco está aislado");
        }
        let is_known = |frame: &Rc<Frame>| self.origin_of(frame).is_some_and(|origin| origin == from.place.origin);
        if self.lineage(target).iter().any(is_known) { Ok(()) } else { Err("el marco es de otro origen") }
    }

    /// Las restricciones de lo que se abra en un marco: las de su `<iframe>` y las del documento que lo contiene.
    pub fn sandbox_of(&self, frame: &Frame) -> Sandbox {
        let Some(parent) = self.parent(frame) else { return Sandbox::default() };
        let Some(living) = parent.living.borrow().clone() else { return Sandbox::parse("") };
        let own = frame
            .owner
            .get()
            .and_then(|owner| living.world.read(|d| d.get_attribute(owner, "sandbox").map(Sandbox::parse)));
        living.world.place.sandbox.with(own.unwrap_or_default())
    }

    /// Empieza un viaje por encargo de un documento.
    pub fn set_out(self: &Rc<Tree>, from: &World, frame: &Rc<Frame>, visit: Visit, how: How) {
        let trip = self.plan(from, frame, visit, how);
        frame.lazy.take();
        self.begin(frame, trip);
    }

    /// Lo deja para cuando el marco se acerque a lo que se ve.
    pub fn postpone(&self, from: &World, frame: &Rc<Frame>, visit: Visit) {
        frame.is_deferred.set(true);
        *frame.lazy.borrow_mut() = Some(self.plan(from, frame, visit, How::Replace));
    }

    /// Abre ya lo que se había dejado para luego.
    pub fn hasten(self: &Rc<Tree>, frame: &Rc<Frame>) {
        let trip = frame.lazy.take();
        if let Some(trip) = trip {
            self.begin(frame, trip);
        }
    }

    fn plan(&self, from: &World, frame: &Frame, visit: Visit, how: How) -> Trip {
        let core = from.core.borrow();
        let (page, base) = (core.address().clone(), core.base());
        Trip { frame: frame.id, how, visit, page, base, origin: from.place.origin.clone() }
    }

    fn begin(self: &Rc<Tree>, frame: &Rc<Frame>, trip: Trip) {
        frame.trip.set(None);
        let (href, post) = match &trip.visit {
            Visit::Url(href, post) => (href.clone(), post.clone()),
            Visit::Blank | Visit::Srcdoc(_) => {
                self.arrive(frame, trip, None);
                return;
            }
        };
        let Ok(url) = Url::parse(&href) else { return };
        if url.scheme() == "about" {
            self.arrive(frame, trip, None);
            return;
        }
        let refusal = if !matches!(url.scheme(), "http" | "https" | "file" | "data" | "faro") {
            Some("Faro no sabe enseñar en un marco direcciones de esa clase")
        } else if !may_open(&trip.page, &url) {
            Some("una página no puede enseñar archivos de este equipo ni páginas del navegador")
        } else if self.repeats(frame, &url) {
            Some("se incluye a sí misma una y otra vez")
        } else {
            None
        };
        if let Some(why) = refusal {
            self.complain(frame, format!("No se abre el marco {}: {why}", url.href()));
            return;
        }
        let id = self.last_trip.get() + 1;
        self.last_trip.set(id);
        frame.trip.set(Some(id));
        let mut order = Order::get(url, Purpose::Frame, trip.page.clone());
        order.top = self.address(&self.top());
        order.is_opaque = matches!(trip.origin, Origin::Opaque(_));
        if let Some((body, kind)) = post {
            order.method = "POST".to_owned();
            order.headers.push(("content-type".to_owned(), kind));
            order.body = Some(body);
        }
        self.trips.borrow_mut().insert(id, trip);
        let wake = self.options.borrow().wake.clone();
        self.network.start(order, Reply::new(id, self.sender.clone(), wake));
    }

    fn address(&self, frame: &Rc<Frame>) -> Option<Url> {
        frame.living.borrow().as_ref().map(|living| living.world.core.borrow().url.clone())
    }

    /// Verdadero si esa dirección ya está dos veces por encima. Una se consiente, como en los demás navegadores: hay páginas que se enmarcan a sí
    /// mismas y solo la de fuera pone el marco.
    fn repeats(&self, frame: &Rc<Frame>, url: &Url) -> bool {
        let own = url.without_fragment();
        let outer = self.lineage(frame).into_iter().skip(1);
        outer.filter_map(|f| self.address(&f)).filter(|url| url.without_fragment() == own).count() >= 2
    }

    /// Lo cuenta en la consola, en nombre de la página.
    fn complain(&self, frame: &Rc<Frame>, text: String) {
        let outer = self.parent(frame).and_then(|parent| parent.living.borrow().clone());
        if let Some(outer) = outer {
            outer.world.log(ConsoleLevel::Error, text);
        }
    }

    /// Recoge los documentos que han llegado.
    pub(super) fn receive(self: &Rc<Tree>) {
        while let Ok((id, arrival)) = self.receiver.try_recv() {
            // Un documento se pide entero.
            let Arrival::Whole(outcome) = arrival else { continue };
            let Some(trip) = self.trips.borrow_mut().remove(&id) else { continue };
            let Some(frame) = self.frame(trip.frame) else { continue };
            // Se ha ido a otro sitio mientras tanto.
            if frame.trip.get() != Some(id) {
                continue;
            }
            frame.trip.set(None);
            self.arrive(&frame, trip, Some(outcome));
        }
    }

    /// Quita de la vista un marco que no se ha dejado pedir, o lo devuelve.
    fn collapse(&self, frame: &Rc<Frame>, is_stopped: bool) {
        let outer = self.parent(frame).and_then(|parent| parent.living.borrow().clone());
        let (Some(outer), Some(owner)) = (outer, frame.owner.get()) else { return };
        let mut core = outer.world.core.borrow_mut();
        core.set_state(owner, ElementState::COLLAPSED, is_stopped);
        if is_stopped {
            core.note_stopped_frame(owner);
        }
    }

    /// Mira lo que ha llegado y, si se puede, lo deja listo para abrirlo.
    fn arrive(&self, frame: &Rc<Frame>, trip: Trip, outcome: Option<Outcome>) {
        let is_stopped = matches!(&outcome, Some(Err(why)) if why.is_stopped);
        self.collapse(frame, is_stopped);
        let outer = self.sandbox_of(frame);
        let is_apart = outer.forbids(Sandbox::ORIGIN);
        let blank = |url: &str, text: &str| {
            let url = Url::parse(url).expect("está bien escrita");
            let mut answer = Answer::local(url, Some("text/html"), text.as_bytes().to_vec());
            answer.charset = Some("utf-8".to_owned());
            answer
        };
        let inherited = |answer: Answer, is_srcdoc: bool| Fresh {
            answer,
            origin: if is_apart { Origin::opaque() } else { trip.origin.clone() },
            sandbox: outer,
            base: Some(trip.base.clone()),
            is_srcdoc,
            how: trip.how,
            visit: trip.visit.clone(),
        };
        let failure = |title: &str, detail: &str| {
            let url = if let Visit::Url(url, _) = &trip.visit { url.as_str() } else { "about:blank" };
            let mut answer = blank("about:blank", &message(title, detail));
            answer.url = Url::parse(url).unwrap_or(answer.url);
            // Quien lo enmarca no tiene por qué saber qué ha pasado: el aviso no es del origen de nadie.
            Fresh { origin: Origin::opaque(), base: None, ..inherited(answer, false) }
        };
        let fresh = match (&trip.visit, outcome) {
            (Visit::Srcdoc(text), _) => inherited(blank("about:srcdoc", text), true),
            (Visit::Blank, _) => inherited(blank("about:blank", ""), false),
            (Visit::Url(url, _), None) => inherited(blank(url, ""), false),
            (_, Some(Err(_))) if is_stopped => {
                // No hay nada que avisar: no se ve. Para quien lo enmarca es un documento ajeno, como el de cualquier fallo.
                let url = if let Visit::Url(url, _) = &trip.visit { url.as_str() } else { "about:blank" };
                let mut answer = blank("about:blank", "");
                answer.url = Url::parse(url).unwrap_or(answer.url);
                Fresh { origin: Origin::opaque(), base: None, ..inherited(answer, false) }
            }
            (_, Some(Err(error))) => failure("No se ha podido abrir", &error.text),
            (_, Some(Ok(answer))) if matches!(answer.status, 204 | 205) => return,
            (_, Some(Ok(answer))) if is_attachment(&answer) => {
                if outer.forbids(Sandbox::DOWNLOADS) {
                    self.complain(frame, format!("El marco {} no puede descargar nada", answer.url.href()));
                } else {
                    let url = answer.url.href();
                    self.leave(Navigation { download: Some(String::new()), ..self.outing(url) });
                }
                return;
            }
            (_, Some(Ok(answer))) => {
                let ancestors: Vec<Origin> =
                    self.lineage(frame).iter().skip(1).filter_map(|frame| self.origin_of(frame)).collect();
                if !may_open(&trip.page, &answer.url) {
                    failure("No se puede abrir aquí", "Una página no puede enseñar archivos de este equipo.")
                } else if let Err(why) = may_embed(&answer, &ancestors) {
                    let href = answer.url.href();
                    self.complain(frame, format!("{href} no se deja poner dentro de otra página: {why}"));
                    failure(
                        "Esta página no se deja enmarcar",
                        &format!("{} solo se puede abrir aparte.", answer.url.host_str()),
                    )
                } else {
                    let sandbox = outer.with(own_sandbox(&answer));
                    let is_apart = sandbox.forbids(Sandbox::ORIGIN);
                    let origin = if is_apart { Origin::opaque() } else { answer.url.origin() };
                    Fresh { origin, sandbox, base: None, ..inherited(answer, false) }
                }
            }
        };
        self.landed.borrow_mut().push_back((frame.id, fresh));
    }

    /// Abre los documentos que ya se pueden abrir.
    pub(super) fn land(self: &Rc<Tree>) {
        // De una vez solo los que hay: abrir uno puede pedir otros, y no hay que quedarse aquí para siempre.
        let ready = self.landed.take();
        for (id, fresh) in ready {
            let Some(frame) = self.frame(id) else { continue };
            // El que viene detrás no se pierde por cerrar el que había.
            let (trip, lazy) = (frame.trip.get(), frame.lazy.take());
            self.clear(&frame);
            self.say_goodbye();
            if !frame.is_alive.get() {
                continue;
            }
            frame.trip.set(trip);
            *frame.lazy.borrow_mut() = lazy;
            self.note_visit(&frame, &fresh);
            let agent = self.agent(&fresh.origin);
            if let Ok(mut ctx) = agent.ctx.try_borrow_mut() {
                ctx.note_memory();
                super::open(self, &mut ctx, &agent, &frame, fresh);
                ctx.note_memory();
            }
        }
    }

    // ------------------------------------------------------------------ historial

    fn note_visit(&self, frame: &Frame, fresh: &Fresh) {
        let mut visits = frame.visits.borrow_mut();
        let at = frame.visit.get();
        match fresh.how {
            How::New => {
                visits.truncate(at + 1);
                visits.push(fresh.visit.clone());
                frame.visit.set(at + 1);
                drop(visits);
                self.push_step(frame.id, true);
            }
            How::Replace => visits[at] = fresh.visit.clone(),
            How::Travel(to) => frame.visit.set(to.min(visits.len() - 1)),
        }
    }

    /// Un sitio más en el historial. Los que hubiera por delante se pierden.
    pub fn push_step(&self, frame: u32, is_document: bool) {
        let mut steps = self.steps.borrow_mut();
        steps.truncate(self.step.get());
        steps.push(Step { frame, is_document });
        self.step.set(steps.len());
    }

    /// El documento de la pestaña ya había pasado por otros tantos sitios, y está en ese.
    pub fn take_steps(&self, count: usize, at: usize) {
        let frame = self.top().id;
        *self.steps.borrow_mut() = (0..count).map(|_| Step { frame, is_document: false }).collect();
        self.step.set(at);
    }

    /// Verdadero si se puede avanzar tanto sin salir de esta página.
    pub fn can_stride(&self, by: i32) -> bool {
        self.step.get().checked_add_signed(by as isize).is_some_and(|to| to <= self.steps.borrow().len())
    }

    /// Avanza o retrocede lo que se haya pedido.
    pub(super) fn stride(self: &Rc<Tree>) {
        let by = self.strides.take();
        if by == 0 {
            return;
        }
        if !self.can_stride(by) {
            self.travel.set(by);
            return;
        }
        for _ in 0..by.unsigned_abs() {
            let at = self.step.get();
            let (step, side) = if by < 0 { (at - 1, -1) } else { (at, 1) };
            self.step.set(at.wrapping_add_signed(side));
            let Step { frame, is_document } = self.steps.borrow()[step];
            let Some(frame) = self.frame(frame) else { continue };
            if !is_document {
                let living = frame.living.borrow().clone();
                if let Some(living) = living {
                    living
                        .world
                        .queue(move |ctx| crate::js::world(ctx).hook(ctx, "step", &[(side as i32).into()]).map(drop));
                }
                continue;
            }
            let to = frame.visit.get().wrapping_add_signed(side);
            let visit = frame.visits.borrow().get(to).cloned();
            let outer = self.parent(&frame).and_then(|parent| parent.living.borrow().clone());
            if let (Some(visit), Some(outer)) = (visit, outer) {
                // Puede que haya que dar más de un paso por el mismo marco: se apunta ya dónde está.
                frame.visit.set(to);
                self.set_out(&outer.world, &frame, visit, How::Travel(to));
            }
        }
    }

    // ------------------------------------------------------------------ `loading=lazy`

    /// Empieza los marcos de un documento que se hayan acercado a lo que se ve.
    pub(super) fn start_lazy(self: &Rc<Tree>, frame: &Rc<Frame>) {
        let waiting: Vec<Rc<Frame>> =
            frame.children.borrow().iter().filter(|child| child.lazy.borrow().is_some()).cloned().collect();
        let Some(living) = frame.living.borrow().clone().filter(|_| !waiting.is_empty()) else { return };
        let mut near = Vec::new();
        for child in waiting {
            let Some(owner) = child.owner.get() else { continue };
            let mut core = living.world.core.borrow_mut();
            let size = core.styles.device().viewport;
            let around = Rect::new(0.0, 0.0, size.width, size.height).outset(faro_base::Sides::all(LAZY_DISTANCE));
            let place = core
                .with_view(|core, view| view.tree.box_of(owner).map(|_| view.tree.bounding_rect(owner, &core.scroll)));
            if place.flatten().is_some_and(|r| {
                r.x <= around.right() && r.right() >= around.x && r.y <= around.bottom() && r.bottom() >= around.y
            }) {
                near.push(child);
            }
        }
        for child in near {
            self.hasten(&child);
        }
    }
}

/// Es para guardarlo, no para enseñarlo.
fn is_attachment(answer: &Answer) -> bool {
    let value = answer.headers.iter().find(|(name, _)| name == "content-disposition").map(|(_, value)| value);
    value.is_some_and(|value| value.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("attachment"))
}
