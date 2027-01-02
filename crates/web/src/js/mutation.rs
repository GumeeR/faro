//! Lo que pasa después de cada cambio del documento: `MutationObserver`, los guiones que entran y los elementos definidos por la página.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use faro_css::ElementState;
use faro_dom::{Document, Mutation, Name, NodeId, Recording, names};
use faro_js::{Args, Context, JsResult, NativeData, Object, Trace, Tracer, Value};

use super::secret::{Secret, record};
use super::target::{Handler, Target};
use super::world::{World, world};
use super::{event, named, script};
use super::{node_arg, require};
use crate::core::Core;

/// Qué quiere saber un observador de un nodo.
#[derive(Clone, Default, PartialEq)]
struct Interest {
    children: bool,
    attributes: bool,
    text: bool,
    subtree: bool,
    old_attribute: bool,
    old_text: bool,
    filter: Option<Vec<String>>,
}

pub(super) struct Observer {
    callback: Object,
    /// Cada nodo con el mundo de su documento.
    targets: RefCell<Vec<(u32, NodeId, Interest)>>,
    records: RefCell<Vec<Value>>,
    /// Los observadores transitorios: lo que se ha quitado de debajo de algo que se miraba con `subtree` se sigue mirando hasta que se avisa. Cada nodo,
    /// con qué se quería saber de él y desde qué nodo.
    transients: RefCell<Transients>,
}

type Transients = HashMap<(u32, NodeId), Vec<(NodeId, Interest)>>;

impl Trace for Observer {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.callback.trace(tracer);
        self.records.borrow().iter().for_each(|r| r.trace(tracer));
    }
}

impl Observer {
    /// Lo que mira en ese mundo.
    pub fn targets_in(&self, realm: u32) -> Vec<NodeId> {
        self.targets.borrow().iter().filter(|(own, ..)| *own == realm).map(|(_, node, _)| *node).collect()
    }

    /// Le queda algo por contar.
    pub fn has_records(&self) -> bool {
        !self.records.borrow().is_empty()
    }

    /// Deja de mirar los nodos de ese mundo que ya no existen. Devuelve si aún mira alguno.
    pub fn forget_freed(&self, realm: u32, is_alive: impl Fn(NodeId) -> bool) -> bool {
        let mut targets = self.targets.borrow_mut();
        targets.retain(|(own, node, _)| *own != realm || is_alive(*node));
        self.transients.borrow_mut().retain(|(own, node), _| *own != realm || is_alive(*node));
        targets.iter().any(|(own, ..)| *own == realm)
    }
}

impl NativeData for Observer {
    fn class_name(&self) -> &'static str {
        "MutationObserver"
    }
}

/// Atiende los cambios que se acaban de hacer en el documento.
pub(super) fn settle(ctx: &mut Context) {
    let world = world(ctx);
    let mutations = world.core.borrow_mut().absorb();
    named::update_document(ctx, &world);
    if !mutations.is_empty() {
        attend(ctx, &world, &mutations, false);
    }
}

/// Lo mismo para lo que ha creado el analizador, que se encarga él de los guiones.
pub(super) fn settle_parsed(ctx: &mut Context) {
    let world = world(ctx);
    let mutations = world.core.borrow_mut().absorb();
    named::update_document(ctx, &world);
    if !mutations.is_empty() {
        attend(ctx, &world, &mutations, true);
    }
}

