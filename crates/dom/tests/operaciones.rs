//! Programas aleatorios de operaciones del DOM comparados, paso a paso, con lo que hace Chromium: resultado, error y registros de
//! `MutationObserver`. Los escribe `herramientas/dom_operaciones.mjs`.

use std::collections::HashMap;
use std::fmt::Write;

use faro_base::Json;
use faro_dom::{
    Attr, Doctype, Document, DocumentKind, DomError, Mutation, NodeId, NodeKind, Position, QualName, Recording,
    ShadowInit,
};

struct Machine {
    doc: Document,
    nodes: Vec<NodeId>,
    numbers: HashMap<NodeId, usize>,
}

impl Machine {
    /// Los mismos nodos de partida que el guion, en el mismo orden.
    fn new() -> Machine {
        let mut doc = Document::new();
        doc.set_recording(Recording::WithOldText);
        let html = |doc: &mut Document, name: &str, id: &str| {
            let attrs = if id.is_empty() { vec![] } else { vec![Attr::new("id", id)] };
            doc.create_element_with(name, attrs)
        };
        let xlink = QualName::for_attribute("http://www.w3.org/1999/xlink", "xlink:href").unwrap();
        let roots = [
            doc.root(),
            doc.create_document(DocumentKind::Html),
            doc.create_doctype(Doctype { name: "html".into(), ..Doctype::default() }),
            html(&mut doc, "html", ""),
            html(&mut doc, "body", ""),
            html(&mut doc, "div", "a"),
            html(&mut doc, "p", "b"),
            html(&mut doc, "span", "a"),
            html(&mut doc, "template", "c"),
            doc.create_text("uno"),
            doc.create_text("dos"),
            doc.create_text(""),
            doc.create_comment("nota"),
            doc.create_fragment(),
            doc.create_element_with(QualName::svg("g"), vec![Attr::with_name(xlink, "#a")]),
            html(&mut doc, "div", "b"),
        ];
        let mut machine = Machine { doc, nodes: Vec::new(), numbers: HashMap::new() };
        roots.into_iter().for_each(|root| machine.register(root));
        machine
    }

    /// Numera un nodo y todo lo que cuelga de él, si aún no tienen número.
    fn register(&mut self, id: NodeId) {
        if !self.numbers.contains_key(&id) {
            self.numbers.insert(id, self.nodes.len());
            self.nodes.push(id);
        }
        let element = self.doc.element(id);
        for root in
            element.into_iter().flat_map(|e| [e.template_contents(), e.shadow_root()]).flatten().collect::<Vec<_>>()
        {
            self.register(root);
        }
        for child in self.doc.children(id).collect::<Vec<_>>() {
            self.register(child);
        }
    }

    fn number(&self, id: Option<NodeId>) -> String {
        id.map_or("-".into(), |id| self.numbers.get(&id).map_or("?".into(), usize::to_string))
    }

