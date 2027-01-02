//! El estilo de un elemento a partir de todo lo que lo rodea: su padre, sus reglas, sus atributos y lo que se mueve.

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use faro_base::Size;
use faro_css::properties::Change;
use faro_css::values::{ContainerNames, ContainerType, Display};
use faro_css::{
    AncestorFilter, ComputedStyle, Container, DeclarationBlock, Dependencies, Element, ElementState, Kin, Lineage,
    PseudoElement, Relation, Sharing, StyleRequest, Stylist, Tree,
};
use faro_dom::{Document, NodeId, NodeKind, names};

use crate::element::ElementRef;
use crate::motion::{Cause, Imposed, Moment, Mover};
use crate::tree::StyleTree;
use crate::{Host, hints};

/// Los estilos de un elemento.
#[derive(Clone)]
pub(crate) struct Entry {
    pub look: Look,
    pub pseudos: Vec<(PseudoElement, Look)>,
}

/// El estilo que se ve de algo, y los dos de los que sale. Si no se mueve nada, los tres son el mismo.
#[derive(Clone)]
pub(crate) struct Look {
    pub own: Arc<ComputedStyle>,
    /// Sin lo suyo animado.
    pub base: Arc<ComputedStyle>,
    /// Sin nada animado, ni suyo ni de aquellos de quienes hereda.
    plain: Arc<ComputedStyle>,
    pub imposed: Option<Rc<Imposed>>,
}

impl Entry {
    pub fn pseudo(&self, which: &PseudoElement) -> Option<&Look> {
        self.pseudos.iter().find(|(own, _)| own == which).map(|(_, look)| look)
    }

    /// Conserva los estilos de antes que siguen diciendo lo mismo en todo.
    pub fn keep(&mut self, old: &Entry) {
        self.look.keep(&old.look);
        for (which, look) in &mut self.pseudos {
            if let Some(old) = old.pseudo(which) {
                look.keep(old);
            }
        }
    }
}

impl Look {
    fn is_moving(&self) -> bool {
        !Arc::ptr_eq(&self.own, &self.plain)
    }

    fn keep(&mut self, old: &Look) {
        if !self.own.is_identical(&old.own) {
            return;
        }
        let before = std::mem::replace(&mut self.own, old.own.clone());
        for other in [&mut self.base, &mut self.plain] {
            if Arc::ptr_eq(other, &before) {
                *other = old.own.clone();
            }
        }
    }

    /// Verdadero si son los mismos estilos, y no otros iguales.
    pub fn is_the_same(&self, other: &Look) -> bool {
        Arc::ptr_eq(&self.own, &other.own) && Arc::ptr_eq(&self.plain, &other.plain)
    }

    /// Verdadero si un hijo hereda lo mismo de los dos, se mire lo que se ve o lo quieto.
    pub fn passes_down_the_same(&self, new: &Look) -> bool {
        self.own.inherits_the_same(&new.own)
            && (!(self.is_moving() || new.is_moving()) || self.plain.inherits_the_same(&new.plain))
    }

    /// Verdadero si lo quieto no ha cambiado en nada que se vea.
    pub fn rests_the_same(&self, new: &Look) -> bool {
        !(self.is_moving() || new.is_moving()) || self.plain.change_to(&new.plain) == Change::None
    }
}

/// Declaraciones que salen de los atributos.
#[derive(Default)]
pub(crate) struct Blocks {
    /// El atributo `style`.
    pub inline: Option<Arc<DeclarationBlock>>,
    /// Los que son estilo por su cuenta.
    hints: Option<DeclarationBlock>,
}

/// Lo que un elemento recibe de sus antepasados en el árbol plano.
#[derive(Clone)]
pub(crate) struct Inherited {
    style: Arc<ComputedStyle>,
    /// El estilo quieto del padre.
    pub plain: Arc<ComputedStyle>,
    /// El del antepasado más cercano que genera una caja.
    container_box: Arc<ComputedStyle>,
    pub filter: AncestorFilter,
    /// Lo mismo, para reconocer a los que se parecen. `None` si no se lleva la cuenta en su árbol.
    lineage: Option<Lineage>,
    /// En un árbol de sombra, lo que recibe lo que entra por sus huecos.
    beyond: Option<Rc<Beyond>>,
    query: Option<Rc<Query>>,
}

