//! Los `<script>`: cuándo se ejecuta cada uno (HTML §4.12.1) y cómo avanza la carga del documento.

use faro_base::hash::{HashMap, HashSet};
use std::collections::VecDeque;
use std::rc::Rc;

use faro_dom::{Document, NodeId, names};
use faro_html::{Parser, Step};
use faro_js::{ConsoleLevel, Context, JsResult, Module, Script, Value};
use faro_url::Url;

use super::mutation::settle_parsed;
use super::target::Target;
use super::world::{Waiting, World, world};
use super::{event, items};
use crate::network::Outcome;

/// En qué punto de la carga está el documento.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum ReadyState {
    Loading,
    Interactive,
    Complete,
}

/// El código de un `<script>`.
enum Code {
    /// Aún no ha llegado.
    Waiting,
    Text {
        text: String,
        url: String,
    },
    Module(Module),
    /// No ha podido ser: se avisa con `error`.
    Failed(Option<Value>),
}

/// Cuándo hay que ejecutar un guion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum When {
    /// En cuanto llegue, sea cuando sea.
    Soon,
    /// Cuando acabe de leerse el documento, en orden.
    Deferred,
    /// El documento no sigue hasta entonces.
    Blocking,
    /// Los que no ha puesto el analizador y tienen `async = false`: en orden entre ellos.
    Ordered,
}

struct Pending {
    code: Code,
    when: When,
    is_external: bool,
}

/// Lo que dice `<script type="importmap">`.
#[derive(Default)]
pub(crate) struct ImportMap {
    /// De más largo a más corto, que es como hay que probarlos.
    entries: Vec<(String, String)>,
}

impl ImportMap {
    fn add(&mut self, entries: impl IntoIterator<Item = (String, String)>) {
        for (key, value) in entries {
            if !self.entries.iter().any(|(known, _)| *known == key) {
                self.entries.push((key, value));
            }
        }
        self.entries.sort_by_key(|(key, _)| std::cmp::Reverse(key.len()));
    }

    /// La dirección a la que se refiere un `import`.
    pub fn resolve(&self, specifier: &str, base: &Url) -> Option<String> {
        let is_path = ["/", "./", "../"].iter().any(|start| specifier.starts_with(start));
        let url = if is_path { base.join(specifier).ok() } else { Url::parse(specifier).ok() };
        let full = url.map(|url| url.href());
        for name in [Some(specifier), full.as_deref()].into_iter().flatten() {
            for (key, target) in &self.entries {
                if key == name {
                    return Some(target.clone());
                }
                if let Some(rest) = name.strip_prefix(key.as_str()).filter(|_| key.ends_with('/')) {
                    return Url::parse(target).ok()?.join(rest).ok().map(|url| url.href());
                }
            }
        }
        full
    }
}

pub(crate) struct Loader {
    parser: Option<Parser>,
    scripts: HashMap<NodeId, Pending>,
    deferred: VecDeque<NodeId>,
    ordered: VecDeque<NodeId>,
    /// El guion que detiene el documento, y si es de los escritos con `document.write` por otro.
    blocking: Option<NodeId>,
    pub imports: ImportMap,
    pub state: ReadyState,
    /// Los guiones en marcha, unos dentro de otros: `document.currentScript`.
    running: Vec<Option<NodeId>>,
    /// Cuántos guiones del analizador hay en marcha, unos dentro de otros: mientras, lo que se escriba va donde están.
    inserting: u32,
    /// Cuántos de los que hay en marcha no pueden vaciar el documento con `document.write`: los de fuera y los módulos.
    careful: u32,
    is_pumping: bool,
    /// Se ha dejado a medias para que se pueda dibujar.
    is_cut: bool,
    pub(super) has_loaded: bool,
    /// Lo ha abierto un guion con `document.open`: no se acaba hasta que llame a `close`.
    is_open: bool,
}

