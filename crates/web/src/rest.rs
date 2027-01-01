//! Soltar una página y volver a abrirla como estaba.
//!
//! De una página que nadie mira se puede tirar casi todo: volverá a salir de la red o de la caché. Lo que no se puede volver a pedir es lo que recuerda
//! [`Rest`]. Y hay páginas que no se pueden soltar sin que la persona pierda algo: [`Page::rest`] dice cuáles y por qué.

use std::rc::Rc;

use faro_base::Point;
use faro_url::Url;

use crate::Page;
use crate::frames::{Living, Tree};
use crate::js::{Parcel, World};

/// Lo que hay que recordar de una página.
#[derive(Clone, Debug, Default)]
pub struct Rest {
    /// Los sitios por los que ha ido pasando sin cambiar de documento, con lo que guardó en cada uno (`history.state`).
    pub(crate) steps: Vec<(String, Option<Parcel>)>,
    /// En cuál está.
    pub(crate) at: usize,
    /// Por dónde iba.
    pub scroll: Point,
}

/// Por qué no se puede soltar una página.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Awake {
    /// Aún está cargando.
    Loading,
    /// Está sonando algo.
    Playing,
    /// Hay algo escrito que no se ha mandado.
    Writing,
    /// La propia página avisa de que se perdería algo, con `beforeunload`.
    Asking,
}

impl Page {
    fn all_living(&self) -> Vec<Rc<Living>> {
        self.tree.all().iter().filter_map(|frame| frame.living.borrow().clone()).collect()
    }

    /// Se está oyendo algo de la página o de sus marcos.
    pub fn is_sounding(&self) -> bool {
        self.all_living().iter().any(|living| living.world.is_sounding())
    }

    /// Lo que hay que recordar de la página. No la suelta todavía: para eso, [`leave`](Self::leave).
    ///
    /// # Errors
    ///
    /// Si al soltarla se perdería algo que no se puede recuperar.
    pub fn rest(&mut self) -> Result<Rest, Awake> {
        if self.is_loading() {
            return Err(Awake::Loading);
        }
        if self.is_sounding() {
            return Err(Awake::Playing);
        }
        let all = self.all_living();
        let ask = |name: &str| {
            all.iter().any(|living| {
                let said = self.tree.enter(living, |ctx, world| world.run(ctx, |ctx| world.hook(ctx, name, &[])));
                said.flatten().is_none_or(|value| value.to_boolean())
            })
        };
        if ask("isWriting") {
            return Err(Awake::Writing);
        }
        // Como al cerrarla: solo cuenta si la persona ha tocado la página.
        if self.tree.was_activated() && ask("mindsLeaving") {
            return Err(Awake::Asking);
        }
        let scroll = self.scroll_position();
        self.tree.enter(&self.top(), |ctx, world| world.run(ctx, |ctx| world.hook(ctx, "keepSteps", &[])));
        let (steps, at) = self.tree.kept.take().unwrap_or_default();
        Ok(Rest { steps, at, scroll })
    }

    /// La página se entera de que se va (`pagehide`) y guarda lo que quiera. Después ya no hace nada más.
    pub fn leave(&mut self) {
        self.tree.leave_all();
    }
}

/// Los sitios de un documento que se vuelve a abrir en esa dirección, si aún le valen.
pub(crate) fn steps_for(tree: &Tree, world: &World) -> Option<(Vec<(String, Option<Parcel>)>, usize)> {
    if world.place.frame.parent.is_some() {
        return None;
    }
    let Rest { mut steps, at, .. } = tree.options.borrow_mut().rest.take()?;
    let url = world.core.borrow().url.clone();
    // El servidor puede haber llevado a otra parte. A un sitio de otro origen no se vuelve sin cambiar de documento.
    let is_ours = |href: &str| Url::parse(href).is_ok_and(|step| step.origin() == url.origin());
    if at >= steps.len() || !steps.iter().all(|(href, _)| is_ours(href)) {
        return None;
    }
    if steps[at].0 != url.href() {
        steps[at] = (url.href(), None);
    }
    tree.take_steps(steps.len() - 1, at);
    Some((steps, at))
}
