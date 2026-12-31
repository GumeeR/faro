//! Los árboles de `tests/datos/*.json`, hechos con lo mínimo que piden los selectores.

use faro_base::Json;
use faro_css::{Element, ElementState};

pub struct Node {
    parent: Option<usize>,
    name: String,
    namespace: String,
    /// Espacio de nombres, nombre y valor.
    attributes: Vec<(String, String, String)>,
    empty: bool,
    states: ElementState,
    rtl: bool,
    /// Anfitrión del árbol de sombra en el que está.
    host: Option<usize>,
    /// Hueco en el que se enseña.
    slot: Option<usize>,
    /// Falso si es hijo de un anfitrión y no se enseña en ningún hueco.
    placed: bool,
}

pub struct Tree(Vec<Node>);

/// Un elemento: el árbol y su posición en el orden del documento.
#[derive(Clone)]
pub struct Handle<'a> {
    tree: &'a Tree,
    pub index: usize,
}

impl Tree {
    pub fn load(file: &str) -> Tree {
        let json = Json::parse(&super::read(file)).expect("lo escribe un guion nuestro");
        let text = |json: Option<&Json>| json.and_then(Json::as_str).unwrap_or_default().to_owned();
        let index = |json: Option<&Json>| json.and_then(Json::as_f64).filter(|i| *i >= 0.0).map(|i| i as usize);
        let nodes = json.as_array().expect("es una lista").iter().map(|node| Node {
            parent: index(node.get("padre")),
            name: text(node.get("nombre")),
            namespace: text(node.get("espacio")),
            attributes: node
                .get("atributos")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .map(|attribute| {
                    let [namespace, name, value] = attribute.as_array().expect("tres textos") else {
                        panic!("tres textos")
                    };
                    (text(Some(namespace)), text(Some(name)), text(Some(value)))
                })
                .collect(),
            empty: node.get("vacio").and_then(Json::as_bool).unwrap_or_default(),
            states: node.get("estados").and_then(Json::as_array).into_iter().flatten().fold(
                ElementState::NONE,
                |all, name| {
                    let name = name.as_str().expect("nombre de un estado");
                    // `:read-only` es lo contrario de `:read-write`, y no un estado.
                    all | ElementState::from_name(name).unwrap_or_default()
                },
            ),
            rtl: node.get("derecha").and_then(Json::as_bool).unwrap_or_default(),
            host: index(node.get("anfitrion")),
            slot: index(node.get("hueco")),
            placed: node.get("colocado").and_then(Json::as_bool).unwrap_or(true),
        });
        Tree(nodes.collect())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn elements(&self) -> impl Iterator<Item = Handle<'_>> {
        (0..self.0.len()).map(|index| Handle { tree: self, index })
    }
}

impl<'a> Handle<'a> {
    /// Cómo llegar hasta él: `li < ul[dir=rtl]`. Los dos más externos se dan por sabidos.
    pub fn describe(&self) -> String {
        let own = |handle: &Handle<'_>| {
            let attributes = handle.node().attributes.iter().map(|(_, name, value)| format!("[{name}={value}]"));
            format!("{}{}", handle.node().name, attributes.collect::<String>())
        };
        let ancestors = std::iter::successors(Some(self.clone()), Element::parent);
        let names: Vec<String> = ancestors.map(|handle| own(&handle)).collect();
        names[..names.len().saturating_sub(3).max(1)].join(" < ")
    }

    /// Falso si no se enseña, y entonces no tiene estilo.
    pub fn is_placed(&self) -> bool {
        self.node().placed
    }

    /// El hermano más cercano entre unas posiciones. Lo que cuelga de un árbol de sombra tampoco tiene padre.
    fn sibling(&self, mut among: impl Iterator<Item = usize>) -> Option<Handle<'a>> {
        let (parent, host) = (self.node().parent, self.node().host);
        let is_sibling = |index: &usize| self.tree.0[*index].parent == parent && self.tree.0[*index].host == host;
        among.find(is_sibling).filter(|_| parent.is_some() || host.is_some()).map(|index| self.at(index))
    }

    fn node(&self) -> &'a Node {
        &self.tree.0[self.index]
    }

    fn at(&self, index: usize) -> Handle<'a> {
        Handle { tree: self.tree, index }
    }

    fn class_list(&self) -> impl Iterator<Item = &'a str> {
        let node = self.node();
        let class = node.attributes.iter().find(|(namespace, name, _)| namespace.is_empty() && name == "class");
        class.into_iter().flat_map(|(_, _, value)| value.split_ascii_whitespace())
    }
}

impl Element for Handle<'_> {
    fn key(&self) -> usize {
        self.index
    }
    fn parent(&self) -> Option<Self> {
        self.node().parent.map(|index| self.at(index))
    }
    fn previous_sibling(&self) -> Option<Self> {
        self.sibling((0..self.index).rev())
    }
    fn next_sibling(&self) -> Option<Self> {
        self.sibling(self.index + 1..self.tree.0.len())
    }
    fn first_child(&self) -> Option<Self> {
        (self.index + 1..self.tree.0.len())
            .find(|index| self.tree.0[*index].parent == Some(self.index))
            .map(|index| self.at(index))
    }
    fn is_empty(&self) -> bool {
        self.node().empty
    }
    fn is_root(&self) -> bool {
        self.node().parent.is_none() && self.node().host.is_none()
    }
    fn local_name(&self) -> &str {
        &self.node().name
    }
    fn namespace(&self) -> &str {
        &self.node().namespace
    }
    fn id(&self) -> Option<&str> {
        self.attribute("id")
    }
    fn has_class(&self, class: &str, ignore_case: bool) -> bool {
        self.class_list().any(|own| own == class || (ignore_case && own.eq_ignore_ascii_case(class)))
    }
    fn each_class(&self, f: &mut dyn FnMut(&str)) {
        self.class_list().for_each(f);
    }
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attribute_in(Some(""), name)
    }
    fn attribute_in(&self, namespace: Option<&str>, name: &str) -> Option<&str> {
        let wanted = |(own, own_name, _): &&(String, String, String)| {
            namespace.is_none_or(|namespace| namespace == own) && own_name.eq_ignore_ascii_case(name)
        };
        self.node().attributes.iter().find(wanted).map(|(_, _, value)| &**value)
    }
    fn each_attribute(&self, f: &mut dyn FnMut(&str)) {
        self.node().attributes.iter().for_each(|(_, name, _)| f(name));
    }
    fn has_state(&self, state: ElementState) -> bool {
        self.node().states.intersects(state)
    }
    fn containing_host(&self) -> Option<Self> {
        self.node().host.map(|index| self.at(index))
    }
    fn first_shadow_child(&self) -> Option<Self> {
        self.tree.0.iter().position(|node| node.host == Some(self.index)).map(|index| self.at(index))
    }
    fn assigned_slot(&self) -> Option<Self> {
        self.node().slot.map(|index| self.at(index))
    }
    fn has_part(&self, name: &str) -> bool {
        self.attribute("part").is_some_and(|parts| parts.split_ascii_whitespace().any(|part| part == name))
    }
    fn direction(&self) -> faro_css::values::Direction {
        if self.node().rtl { faro_css::values::Direction::Rtl } else { faro_css::values::Direction::Ltr }
    }
}
