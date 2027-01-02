//! La vida de los nodos en la arena: liberarlos, llevarlos de un documento a otro y saber qué ha cambiado.

use std::cmp::Ordering;

use faro_base::rng;
use faro_dom::{
    Attr, Document, DocumentKind, Element, ErrorKind, Mutation, NodeId, NodeKind, Recording, ShadowInit, names,
};

/// `<ul id=lista><li>0<li>1…</ul>` colgado del documento.
fn list(items: usize) -> (Document, NodeId) {
    let mut doc = Document::new();
    let list = doc.create_element_with(names::UL, vec![Attr::new(names::ID, "lista")]);
    doc.append_child(doc.root(), list).expect("cabe");
    for i in 0..items {
        let item = doc.create_element(names::LI);
        doc.append_child(list, item).expect("cabe");
        doc.set_text_content(item, &i.to_string());
    }
    (doc, list)
}

#[test]
fn se_puede_mandar_a_otro_hilo() {
    fn check<T: Send + Sync>() {}
    check::<Document>();
    check::<Mutation>();
}

#[test]
fn un_nodo_liberado_no_se_confunde_con_el_que_ocupa_su_hueco() {
    let (mut doc, list) = list(3);
    let first = doc.first_child(list).expect("hay tres");
    let text = doc.first_child(first).expect("tiene texto");
    let before = doc.len();
    doc.free(first);
    assert_eq!(doc.len(), before - 2);
    assert!(!doc.is_alive(first) && !doc.is_alive(text));

    let reused = [doc.create_text("a"), doc.create_text("b")];
    assert!(reused.iter().any(|id| id.index() == first.index()), "el hueco se aprovecha");
    assert!(!reused.contains(&first) && !reused.contains(&text));

    // Consultar el antiguo no falla: no hay nada.
    assert!(doc.get(first).is_none() && doc.element(first).is_none() && doc.parent(first).is_none());
    assert_eq!(doc.children(first).count(), 0);
    assert_eq!(doc.append_child(list, first).expect_err("ya no existe").kind, ErrorKind::NotFound);
    doc.set_attr(first, names::CLASS, "x");
    doc.detach(first);
    doc.free(first);
    assert_eq!(doc.children(list).count(), 2);
}

#[test]
fn liberar_se_lleva_la_sombra_y_el_contenido_de_las_plantillas() {
    let mut doc = Document::new();
    let host = doc.create_element(names::DIV);
    let shadow = doc.attach_shadow(host, ShadowInit::default()).expect("un div puede");
    let template = doc.create_element(names::TEMPLATE);
    doc.append_child(shadow, template).expect("cabe");
    let contents = doc.element(template).and_then(|e| e.template_contents()).expect("es una plantilla");
    let inner = doc.create_element(names::P);
    doc.append_child(contents, inner).expect("cabe");
    doc.free(host);
    for id in [host, shadow, template, contents, inner] {
        assert!(!doc.is_alive(id));
    }
    doc.free(doc.root());
    assert!(doc.is_alive(doc.root()), "el documento principal no se libera");
}

#[test]
fn la_basura_es_lo_que_nadie_guarda() {
    let (mut doc, list) = list(10);
    let children: Vec<NodeId> = doc.children(list).collect();
    // Del primero se guarda solo el texto: basta para que se quede entero. Del segundo no guarda nadie nada.
    let kept_text = doc.first_child(children[0]).expect("tiene texto");
    doc.detach(children[0]);
    doc.detach(children[1]);
    let other = doc.create_document(DocumentKind::Html);
    let alien = doc.create_element(names::P);
    doc.append_child(other, alien).expect("cabe");
    assert_eq!(doc.collect_garbage(|id| id == kept_text || id == alien).len(), 2);
    assert!(doc.is_alive(children[0]) && !doc.is_alive(children[1]) && doc.is_alive(other));
    assert_eq!(doc.collect_garbage(|_| false).len(), 4);
    assert_eq!(doc.children(list).count(), 8);
}

