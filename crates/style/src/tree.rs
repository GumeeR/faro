//! Los estilos de todo un documento, y qué hay que recalcular cuando algo cambia.

use faro_base::hash::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use faro_css::properties::Change;
use faro_css::values::Display;
use faro_css::{
    AncestorFilter, ComputedStyle, DeclarationBlock, Dependencies, Device, DocumentChange, Effect, ElementState,
    Matcher, Names, ParseContext, Place, PseudoElement, RuleSet, Sharing, SheetSource, Stylist, UrlResolver,
};
use faro_dom::{Document, Mutation, Name, Namespace, NodeId, NodeMap, QuirksMode, names};

use crate::apart::Apart;
use crate::compute::{Blocks, Entry, Inherited, Look, Pass, difference};
use crate::motion::{Cause, Mover, Still};
use crate::scopes::Scopes;
use crate::{ElementRef, Host, hints};

/// Los estilos de un documento.
pub struct StyleTree {
    pub(crate) stylist: Stylist,
    /// Compara selectores y recuerda resultados que valen mientras el documento no cambie.
    pub(crate) matcher: Matcher,
    /// Lo que se sabe de los elementos del documento que se parecen, para no repetirlo. Lo de los que están en la sombra va con sus reglas.
    pub(crate) sharing: Sharing,
    pub(crate) context: ParseContext,
    /// Las reglas del documento y las de cada raíz de sombra.
    pub(crate) scopes: Scopes,
    /// Alguna de esas reglas está en un `@starting-style`.
    pub(crate) has_starting: bool,
    pub(crate) styles: NodeMap<Entry>,
    /// Lo que dicen los atributos de cada elemento, ya analizado.
    pub(crate) blocks: NodeMap<Blocks>,
    /// Los estilos de lo que no se dibuja por los que ha preguntado alguien.
    pub(crate) apart: Apart,
    dirty: Dirty,
}

/// Lo que ha cambiado al recalcular.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Damage {
    /// Lo más grave de todo.
    pub level: Change,
    /// Los elementos cuyo estilo, o el de alguno de sus pseudoelementos, se nota que ha cambiado.
    pub nodes: Vec<(NodeId, Change)>,
}

impl Damage {
    fn add(&mut self, node: NodeId, change: Change) {
        if change > Change::None {
            self.level = self.level.max(change);
            self.nodes.push((node, change));
        }
    }
}

/// Lo que está pendiente de recalcular. Mientras algo se mueve se hace uno en cada fotograma, y suele llevar cuatro cosas: por eso no son [`NodeMap`], que
/// mide lo que el documento entero.
#[derive(Default)]
struct Dirty {
    everything: bool,
    nodes: HashMap<NodeId, Level>,
    /// Elementos con alguno pendiente entre sus descendientes.
    above: HashSet<NodeId>,
    /// Los de `nodes` y los de `above`, para no tener que buscarlos entre todos los demás. Puede haber repetidos.
    list: Vec<NodeId>,
    /// Lo que hay que rehacer aunque no cambie ningún estilo: ha entrado o ha salido un nodo.
    floor: Change,
    /// Elementos que ya se han mirado, con todos los que los siguen, porque ha cambiado algo delante de ellos.
    after: HashSet<NodeId>,
    /// Lo mismo con todos los que los preceden, porque ha cambiado algo detrás.
    before: HashSet<NodeId>,
    /// Elementos que se han apuntado con todos los hermanos que los siguen.
    trains: HashMap<NodeId, Level>,
    /// Los que tienen ya apuntados a todos sus hijos.
    families: HashMap<NodeId, Level>,
    /// Lo que ha cambiado, y todo lo que lo contiene: ahí puede haber un `:has()` que ahora diga otra cosa.
    near: HashSet<NodeId>,
    /// Los anfitriones a los que les ha cambiado algo de sus huecos.
    slots: HashMap<NodeId, Slots>,
}

/// Lo que ha cambiado de los huecos de un anfitrión. Lo que se queda fuera de todos deja de tener estilo.
#[derive(Default)]
struct Slots {
    /// Hijos suyos que han entrado, que han salido o que ahora piden otro.
    children: Vec<NodeId>,
    /// Cómo se llaman los que han entrado, los que han salido y los que han cambiado de nombre.
    names: Vec<String>,
    /// Puede haber cambiado cualquiera.
    is_whole: bool,
}

/// Cuánto hay que recalcular a partir de un elemento.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// Solo lo que le imponen las animaciones, y lo que hereden de él si cambia.
    Time,
    /// Él, y lo que herede de él si cambia.
    Own,
    /// Él y todo lo que contiene.
    Subtree,
}