impl Inherited {
    /// Lo que recibe la raíz del documento.
    pub fn top(initial: Arc<ComputedStyle>) -> Inherited {
        Inherited { lineage: Some(Lineage::TOP), ..Inherited::nothing(initial) }
    }

    /// Lo que recibe quien solo tiene un padre con ese estilo.
    pub fn nothing(style: Arc<ComputedStyle>) -> Inherited {
        let filter = AncestorFilter::EMPTY;
        Inherited {
            plain: style.clone(),
            container_box: style.clone(),
            style,
            filter,
            lineage: None,
            beyond: None,
            query: None,
        }
    }

    /// Verdadero si a un hijo le da lo mismo que el padre se esté moviendo. `child` es su estilo tomando lo que se ve de él.
    fn is_still_for(&self, child: &ComputedStyle) -> bool {
        Arc::ptr_eq(&self.style, &self.plain)
            || (self.style.inherits_the_same(&self.plain) && !child.dependencies().intersects(Dependencies::PARENT))
    }
}

/// Lo que un anfitrión da a sus hijos, que se enseñan dentro de su árbol de sombra pero no son de él.
struct Beyond {
    lineage: Option<Lineage>,
    outer: Option<Rc<Beyond>>,
}

/// Contenedores de consultas, del más cercano al más lejano.
struct Query {
    style: Arc<ComputedStyle>,
    /// Lo que mide, si ya se sabe.
    size: Option<Size>,
    outer: Option<Rc<Query>>,
}

/// Lo que comparte todo un recorrido.
pub(crate) struct Pass<'a> {
    pub document: &'a Document,
    pub host: &'a dyn Host,
    pub root: Option<Arc<ComputedStyle>>,
    pub body: Option<Arc<ComputedStyle>>,
    /// En qué árbol de sombra está cada elemento por el que se ha pasado.
    shadows: RefCell<HashMap<NodeId, Option<NodeId>>>,
}

impl<'a> Pass<'a> {
    pub fn new(document: &'a Document, host: &'a dyn Host) -> Pass<'a> {
        Pass { document, host, root: None, body: None, shadows: RefCell::default() }
    }

    fn kin<'s>(&'s self, parent: &'s Arc<ComputedStyle>, container_box: &'s Arc<ComputedStyle>) -> Kin<'s> {
        Kin { parent, container_box, root: self.root.as_ref(), body: self.body.as_ref() }
    }

    /// La raíz de sombra del árbol de un elemento. Se recorre de arriba abajo, así que lo del padre ya se sabe y no hay que subir hasta arriba.
    fn shadow_around(&self, node: NodeId) -> Option<NodeId> {
        let document = self.document;
        let parent = document.parent(node).filter(|_| document.is_in_shadow(node))?;
        let known = self.shadows.borrow().get(&parent).copied();
        let found = match (document.kind(parent), known) {
            (Some(NodeKind::ShadowRoot(_)), _) => Some(parent),
            (_, Some(known)) => known,
            _ => document.containing_shadow_root(node),
        };
        self.shadows.borrow_mut().insert(node, found);
        found
    }
}

/// Lo que hace falta saber de algo para ponerlo en movimiento.
struct Resting<'a> {
    node: NodeId,
    pseudo: Option<&'a PseudoElement>,
    /// El aspecto del elemento, si esto es un pseudoelemento suyo.
    owner: Option<&'a Look>,
    old: Option<&'a Look>,
    cause: Cause,
    is_base_new: bool,
    base: Arc<ComputedStyle>,
    plain: Arc<ComputedStyle>,
}