fn attend(ctx: &mut Context, world: &Rc<World>, mutations: &[Mutation], is_parsing: bool) {
    // Lo que cambie la página desde los avisos de aquí dentro ya no es parte del traslado.
    let is_moving = world.moving.take();
    if !is_moving {
        leave_top(ctx, world, mutations);
    }
    named::note_forms(world, mutations);
    // Antes que nadie: lo que venga después ya tiene que encontrar los rangos en su sitio.
    if world.core.borrow().is_followed {
        tree_changed(ctx, world, mutations);
    }
    if !world.observers.borrow().is_empty() {
        notify(ctx, world, mutations);
    }
    note_slots(ctx, world, mutations);
    let has_customs = world.has_customs.get();
    for mutation in mutations {
        match mutation {
            // Lo que cambia de sitio con `moveBefore` sigue montado: solo se enteran los elementos de la página.
            Mutation::Children { parent, added, .. } if is_moving => {
                if has_customs && !added.is_empty() && world.read(|d| d.is_connected(*parent)) {
                    let moved = world.read(|d| customs_in(d, added));
                    call_each(ctx, world, "customMoved", &moved);
                }
            }
            Mutation::Children { parent, added, removed, .. } => {
                if !removed.is_empty() {
                    super::frames::removed(world, removed);
                    super::frames::say_goodbye(ctx, world);
                    super::media::removed(ctx, world, removed);
                    lose_focus(ctx, world, *parent, removed);
                    if has_customs {
                        // También los que solo cambian de sitio: salen y vuelven a entrar.
                        let gone = world.read(|d| customs_in(d, removed));
                        call_each(ctx, world, "customRemoved", &gone);
                    }
                }
                watch_images(world, added);
                note_hints(ctx, world, added);
                if added.is_empty() || !world.read(|d| d.is_connected(*parent)) {
                    continue;
                }
                let (scripts, customs) = world.read(|d| {
                    let scripts = if is_parsing { Vec::new() } else { scripts_in(d, added) };
                    (scripts, if has_customs { customs_in(d, added) } else { Vec::new() })
                });
                super::frames::added(ctx, world, added);
                super::media::added(ctx, world, added);
                // Los guiones se ejecutan al entrar. A los elementos de la página se les avisa al acabar, cuando ya está todo puesto.
                for node in scripts {
                    script::inserted(ctx, node);
                }
                call_each(ctx, world, "customAdded", &customs);
            }
            Mutation::Attribute { element, name, old, .. } => {
                if let Some(kind) = name.as_str().strip_prefix("on") {
                    update_handler(ctx, world, *element, kind);
                }
                if has_customs && world.read(|d| is_custom(d, *element)) {
                    let new = world.read(|d| d.get_attribute(*element, name).map(str::to_owned));
                    let args = [
                        world.object(ctx, *element).into(),
                        name.as_str().into(),
                        super::text_or_null(old.as_ref()),
                        super::text_or_null(new),
                    ];
                    world.run(ctx, |ctx| world.hook(ctx, "customAttribute", &args));
                }
                if matches!(name.as_str(), "src" | "srcset") && world.read(|d| d.is_html(*element, &names::IMG)) {
                    watch_image(world, *element);
                }
                if name.as_str() == "href" && world.read(|d| is_use(d, *element)) {
                    world.core.borrow_mut().note_use(*element);
                }
                if world.read(|d| d.is_html(*element, &names::IFRAME)) {
                    super::frames::attribute_changed(ctx, world, *element, name.as_str());
                }
                if matches!(name.as_str(), "src" | "autoplay" | "controls") {
                    super::media::attribute_changed(ctx, world, *element, name.as_str());
                }
                if matches!(name.as_str(), "content" | "http-equiv") {
                    note_meta(ctx, world, *element);
                }
                if name.as_str() == "open" && world.read(|d| d.is_html(*element, &names::DETAILS)) {
                    let is_open = world.read(|d| d.attr(*element, &names::OPEN).is_some());
                    if is_open != old.is_some() {
                        let args = [world.object(ctx, *element).into(), is_open.into()];
                        world.run(ctx, |ctx| world.hook(ctx, "toggled", &args));
                    }
                }
                // Un `<script>` sin código empieza a tenerlo.
                if !is_parsing && name.as_str() == "src" {
                    let waits = world.read(|d| d.is_connected(*element) && !scripts_in(d, &[*element]).is_empty());
                    if waits {
                        script::inserted(ctx, *element);
                    }
                }
            }
            Mutation::Text { .. } | Mutation::Shadow { .. } => {}
        }
    }
    super::frames::give_blobs_later(ctx, world);
}