impl Loader {
    /// `text` es el documento entero. Sin él, ya está leído.
    pub fn new(document: &Document, text: Option<String>, options: faro_html::Options) -> Loader {
        let parser = text.map(|text| {
            let mut parser = Parser::new(document.root(), options);
            parser.feed(text);
            parser.close();
            parser
        });
        Loader {
            parser,
            scripts: HashMap::default(),
            deferred: VecDeque::new(),
            ordered: VecDeque::new(),
            blocking: None,
            imports: ImportMap::default(),
            state: ReadyState::Loading,
            running: Vec::new(),
            inserting: 0,
            careful: 0,
            is_pumping: false,
            is_cut: false,
            has_loaded: false,
            is_open: false,
        }
    }

    /// Los nodos que el analizador tiene a medias.
    pub fn retained(&self) -> HashSet<NodeId> {
        let parser = self.parser.iter().flat_map(Parser::retained);
        parser.chain(self.scripts.keys().copied()).chain(self.running.iter().copied().flatten()).collect()
    }

    pub fn current_script(&self) -> Option<NodeId> {
        self.running.last().copied().flatten()
    }

    pub fn is_done(&self) -> bool {
        self.has_loaded
    }

    /// Puede seguir ya, sin que llegue nada más.
    pub fn is_cut(&self) -> bool {
        self.is_cut
    }
}

pub(super) fn is_script(document: &Document, node: NodeId) -> bool {
    document.is_html(node, &names::SCRIPT) || document.element(node).is_some_and(|e| e.is_svg(&names::SCRIPT))
}

#[derive(PartialEq, Eq)]
enum Kind {
    Classic,
    Module,
    ImportMap,
}

fn kind(document: &Document, node: NodeId) -> Option<Kind> {
    let kind = document.attr(node, &names::TYPE).map(|t| t.trim().to_ascii_lowercase());
    match kind.as_deref() {
        None | Some("") => Some(Kind::Classic),
        Some("module") => Some(Kind::Module),
        Some("importmap") => Some(Kind::ImportMap),
        Some(
            "text/javascript"
            | "application/javascript"
            | "application/x-javascript"
            | "text/ecmascript"
            | "application/ecmascript"
            | "text/jscript"
            | "text/x-javascript"
            | "text/livescript"
            | "text/javascript1.0"
            | "text/javascript1.1"
            | "text/javascript1.2"
            | "text/javascript1.3"
            | "text/javascript1.4"
            | "text/javascript1.5"
            | "text/x-ecmascript"
            | "application/x-ecmascript",
        ) => Some(Kind::Classic),
        _ => None,
    }
}

/// Un `<script>` que ha puesto otro guion acaba de entrar en el documento.
pub(super) fn inserted(ctx: &mut Context, node: NodeId) {
    prepare(ctx, node, false);
}