    fn step(&mut self, step: &[Json]) -> String {
        let node = |i: usize| step[i].as_f64().map(|n| self.nodes[n as usize % self.nodes.len()]);
        let must = |i: usize| node(i).expect("ese argumento siempre es un nodo");
        let int = |i: usize| step[i].as_f64().expect("ese argumento siempre es un número") as usize;
        let text = |i: usize| step[i].as_str().expect("ese argumento siempre es un texto");
        let nth_child = |parent: NodeId, i: usize| {
            let children: Vec<NodeId> = self.doc.children(parent).collect();
            children.get(i % children.len().max(1)).copied()
        };
        let is_element = |id: NodeId| self.doc.element(id).is_some();
        let is_text = |id: NodeId| self.doc.text(id).is_some();
        let has_data = |id: NodeId| self.doc.data(id).is_some();
        let is_fragment =
            |id: NodeId| matches!(self.doc.kind(id), Some(NodeKind::Fragment(_) | NodeKind::ShadowRoot(_)));
        let has_children_api = |id: NodeId| {
            is_fragment(id) || matches!(self.doc.kind(id), Some(NodeKind::Element(_) | NodeKind::Document(_)))
        };
        const ABSENT: Result<String, DomError> = Ok(String::new());
        let done = |result: Result<(), DomError>| result.map(|()| String::new());
        match text(0) {
            "append" => {
                let (parent, child) = (must(1), must(2));
                done(self.doc.append_child(parent, child))
            }
            "insertBefore" => {
                let (parent, child, before) = (must(1), must(2), node(3));
                done(self.doc.insert_before(parent, child, before))
            }
            "insertAt" => {
                let (parent, child, before) = (must(1), must(2), nth_child(must(1), int(3)));
                done(self.doc.insert_before(parent, child, before))
            }
            "replaceAt" => {
                let (parent, child, old) = (must(1), must(2), nth_child(must(1), int(3)));
                old.map_or(ABSENT, |old| done(self.doc.replace_child(parent, child, old)))
            }
            "replaceChild" => {
                let (parent, child, old) = (must(1), must(2), must(3));
                done(self.doc.replace_child(parent, child, old))
            }
            "removeChild" => {
                let (parent, child) = (must(1), must(2));
                done(self.doc.remove_child(parent, child))
            }
            "removeAt" => {
                let (parent, child) = (must(1), nth_child(must(1), int(2)));
                child.map_or(ABSENT, |child| done(self.doc.remove_child(parent, child)))
            }
            "remove" => {
                let id = must(1);
                self.doc.detach(id);
                ABSENT
            }
            "replaceChildren" if !has_children_api(must(1)) || node(2).is_some_and(is_fragment) => Ok("no".into()),
            "replaceChildren" => {
                let (parent, child) = (must(1), node(2));
                done(self.doc.replace_children(parent, child))
            }
            "setTextContent" => {
                let (id, text) = (must(1), text(2));
                self.doc.set_text_content(id, text);
                ABSENT
            }
            "normalize" => {
                let id = must(1);
                self.doc.normalize(id);
                ABSENT
            }
            "clone" => {
                let (id, before) = (must(1), self.nodes.len());
                self.doc.clone_node(id, step[2] == Json::Bool(true)).map(|copy| {
                    self.register(copy);
                    format!("{before}:{}", self.nodes.len())
                })
            }
            "adopt" => {
                let (target, id) = (must(1), must(2));
                done(self.doc.adopt(target, id))
            }
            "splitText" if !is_text(must(1)) => Ok("no".into()),
            "splitText" => {
                let (id, offset) = (must(1), int(2));
                self.doc.split_text(id, offset).map(|new| {
                    self.register(new);
                    String::new()
                })
            }
            "replaceData" | "substringData" if !has_data(must(1)) => Ok("no".into()),
            "replaceData" => {
                let (id, offset, count, with) = (must(1), int(2), int(3), text(4));
                done(self.doc.replace_data(id, offset, count, with))
            }
            "substringData" => self.doc.substring_data(must(1), int(2), int(3)),
            "setAttribute" | "removeAttribute" | "toggleAttribute" | "setAttributeNS" | "attachShadow"
                if !is_element(must(1)) =>
            {
                Ok("no".into())
            }
            "setAttribute" => {
                let (id, name, value) = (must(1), text(2), text(3));
                done(self.doc.set_attribute(id, name, value))
            }
            "removeAttribute" => {
                let (id, name) = (must(1), text(2));
                self.doc.remove_attribute(id, name);
                ABSENT
            }
            "toggleAttribute" => {
                let (id, name, force) = (must(1), text(2), step[3].as_bool());
                self.doc.toggle_attribute(id, name, force).map(|on| on.to_string())
            }
            "setAttributeNS" => {
                let (id, namespace, name) = (must(1), text(2), text(3));
                QualName::for_attribute(namespace, name).map(|name| {
                    self.doc.set_attr_ns(id, name, "v");
                    String::new()
                })
            }
            "attachShadow" => {
                let id = must(1);
                self.doc.attach_shadow(id, ShadowInit { open: true, ..ShadowInit::default() }).map(|root| {
                    self.register(root);
                    String::new()
                })
            }
            "byId" => Ok(self.number(self.doc.element_by_id(text(1)))),
            "compare" => {
                let position = self.doc.compare_position(must(1), must(2));
                let apart = position.contains(Position::DISCONNECTED);
                Ok(if apart { "aparte".into() } else { position.bits().to_string() })
            }
            "equal" => Ok(self.doc.is_equal_node(must(1), must(2)).to_string()),
            "info" => Ok(self.describe(must(1))),
            other => panic!("operación desconocida: {other}"),
        }
        .unwrap_or_else(|error| format!("!{error}"))
    }