/// Cuenta a los rangos, los recorridos y la selección qué hijos han entrado y salido: de cada cambio, `[padre, los quitados, cuántos han entrado, el hermano
/// de antes, el de después]`.
fn tree_changed(ctx: &mut Context, world: &Rc<World>, mutations: &[Mutation]) {
    let mut changes = Vec::new();
    for mutation in mutations {
        let Mutation::Children { parent, added, removed, previous, next } = mutation else { continue };
        let parent = world.object(ctx, *parent).into();
        let removed = removed.iter().map(|node| world.object(ctx, *node).into()).collect();
        let removed = ctx.new_array(removed).into();
        let (previous, next) = (world.object_or_null(ctx, *previous), world.object_or_null(ctx, *next));
        let change = vec![parent, removed, (added.len() as f64).into(), previous, next];
        changes.push(ctx.new_array(change).into());
    }
    if !changes.is_empty() {
        let changes = ctx.new_array(changes).into();
        world.run(ctx, |ctx| world.hook(ctx, "treeChanged", &[changes]));
    }
}

/// Avisa a los rangos, los recorridos y la selección, si queda alguno, de lo que el registro de cambios no cuenta: qué trozo de un texto ha cambiado, o
/// que se va a partir o a juntar.
pub(super) fn follow(ctx: &mut Context, hook: &str, node: NodeId, rest: &[Value]) {
    let world = world(ctx);
    if world.core.borrow().is_followed {
        let mut args = vec![world.object(ctx, node).into()];
        args.extend_from_slice(rest);
        world.run(ctx, |ctx| world.hook(ctx, hook, &args));
    }
}

/// Apunta los árboles de sombra en los que las ranuras pueden enseñar ahora otra cosa. Se mira qué ha cambiado cuando acabe lo que está en marcha, y
/// entonces se avisa con `slotchange`.
fn note_slots(ctx: &mut Context, world: &Rc<World>, mutations: &[Mutation]) {
    let is_slot = |d: &Document, n: NodeId| d.is_html(n, &names::SLOT);
    let affected = |d: &Document, mutation: &Mutation| match mutation {
        Mutation::Children { parent, added, removed, .. } => d.shadow_root(*parent).or_else(|| {
            let root = d.containing_shadow_root(*parent)?;
            let mut moved = added.iter().chain(removed);
            moved.any(|top| d.inclusive_descendants(*top).any(|n| is_slot(d, n))).then_some(root)
        }),
        Mutation::Attribute { element, name, .. } => match name.as_str() {
            "slot" => d.shadow_root(d.parent(*element)?),
            "name" if is_slot(d, *element) => d.containing_shadow_root(*element),
            _ => None,
        },
        Mutation::Shadow { host } => d.shadow_root(*host),
        Mutation::Text { .. } => None,
    };
    if !world.has_shadows.get() {
        if !mutations.iter().any(|m| matches!(m, Mutation::Shadow { .. })) {
            return;
        }
        world.has_shadows.set(true);
    }
    let mut due = world.slots_due.borrow_mut();
    let was_empty = due.is_empty();
    world.read(|d| due.extend(mutations.iter().filter_map(|m| affected(d, m))));
    let is_first = was_empty && !due.is_empty();
    drop(due);
    if is_first {
        world.run(ctx, |ctx| world.hook(ctx, "slots", &[]));
    }
}

/// Apunta las imágenes que hay en unos árboles y los `<use>` que copian de otro archivo, para contar cómo acaban, y va pidiendo lo suyo aunque no se vaya
/// a ver.
fn watch_images(world: &World, tops: &[NodeId]) {
    let (mut images, mut uses) = (Vec::new(), Vec::new());
    world.read(|d| {
        for node in tops.iter().flat_map(|top| d.inclusive_descendants(*top)) {
            if d.is_html(node, &names::IMG) {
                images.push(node);
            } else if is_use(d, node) {
                uses.push(node);
            }
        }
    });
    images.into_iter().for_each(|node| watch_image(world, node));
    uses.into_iter().for_each(|node| world.core.borrow_mut().note_use(node));
}

fn is_use(document: &Document, node: NodeId) -> bool {
    document.element(node).is_some_and(|element| element.is_svg(&names::USE))
}