/// Mira qué hay que hacer con un `<script>`: pedirlo, ejecutarlo ya o dejarlo para luego.
fn prepare(ctx: &mut Context, node: NodeId, is_parsed: bool) {
    let world = world(ctx);
    if !world.place.is_scripting {
        return;
    }
    let has = |name: &str| world.read(|d| d.get_attribute(node, name).is_some());
    let is_async = world.read(|d| d.element(node).is_some_and(|e| e.force_async())) || has("async");
    // Uno del analizador que se queda en nada pasa a ser como los que crea un guion.
    if is_parsed && !is_async {
        world.write(|d| d.set_force_async(node, true));
    }
    let (kind, src, text) = world.read(|d| {
        let src = d
            .attr(node, &names::SRC)
            .or_else(|| d.get_attribute(node, "href").filter(|_| !d.is_html(node, &names::SCRIPT)));
        (kind(d, node), src.map(|s| s.trim().to_owned()), d.text_content(node).unwrap_or_default())
    });
    if src.is_none() && text.is_empty() {
        return;
    }
    let Some(kind) = kind else { return };
    if is_parsed {
        world.write(|d| d.set_force_async(node, false));
    }
    if kind == Kind::Classic && has("nomodule") {
        return;
    }
    world.write(|d| d.set_already_started(node, true));
    if kind == Kind::ImportMap {
        let base = world.core.borrow().base().href();
        let args = [Value::from(text), base.into()];
        if let Some(Value::Object(list)) = world.run(ctx, |ctx| world.hook(ctx, "importMap", &args)) {
            let entries = world.run(ctx, |ctx| {
                let mut entries = Vec::new();
                for pair in items(ctx, &list.clone().into())? {
                    let pair = items(ctx, &pair)?;
                    if let [key, value] = &pair[..] {
                        entries.push((key.to_std_string(ctx)?, value.to_std_string(ctx)?));
                    }
                }
                Ok(entries)
            });
            world.loader.borrow_mut().imports.add(entries.unwrap_or_default());
        }
        return;
    }
    let when = match (&kind, &src) {
        (Kind::Module, _) | (_, Some(_)) if is_async => When::Soon,
        (Kind::Module, _) | (_, Some(_)) if !is_parsed => When::Ordered,
        (Kind::Module, _) => When::Deferred,
        (_, Some(_)) if has("defer") => When::Deferred,
        _ => When::Blocking,
    };
    let page = world.core.borrow().base();
    let Some(src) = src else {
        let url = page.href();
        if kind == Kind::Module {
            add(&world, node, Pending { code: Code::Waiting, when, is_external: false });
            ctx.load_module_source(&url, &text, 1, move |ctx, module| module_arrived(ctx, node, module));
            return;
        }
        let waits = is_parsed && world.core.borrow().has_blocking_sheets();
        let code = Code::Text { text, url };
        if waits {
            add(&world, node, Pending { code, when: When::Blocking, is_external: false });
        } else {
            execute(ctx, node, Pending { code, when: When::Blocking, is_external: false });
        }
        return;
    };
    let url = if src.is_empty() { None } else { page.join(&src).ok() };
    let Some(url) = url else {
        let script = world.object(ctx, node);
        world.queue(move |ctx| {
            event::dispatch_simple(ctx, &script, "error", false, false);
            Ok(())
        });
        return;
    };
    add(&world, node, Pending { code: Code::Waiting, when, is_external: true });
    if kind == Kind::Module {
        ctx.load_module(&url.href(), move |ctx, module| module_arrived(ctx, node, module));
    } else {
        world.request_script(url, Waiting::Script(node));
    }
}

fn add(world: &World, node: NodeId, pending: Pending) {
    let mut loader = world.loader.borrow_mut();
    match pending.when {
        When::Deferred => loader.deferred.push_back(node),
        When::Ordered => loader.ordered.push_back(node),
        When::Blocking => loader.blocking = Some(node),
        When::Soon => {}
    }
    loader.scripts.insert(node, pending);
}

fn set_code(world: &World, node: NodeId, code: Code) {
    if let Some(pending) = world.loader.borrow_mut().scripts.get_mut(&node) {
        pending.code = code;
    }
}

/// Ha llegado el archivo de un guion.
pub(super) fn arrived(ctx: &mut Context, node: NodeId, outcome: Outcome) {
    let world = world(ctx);
    let code = match outcome {
        Ok(answer) if answer.is_ok() => {
            let charset = world.read(|d| d.get_attribute(node, "charset").map(str::to_owned));
            Code::Text { text: crate::sheets::decode_as(&answer, charset.as_deref()), url: answer.url.href() }
        }
        _ => Code::Failed(None),
    };
    set_code(&world, node, code);
    pump(ctx);
}

fn module_arrived(ctx: &mut Context, node: NodeId, module: JsResult<Module>) {
    let code = match module {
        Ok(module) => Code::Module(module),
        Err(error) => Code::Failed(Some(error)),
    };
    let world = world(ctx);
    set_code(&world, node, code);
    // Puede llegar en el momento, desde dentro de otro guion.
    world.queue(|ctx| {
        pump(ctx);
        Ok(())
    });
}

fn fire(ctx: &mut Context, node: NodeId, kind: &str) {
    let object = world(ctx).object(ctx, node);
    event::dispatch_simple(ctx, &object, kind, false, false);
}