/// Pseudoelementos que puede tener cualquiera. Se calculan siempre que alguna regla hable de ellos; los demás, cuando alguien los pide.
static PSEUDOS: [PseudoElement; 5] = [
    PseudoElement::Before,
    PseudoElement::After,
    PseudoElement::Marker,
    PseudoElement::FirstLine,
    PseudoElement::FirstLetter,
];

/// Los que solo tienen algunos.
static SPECIAL: [PseudoElement; 3] =
    [PseudoElement::Placeholder, PseudoElement::Backdrop, PseudoElement::FileSelectorButton];

/// Los de los campos de fecha.
static DATE_PSEUDOS: LazyLock<Vec<PseudoElement>> =
    LazyLock::new(|| PseudoElement::DATE_PARTS.map(|name| PseudoElement::Other(name.into())).into());

/// Los pseudoelementos que puede tener un elemento por lo que es o por cómo está. Las reglas que hablan de ellos suelen valer para cualquiera, como `::backdrop { … }`:
/// calcularlos en toda la página sería hacer miles de estilos que no se ven.
fn special_pseudos(
    pass: &Pass<'_>,
    node: NodeId,
    style: &ComputedStyle,
) -> impl Iterator<Item = &'static PseudoElement> {
    const DATES: [&str; 5] = ["date", "time", "datetime-local", "month", "week"];
    let document = pass.document;
    let input = document.element(node).filter(|_| document.is_html(node, &names::INPUT));
    let kind = input.and_then(|input| input.attr(&names::TYPE)).unwrap_or_default();
    let is_date = DATES.iter().any(|known| kind.eq_ignore_ascii_case(known));
    let is_file = kind.eq_ignore_ascii_case("file");
    let has_hint = input.is_some() || document.is_html(node, &names::TEXTAREA);
    // Lo que se pone por encima de la página está siempre fuera del flujo, y mirar eso cuesta menos.
    let on_top = ElementState::MODAL | ElementState::POPOVER_OPEN | ElementState::FULLSCREEN;
    let has_backdrop = style.position().is_out_of_flow() && pass.host.state(document, node).intersects(on_top);
    let special = SPECIAL.iter().filter(move |which| match which {
        PseudoElement::Placeholder => has_hint,
        PseudoElement::Backdrop => has_backdrop,
        _ => is_file,
    });
    special.chain(if is_date { DATE_PSEUDOS.as_slice() } else { &[] })
}

impl StyleTree {
    /// Lo que reciben los hijos de un elemento.
    pub(crate) fn passed_down(&self, pass: &Pass<'_>, node: NodeId, look: &Look, up: &Inherited) -> Inherited {
        let style = &look.own;
        let container_box = if *style.display() == Display::Contents { &up.container_box } else { style };
        let element = ElementRef::new(pass.document, pass.host, node);
        let filter = element.as_ref().map_or(up.filter, |element| up.filter.with(element));
        let shared = up.lineage.zip(element.as_ref()).zip(self.sharing_around(pass, node));
        let lineage = shared.map(|((above, element), sharing)| sharing.below(above, element, &self.matcher));
        let (lineage, beyond) = if let Some(shadow) = pass.document.shadow_root(node) {
            // Los que se enseñan dentro de un anfitrión son los de su árbol de sombra, y ahí se empieza de nuevo.
            let top = self.scopes.sharing(shadow, &self.stylist).map(|_| Lineage::TOP);
            (top, Some(Rc::new(Beyond { lineage, outer: up.beyond.clone() })))
        } else if let Some(beyond) = &up.beyond
            && pass.document.is_html(node, &names::SLOT)
            && !pass.document.assigned_nodes(node).is_empty()
        {
            (beyond.lineage, beyond.outer.clone())
        } else {
            (lineage, up.beyond.clone())
        };
        // Todos los elementos contestan a las consultas de estilo, pero casi ninguno tiene nombre ni medidas que consultar.
        let is_named = *style.container_name() != ContainerNames::none();
        let is_container = *style.container_type() != ContainerType::default() || is_named || up.query.is_none();
        Inherited {
            style: style.clone(),
            plain: look.plain.clone(),
            container_box: container_box.clone(),
            filter,
            lineage,
            beyond,
            query: if is_container {
                let size = pass.host.container_size(node);
                Some(Rc::new(Query { style: style.clone(), size, outer: up.query.clone() }))
            } else {
                up.query.clone()
            },
        }
    }