struct Visit {
    node: NodeId,
    up: Rc<Inherited>,
    /// Hay que recalcularlo aunque nadie lo haya pedido: ha cambiado algo que hereda.
    force: bool,
    /// Por qué ha cambiado.
    cause: Cause,
    /// Hay que recalcular también todo lo que cuelga de él, porque a un antepasado le ha cambiado algo que miran los selectores.
    is_deep: bool,
    /// Ha cambiado algo del padre, aunque no sea de lo que se hereda.
    parent_changed: bool,
}

impl StyleTree {
    /// Sin más reglas que las del navegador. `quirks` es el modo de compatibilidad si ya se sabe: luego manda el del documento. Y `resolver` completa las direcciones que hay en
    /// los atributos.
    pub fn new(device: Device, quirks: bool, resolver: Option<UrlResolver>) -> StyleTree {
        let mut context = ParseContext::default();
        (context.quirks, context.resolver) = (quirks, resolver);
        StyleTree {
            stylist: Stylist::new(device, quirks),
            matcher: Matcher::new(quirks),
            sharing: Sharing::default(),
            context,
            scopes: Scopes::default(),
            has_starting: false,
            styles: NodeMap::new(),
            blocks: NodeMap::new(),
            apart: Apart::default(),
            dirty: Dirty { everything: true, floor: Change::Rebuild, ..Dirty::default() },
        }
    }