/// Ejecuta un guion que ya tiene su código.
fn execute(ctx: &mut Context, node: NodeId, pending: Pending) {
    let world = world(ctx);
    let is_external = pending.is_external;
    match pending.code {
        Code::Waiting => {}
        Code::Failed(error) => {
            if let Some(error) = error {
                super::world::report(ctx, &world, &error);
            } else {
                let src = world.read(|d| d.attr(node, &names::SRC).unwrap_or("").to_owned());
                world.log(ConsoleLevel::Error, format!("No se ha podido cargar el guion {src}"));
            }
            fire(ctx, node, "error");
        }
        Code::Text { text, url } => {
            let is_in_shadow = world.read(|d| d.containing_shadow_root(node).is_some());
            {
                let mut loader = world.loader.borrow_mut();
                loader.running.push((!is_in_shadow).then_some(node));
                loader.careful += u32::from(is_external);
            }
            world.run(ctx, |ctx| ctx.run_script(&Script { source: &text, name: &url, first_line: 1 }).map(drop));
            {
                let mut loader = world.loader.borrow_mut();
                loader.running.pop();
                loader.careful -= u32::from(is_external);
            }
            if is_external {
                fire(ctx, node, "load");
            }
        }
        Code::Module(module) => {
            {
                let mut loader = world.loader.borrow_mut();
                loader.running.push(None);
                loader.careful += 1;
            }
            let result = world.run(ctx, |ctx| Ok(module.evaluate(ctx)));
            {
                let mut loader = world.loader.borrow_mut();
                loader.running.pop();
                loader.careful -= 1;
            }
            // Lo que falle dentro lo cuenta la propia promesa, que nadie atiende.
            drop(result);
            if is_external {
                fire(ctx, node, "load");
            }
        }
    }
}

/// Saca un guion si ya se puede ejecutar.
fn take_ready(world: &World, node: NodeId) -> Option<Pending> {
    let mut loader = world.loader.borrow_mut();
    let is_ready = loader.scripts.get(&node).is_some_and(|p| !matches!(p.code, Code::Waiting));
    if is_ready { loader.scripts.remove(&node) } else { None }
}

/// Hace avanzar la carga todo lo que se pueda sin esperar, o hasta que toque dibujar.
pub(crate) fn pump(ctx: &mut Context) {
    let world = world(ctx);
    if std::mem::replace(&mut world.loader.borrow_mut().is_pumping, true) {
        return;
    }
    let mut is_cut = false;
    while !is_cut && advance(ctx, &world) {
        is_cut = world.shift().is_over(|| true);
    }
    let mut loader = world.loader.borrow_mut();
    (loader.is_pumping, loader.is_cut) = (false, is_cut);
}

/// Da un paso. Devuelve si puede haber otro.
fn advance(ctx: &mut Context, world: &Rc<World>) -> bool {
    // Los que no tienen que esperar a nadie.
    let soon = {
        let loader = world.loader.borrow();
        let ready = |(node, p): (&NodeId, &Pending)| {
            (p.when == When::Soon && !matches!(p.code, Code::Waiting)).then_some(*node)
        };
        loader.scripts.iter().filter_map(ready).min_by_key(|n| n.index())
    };
    if let Some(node) = soon {
        if let Some(pending) = take_ready(world, node) {
            execute(ctx, node, pending);
        }
        return true;
    }
    let ordered = world.loader.borrow().ordered.front().copied();
    if let Some(node) = ordered
        && let Some(pending) = take_ready(world, node)
    {
        world.loader.borrow_mut().ordered.pop_front();
        execute(ctx, node, pending);
        return true;
    }
    if world.loader.borrow().state == ReadyState::Loading {
        return advance_parser(ctx, world);
    }
    advance_ending(ctx, world)
}

fn advance_parser(ctx: &mut Context, world: &Rc<World>) -> bool {
    let blocking = world.loader.borrow().blocking;
    if let Some(node) = blocking {
        // Un guion puede preguntar por los estilos, así que espera a las hojas que tiene delante.
        if world.core.borrow().has_blocking_sheets() {
            return false;
        }
        let Some(pending) = take_ready(world, node) else { return false };
        world.loader.borrow_mut().blocking = None;
        within_parser(ctx, world, |ctx| execute(ctx, node, pending));
        return true;
    }
    match step(ctx, world) {
        Some(Step::Script(node)) => {
            within_parser(ctx, world, |ctx| prepare(ctx, node, true));
            true
        }
        // Un guion lo ha abierto y aún puede escribir más.
        Some(Step::Waiting) if world.loader.borrow().is_open => false,
        _ => {
            world.loader.borrow_mut().parser = None;
            set_state(ctx, world, ReadyState::Interactive);
            true
        }
    }
}