    /// Lo que comparten los elementos del árbol de este.
    fn sharing_around(&self, pass: &Pass<'_>, node: NodeId) -> Option<&Sharing> {
        match pass.shadow_around(node) {
            None => Some(&self.sharing),
            Some(shadow) => self.scopes.sharing(shadow, &self.stylist),
        }
    }

    pub(crate) fn load_blocks(&mut self, document: &Document, node: NodeId) {
        if self.blocks.contains(node) {
            return;
        }
        // Una celda sin atributos también toma algunos de su tabla, como `cellpadding`.
        let is_cell = document.is_html(node, &names::TD) || document.is_html(node, &names::TH);
        let Some(element) = document.element(node).filter(|e| is_cell || !e.attrs().is_empty()) else { return };
        // Un guion lo deja ya entendido, y con los números sin redondear.
        let known = element.style().and_then(|known| known.clone().downcast().ok());
        let read = || Some(Arc::new(DeclarationBlock::parse(element.attr(&names::STYLE)?, &self.context)));
        let inline = known.or_else(read);
        let hints = hints::presentation(document, node, &self.context);
        self.blocks.insert(node, Blocks { inline, hints });
    }

    /// Estilo de un elemento y de sus pseudoelementos. `from_above` dice si ha cambiado algo de lo que toma de su padre.
    pub(crate) fn compute(
        &mut self,
        pass: &Pass<'_>,
        node: NodeId,
        up: &Inherited,
        old: Option<&Entry>,
        cause: Cause,
        from_above: bool,
        mover: &mut dyn Mover,
    ) -> Entry {
        self.load_blocks(pass.document, node);
        let before = old.map(|entry| &entry.look);
        let known = before.filter(|_| cause == Cause::Time);
        let is_base_new = known.is_none() || from_above;
        let base = match known {
            Some(look) if !is_base_new => look.base.clone(),
            _ => self.compute_element(pass, node, up, None),
        };
        let plain = match known {
            Some(look) => look.plain.clone(),
            None if up.is_still_for(&base) => base.clone(),
            None => {
                let up = Inherited { style: up.plain.clone(), ..up.clone() };
                self.compute_element(pass, node, &up, None)
            }
        };
        let resting = Resting { node, pseudo: None, owner: None, old: before, cause, is_base_new, base, plain };
        let look = self.put_in_motion(pass, up, resting, mover);
        let pseudos = self.compute_pseudos(pass, node, up, &look, old, cause, mover);
        Entry { look, pseudos }
    }

    /// Lo que hace falta de un elemento que no se dibuja: se calcula solo para él o para los que contiene.
    pub(crate) fn compute_apart(&mut self, pass: &Pass<'_>, node: NodeId, up: &Inherited) -> Look {
        self.load_blocks(pass.document, node);
        let own = self.compute_element(pass, node, up, None);
        Look { own: own.clone(), base: own.clone(), plain: own, imposed: None }
    }

    fn compute_pseudos(
        &self,
        pass: &Pass<'_>,
        node: NodeId,
        up: &Inherited,
        look: &Look,
        old: Option<&Entry>,
        cause: Cause,
        mover: &mut dyn Mover,
    ) -> Vec<(PseudoElement, Look)> {
        let mut pseudos = Vec::new();
        if *look.own.display() != Display::None {
            for which in PSEUDOS.iter().chain(special_pseudos(pass, node, &look.own)) {
                let before = old.and_then(|entry| entry.pseudo(which));
                if let Some(look) = self.compute_pseudo_look(pass, node, up, look, which, before, cause, mover) {
                    pseudos.push((which.clone(), look));
                }
            }
        }
        pseudos
    }

