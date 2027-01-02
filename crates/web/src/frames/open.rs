//! Abrir un documento en un marco.

use std::rc::Rc;
use std::time::Duration;

use faro_dom::Document;
use faro_font::FontContext;
use faro_html::{Options as HtmlOptions, parse_document};
use faro_js::{ConsoleLevel, Context};
use faro_url::{Origin, Url};

use super::model::{self, Recipe};
use super::{Agent, Filling, Frame, Living, Place, Sandbox, Tree, Visit};
use crate::core::{Core, Line};
use crate::fields::Fields;
use crate::js::{self, Loader, World};
use crate::network::Answer;
use crate::page::{Source, source};

/// Qué le hace al historial abrir un documento.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    /// Añade un sitio.
    New,
    /// Ocupa el del que había.
    Replace,
    /// Vuelve a uno que ya estaba: el número es cuál.
    Travel(usize),
}

/// Un documento que se puede abrir.
pub(crate) struct Fresh {
    pub answer: Answer,
    pub origin: Origin,
    pub sandbox: Sandbox,
    /// Con qué se completan sus direcciones si la suya no sirve: la del documento que lo creó.
    pub base: Option<Url>,
    pub is_srcdoc: bool,
    pub how: How,
    pub visit: Visit,
}

/// Abre un documento en un marco vacío. `ctx` es el del montón de su origen.
pub(crate) fn open(
    tree: &Rc<Tree>,
    ctx: &mut Context,
    agent: &Rc<Agent>,
    frame: &Rc<Frame>,
    fresh: Fresh,
) -> Rc<Living> {
    let options = tree.options.borrow().clone();
    let is_scripting = options.scripting && !fresh.sandbox.forbids(Sandbox::SCRIPTS);
    let html = HtmlOptions { scripting: is_scripting, declarative_shadow_roots: true, iframe_srcdoc: fresh.is_srcdoc };
    let url = fresh.answer.url.clone();
    let (document, text) = match source(&fresh.answer) {
        Source::Text(text) if is_scripting => (Document::new(), Some(text)),
        Source::Text(text) => (parse_document(&text, html), None),
        Source::Document(document) => (*document, None),
    };
    // Lo que ya está leído no se va contando nodo a nodo.
    let is_whole = text.is_none();
    let loader = Loader::new(&document, text, html);
    let is_top = frame.parent.is_none();
    let mut device = options.device();
    device.scripting = is_scripting;
    let fonts = if is_top {
        options.fonts.clone()
    } else {
        device.viewport = frame.size.get();
        device.device_pixel_ratio *= frame.zoom.get();
        // Las que traiga la página se añaden a las suyas: con las de otra, cada una vería las fuentes de las demás.
        Rc::new(FontContext::system())
    };
    let mut line = Line::new(tree.network.clone(), url.clone(), options.wake.clone());
    line.is_opaque = !is_top && matches!(fresh.origin, Origin::Opaque(_));
    if !is_top {
        let top = tree.top().living.borrow().clone();
        line.top = top.map(|living| living.world.core.borrow().url.clone());
        if let (Some(base), "about") = (&fresh.base, url.scheme()) {
            line.page = base.clone();
        }
    }
    let mut core = Core::new(url, document, device, fonts, line);
    core.fallback_base = fresh.base;
    core.is_transparent = options.is_transparent || !is_top;
    core.fields = Fields::new(options.languages.clone());
    // Un marco se dibuja entero cada vez que cambia.
    core.animations.can_share = is_top && options.moves_alone;
    if options.reads_apart {
        core.read_apart();
    }
    core.shared.clock.follow(&agent.pulse);
    let filling = Filling::of(&fresh.answer, tree.embedding(frame).as_ref(), &fresh.origin);
    let place = Place {
        tree: tree.clone(),
        frame: frame.clone(),
        agent: Rc::downgrade(agent),
        origin: fresh.origin,
        sandbox: fresh.sandbox,
        filling,
        opened: tree.now.get(),
        is_scripting,
    };
    let recipe = Recipe { is_secure: place.is_secure(&core.url), document: World::document_interface(&core.document) };
    let copied = if is_top { None } else { model::copy(ctx, agent, recipe) };
    let (realm, setup) = match copied {
        Some((realm, setup)) => (realm, Some(setup)),
        None if agent.is_new.replace(false) => (ctx.realm(), None),
        None => (ctx.prepare(Context::new_realm), None),
    };
    let is_live = place.tree.options.borrow().is_live;
    let world = World::new(realm.id(), core, loader, agent.pulse.clone(), place);
    world.set_time(Duration::ZERO, is_live);
    realm.set_state(world);
    let world = realm.state::<World>().expect("se acaba de guardar");
    world.is_hidden.set(tree.is_hidden.get());
    world.core.borrow_mut().set_hidden(tree.is_hidden.get());
    ctx.in_realm(&realm, |ctx| {
        let lines = tree.console.borrow().len();
        let is_copy = setup.is_some();
        let result = match setup {
            Some(setup) => {
                world.adopt_setup(setup);
                js::start_copy(ctx)
            }
            None => ctx.prepare(js::install),
        };
        if result.is_ok() && !is_copy && !is_top {
            model::note(ctx, agent, recipe, &world);
        }
        if let Err(error) = result {
            let text = ctx.format_error(&error);
            // A un `Worker` lo pueden parar antes de que empiece.
            if tree.inside.as_ref().is_none_or(|inside| !inside.is_over()) {
                world.log(ConsoleLevel::Error, format!("Faro no ha podido preparar la página: {text}"));
            }
        }
        world.forget_setup(lines);
        js::attach_window(ctx, tree, agent, frame);
        if let Some((_, text)) = fresh.answer.headers.iter().find(|(name, _)| name == "refresh") {
            js::refresh::note(ctx, &world, text);
        }
        let living = Rc::new(Living { world: world.clone(), realm: realm.clone(), agent: agent.clone() });
        *frame.living.borrow_mut() = Some(living.clone());
        if is_whole {
            js::find_frames(ctx);
        }
        living
    })
}