/// Un paso del analizador, con los cambios que haya hecho ya atendidos.
fn step(ctx: &mut Context, world: &Rc<World>) -> Option<Step> {
    let mut parser = world.loader.borrow_mut().parser.take()?;
    let step = world.write(|d| parser.step(d));
    world.loader.borrow_mut().parser = Some(parser);
    settle_parsed(ctx);
    world.core.borrow_mut().sync_sheets();
    Some(step)
}

/// Ejecuta algo mientras el analizador espera: lo que se escriba entonces va en ese punto del documento.
fn within_parser(ctx: &mut Context, world: &Rc<World>, work: impl FnOnce(&mut Context)) {
    let change = |by: i32| {
        let mut loader = world.loader.borrow_mut();
        loader.inserting = loader.inserting.saturating_add_signed(by);
        if let Some(parser) = &mut loader.parser {
            if by > 0 { parser.begin_script() } else { parser.end_script() }
        }
    };
    change(1);
    work(ctx);
    change(-1);
}

/// `document.write`
pub(super) fn write(ctx: &mut Context, text: &str) -> JsResult<()> {
    let world = world(ctx);
    // Fuera de los guiones del analizador no hay dónde escribir: se empieza un documento nuevo. Uno que se ha cargado aparte no puede.
    let (has_place, is_careful) = {
        let loader = world.loader.borrow();
        (loader.inserting > 0 || loader.is_open, loader.careful > 0)
    };
    if !has_place {
        if is_careful {
            world.log(
                ConsoleLevel::Warn,
                "Failed to execute 'write' on 'Document': It isn't possible to write into a document from an asynchronously-loaded external script unless it is explicitly opened."
                    .to_owned(),
            );
            return Ok(());
        }
        open(ctx);
    }
    {
        let mut loader = world.loader.borrow_mut();
        let Some(parser) = &mut loader.parser else { return Ok(()) };
        parser.write(text);
        // Lo que venga detrás de un guion que aún no ha llegado lo espera.
        if loader.blocking.is_some() {
            return Ok(());
        }
    }
    while let Some(Step::Script(node)) = step(ctx, &world) {
        within_parser(ctx, &world, |ctx| prepare(ctx, node, true));
        if world.loader.borrow().blocking.is_some() {
            break;
        }
    }
    Ok(())
}

/// `document.open`: tira lo que haya y se queda esperando a que se escriba otro documento.
pub(super) fn open(ctx: &mut Context) {
    let world = world(ctx);
    // Desde un guion del analizador no hace nada.
    if world.loader.borrow().inserting > 0 || !world.place.frame.is_alive.get() {
        return;
    }
    // Lo que estuviera apuntado en la ventana y en el documento era del que se va.
    for object in [Some(ctx.global()), world.known_object(world.root())].into_iter().flatten() {
        if let Some(target) = object.data::<Target>() {
            let old = (target.listeners.take(), target.handlers.take());
            drop(old);
        }
    }
    world.write(|d| {
        let root = d.root();
        drop(d.replace_children(root, None));
        d.set_quirks(root, faro_dom::QuirksMode::NoQuirks);
    });
    super::mutation::settle(ctx);
    let options = faro_html::Options {
        scripting: world.place.is_scripting,
        declarative_shadow_roots: true,
        ..faro_html::Options::default()
    };
    let mut loader = world.loader.borrow_mut();
    loader.parser = Some(Parser::new(world.root(), options));
    loader.scripts.clear();
    loader.deferred.clear();
    loader.ordered.clear();
    loader.blocking = None;
    loader.state = ReadyState::Loading;
    (loader.has_loaded, loader.is_open) = (false, true);
    world.has_content_loaded.set(false);
}

/// `document.close`: ya está todo escrito.
pub(super) fn close(ctx: &mut Context) {
    let world = world(ctx);
    {
        let mut loader = world.loader.borrow_mut();
        if !std::mem::take(&mut loader.is_open) {
            return;
        }
        if let Some(parser) = &mut loader.parser {
            parser.close();
        }
    }
    pump(ctx);
}

/// Cuántos documentos sin ventana pueden estar a medio escribir. Lo que tienen entre manos no se puede soltar, así que al pasarse se da por cerrado el más
/// antiguo.
const MAX_APART: usize = 16;

