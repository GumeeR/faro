//! Un elemento del DOM, visto como lo ven los selectores.

use faro_css::values::Direction;
use faro_css::{Element, ElementState};
use faro_dom::{Document, DocumentKind, Name, NodeId, NodeKind, names};

use crate::Host;

/// Un elemento con su documento y con quien sabe lo que le está pasando.
#[derive(Clone, Copy)]
pub struct ElementRef<'a> {
    document: &'a Document,
    host: &'a dyn Host,
    id: NodeId,
}

impl<'a> ElementRef<'a> {
    /// `None` si el nodo no es un elemento.
    pub fn new(document: &'a Document, host: &'a dyn Host, id: NodeId) -> Option<ElementRef<'a>> {
        document.element(id).map(|_| ElementRef { document, host, id })
    }

    /// El nodo.
    pub fn id(&self) -> NodeId {
        self.id
    }

    fn at(&self, id: Option<NodeId>) -> Option<ElementRef<'a>> {
        id.map(|id| ElementRef { id, ..*self })
    }

    fn data(&self) -> &'a faro_dom::Element {
        self.document.element(self.id).expect("solo se construye con elementos")
    }
}

impl Element for ElementRef<'_> {
    fn key(&self) -> usize {
        self.id.index()
    }

    fn parent(&self) -> Option<Self> {
        self.at(self.document.parent_element(self.id))
    }

    fn previous_sibling(&self) -> Option<Self> {
        self.at(self.document.previous_element_sibling(self.id))
    }

    fn next_sibling(&self) -> Option<Self> {
        self.at(self.document.next_element_sibling(self.id))
    }

    fn first_child(&self) -> Option<Self> {
        self.at(self.document.first_element_child(self.id))
    }

    fn first_shadow_child(&self) -> Option<Self> {
        self.at(self.document.first_element_child(self.document.shadow_root(self.id)?))
    }

    fn is_empty(&self) -> bool {
        self.document.children(self.id).all(|child| match self.document.kind(child) {
            Some(NodeKind::Element(_)) => false,
            Some(NodeKind::Text(text)) => text.is_empty(),
            _ => true,
        })
    }

    fn is_root(&self) -> bool {
        self.document
            .parent(self.id)
            .is_some_and(|parent| matches!(self.document.kind(parent), Some(NodeKind::Document(_))))
    }

    fn local_name(&self) -> &str {
        self.data().local_name().as_str()
    }

    fn namespace(&self) -> &str {
        self.data().namespace().url().unwrap_or_default()
    }

    fn in_html_document(&self) -> bool {
        let owner = self.document.owner_document(self.id).unwrap_or(self.document.root());
        self.document.document_info(owner).kind == DocumentKind::Html
    }

    fn id(&self) -> Option<&str> {
        self.data().id()
    }

    fn has_class(&self, class: &str, ignore_case: bool) -> bool {
        if ignore_case {
            self.data().classes().any(|own| own.eq_ignore_ascii_case(class))
        } else {
            self.data().has_class(class)
        }
    }

    fn each_class(&self, f: &mut dyn FnMut(&str)) {
        self.data().classes().for_each(f);
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        let element = self.data();
        // Se compara el texto: hacer un nombre de `data-…` pide memoria, y de estos hay uno por cada regla y cada elemento.
        let is_named = |attr: &&faro_dom::Attr| {
            attr.local_name().as_str() == name && *attr.namespace() == faro_dom::Namespace::None
        };
        let exact = element.attrs().iter().find(is_named).map(faro_dom::Attr::value);
        if exact.is_some() || element.namespace() == &faro_dom::Namespace::Html || !self.in_html_document() {
            return exact;
        }
        // En una hoja de un documento HTML los nombres llegan en minúsculas, y en SVG los hay con mayúsculas.
        let same = |attr: &&faro_dom::Attr| {
            *attr.namespace() == faro_dom::Namespace::None && attr.local_name().as_str().eq_ignore_ascii_case(name)
        };
        element.attrs().iter().find(same).map(faro_dom::Attr::value)
    }

    fn attribute_in(&self, namespace: Option<&str>, name: &str) -> Option<&str> {
        let fits = |attr: &&faro_dom::Attr| {
            attr.local_name().as_str() == name
                && namespace.is_none_or(|n| attr.namespace().url().unwrap_or_default() == n)
        };
        self.data().attrs().iter().find(fits).map(faro_dom::Attr::value)
    }

    fn own_language(&self) -> Option<&str> {
        let element = self.data();
        let xml = || element.attr_ns(&faro_dom::Namespace::Xml, "lang");
        (!element.attrs().is_empty()).then(|| xml().or_else(|| element.attr(&names::LANG))).flatten()
    }

    fn each_attribute(&self, f: &mut dyn FnMut(&str)) {
        self.data().attrs().iter().for_each(|attr| f(attr.local_name().as_str()));
    }

    fn states(&self) -> ElementState {
        self.host.state(self.document, self.id)
    }

    fn has_state(&self, state: ElementState) -> bool {
        self.host.state(self.document, self.id).intersects(state)
    }

    fn own_editing(&self) -> Option<bool> {
        match *self.document.html_name(self.id)? {
            // En un campo manda lo suyo, aunque esté dentro de un editor.
            names::INPUT | names::TEXTAREA => Some(false),
            _ => self.data().attr(&names::CONTENTEDITABLE).and_then(faro_css::editing),
        }
    }

    fn direction(&self) -> Direction {
        let mut at = Some(self.id);
        while let Some(id) = at {
            let dir = self.document.attr(id, &names::DIR).unwrap_or_default();
            if dir.eq_ignore_ascii_case("rtl") {
                return Direction::Rtl;
            }
            if dir.eq_ignore_ascii_case("ltr") {
                return Direction::Ltr;
            }
            let is_auto = dir.eq_ignore_ascii_case("auto") || self.document.is_html(id, &names::BDI);
            if is_auto && let Some(direction) = text_direction(self.document, id) {
                return direction;
            }
            if is_auto {
                return Direction::Ltr;
            }
            at = self.document.flat_parent(id).filter(|parent| self.document.element(*parent).is_some());
        }
        Direction::Ltr
    }

    fn containing_host(&self) -> Option<Self> {
        let root = self.document.containing_shadow_root(self.id)?;
        let Some(NodeKind::ShadowRoot(shadow)) = self.document.kind(root) else { return None };
        self.at(Some(shadow.host))
    }

    fn assigned_slot(&self) -> Option<Self> {
        self.at(self.document.assigned_slot(self.id))
    }

    fn has_part(&self, part: &str) -> bool {
        self.data().attr(&names::PART).is_some_and(|parts| parts.split_ascii_whitespace().any(|own| own == part))
    }
}