fn watch_image(world: &World, node: NodeId) {
    if world.read(|d| d.attr(node, &names::SRC).is_none() && d.attr(node, &names::SRCSET).is_none()) {
        world.core.borrow_mut().note_stopped_image(node);
        return;
    }
    world.core.borrow_mut().image_state(node);
    let mut images = world.images.borrow_mut();
    if !images.contains(&node) {
        images.push(node);
    }
}

/// Lo que hacen dos etiquetas de la cabecera al entrar. Los `<link>` que solo adelantan trabajo (`preload` y compañía) avisan: aquí no se adelanta nada, pero
/// hay páginas que esperan a eso para usar lo que nombran, y entonces se pide de verdad. Y un `<meta>` puede decir que la página se va sola.
fn note_hints(ctx: &mut Context, world: &Rc<World>, tops: &[NodeId]) {
    let is_hint = |k: &str| ["preload", "modulepreload", "prefetch"].iter().any(|h| k.eq_ignore_ascii_case(h));
    let mut metas = Vec::new();
    let found: Vec<NodeId> = world.read(|d| {
        let all = tops.iter().flat_map(|top| d.inclusive_descendants(*top));
        let all = all.filter(|n| {
            // Casi ninguno es de estos.
            let Some(element) = d.element(*n).filter(|e| !e.attrs().is_empty()) else { return false };
            if element.is_html(&names::META) {
                metas.push(*n);
            }
            if !element.is_html(&names::LINK) || !d.is_connected(*n) {
                return false;
            }
            d.attr(*n, &names::REL).is_some_and(|rel| rel.split_ascii_whitespace().any(is_hint))
        });
        all.collect()
    });
    if !found.is_empty() {
        let mut core = world.core.borrow_mut();
        found.into_iter().for_each(|node| core.sheets.announce(node, true));
    }
    metas.into_iter().for_each(|node| note_meta(ctx, world, node));
}

/// Un `<meta>` que puede ser el que dice que la página se va sola.
fn note_meta(ctx: &mut Context, world: &Rc<World>, node: NodeId) {
    let text = world.read(|d| {
        let kind = d.attr(node, &names::HTTP_EQUIV).filter(|_| d.is_html(node, &names::META) && d.is_in_page(node))?;
        kind.eq_ignore_ascii_case("refresh").then(|| d.attr(node, &names::CONTENT).map(str::to_owned))?
    });
    if let Some(text) = text {
        super::refresh::note(ctx, world, &text);
    }
}

/// Avisa a los `<link>` y a los `<style>` de que lo suyo ya está, o de que no ha podido ser.
pub(crate) fn finish_sheets(ctx: &mut Context) -> bool {
    let world = world(ctx);
    let news = world.core.borrow_mut().sheets.take_news();
    let has_any = !news.is_empty();
    for (node, is_ok) in news {
        if world.read(|d| d.is_alive(node)) {
            let object = world.object(ctx, node);
            event::dispatch_simple(ctx, &object, if is_ok { "load" } else { "error" }, false, false);
        }
    }
    has_any
}

/// Avisa con `load` o con `error` de las imágenes que han terminado.
pub(crate) fn finish_images(ctx: &mut Context) -> bool {
    let world = world(ctx);
    let waiting = world.images.take();
    let mut has_any = false;
    for node in waiting {
        if !world.read(|d| d.is_alive(node)) {
            continue;
        }
        let (_, _, is_done, is_broken) = world.core.borrow_mut().image_state(node);
        if !is_done {
            world.images.borrow_mut().push(node);
            continue;
        }
        let object = world.object(ctx, node);
        event::dispatch_simple(ctx, &object, if is_broken { "error" } else { "load" }, false, false);
        has_any = true;
    }
    has_any
}

/// Lo mismo con los `<use>` que copian de otro archivo.
pub(crate) fn finish_uses(ctx: &mut Context) -> bool {
    let world = world(ctx);
    let done = world.core.borrow_mut().take_finished_uses();
    let has_any = !done.is_empty();
    for (node, is_ok) in done {
        if world.read(|d| d.is_alive(node)) {
            let object = world.object(ctx, node);
            event::dispatch_simple(ctx, &object, if is_ok { "load" } else { "error" }, false, false);
        }
    }
    has_any
}