    fn compute_pseudo_look(
        &self,
        pass: &Pass<'_>,
        node: NodeId,
        up: &Inherited,
        owner: &Look,
        which: &PseudoElement,
        old: Option<&Look>,
        cause: Cause,
        mover: &mut dyn Mover,
    ) -> Option<Look> {
        let base = self.compute_pseudo(pass, node, up, &owner.own, which, None)?;
        let plain = match old.filter(|_| cause == Cause::Time) {
            Some(look) => look.plain.clone(),
            None if owner.is_moving() => {
                let plain = self.compute_pseudo(pass, node, up, &owner.plain, which, None);
                plain.unwrap_or_else(|| base.clone())
            }
            None => base.clone(),
        };
        let resting =
            Resting { node, pseudo: Some(which), owner: Some(owner), old, cause, is_base_new: true, base, plain };
        Some(self.put_in_motion(pass, up, resting, mover))
    }

    /// Pregunta qué se le impone a algo y se lo pone.
    fn put_in_motion(&self, pass: &Pass<'_>, up: &Inherited, resting: Resting<'_>, mover: &mut dyn Mover) -> Look {
        let Resting { node, pseudo, owner, old, cause, is_base_new, base, plain } = resting;
        let moment = Moment {
            node,
            pseudo,
            cause,
            before: old.filter(|look| *look.own.display() != Display::None).map(|look| &*look.plain),
            plain: &plain,
            base: &base,
            is_base_new,
            tree: self,
            pass,
            up,
            owner: owner.map(|look| (&*look.own, &*look.plain)),
        };
        let Some(imposed) = mover.settle(&moment) else {
            return Look { own: base.clone(), base, plain, imposed: None };
        };
        let own = match (pseudo, owner) {
            (Some(which), Some(owner)) => {
                let style = self.compute_pseudo(pass, node, up, &owner.own, which, Some(&imposed));
                style.unwrap_or_else(|| base.clone())
            }
            _ => self.compute_element(pass, node, up, Some(&imposed)),
        };
        Look { own, base, plain, imposed: Some(Rc::new(imposed)) }
    }

    /// El estilo de un elemento con lo que se le imponga. Sus atributos tienen que estar ya leídos.
    pub(crate) fn compute_element(
        &self,
        pass: &Pass<'_>,
        node: NodeId,
        up: &Inherited,
        imposed: Option<&Imposed>,
    ) -> Arc<ComputedStyle> {
        let kin = pass.kin(&up.style, &up.container_box);
        let old = self.styles.get(node).map(|entry| &*entry.look.own);
        let style = self.with_request(pass, node, up, |stylist, request| {
            stylist.shared_style(&imposing(request, imposed), kin, None, old)
        });
        style.flatten().unwrap_or_else(|| Arc::new(ComputedStyle::inheriting(&up.style)))
    }

    /// El estilo de un pseudoelemento de un elemento cuyo estilo es `own`, si alguna regla lo crea.
    pub(crate) fn compute_pseudo(
        &self,
        pass: &Pass<'_>,
        node: NodeId,
        up: &Inherited,
        own: &Arc<ComputedStyle>,
        which: &PseudoElement,
        imposed: Option<&Imposed>,
    ) -> Option<Arc<ComputedStyle>> {
        // Solo las listas tienen viñeta.
        if *which == PseudoElement::Marker && !matches!(own.display(), Display::Box { list_item: true, .. }) {
            return None;
        }
        let style = self.with_request(pass, node, up, |stylist, request| {
            stylist.shared_style(&imposing(request, imposed), pass.kin(own, own), Some(which), None)
        });
        style.flatten()
    }