#[test]
fn de_que_arbol_suelto_es_cada_nodo() {
    let (mut doc, list) = list(2);
    let child = doc.first_child(list).expect("tiene");
    let template = doc.create_element(names::TEMPLATE);
    let contents = doc.element(template).and_then(Element::template_contents).expect("es una plantilla");
    let inside = doc.create_element(names::P);
    doc.append_child(contents, inside).expect("cabe");
    let other = doc.create_document(DocumentKind::Html);
    let alien = doc.create_element(names::P);
    doc.append_child(other, alien).expect("cabe");
    doc.detach(alien);
    let mut trees = doc.trees();
    assert_eq!([child, doc.root()].map(|id| trees.loose_root(id)), [None, None]);
    assert_eq!([template, contents, inside].map(|id| trees.loose_root(id)), [Some(template); 3]);
    assert_eq!(trees.carried(template).count(), 0, "el suyo es el principal");
    // Sigue siendo del otro documento, y desde él se llega. Al revés no.
    assert_eq!((trees.loose_root(alien), trees.carried(alien).collect::<Vec<_>>()), (Some(alien), vec![other]));
    assert_eq!(trees.carried(other).count(), 0);
    assert_eq!(doc.collect_garbage(|id| id == alien), [template, contents, inside]);
    assert_eq!(doc.collect_garbage(|id| id == other), [alien]);
    doc.append_child(list, child).expect("cabe");
    let template = doc.create_element(names::TEMPLATE);
    doc.append_child(list, template).expect("cabe");
    let contents = doc.element(template).and_then(Element::template_contents).expect("es una plantilla");
    let owner = doc.owner_document(contents).expect("tiene");
    let mut trees = doc.trees();
    assert_eq!([contents, owner].map(|id| trees.loose_root(id)), [None, None], "va con la página");
}

#[test]
fn importar_copia_y_adoptar_mueve() {
    let (source, list) = list(2);
    let mut target = Document::new();
    let copy = target.import_node(&source, list, true).expect("se puede");
    assert_eq!(target.outline(copy), source.outline(list));
    assert_eq!(target.owner_document(copy), Some(target.root()));
    assert_eq!(target.element_by_id("lista"), None, "está suelta");
    target.append_child(target.root(), copy).expect("cabe");
    assert_eq!(target.element_by_id("lista"), Some(copy));

    // Dentro de una arena no hace falta copiar.
    let other = target.create_document(DocumentKind::Html);
    target.append_child(other, copy).expect("cabe");
    assert_eq!(target.element_by_id("lista"), None);
    assert_eq!(target.element_by_id_in(other, "lista"), Some(copy));
    assert!(target.descendants(other).all(|id| target.owner_document(id) == Some(other)));
    assert!(target.is_equal_node(copy, copy) && target.children(target.root()).next().is_none());
}

#[test]
fn el_registro_cuenta_lo_que_ha_cambiado() {
    let (mut doc, list) = list(1);
    assert!(doc.mutations().is_empty(), "sin pedirlo no se anota nada");
    doc.set_recording(Recording::WithOldText);
    let item = doc.first_child(list).expect("hay uno");
    let text = doc.first_child(item).expect("tiene texto");
    doc.set_attr(item, names::CLASS, "a");
    doc.set_attr(item, names::CLASS, "b");
    doc.set_data(text, "otro");
    doc.detach(item);
    let attribute = |old: Option<&str>| Mutation::Attribute {
        element: item,
        namespace: faro_dom::Namespace::None,
        name: names::CLASS,
        old: old.map(str::to_owned),
    };
    assert_eq!(
        doc.take_mutations(),
        [
            attribute(None),
            attribute(Some("a")),
            Mutation::Text { node: text, old: Some("0".into()) },
            Mutation::Children { parent: list, added: vec![], removed: vec![item], previous: None, next: None },
        ]
    );
    assert!(doc.take_mutations().is_empty());

    // Un texto que llega a trozos es un solo cambio.
    for piece in ["uno", " ", "dos"] {
        doc.insert_text(list, None, piece);
    }
    let whole = doc.last_child(list).expect("el texto");
    assert_eq!(doc.text(whole), Some("uno dos"));
    assert_eq!(doc.take_mutations().len(), 1);
    doc.insert_text(list, None, "!");
    assert_eq!(doc.take_mutations(), [Mutation::Text { node: whole, old: Some("uno dos".into()) }]);
}