/// Avisa de todo lo que ha llegado. Devuelve si había algo.
pub(super) fn finish_loads(ctx: &mut Context) -> bool {
    let has_sheets = finish_sheets(ctx);
    let has_images = finish_images(ctx);
    has_sheets | has_images | finish_uses(ctx)
}

fn call_each(ctx: &mut Context, world: &Rc<World>, hook: &str, nodes: &[NodeId]) {
    for node in nodes {
        let object = world.object(ctx, *node);
        world.run(ctx, |ctx| world.hook(ctx, hook, &[object.into()]));
    }
}

fn is_custom(document: &Document, node: NodeId) -> bool {
    let Some(name) = document.html_name(node) else { return false };
    name.as_str().contains('-') || document.get_attribute(node, "is").is_some()
}

/// Da su clase a los elementos de la página que se acaban de crear copiando o leyendo HTML, aunque todavía no estén en ningún sitio. Los de dentro de una
/// plantilla o de un documento aparte se quedan como están.
pub(super) fn upgrade_new(ctx: &mut Context, tops: &[NodeId]) {
    let world = world(ctx);
    if world.has_customs.get() {
        let customs = world.read(|d| customs_in(d, tops));
        call_each(ctx, &world, "customMade", &customs);
    }
}

/// Un nodo y todo lo que cuelga de él, también dentro de los árboles de sombra: lo de una sombra va justo detrás de su anfitrión, antes que los hijos de este.
fn deep(document: &Document, top: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    let mut trees = vec![document.inclusive_descendants(top)];
    std::iter::from_fn(move || {
        loop {
            let Some(node) = trees.last_mut()?.next() else {
                trees.pop();
                continue;
            };
            trees.extend(document.shadow_root(node).map(|root| document.descendants(root)));
            return Some(node);
        }
    })
}

/// Los elementos de la página que hay en unos árboles, también dentro de los de sombra.
fn customs_in(document: &Document, tops: &[NodeId]) -> Vec<NodeId> {
    tops.iter().flat_map(|top| deep(document, *top)).filter(|node| is_custom(document, *node)).collect()
}

/// Los que hay desde un nodo. Con `tag`, solo los que se llaman así; y si eso amplía a uno del navegador, los que además dicen `is`.
pub(super) fn customs(document: &Document, top: NodeId, tag: Option<&str>, is: Option<&str>) -> Vec<NodeId> {
    let Some(tag) = tag.map(Name::new) else { return customs_in(document, &[top]) };
    let says = |node: NodeId| is.is_none_or(|is| document.get_attribute(node, "is") == Some(is));
    deep(document, top).filter(|node| document.html_name(*node) == Some(&tag) && says(*node)).collect()
}

/// Lo que se quita deja de estar por encima de la página antes de que ella se entere de nada: si entonces mide algo, ya no lo encuentra ahí.
fn leave_top(ctx: &mut Context, world: &Rc<World>, mutations: &[Mutation]) {
    let is_filled = world.place.frame.filled.get() > 0;
    if !is_filled && world.core.borrow().top_layer.is_empty() {
        return;
    }
    for mutation in mutations {
        let Mutation::Children { removed, .. } = mutation else { continue };
        // El de toda la página no está entre los que van por encima.
        if is_filled {
            call_each(ctx, world, "screenLost", removed);
        }
        let gone = on_top_in(&world.core.borrow(), removed);
        call_each(ctx, world, "topRemoved", &gone);
    }
}

/// Lo que está por encima de la página y va dentro de unos árboles.
fn on_top_in(core: &Core, tops: &[NodeId]) -> Vec<NodeId> {
    let d = &core.document;
    let is_inside = |node: &NodeId| {
        let up = |n: &NodeId| d.parent(*n).or_else(|| d.host(*n));
        std::iter::successors(Some(*node), up).any(|n| tops.contains(&n))
    };
    core.top_layer.iter().copied().filter(is_inside).collect()
}