/// Sentido del primer carácter que lo tiene (HTML §3.2.6.4 «dir=auto»). `None` si no hay ninguno.
fn text_direction(document: &Document, id: NodeId) -> Option<Direction> {
    let first_strong = |text: &str| {
        text.chars().find_map(|c| match u32::from(c) {
            0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff => {
                Some(Direction::Rtl)
            }
            _ if c.is_alphabetic() => Some(Direction::Ltr),
            _ => None,
        })
    };
    if document.is_html(id, &names::INPUT) {
        return document.attr(id, &names::VALUE).and_then(first_strong);
    }
    let mut at = document.first_child(id);
    while let Some(node) = at {
        // Lo que lleva su propio `dir` no cuenta, ni lo que no se lee.
        let is_apart = document.element(node).is_some_and(|e| {
            e.has_attr(&names::DIR)
                || [&names::BDI, &names::SCRIPT, &names::STYLE, &names::TEXTAREA].iter().any(|n| e.is_html(n))
        });
        if let Some(direction) = document.text(node).and_then(first_strong) {
            return Some(direction);
        }
        at = if is_apart { document.following_skipping(node, id) } else { document.following(node, id) };
    }
    None
}

/// Los estados que se deducen del documento, sin contar lo que hace la persona ni lo que ha escrito en los campos.
///
/// Que se pueda escribir en un elemento porque él o un antepasado lleva `contenteditable` se mira aparte, y solo si alguien lo pregunta: ver
/// [`Element::own_editing`].
pub fn document_state(document: &Document, node: NodeId) -> ElementState {
    use ElementState as S;
    let Some(element) = document.element(node) else { return S::NONE };
    let has = |name: &Name| element.has_attr(name);
    let Some(name) = document.html_name(node) else {
        // Los enlaces de SVG también lo son.
        let is_link = element.is_svg(&names::A)
            && (has(&names::HREF) || element.attr_ns(&faro_dom::Namespace::XLink, "href").is_some());
        return if is_link { S::LINK | S::DEFINED } else { S::DEFINED };
    };
    // Un nombre con guion, o uno del navegador que dice ser otro, es de un elemento que alguien tendrá que registrar.
    let mut state = if name.as_str().contains('-') || has(&names::IS) { S::NONE } else { S::DEFINED };
    let kind = || element.attr(&names::TYPE).unwrap_or("text").to_ascii_lowercase();
    match name {
        &names::A | &names::AREA if has(&names::HREF) => state |= S::LINK,
        &names::DETAILS | &names::DIALOG if has(&names::OPEN) => state |= S::OPEN,
        &names::PROGRESS if !has(&names::VALUE) => state |= S::INDETERMINATE,
        &names::BUTTON
        | &names::INPUT
        | &names::SELECT
        | &names::TEXTAREA
        | &names::OPTION
        | &names::OPTGROUP
        | &names::FIELDSET => {
            let disabled = is_disabled(document, node);
            state |= if disabled { S::DISABLED } else { S::ENABLED };
            if matches!(name, &names::INPUT | &names::SELECT | &names::TEXTAREA) {
                state |= if has(&names::REQUIRED) { S::REQUIRED } else { S::OPTIONAL };
            }
            match *name {
                names::OPTION if has(&names::SELECTED) => state |= S::CHECKED | S::DEFAULT,
                names::INPUT => {
                    let kind = kind();
                    let is_text = !matches!(
                        &*kind,
                        "button"
                            | "checkbox"
                            | "color"
                            | "file"
                            | "hidden"
                            | "image"
                            | "radio"
                            | "range"
                            | "reset"
                            | "submit"
                    );
                    if matches!(&*kind, "checkbox" | "radio") && has(&names::CHECKED) {
                        state |= S::CHECKED | S::DEFAULT;
                    }
                    if is_text {
                        state |=
                            writable(element, disabled, element.attr(&names::VALUE).unwrap_or_default().is_empty());
                    }
                }
                names::TEXTAREA => {
                    state |= writable(element, disabled, document.text_content(node).unwrap_or_default().is_empty());
                }
                _ => {}
            }
        }
        _ => {}
    }
    state
}