#[test]
fn los_indices_y_el_orden_se_mantienen_al_mover() {
    rng::check("id", 200, |rng| {
        let mut doc = Document::new();
        let top = doc.create_element(names::DIV);
        doc.append_child(doc.root(), top).expect("cabe");
        let mut nodes = vec![top];
        doc.watch_shown();
        let mut shown = [false; 2];
        for _ in 0..60 {
            let tag =
                rng.pick(&[names::P, names::FORM, names::IMG, names::OBJECT, names::IFRAME, names::INPUT]).clone();
            let node = if rng.chance(0.5) { doc.create_element(tag) } else { *rng.pick(&nodes) };
            let parent = *rng.pick(&nodes);
            let before = doc.first_child(parent).filter(|_| rng.chance(0.5));
            // Muchas no caben (un nodo dentro de sí mismo), y entonces no debe cambiar nada.
            let _ = doc.insert_before(parent, node, before);
            for attribute in [names::ID, names::NAME, names::FORM] {
                if rng.chance(if attribute == names::FORM { 0.1 } else { 0.4 }) {
                    doc.set_attr(node, attribute, *rng.pick(&["a", "b", ""]));
                }
            }
            if rng.chance(0.1) && node != top {
                doc.detach(node);
            }
            nodes.push(node);
            let in_order: Vec<NodeId> = doc.descendants(doc.root()).collect();
            for id in ["a", "b"] {
                let expected: Vec<NodeId> =
                    in_order.iter().copied().filter(|&n| doc.element(n).is_some_and(|e| e.id() == Some(id))).collect();
                assert_eq!(doc.elements_by_id(id), expected, "{}", doc.outline(top));
                // Por su `name` solo se llega a unos pocos: un `<p>` no es de esos.
                let tags = [names::FORM, names::IMG, names::OBJECT];
                let is_named =
                    |n: &NodeId| tags.iter().any(|t| doc.is_html(*n, t)) && doc.attr(*n, &names::NAME) == Some(id);
                let is_expected = |n: &NodeId| expected.contains(n) || is_named(n);
                let expected: Vec<NodeId> = in_order.iter().copied().filter(is_expected).collect();
                assert_eq!(doc.elements_named(id), expected, "{}", doc.outline(top));
                // Desde `document` también cuentan los marcos, y por su `id` menos.
                let is_shown = |n: &NodeId| {
                    let (own, name) = (doc.element(*n).and_then(Element::id), doc.attr(*n, &names::NAME).unwrap_or(""));
                    let by_id = doc.is_html(*n, &names::OBJECT) || doc.is_html(*n, &names::IMG) && !name.is_empty();
                    is_named(n) || doc.is_html(*n, &names::IFRAME) && name == id || by_id && own == Some(id)
                };
                let expected: Vec<NodeId> = in_order.iter().copied().filter(is_shown).collect();
                assert_eq!(doc.elements_shown_as(id), expected, "{}", doc.outline(top));
                assert_eq!(doc.is_shown(id), !expected.is_empty());
                // Y desde un formulario, los suyos.
                for form in nodes.iter().copied().filter(|form| doc.is_html(*form, &names::FORM)) {
                    let has_name = |n: &NodeId| [names::ID, names::NAME].iter().any(|a| doc.attr(*n, a) == Some(id));
                    let is_part = |n: &NodeId| doc.form_owner(*n) == Some(form) && has_name(n);
                    let expected: Vec<NodeId> = in_order.iter().copied().filter(is_part).collect();
                    let wanted = doc.is_connected(form).then_some(expected);
                    assert_eq!(doc.form_parts_named(form, id), wanted, "{}", doc.outline(top));
                }
            }
            assert!(doc.elements_named("").is_empty() && doc.elements_shown_as("").is_empty());
            // Todo el que aparece o desaparece se cuenta.
            let changes = doc.take_shown_changes();
            for (id, was) in ["a", "b"].iter().zip(&mut shown) {
                let is = doc.is_shown(id);
                assert!(std::mem::replace(was, is) == is || changes.iter().any(|name| &**name == *id));
            }
            for pair in in_order.windows(2) {
                assert_eq!(doc.document_order(pair[0], pair[1]), Some(Ordering::Less));
                assert_eq!(doc.following(pair[0], doc.root()), Some(pair[1]));
                assert_eq!(doc.preceding(pair[1], doc.root()), Some(pair[0]));
            }
        }
    });
}