fn scripts_in(document: &Document, tops: &[NodeId]) -> Vec<NodeId> {
    let all = tops.iter().flat_map(|top| document.inclusive_descendants(*top));
    all.filter(|n| script::is_script(document, *n) && document.element(*n).is_some_and(|e| !e.already_started()))
        .collect()
}

/// Si entre lo que se va de `parent` está lo que tiene el foco, lo pierde, aunque vuelva a entrar en otro sitio.
fn lose_focus(ctx: &mut Context, world: &World, parent: NodeId, removed: &[NodeId]) {
    let Some(focused) = world.focused.get() else { return };
    let chain = |from: NodeId| {
        let up = |document: &Document, node: NodeId| document.parent(node).or_else(|| document.host(node));
        world.read(|d| std::iter::successors(Some(from), |node| up(d, *node)).collect::<Vec<_>>())
    };
    if !chain(focused).iter().any(|node| removed.contains(node)) {
        return;
    }
    let around = chain(parent);
    for outer in around {
        world.core.borrow_mut().set_state(outer, ElementState::FOCUS_WITHIN, false);
    }
    world.run(ctx, |ctx| world.hook(ctx, "focusLost", &[]));
}

/// Un atributo `on…` ha cambiado y ya había una función en su lugar.
fn update_handler(ctx: &mut Context, world: &World, node: NodeId, kind: &str) {
    let (source, is_window) = world.read(|d| {
        let source = d.get_attribute(node, &format!("on{kind}")).map(str::to_owned);
        (source, d.body(d.root()) == Some(node) && super::event::WINDOW_EVENTS.contains(&kind))
    });
    let object = if is_window { Some(ctx.global()) } else { world.known_object(node) };
    let Some(object) = object else { return };
    let Some(target) = object.data::<Target>() else { return };
    if source.is_some() || target.handlers.borrow().contains_key(kind) {
        target.set_handler(kind, source.map_or(Handler::None, Handler::Source), false);
        super::wheel::note(ctx, &object, kind);
    }
}

// ---------------------------------------------------------------------- MutationObserver

fn notify(ctx: &mut Context, world: &Rc<World>, mutations: &[Mutation]) {
    let observers = world.observers.borrow().clone();
    let here = ctx.realm().id();
    let mut any = false;
    for mutation in mutations {
        let target = match mutation {
            Mutation::Children { parent, .. } => *parent,
            Mutation::Attribute { element, .. } => *element,
            Mutation::Text { node, .. } => *node,
            Mutation::Shadow { .. } => continue,
        };
        for object in &observers {
            let Some(observer) = object.data::<Observer>() else { continue };
            let interest = world.read(|d| {
                let targets = observer.targets.borrow();
                let mut found: Option<Interest> = None;
                for (_, node, interest) in targets.iter().filter(|(realm, ..)| *realm == here) {
                    if (*node == target || (interest.subtree && d.contains(*node, target))) && wants(interest, mutation)
                    {
                        let known = found.get_or_insert_with(Interest::default);
                        known.old_attribute |= interest.old_attribute;
                        known.old_text |= interest.old_text;
                    }
                }
                let transients = observer.transients.borrow();
                if !transients.is_empty() {
                    let up = std::iter::successors(Some(target), |n| d.parent(*n));
                    for (_, interest) in up.filter_map(|n| transients.get(&(here, n))).flatten() {
                        if wants(interest, mutation) {
                            let known = found.get_or_insert_with(Interest::default);
                            known.old_attribute |= interest.old_attribute;
                            known.old_text |= interest.old_text;
                        }
                    }
                }
                found
            });
            if let Some(interest) = interest
                && let Ok(record) = note(ctx, world, mutation, target, &interest)
            {
                observer.records.borrow_mut().push(record.into());
                any = true;
            }
            if let Mutation::Children { parent, removed, .. } = mutation {
                any |= world.read(|d| observer.keep_watching(d, here, *parent, removed));
            }
        }
    }
    if any {
        schedule(ctx, world);
    }
}