fn writable(element: &faro_dom::Element, disabled: bool, is_empty: bool) -> ElementState {
    let mut state = ElementState::NONE;
    if !disabled && !element.has_attr(&names::READONLY) {
        state |= ElementState::READ_WRITE;
    }
    if is_empty && element.has_attr(&names::PLACEHOLDER) {
        state |= ElementState::PLACEHOLDER_SHOWN;
    }
    state
}

/// Desactivado por sí mismo o por el grupo en el que está (HTML §4.10.19.2).
fn is_disabled(document: &Document, node: NodeId) -> bool {
    if document.attr(node, &names::DISABLED).is_some() {
        return true;
    }
    if document.is_html(node, &names::OPTION) {
        let group = document.parent(node).filter(|p| document.is_html(*p, &names::OPTGROUP));
        return group.is_some_and(|group| document.attr(group, &names::DISABLED).is_some());
    }
    if document.is_html(node, &names::OPTGROUP) {
        return false;
    }
    let mut child = node;
    for ancestor in document.ancestors(node) {
        if document.is_html(ancestor, &names::FIELDSET) && document.attr(ancestor, &names::DISABLED).is_some() {
            // Lo que hay en su primera leyenda sigue funcionando: es donde suele estar la casilla que lo activa.
            let legend = document.children(ancestor).find(|c| document.is_html(*c, &names::LEGEND));
            if legend != Some(child) {
                return true;
            }
        }
        child = ancestor;
    }
    false
}