    /// Pone las hojas del documento, o las de una raíz de sombra, en el orden en el que aparecen. Hay que recalcularlo todo.
    pub fn set_sheets(&mut self, scope: NodeId, sheets: &[SheetSource<'_>]) {
        let rules = Rc::new(self.prepare(sheets));
        self.scopes.put(scope, Some(rules));
        self.update_registry(scope);
        self.start_over();
    }

    /// Prepara las reglas de unas hojas para este dispositivo. Sirven para cualquier raíz que las use, salvo que dependan de
    /// [dónde están](RuleSet::depends_on_owner).
    pub fn prepare(&self, sheets: &[SheetSource<'_>]) -> RuleSet {
        RuleSet::new(sheets, self.stylist.device())
    }

    /// Pone las reglas del documento, o las de una raíz de sombra, o se las quita. De lo que hay en la página solo se recalcula lo que puede cambiar.
    /// Devuelve si no eran esas las que tenía.
    pub fn set_rules(&mut self, document: &Document, scope: NodeId, rules: Option<Rc<RuleSet>>) -> bool {
        let Some(swap) = self.scopes.put(scope, rules) else { return false };
        self.update_registry(scope);
        // Una fuente la puede pedir cualquiera.
        let is_wider = self.scopes.changes_fonts(&swap);
        match document.host(scope).filter(|_| !is_wider) {
            // Las reglas de un árbol de sombra hablan de su anfitrión, de lo que hay en él, de lo que entra por sus huecos y de las piezas de los componentes
            // que lleve dentro, y todo eso cuelga del anfitrión al dibujarse.
            Some(host) => self.mark(document, host, Level::Subtree),
            // Una raíz que ya no existe no enseña nada.
            None if !is_wider && scope != document.root() => {}
            None => self.start_over(),
        }
        true
    }

    fn forget_shared(&self) {
        self.sharing.forget();
        self.scopes.forget_shared();
    }

    /// Nada de lo que se sabía vale.
    fn start_over(&mut self) {
        self.dirty.everything = true;
        self.apart.clear();
    }

    /// Prepara lo que se comparte para un recorrido.
    pub(crate) fn begin(&mut self, document: &Document) {
        let is_lost = self.stylist.begin(&self.sharing, self.scopes.get(document.root()));
        if self.scopes.begin(&self.stylist) || is_lost {
            self.apart.clear();
        }
    }

    /// Mira lo que las reglas de un ámbito dicen de toda la página.
    fn update_registry(&mut self, scope: NodeId) {
        self.has_starting = self.scopes.all().any(RuleSet::has_starting_styles);
        // Los `@property` solo cuentan en el documento, que es siempre el primer nodo.
        if scope.index() == 0 {
            let registered = self.scopes.get(scope).map(RuleSet::registered_properties);
            if self.stylist.set_registered_properties(registered.unwrap_or_default()) {
                self.forget_shared();
            }
        }
    }

    /// Se pone en el modo de compatibilidad si es el del documento. Quien prepara los estilos lo hace antes de que llegue la primera letra
    /// de la página, y hasta que no se ve si empieza por `<!DOCTYPE html>` no se sabe.
    pub(crate) fn follow_quirks(&mut self, document: &Document) {
        let quirks = document.quirks() == QuirksMode::Quirks;
        if quirks != self.stylist.quirks() {
            self.stylist.set_quirks(quirks);
            self.matcher = Matcher::new(quirks);
            self.context.quirks = quirks;
            // Los atributos `style` ya leídos se leyeron con las otras reglas.
            self.blocks.clear();
            self.start_over();
        }
    }

    /// Las reglas de un documento o de una raíz de sombra.
    pub fn rules(&self, scope: NodeId) -> Option<&RuleSet> {
        self.scopes.get(scope)
    }

    /// Todas las reglas de la página. Las que comparten varias raíces salen una vez.
    pub fn all_rules(&self) -> impl Iterator<Item = &RuleSet> {
        self.scopes.all()
    }

    /// Dónde se enseña el documento.
    pub fn device(&self) -> &Device {
        self.stylist.device()
    }

    /// Cambia el tamaño de la ventana, el esquema de color… Devuelve si alguna consulta de medios da ahora otra cosa: entonces las reglas
    /// que había ya no valen, y hay que volver a [prepararlas](Self::prepare) y a ponerlas.
    #[must_use]
    pub fn set_device(&mut self, device: Device) -> bool {
        if *self.stylist.device() == device {
            return false;
        }
        let is_stale = self.scopes.all().any(|rules| !rules.is_current(&device));
        self.stylist.set_device(device);
        self.forget_shared();
        self.start_over();
        is_stale
    }

    /// Hay algo pendiente: conviene llamar a [`update`](Self::update) antes de preguntar por ningún estilo.
    pub fn is_dirty(&self) -> bool {
        self.dirty.everything
            || self.dirty.floor > Change::None
            || !self.dirty.nodes.is_empty()
            || !self.dirty.near.is_empty()
    }

    /// Obliga a recalcularlo todo. Hace falta si cambia algo que el documento no sabe, como una fuente que termina de llegar.
    pub fn invalidate(&mut self) {
        self.forget_shared();
        self.start_over();
    }

    /// Obliga a recalcular un elemento.
    pub fn invalidate_node(&mut self, document: &Document, node: NodeId) {
        self.mark(document, node, Level::Own);
    }

    /// Avisa de que lo que imponen las animaciones a un elemento, o a uno de sus pseudoelementos, ya no es lo mismo. Es más barato que
    /// [`invalidate_node`](Self::invalidate_node): sus reglas no se vuelven a buscar para nada más.
    pub fn note_time(&mut self, document: &Document, node: NodeId) {
        self.mark(document, node, Level::Time);
    }

    /// Obliga a recalcular lo que hay dentro de un contenedor de consultas que ha cambiado de tamaño.
    pub fn invalidate_container(&mut self, document: &Document, node: NodeId) {
        self.mark(document, node, Level::Subtree);
    }

    /// Estilo de un elemento. `None` si no se dibuja: está dentro de un `display: none`, o fuera del documento.
    pub fn style(&self, node: NodeId) -> Option<&Arc<ComputedStyle>> {
        self.styles.get(node).map(|entry| &entry.look.own)
    }

    /// Estilo de un pseudoelemento de un elemento que se dibuja, si alguna regla lo crea.
    pub fn pseudo(&self, node: NodeId, which: &PseudoElement) -> Option<&Arc<ComputedStyle>> {
        self.styles.get(node)?.pseudo(which).map(|look| &look.own)
    }

    /// Los estilos de todo lo que se dibuja, también los de los pseudoelementos. Lo que se anima da dos: el que se ve y el que tendría parado.
    pub fn all(&self) -> impl Iterator<Item = &ComputedStyle> {
        let looks = self
            .styles
            .iter()
            .flat_map(|(_, entry)| std::iter::once(&entry.look).chain(entry.pseudos.iter().map(|(_, look)| look)));
        looks.flat_map(|look| {
            let still = (!Arc::ptr_eq(&look.own, &look.base)).then_some(&*look.base);
            std::iter::once(&*look.own).chain(still)
        })
    }

    /// El estilo de un elemento, o de uno de sus pseudoelementos, sin lo que le imponen las animaciones: sobre él se calculan los fotogramas.
    pub fn base(&self, node: NodeId, pseudo: Option<&PseudoElement>) -> Option<&Arc<ComputedStyle>> {
        let entry = self.styles.get(node)?;
        let look = if let Some(which) = pseudo { entry.pseudo(which)? } else { &entry.look };
        Some(&look.base)
    }

    /// El atributo `style` de un elemento, ya analizado.
    pub fn inline_block(&mut self, document: &Document, node: NodeId) -> Option<&DeclarationBlock> {
        self.load_blocks(document, node);
        self.blocks.get(node)?.inline.as_deref()
    }

    /// Lee el registro de cambios del documento y apunta a quién pueden afectar.
    pub fn note(&mut self, document: &Document, mutations: &[Mutation]) {
        for mutation in mutations {
            match mutation {
                Mutation::Children { parent, added, removed, previous, next } => {
                    self.dirty.floor = Change::Rebuild;
                    for node in added.iter().chain(removed) {
                        self.dirty.trains.remove(node);
                        self.dirty.after.remove(node);
                        self.dirty.before.remove(node);
                    }
                    // Si alguien lo vuelve a poner en otro sitio, todo lo suyo puede ser distinto. También lo que hay en sus árboles de sombra.
                    let mut gone = removed.clone();
                    while let Some(top) = gone.pop() {
                        for id in document.inclusive_descendants(top) {
                            self.styles.remove(id);
                            self.apart.forget(id);
                            gone.extend(document.shadow_root(id));
                        }
                    }
                    for node in added {
                        self.mark(document, *node, Level::Subtree);
                    }
                    self.note_slots(document, *parent, added.iter().chain(removed).copied());
                    self.note_contents(document, *parent);
                    self.note_neighbours(document, *parent, *next, Place::After);
                    self.note_neighbours(document, *parent, *previous, Place::Before);
                }
                Mutation::Attribute { element, namespace, name, old } => {
                    self.note_attribute(document, *element, namespace, name, old.as_deref());
                }
                Mutation::Text { node, .. } => {
                    self.dirty.floor = Change::Rebuild;
                    // Un texto que se queda sin nada puede dejar a su padre vacío para `:empty`.
                    if let Some(parent) = document.parent(*node) {
                        self.note_contents(document, parent);
                    }
                }
                Mutation::Shadow { host } => {
                    self.dirty.floor = Change::Rebuild;
                    self.dirty.slots.entry(*host).or_default().is_whole = true;
                    self.mark(document, *host, Level::Subtree);
                }
            }
        }
    }

    /// Han entrado en `parent`, o han salido, esos nodos. Si es un anfitrión son los que van en sus huecos; y si está en la sombra de otro, puede haber
    /// huecos entre ellos.
    fn note_slots(&mut self, document: &Document, parent: NodeId, moved: impl Iterator<Item = NodeId> + Clone) {
        if document.shadow_root(parent).is_some() {
            self.dirty.slots.entry(parent).or_default().children.extend(moved.clone());
        }
        if !document.is_in_shadow(parent) {
            return;
        }
        let slots = moved.flat_map(|top| document.inclusive_descendants(top)).filter(|node| is_slot(document, *node));
        let mut names = slots.map(|slot| slot_name(document, slot).to_owned()).peekable();
        if names.peek().is_some()
            && let Some(host) = document.host(document.tree_root(parent))
        {
            self.dirty.slots.entry(host).or_default().names.extend(names);
        }
    }

    /// Ha cambiado el hueco que pide un elemento, o el nombre de un hueco.
    fn note_slotting(&mut self, document: &Document, node: NodeId, name: &Name, old: &str) {
        if *name == names::SLOT {
            let Some(host) = document.parent(node).filter(|host| document.shadow_root(*host).is_some()) else { return };
            self.dirty.slots.entry(host).or_default().children.push(node);
        } else {
            let root = Some(node)
                .filter(|node| is_slot(document, *node))
                .and_then(|slot| document.containing_shadow_root(slot));
            let Some(host) = root.and_then(|root| document.host(root)) else { return };
            let names = [old.to_owned(), slot_name(document, node).to_owned()];
            self.dirty.slots.entry(host).or_default().names.extend(names);
        }
        self.dirty.floor = Change::Rebuild;
    }

    /// Apunta a quienes enseñan ahora los huecos que han cambiado, y olvida a quienes ya no.
    fn settle_slots(&mut self, document: &Document) {
        for (host, what) in std::mem::take(&mut self.dirty.slots) {
            let Some(shadow) = document.shadow_root(host) else { continue };
            let is_touched = |name: &str| what.is_whole || what.names.iter().any(|known| known == name);
            let is_out =
                |child: &NodeId| document.parent(*child) == Some(host) && document.assigned_slot(*child).is_none();
            what.children.iter().copied().filter(is_out).for_each(|child| self.forget(document, child));
            let mut shown: HashSet<NodeId> = HashSet::default();
            for slot in document.descendants(shadow).filter(|node| is_slot(document, *node)) {
                let is_touched = is_touched(slot_name(document, slot));
                let spare = || element_children(document, slot);
                if !is_touched && spare().next().is_none() {
                    continue;
                }
                let assigned = document.assigned_nodes(slot);
                // Lo de reserva solo se ve si no ha entrado nadie.
                for child in spare() {
                    match (assigned.is_empty(), self.styles.get(child).is_some()) {
                        (true, false) => self.mark(document, child, Level::Subtree),
                        (false, true) => self.forget(document, child),
                        _ => {}
                    }
                }
                if is_touched {
                    self.mark(document, slot, Level::Subtree);
                    shown.extend(assigned);
                }
            }
            if what.is_whole || !what.names.is_empty() {
                let wanted = |child: NodeId| document.attr(child, &names::SLOT).unwrap_or_default();
                element_children(document, host)
                    .filter(|child| is_touched(wanted(*child)) && !shown.contains(child))
                    .for_each(|child| self.forget(document, child));
            }
        }
    }

    /// Ha cambiado lo que hay dentro de un nodo: afecta a `:has()` y a `:empty`.
    fn note_contents(&mut self, document: &Document, parent: NodeId) {
        let mut effect = self.effect_of(DocumentChange::Children);
        if let Some(names) = names_of(document, parent) {
            effect |= self.stylist.effect_on(Place::Parent, &names, self.scopes.all());
        }
        self.apply(document, parent, effect);
    }

    /// Ha entrado o salido un hijo de `parent` junto a `from`: afecta a los que miran su puesto entre los hermanos, desde ese hacia un lado.
    fn note_neighbours(&mut self, document: &Document, parent: NodeId, from: Option<NodeId>, place: Place) {
        let Some(from) = from.filter(|_| self.stylist.looks_at(place, self.scopes.all())) else { return };
        let is_after = place == Place::After;
        let step = |node| if is_after { document.next_sibling(node) } else { document.previous_sibling(node) };
        // Si aquel hermano ya no está ahí, no se sabe por dónde empezar: se miran todos.
        let start = match document.parent(from) == Some(parent) {
            true => Some(from),
            false if is_after => document.first_child(parent),
            false => document.last_child(parent),
        };
        let mut next = start;
        while let Some(node) = next {
            let known = if is_after { &mut self.dirty.after } else { &mut self.dirty.before };
            // Los que hay más allá de uno ya mirado también lo están. Los que han entrado después se apuntaron al entrar.
            if !known.insert(node) {
                break;
            }
            if let Some(names) = names_of(document, node) {
                let effect = self.stylist.effect_on(place, &names, self.scopes.all());
                self.apply(document, node, effect);
            }
            next = step(node);
        }
    }

    /// Apunta que un elemento ha entrado en alguno de esos estados o ha salido de él.
    pub fn note_state(&mut self, document: &Document, node: NodeId, changed: ElementState) {
        let effect = self.effect_of(DocumentChange::State(changed));
        self.apply(document, node, effect);
    }

    fn note_attribute(
        &mut self,
        document: &Document,
        node: NodeId,
        namespace: &Namespace,
        name: &Name,
        old: Option<&str>,
    ) {
        let Some(element) = document.element(node) else { return };
        if *namespace != Namespace::None && *namespace != Namespace::Xml {
            // Los demás no pueden ser estilo, pero un selector sí puede mirarlos.
            let effect = self.effect_of(DocumentChange::Attribute(name.as_str()));
            return self.apply(document, node, effect);
        }
        let new = element.attr(name);
        let old = old.unwrap_or_default();
        let mut effect = self.effect_of(DocumentChange::Attribute(name.as_str()));
        match *name {
            names::CLASS => {
                let was = |class: &str| old.split_ascii_whitespace().any(|c| c == class);
                let gone = old.split_ascii_whitespace().filter(|class| !element.has_class(class));
                for class in gone.chain(element.classes().filter(|class| !was(class))) {
                    effect |= self.effect_of(DocumentChange::Class(class));
                }
            }
            names::ID => {
                for id in [Some(old), new].into_iter().flatten() {
                    effect |= self.effect_of(DocumentChange::Id(id));
                }
            }
            names::STYLE => {
                self.blocks.remove(node);
                effect.own = true;
            }
            _ => {
                if matches!(*name, names::SLOT | names::NAME) {
                    self.note_slotting(document, node, name, old);
                }
                // Con `bgcolor`, `width`, `lang`… lo raro es que no cambie nada.
                self.blocks.remove(node);
                effect.own = true;
                if hints::reaches_descendants(document, node, name) {
                    self.blocks.clear();
                    effect.descendants = true;
                }
                if matches!(*name, names::DIR | names::LANG | names::SLOT | names::DISABLED | names::CONTENTEDITABLE) {
                    effect.descendants = true;
                }
                effect |= self.effect_of(DocumentChange::State(states_of(name)));
            }
        }
        let depends =
            self.styles.get(node).is_some_and(|e| e.look.own.dependencies().intersects(Dependencies::ATTRIBUTES));
        effect.own |= depends || self.apart.reads_attributes(node);
        self.apply(document, node, effect);
    }

    fn effect_of(&self, change: DocumentChange<'_>) -> Effect {
        self.stylist.effect_of(change, self.scopes.all())
    }

    /// Apunta que ha cambiado algo dentro de un nodo.
    fn approach(&mut self, document: &Document, node: NodeId) {
        let mut up = (!self.dirty.everything).then_some(node);
        while let Some(at) = up {
            if !self.dirty.near.insert(at) {
                break;
            }
            up = document.parent(at).or_else(|| document.host(at));
        }
    }

    /// Repite los `:has()` que tienen cerca algún cambio, y apunta a quién afecta que respondan otra cosa.
    fn ask_again(&mut self, document: &Document, host: &dyn Host) {
        if self.dirty.everything {
            return self.matcher.forget_watched();
        }
        let near = std::mem::take(&mut self.dirty.near);
        if near.is_empty() {
            return;
        }
        let element = |key| ElementRef::new(document, host, document.node_at(key)?);
        // Los de arriba de un árbol de sombra no tienen un padre por el que enterarse de que han cambiado sus hermanos.
        let is_below =
            |node| document.parent(node).is_some_and(|up| document.element(up).is_none() && near.contains(&up));
        let is_near = |e: &ElementRef<'_>| near.contains(&e.id()) || is_below(e.id());
        let Some(flipped) = self.matcher.flipped(is_near, element) else {
            self.start_over();
            return self.matcher.forget_watched();
        };
        let flipped: Vec<(NodeId, Effect)> = flipped
            .iter()
            .map(|(list, element)| (element.id(), self.stylist.effect_of_answer(list, self.scopes.all())))
            .collect();
        for (node, effect) in flipped {
            self.apply(document, node, effect);
        }
        if self.dirty.everything {
            self.matcher.forget_watched();
        }
    }

    fn apply(&mut self, document: &Document, node: NodeId, effect: Effect) {
        if effect.has {
            self.approach(document, node);
        }
        if effect.descendants {
            self.mark(document, node, Level::Subtree);
        } else if effect.own {
            self.mark(document, node, Level::Own);
        }
        if effect.family
            && let Some(parent) = document.parent(node)
        {
            let level = if effect.family_descendants { Level::Subtree } else { Level::Own };
            // Los que hayan entrado después ya se apuntan al entrar.
            if self.dirty.families.get(&parent).is_none_or(|known| *known < level) {
                self.dirty.families.insert(parent, level);
                let first = document.first_element_child(parent);
                for child in std::iter::successors(first, |child| document.next_element_sibling(*child)) {
                    self.mark(document, child, level);
                }
            }
        }
        if effect.siblings || effect.sibling_descendants {
            let level = if effect.sibling_descendants { Level::Subtree } else { Level::Own };
            let mut next = document.next_element_sibling(node);
            // Los que siguen a uno que ya se apuntó así también lo están: los que han entrado después se apuntan al entrar.
            while let Some(sibling) = next.filter(|n| self.dirty.trains.get(n).is_none_or(|known| *known < level)) {
                self.mark(document, sibling, level);
                self.dirty.trains.insert(sibling, level);
                next = document.next_element_sibling(sibling);
            }
        }
    }

    fn mark(&mut self, document: &Document, node: NodeId, level: Level) {
        if self.dirty.everything || document.element(node).is_none() {
            return;
        }
        self.apart.forget(node);
        let known = self.dirty.nodes.entry(node).or_insert_with(|| {
            self.dirty.list.push(node);
            level
        });
        *known = level.max(*known);
        let mut up = document.flat_parent(node);
        while let Some(parent) = up {
            if !self.dirty.above.insert(parent) {
                break;
            }
            self.dirty.list.push(parent);
            up = document.flat_parent(parent);
        }
    }

    /// Recalcula lo que esté pendiente en una página en la que no se mueve nada.
    pub fn update(&mut self, document: &Document, host: &dyn Host) -> Damage {
        self.update_moving(document, host, &mut Still)
    }

    /// Recalcula lo que esté pendiente. A `mover` se le pregunta qué imponen las animaciones y las transiciones a cada elemento que se
    /// recalcula.
    pub fn update_moving(&mut self, document: &Document, host: &dyn Host, mover: &mut dyn Mover) -> Damage {
        // Lo recordado de los selectores es de antes de los cambios.
        self.matcher.clear();
        self.follow_quirks(document);
        self.settle_slots(document);
        self.ask_again(document, host);
        let mut dirty = std::mem::take(&mut self.dirty);
        let mut below: HashMap<NodeId, Vec<NodeId>> = HashMap::default();
        for node in std::mem::take(&mut dirty.list) {
            if let Some(parent) = document.flat_parent(node) {
                below.entry(parent).or_default().push(node);
            }
        }
        let mut damage = Damage { level: dirty.floor, nodes: Vec::new() };
        let Some(root) = document.document_element(document.root()) else {
            self.styles.clear();
            return damage;
        };
        let initial = Arc::new(ComputedStyle::initial().clone());
        let mut pass = Pass::new(document, host);
        let body = document.body(document.root());
        if let Some(entry) = body.and_then(|body| self.styles.get(body)) {
            pass.body = Some(entry.look.own.clone());
        }
        self.begin(document);
        let top = Rc::new(Inherited::top(initial));
        let cause = Cause::Time;
        let mut stack = vec![Visit { node: root, up: top, force: false, cause, is_deep: false, parent_changed: false }];
        while let Some(visit) = stack.pop() {
            let node = visit.node;
            let level = dirty.nodes.get(&node).copied();
            let old = self.styles.get(node);
            let depends = |on| old.is_some_and(|e| e.look.own.dependencies().intersects(on));
            let stale = dirty.everything
                || visit.force
                || old.is_none()
                || level.is_some()
                || (visit.parent_changed && depends(Dependencies::PARENT));
            if !stale && !dirty.above.contains(&node) {
                continue;
            }
            let old = old.cloned();

            let is_deep = visit.is_deep || level == Some(Level::Subtree);
            // El paso del tiempo no empieza ninguna transición; lo demás, sí.
            let is_change = dirty.everything || old.is_none() || level.is_some_and(|l| l > Level::Time);
            let cause = if is_change { Cause::Change } else { visit.cause };
            let (mut force, mut changed) = (is_deep, false);
            let entry = match old {
                Some(entry) if !stale => entry,
                old => {
                    let from_above = visit.force || visit.parent_changed;
                    let mut new = self.compute(&pass, node, &visit.up, old.as_ref(), cause, from_above, mover);
                    let new = match old {
                        Some(old) => {
                            let change = difference(&old, &new);
                            damage.add(node, change);
                            changed = change > Change::None || !old.look.rests_the_same(&new.look);
                            force |= !old.look.passes_down_the_same(&new.look);
                            // Lo de dentro de uno sin caja, como un hueco, está en la caja del que lo contiene.
                            let is_open = |look: &Look| *look.own.display() == Display::Contents;
                            force |= visit.force && is_open(&new.look) || is_open(&old.look) != is_open(&new.look);
                            // Si es igual se conserva el de antes: así quien lo tenga apuntado sabe que no ha cambiado.
                            if change == Change::None {
                                new.keep(&old);
                            }
                            new
                        }
                        None => {
                            damage.add(node, Change::Rebuild);
                            force = true;
                            new
                        }
                    };
                    self.styles.insert(node, new.clone());
                    new
                }
            };

            if node == root {
                // Los `rem` de toda la página dependen de la letra de la raíz.
                let before = pass.root.replace(entry.look.own.clone());
                dirty.everything |= changed && before.is_none();
            }
            if Some(node) == body {
                pass.body = Some(entry.look.own.clone());
            }
            if *entry.look.own.display() == Display::None {
                self.forget_descendants(document, node);
                continue;
            }
            let children = if force || is_deep || changed || dirty.everything {
                flat_elements(document, node)
            } else {
                // A los demás no les pasa nada.
                pending_children(document, node, below.remove(&node).unwrap_or_default())
            };
            #[cfg(debug_assertions)]
            for child in flat_elements(document, node) {
                let is_known = self.styles.get(child).is_some() && !dirty.nodes.contains_key(&child);
                assert!(children.contains(&child) || is_known && !dirty.above.contains(&child), "se olvida {child:?}");
            }
            if children.is_empty() {
                continue;
            }
            let up = Rc::new(self.passed_down(&pass, node, &entry.look, &visit.up));
            let visit = |node| Visit { node, up: up.clone(), force, cause, is_deep, parent_changed: changed };
            let from = stack.len();
            stack.extend(children.into_iter().map(visit));
            stack[from..].reverse();
        }
        damage
    }

    /// El estilo que tendría un elemento si colgara de otro sitio: es lo que pasa con lo que copia un `<use>` de SVG. Los selectores lo siguen viendo
    /// donde está; de `parent` solo toma lo que se hereda.
    pub fn style_under(
        &mut self,
        document: &Document,
        host: &dyn Host,
        node: NodeId,
        parent: &Arc<ComputedStyle>,
    ) -> Arc<ComputedStyle> {
        let root =
            document.document_element(document.root()).and_then(|id| self.styles.get(id)).map(|e| e.look.own.clone());
        let mut pass = Pass::new(document, host);
        pass.root = root;
        let mut up = Inherited::nothing(parent.clone());
        up.filter = AncestorFilter::FULL;
        // La copia se mueve como el original.
        let imposed = self.styles.get(node).and_then(|entry| entry.look.imposed.clone());
        self.load_blocks(document, node);
        self.compute_element(&pass, node, &up, imposed.as_deref())
    }

    /// Un elemento ya no se enseña, ni lo que lleva dentro.
    fn forget(&mut self, document: &Document, node: NodeId) {
        if self.styles.remove(node).is_some() {
            self.forget_descendants(document, node);
        }
    }

    fn forget_descendants(&mut self, document: &Document, node: NodeId) {
        let mut pending = flat_elements(document, node);
        while let Some(id) = pending.pop() {
            // Lo que no tenía estilo tampoco lo tiene dentro.
            if self.styles.remove(id).is_some() {
                pending.extend(flat_elements(document, id));
            }
        }
    }
}

/// Cómo se llama un elemento.
fn names_of(document: &Document, node: NodeId) -> Option<Names<'_>> {
    let element = document.element(node)?;
    let (id, class) = (element.attr(&names::ID), element.attr(&names::CLASS));
    Some(Names { tag: element.local_name().as_str(), id, class })
}

/// Los hijos de un elemento que están en `pending`, en su orden.
fn pending_children(document: &Document, node: NodeId, pending: Vec<NodeId>) -> Vec<NodeId> {
    if pending.len() < 2 {
        return pending;
    }
    let pending: HashSet<NodeId> = pending.into_iter().collect();
    flat_elements(document, node).into_iter().filter(|child| pending.contains(child)).collect()
}

/// Los elementos hijos en el árbol plano.
fn flat_elements(document: &Document, node: NodeId) -> Vec<NodeId> {
    document.flat_children(node).into_iter().filter(|child| document.element(*child).is_some()).collect()
}

fn element_children(document: &Document, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    std::iter::successors(document.first_element_child(node), |child| document.next_element_sibling(*child))
}

/// Un hueco de los de un árbol de sombra.
fn is_slot(document: &Document, node: NodeId) -> bool {
    document.is_html(node, &names::SLOT)
}

fn slot_name(document: &Document, slot: NodeId) -> &str {
    document.attr(slot, &names::NAME).unwrap_or_default()
}

/// Estados que se deducen de un atributo.
fn states_of(name: &Name) -> ElementState {
    use ElementState as S;
    match *name {
        names::HREF => S::ANY_LINK,
        names::OPEN => S::OPEN,
        names::DISABLED => S::DISABLED | S::ENABLED | S::READ_WRITE,
        names::CHECKED | names::SELECTED => S::CHECKED | S::DEFAULT,
        names::REQUIRED => S::REQUIRED | S::OPTIONAL | S::VALID | S::INVALID,
        names::READONLY | names::CONTENTEDITABLE => S::READ_WRITE,
        names::PLACEHOLDER => S::PLACEHOLDER_SHOWN,
        names::VALUE => S::PLACEHOLDER_SHOWN | S::INDETERMINATE | S::IN_RANGE | S::OUT_OF_RANGE | S::VALID | S::INVALID,
        names::TYPE | names::MIN | names::MAX | names::PATTERN | names::STEP | names::MINLENGTH | names::MAXLENGTH => {
            S::IN_RANGE | S::OUT_OF_RANGE | S::VALID | S::INVALID | S::READ_WRITE | S::PLACEHOLDER_SHOWN
        }
        _ => S::NONE,
    }
}