    fn describe(&self, id: NodeId) -> String {
        let doc = &self.doc;
        let owner = match doc.kind(id) {
            Some(NodeKind::Document(_)) => "-".into(),
            // Los documentos inertes de las plantillas no tienen número.
            _ => match self.number(doc.owner_document(id)) {
                number if number == "?" => "otro".into(),
                number => number,
            },
        };
        [
            doc.node_name(id),
            doc[id].node_type().to_string(),
            doc.is_connected(id).to_string(),
            self.number(doc.parent(id)),
            self.number(Some(doc.tree_root(id))),
            self.number(Some(doc.shadow_including_root(id))),
            owner,
            doc.text_content(id).map_or("null".into(), |text| Json::from(&*text).to_string()),
        ]
        .join(" ")
    }

    fn mutations(&mut self) -> String {
        let mutations = self.doc.take_mutations();
        for mutation in &mutations {
            if let Mutation::Children { added, .. } = mutation {
                added.iter().for_each(|&id| self.register(id));
            }
        }
        let list = |ids: &[NodeId]| ids.iter().map(|&id| self.number(Some(id))).collect::<Vec<_>>().join(",");
        let quoted = |old: &Option<String>| old.as_ref().map_or("null".into(), |old| Json::from(&**old).to_string());
        let mut out = String::new();
        for mutation in &mutations {
            let _ = match mutation {
                Mutation::Children { parent, added, removed, previous, next } => write!(
                    out,
                    "\nhijos {} +{} -{} {} {}",
                    self.number(Some(*parent)),
                    list(added),
                    list(removed),
                    self.number(*previous),
                    self.number(*next)
                ),
                Mutation::Attribute { element, namespace, name, old } => write!(
                    out,
                    "\natributo {} {name} {} {}",
                    self.number(Some(*element)),
                    namespace.url().unwrap_or_default(),
                    quoted(old)
                ),
                Mutation::Text { node, old } => write!(out, "\ntexto {} {}", self.number(Some(*node)), quoted(old)),
                _ => Ok(()),
            };
        }
        out
    }

    /// Lo que siempre debe cumplirse: enlaces coherentes en los dos sentidos e índice de `id` igual que un recorrido completo.
    fn check(&self) {
        let doc = &self.doc;
        for &id in &self.nodes {
            let children: Vec<NodeId> = doc.children(id).collect();
            assert_eq!(children.first().copied(), doc.first_child(id));
            assert_eq!(children.last().copied(), doc.last_child(id));
            assert!(children.iter().all(|&child| doc.parent(child) == Some(id)));
            assert!(
                children
                    .windows(2)
                    .all(|w| doc.next_sibling(w[0]) == Some(w[1]) && doc.previous_sibling(w[1]) == Some(w[0]))
            );
        }
        let mut expected: HashMap<&str, Vec<NodeId>> = HashMap::new();
        for id in doc.descendants(doc.root()) {
            if let Some(name) = doc.element(id).and_then(|e| e.id()) {
                expected.entry(name).or_default().push(id);
            }
        }
        for name in ["a", "b", "c", "A", "", "v"] {
            assert_eq!(doc.elements_by_id(name), expected.get(name).map_or(&[][..], |ids| ids), "id={name:?}");
        }
    }
}

#[test]
fn las_operaciones_hacen_lo_mismo_que_en_chromium() {
    let programs = Json::parse(include_str!("datos/operaciones.json")).unwrap();
    let mut failures = Vec::new();
    let mut steps = 0;
    for (number, program) in programs.as_array().unwrap().iter().enumerate() {
        let mut machine = Machine::new();
        for (index, step) in program.as_array().unwrap().iter().enumerate() {
            let [action, expected] = step.as_array().unwrap() else { panic!("cada paso son dos cosas") };
            let mut got = machine.step(action.as_array().unwrap());
            got.push_str(&machine.mutations());
            machine.check();
            steps += 1;
            let expected = expected.as_str().unwrap();
            if got != expected {
                failures.push(format!(
                    "programa {number}, paso {index}: {action}\n  esperado: {expected:?}\n  obtenido: {got:?}"
                ));
                // A partir de la primera diferencia los árboles ya no coinciden.
                break;
            }
        }
    }
    assert!(steps > 7000 || !failures.is_empty(), "solo se han ejecutado {steps} pasos");
    assert!(
        failures.is_empty(),
        "{} programas fallan\n{}",
        failures.len(),
        failures[..failures.len().min(12)].join("\n")
    );
}