#[test]
fn un_arbol_muy_hondo_no_desborda_la_pila() {
    let mut doc = Document::new();
    let top = doc.create_element(names::DIV);
    let mut deepest = top;
    for _ in 0..100_000 {
        let child = doc.create_element(names::DIV);
        doc.append_child(deepest, child).expect("cabe");
        deepest = child;
    }
    doc.append_child(doc.root(), top).expect("cabe");
    assert!(doc.is_connected(deepest) && doc.contains(top, deepest));
    let copy = doc.clone_node(top, true).expect("se puede");
    assert!(doc.is_equal_node(top, copy));
    assert_eq!(doc.text_content(top).as_deref(), Some(""));
    doc.normalize(top);
    assert_eq!(doc.append_child(deepest, top).expect_err("se contendría").kind, ErrorKind::HierarchyRequest);
    doc.free(copy);
    doc.free(top);
    assert_eq!(doc.len(), 1);
}

#[test]
fn los_hijos_se_recorren_por_los_dos_extremos() {
    let (doc, list) = list(5);
    let forwards: Vec<NodeId> = doc.children(list).collect();
    let mut backwards: Vec<NodeId> = doc.children(list).rev().collect();
    backwards.reverse();
    assert_eq!(forwards, backwards);
    let mut both = doc.children(list);
    assert_eq!((both.next(), both.next_back(), both.next()), (Some(forwards[0]), Some(forwards[4]), Some(forwards[1])));
    assert_eq!((both.next(), both.next(), both.next_back()), (Some(forwards[2]), Some(forwards[3]), None));
    assert!(forwards.iter().all(|&id| matches!(doc.kind(id), Some(NodeKind::Element(_)))));
}

/// Buscar la raíz de cada nodo subiendo desde él sería recorrer cincuenta mil niveles cincuenta mil veces.
#[test]
fn recoger_un_arbol_hondo_no_tarda() {
    let mut doc = Document::new();
    let top = doc.create_element(names::DIV);
    let mut last = top;
    for _ in 0..50_000 {
        let next = doc.create_element(names::DIV);
        doc.append_child(last, next).expect("cabe");
        last = next;
    }
    let start = std::time::Instant::now();
    // Quien pregunta los tiene a todos, como una página que ha guardado cada uno en una variable.
    assert_eq!(doc.collect_garbage(|_| true).len(), 0);
    assert_eq!(doc.collect_garbage(|id| id == last).len(), 0, "con el último basta para que se quede entero");
    assert_eq!(doc.collect_garbage(|_| false).len(), 50_001);
    assert!(!doc.is_alive(top));
    assert!(start.elapsed().as_secs() < 5, "ha tardado {:?}", start.elapsed());
}