    /// Prepara todo lo que rodea a un elemento para preguntar por su estilo.
    pub(crate) fn with_request<T>(
        &self,
        pass: &Pass<'_>,
        node: NodeId,
        up: &Inherited,
        ask: impl FnOnce(&Stylist, &StyleRequest<'_, ElementRef<'_>>) -> T,
    ) -> Option<T> {
        let element = ElementRef::new(pass.document, pass.host, node)?;
        let trees = self.trees(pass, node);
        let metrics = |style: &ComputedStyle| pass.host.font_metrics(style);
        let blocks = self.blocks.get(node);
        let mut containers = Vec::new();
        let mut query = up.query.as_ref();
        while let Some(container) = query {
            containers.push(Container {
                style: &container.style,
                width: container.size.map(|s| s.width),
                height: container.size.map(|s| s.height),
            });
            query = container.outer.as_ref();
        }
        let mut request = StyleRequest::new(&element, &trees, &self.matcher, &metrics);
        request.parent = (!element.is_root()).then_some(&*up.style);
        request.container_box = (!element.is_root()).then_some(&*up.container_box);
        request.root = pass.root.as_deref();
        request.body = pass.body.as_deref();
        request.filter = &up.filter;
        request.inline = blocks.and_then(|b| b.inline.as_deref());
        request.hints = blocks.and_then(|b| b.hints.as_ref());
        request.query_containers = &containers;
        request.sharing = up.lineage.and_then(|lineage| Some((self.sharing_around(pass, node)?, lineage)));
        Some(ask(&self.stylist, &request))
    }

    /// Los árboles con reglas que le pueden tocar a un elemento, de fuera adentro.
    fn trees(&self, pass: &Pass<'_>, node: NodeId) -> Vec<Tree<'_>> {
        let document = pass.document;
        let mut out = Vec::with_capacity(1);
        let host_of = |root: NodeId| match document.kind(root) {
            Some(NodeKind::ShadowRoot(shadow)) => Some(shadow.host),
            _ => None,
        };
        let scope = pass.shadow_around(node).unwrap_or(document.root());
        let host = host_of(scope);
        // Los árboles de fuera mandan sobre las piezas que cada anfitrión ofrece. Con `exportparts` cuentan todos, y no solo el inmediato.
        let mut above = host;
        while let Some(host) = above {
            let outer = document.containing_shadow_root(host).unwrap_or(document.root());
            above = host_of(outer);
            if let Some(rules) = self.scopes.get(outer) {
                out.push(Tree { rules, relation: Relation::Encloses, host: above.map(NodeId::index) });
            }
        }
        out.reverse();
        if let Some(rules) = self.scopes.get(scope) {
            out.push(Tree { rules, relation: Relation::Contains, host: host.map(NodeId::index) });
        }
        let shadow = document.shadow_root(node);
        if let Some(rules) = shadow.and_then(|root| self.scopes.get(root)) {
            out.push(Tree { rules, relation: Relation::Hosted, host: Some(node.index()) });
        }
        // Un hijo del anfitrión puede pasar por varios huecos, uno dentro de otro.
        let mut slot = document.assigned_slot(node);
        while let Some(id) = slot {
            if let Some(root) = document.containing_shadow_root(id)
                && let Some(rules) = self.scopes.get(root)
            {
                out.push(Tree { rules, relation: Relation::Slots, host: host_of(root).map(NodeId::index) });
            }
            slot = document.assigned_slot(id);
        }
        out
    }
}

/// Una petición en la que además mandan unos valores.
fn imposing<'a, E>(request: &StyleRequest<'a, E>, imposed: Option<&'a Imposed>) -> StyleRequest<'a, E> {
    match imposed {
        Some(Imposed { animations, transitions }) => StyleRequest { animations, transitions, ..*request },
        None => *request,
    }
}

/// Lo que hay que rehacer si unos estilos sustituyen a otros.
pub(crate) fn difference(old: &Entry, new: &Entry) -> Change {
    let mut change = old.look.own.change_to(&new.look.own);
    for (which, look) in &new.pseudos {
        change = change.max(match old.pseudo(which) {
            Some(before) => before.own.change_to(&look.own),
            None => Change::Rebuild,
        });
    }
    if old.pseudos.iter().any(|(which, _)| new.pseudo(which).is_none()) {
        change = Change::Rebuild;
    }
    change
}