impl Observer {
    /// Acaban de quitar unos hijos de `parent`: los que miraban todo lo que hubiera por debajo los siguen mirando. Devuelve si hay alguno.
    fn keep_watching(&self, d: &Document, realm: u32, parent: NodeId, removed: &[NodeId]) -> bool {
        if removed.is_empty() {
            return false;
        }
        let mut found = Vec::new();
        for (own, node, interest) in self.targets.borrow().iter() {
            if *own == realm && interest.subtree && d.contains(*node, parent) {
                found.push((*node, interest.clone()));
            }
        }
        let mut transients = self.transients.borrow_mut();
        if !transients.is_empty() {
            let up = std::iter::successors(Some(parent), |n| d.parent(*n));
            found.extend(up.filter_map(|n| transients.get(&(realm, n))).flatten().cloned());
        }
        if found.is_empty() {
            return false;
        }
        for node in removed {
            let list = transients.entry((realm, *node)).or_default();
            for entry in &found {
                if !list.contains(entry) {
                    list.push(entry.clone());
                }
            }
        }
        true
    }
}

fn wants(interest: &Interest, mutation: &Mutation) -> bool {
    match mutation {
        Mutation::Children { .. } => interest.children,
        Mutation::Text { .. } => interest.text,
        Mutation::Attribute { name, .. } => {
            interest.attributes && interest.filter.as_ref().is_none_or(|f| f.iter().any(|n| n == name.as_str()))
        }
        Mutation::Shadow { .. } => false,
    }
}

fn note(
    ctx: &mut Context,
    world: &Rc<World>,
    mutation: &Mutation,
    target: NodeId,
    interest: &Interest,
) -> JsResult<Object> {
    let (mut added, mut removed): (&[NodeId], &[NodeId]) = (&[], &[]);
    let (mut previous, mut next, mut name, mut namespace, mut old) =
        (Value::Null, Value::Null, Value::Null, Value::Null, Value::Null);
    let kind = match mutation {
        Mutation::Children { added: a, removed: r, previous: p, next: n, .. } => {
            (added, removed) = (a, r);
            (previous, next) = (world.object_or_null(ctx, *p), world.object_or_null(ctx, *n));
            "childList"
        }
        Mutation::Attribute { namespace: space, name: own, old: before, .. } => {
            (name, namespace) = (own.as_str().into(), super::text_or_null(space.url()));
            if interest.old_attribute {
                old = super::text_or_null(before.as_ref());
            }
            "attributes"
        }
        Mutation::Text { old: before, .. } => {
            if interest.old_text {
                old = super::text_or_null(before.as_ref());
            }
            "characterData"
        }
        Mutation::Shadow { .. } => "childList",
    };
    let [added, removed] = [added, removed].map(|nodes| super::list::fixed_list(ctx, nodes.to_vec()));
    let target = world.object(ctx, target);
    let values = [kind.into(), target.into(), added, removed, previous, next, name, namespace, old];
    let prototype = world.prototype("MutationRecord").unwrap_or_else(|| ctx.new_object());
    Ok(record(ctx, &prototype, Secret::new("MutationRecord", values)))
}

/// Deja para el final de lo que hay en marcha la entrega de lo apuntado.
fn schedule(ctx: &mut Context, world: &Rc<World>) {
    if world.is_observing.replace(true) {
        return;
    }
    ctx.queue_job(|ctx| {
        let world = super::world::world(ctx);
        world.is_observing.set(false);
        let observers = world.observers.borrow().clone();
        for object in observers {
            let Some(observer) = object.data::<Observer>() else { continue };
            let records = observer.records.take();
            observer.transients.borrow_mut().clear();
            if records.is_empty() {
                continue;
            }
            let list = ctx.new_array(records);
            let this = Value::from(&object);
            world.call(ctx, &observer.callback, &this, &[list.into(), this.clone()]);
        }
        Ok(())
    });
}

