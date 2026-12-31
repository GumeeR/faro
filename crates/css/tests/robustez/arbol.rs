//! Un documento de mentira en el que moverse cuesta lo mismo que en uno de verdad.

use faro_css::{Element, ElementState};

#[derive(Default)]
struct Node {
    parent: Option<usize>,
    previous: Option<usize>,
    next: Option<usize>,
    first_child: Option<usize>,
    last_child: Option<usize>,
    name: String,
    id: Option<String>,
    classes: Vec<String>,
}

/// Elementos con nombre, id y clases, en el orden del documento.
#[derive(Default)]
pub struct Document(Vec<Node>);

#[derive(Clone, Copy)]
pub struct Handle<'a> {
    document: &'a Document,
    pub index: usize,
}

impl Document {
    /// Añade un elemento al final de otro y devuelve su posición. El primero es la raíz. `name` puede llevar id y clases: `li#a.b.c`.
    pub fn add(&mut self, parent: Option<usize>, name: &str) -> usize {
        let index = self.0.len();
        let previous = parent.and_then(|parent| self.0[parent].last_child);
        let (head, classes) = name.split_once('.').unwrap_or((name, ""));
        let (tag, id) = head.split_once('#').unwrap_or((head, ""));
        self.0.push(Node {
            parent,
            previous,
            name: tag.to_owned(),
            id: (!id.is_empty()).then(|| id.to_owned()),
            classes: classes.split('.').filter(|class| !class.is_empty()).map(str::to_owned).collect(),
            ..Node::default()
        });
        if let Some(previous) = previous {
            self.0[previous].next = Some(index);
        }
        if let Some(parent) = parent {
            self.0[parent].first_child.get_or_insert(index);
            self.0[parent].last_child = Some(index);
        }
        index
    }

    pub fn elements(&self) -> impl Iterator<Item = Handle<'_>> {
        (0..self.0.len()).map(|index| Handle { document: self, index })
    }
}

impl<'a> Handle<'a> {
    fn node(&self) -> &'a Node {
        &self.document.0[self.index]
    }

    fn to(self, index: Option<usize>) -> Option<Handle<'a>> {
        index.map(|index| Handle { index, ..self })
    }
}

impl Element for Handle<'_> {
    fn key(&self) -> usize {
        self.index
    }
    fn parent(&self) -> Option<Self> {
        self.to(self.node().parent)
    }
    fn previous_sibling(&self) -> Option<Self> {
        self.to(self.node().previous)
    }
    fn next_sibling(&self) -> Option<Self> {
        self.to(self.node().next)
    }
    fn first_child(&self) -> Option<Self> {
        self.to(self.node().first_child)
    }
    fn is_empty(&self) -> bool {
        self.node().first_child.is_none()
    }
    fn is_root(&self) -> bool {
        self.node().parent.is_none()
    }
    fn local_name(&self) -> &str {
        &self.node().name
    }
    fn namespace(&self) -> &str {
        "http://www.w3.org/1999/xhtml"
    }
    fn id(&self) -> Option<&str> {
        self.node().id.as_deref()
    }
    fn has_class(&self, class: &str, ignore_case: bool) -> bool {
        self.node().classes.iter().any(|own| own == class || (ignore_case && own.eq_ignore_ascii_case(class)))
    }
    fn each_class(&self, f: &mut dyn FnMut(&str)) {
        self.node().classes.iter().for_each(|class| f(class));
    }
    fn attribute(&self, name: &str) -> Option<&str> {
        if name == "id" { self.id() } else { None }
    }
    fn each_attribute(&self, f: &mut dyn FnMut(&str)) {
        if self.node().id.is_some() {
            f("id");
        }
    }
    fn has_state(&self, _: ElementState) -> bool {
        false
    }
}