/// `document.open` en un documento sin ventana: lo vacía y espera a que se escriba otro.
pub(super) fn open_apart(ctx: &mut Context, document: NodeId) {
    let world = world(ctx);
    world.write(|d| {
        drop(d.replace_children(document, None));
        d.set_quirks(document, faro_dom::QuirksMode::NoQuirks);
    });
    super::mutation::settle(ctx);
    let mut apart = world.apart.borrow_mut();
    apart.retain(|(other, _)| *other != document);
    if apart.len() >= MAX_APART {
        apart.remove(0);
    }
    apart.push((document, Parser::new(document, faro_html::Options::default())));
}

/// `document.write` en un documento sin ventana. Sus guiones no se ejecutan.
pub(super) fn write_apart(ctx: &mut Context, document: NodeId, text: &str) {
    let world = world(ctx);
    if !is_open_apart(&world, document) {
        open_apart(ctx, document);
    }
    if let Some((_, parser)) = world.apart.borrow_mut().iter_mut().find(|(other, _)| *other == document) {
        parser.feed(text);
        world.write(|d| while let Step::Script(_) = parser.step(d) {});
    }
    super::mutation::settle_parsed(ctx);
}

/// `document.close` en un documento sin ventana.
pub(super) fn close_apart(ctx: &mut Context, document: NodeId) {
    let world = world(ctx);
    let found = world.apart.borrow_mut().extract_if(.., |(other, _)| *other == document).next();
    if let Some((_, mut parser)) = found {
        parser.close();
        world.write(|d| while parser.step(d) != Step::Finished {});
        super::mutation::settle_parsed(ctx);
    }
}

pub(super) fn is_open_apart(world: &World, document: NodeId) -> bool {
    world.apart.borrow().iter().any(|(other, _)| *other == document)
}

fn set_state(ctx: &mut Context, world: &Rc<World>, state: ReadyState) {
    world.loader.borrow_mut().state = state;
    let root = world.root();
    fire(ctx, root, "readystatechange");
}

/// Después de leer el documento: los aplazados, `DOMContentLoaded` y, cuando ha llegado todo, `load`.
fn advance_ending(ctx: &mut Context, world: &Rc<World>) -> bool {
    let next = world.loader.borrow().deferred.front().copied();
    if let Some(node) = next {
        if world.core.borrow().has_blocking_sheets() {
            return false;
        }
        let Some(pending) = take_ready(world, node) else { return false };
        world.loader.borrow_mut().deferred.pop_front();
        execute(ctx, node, pending);
        return true;
    }
    if !world.has_content_loaded.replace(true) {
        let root = world.object(ctx, world.root());
        event::dispatch_simple(ctx, &root, "DOMContentLoaded", true, false);
        // Si ahí se ha escrito otro documento, ya está entero.
        close(ctx);
        return true;
    }
    if world.loader.borrow().has_loaded || !world.loader.borrow().scripts.is_empty() {
        return false;
    }
    // Las imágenes no se piden hasta saber cuáles hacen falta.
    world.core.borrow_mut().update_layout();
    let has_loading_frames = world.place.tree.has_loading_children(&world.place.frame);
    let is_waiting = world.core.borrow().is_loading() || world.owes_arrivals() || !world.tasks.borrow().is_empty();
    if has_loading_frames || is_waiting {
        return false;
    }
    // De lo último que ha llegado puede que no se haya avisado todavía. Va antes, y quien lo oye puede pedir más.
    if super::mutation::finish_loads(ctx) {
        return true;
    }
    set_state(ctx, world, ReadyState::Complete);
    world.loader.borrow_mut().has_loaded = true;
    let global = ctx.global();
    event::dispatch_simple(ctx, &global, "load", false, false);
    world.run(ctx, |ctx| world.hook(ctx, "loaded", &[]));
    super::frames::loaded(world);
    super::refresh::start(ctx, world);
    false
}

/// El nombre que usa `document.readyState`.
pub(super) fn state_name(state: ReadyState) -> &'static str {
    match state {
        ReadyState::Loading => "loading",
        ReadyState::Interactive => "interactive",
        ReadyState::Complete => "complete",
    }
}