fn observe(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let what = "'observe' on 'MutationObserver'";
    let observer = ctx.receiver::<Observer>(this)?;
    require(ctx, args, 1, what)?;
    // Se puede mirar el documento de un marco: entonces quien avisa es él.
    if let Some(object) = args.arg(0).as_object().filter(|o| o.is::<Target>() && o.home() != Some(ctx.realm().id())) {
        let object = object.clone();
        return ctx.at_home(&object, |ctx| {
            if super::as_node(ctx, args.arg(0)).is_some() {
                observe(ctx, this, args)
            } else {
                node_arg(ctx, args, 0, what).map(|_| Value::Undefined)
            }
        });
    }
    let node = node_arg(ctx, args, 0, what)?;
    let mut interest = Interest::default();
    let (mut attributes, mut text) = (None, None);
    if let Some(options) = args.arg(1).as_object().cloned() {
        let flag = |ctx: &mut Context, name: &str| -> JsResult<Option<bool>> {
            let value = options.get(ctx, name)?;
            Ok((!value.is_undefined()).then(|| value.to_boolean()))
        };
        interest.children = flag(ctx, "childList")?.unwrap_or(false);
        interest.subtree = flag(ctx, "subtree")?.unwrap_or(false);
        interest.old_attribute = flag(ctx, "attributeOldValue")?.unwrap_or(false);
        interest.old_text = flag(ctx, "characterDataOldValue")?.unwrap_or(false);
        attributes = flag(ctx, "attributes")?;
        text = flag(ctx, "characterData")?;
        let filter = options.get(ctx, "attributeFilter")?;
        if !filter.is_undefined() {
            let mut names = Vec::new();
            for name in ctx.list_from_iterable(&filter)? {
                names.push(name.to_std_string(ctx)?);
            }
            interest.filter = Some(names);
        }
    }
    interest.attributes = attributes.unwrap_or(interest.old_attribute || interest.filter.is_some());
    interest.text = text.unwrap_or(interest.old_text);
    if !(interest.children || interest.attributes || interest.text) {
        let message = format!(
            "Failed to execute {what}: The options object must set at least one of 'attributes', 'characterData', or 'childList' to true."
        );
        return Err(ctx.type_error(message));
    }
    let world = world(ctx);
    if interest.old_text {
        world.write(|d| d.set_recording(Recording::WithOldText));
    }
    let mut targets = observer.targets.borrow_mut();
    let here = ctx.realm().id();
    targets.retain(|(realm, known, _)| (*realm, *known) != (here, node));
    targets.push((here, node, interest));
    drop(targets);
    // Lo que seguía mirando por lo que antes se quería de este nodo, ya no.
    observer.transients.borrow_mut().retain(|_, list| {
        list.retain(|(source, _)| *source != node);
        !list.is_empty()
    });
    let object = this.to_object(ctx)?;
    let mut observers = world.observers.borrow_mut();
    if !observers.iter().any(|o| o.ptr_eq(&object)) {
        observers.push(object);
    }
    Ok(Value::Undefined)
}

pub(super) fn define(ctx: &mut Context) {
    let class = ctx
        .class::<Observer>("MutationObserver", 1, |ctx, _, args| {
            let callback = ctx.callable(args.arg(0))?;
            let observer = Observer {
                callback,
                targets: RefCell::default(),
                records: RefCell::default(),
                transients: RefCell::default(),
            };
            ctx.construct_instance(observer).map(Value::from)
        })
        .method("observe", 1, observe)
        .method("disconnect", 0, |ctx, this, _| {
            let observer = ctx.receiver::<Observer>(this)?;
            observer.targets.borrow_mut().clear();
            observer.transients.borrow_mut().clear();
            let records = observer.records.take();
            let object = this.to_object(ctx)?;
            world(ctx).observers.borrow_mut().retain(|o| !o.ptr_eq(&object));
            drop(records);
            Ok(Value::Undefined)
        })
        .method("takeRecords", 0, |ctx, this, _| {
            let records = ctx.receiver::<Observer>(this)?.records.take();
            Ok(ctx.new_array(records).into())
        })
        .finish();
    let global = ctx.global();
    drop(ctx.define(&global).value("MutationObserver", class));
}
