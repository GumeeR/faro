//! Escribir árboles como HTML y como XML.

use faro_base::Json;
use faro_dom::{Document, NodeId, QualName, ShadowInit};
use faro_html::{Serializer, serialize_xml};

/// Crea un nodo a partir de su descripción: ver `herramientas/html_serializar.mjs`.
fn create(doc: &mut Document, node: &Json) -> NodeId {
    if let Some(text) = node.as_str() {
        return doc.create_text(text);
    }
    let parts = node.as_array().expect("texto o lista");
    let text = |part: &Json| part.as_str().expect("texto").to_owned();
    match parts[0].as_str() {
        Some("comentario") => return doc.create_comment(text(&parts[1])),
        Some("pi") => return doc.create_processing_instruction(text(&parts[1]), text(&parts[2])),
        _ => {}
    }
    let name = QualName::for_element(&text(&parts[0]), &text(&parts[1])).expect("nombre válido");
    let element = doc.create_element(name);
    for attr in parts[2].as_array().expect("atributos") {
        let [space, name, value] = [0, 1, 2].map(|i| text(&attr.as_array().expect("atributo")[i]));
        if space.is_empty() {
            doc.set_attribute(element, &name, value).expect("atributo válido");
        } else {
            doc.set_attr_ns(element, QualName::for_attribute(&space, &name).expect("atributo válido"), value);
        }
    }
    for child in parts[3].as_array().expect("hijos") {
        let child = create(doc, child);
        doc.append_child(element, child).expect("cabe");
    }
    element
}

#[test]
fn arboles_creados_con_guiones_se_escriben_como_en_chromium() {
    let cases = Json::parse(include_str!("datos/serializar.json")).expect("JSON válido");
    let writer = Serializer { scripting: true, ..Serializer::default() };
    for case in cases.as_array().expect("lista") {
        let case = case.as_array().expect("caso");
        let mut doc = Document::new();
        let node = create(&mut doc, &case[0]);
        assert_eq!(Some(&*writer.outer(&doc, node)), case[1].as_str(), "HTML de {}", case[0]);
        assert_eq!(Some(&*serialize_xml(&doc, node)), case[2].as_str(), "XML de {}", case[0]);
    }
}

#[test]
fn las_raices_de_sombra_solo_si_se_piden() {
    // Lo que contesta Chromium a `getHTML` con este mismo árbol.
    let mut doc = Document::new();
    let (outer, open, closed) = (doc.create_element("p"), doc.create_element("div"), doc.create_element("div"));
    let all = ShadowInit { open: true, delegates_focus: true, manual_slots: true, clonable: true, serializable: true };
    let open_root = doc.attach_shadow(open, all).expect("un div puede");
    let closed_root = doc.attach_shadow(closed, ShadowInit::default()).expect("un div puede");
    doc.set_text_content(open, "luz");
    doc.set_text_content(open_root, "a");
    doc.set_text_content(closed_root, "b");
    for host in [open, closed] {
        doc.append_child(outer, host).expect("cabe");
    }
    let open_tag = "<template shadowrootmode=\"open\" shadowrootdelegatesfocus=\"\" shadowrootserializable=\"\" \
                    shadowrootslotassignment=\"manual\" shadowrootclonable=\"\">";
    let html = |serializable_shadow_roots, shadow_roots: &[NodeId]| {
        let shadow_roots = shadow_roots.to_vec();
        Serializer { serializable_shadow_roots, shadow_roots, scripting: true }.inner(&doc, outer)
    };
    assert_eq!(html(false, &[]), "<div>luz</div><div></div>");
    assert_eq!(html(true, &[]), format!("<div>{open_tag}a</template>luz</div><div></div>"));
    let closed_html = "<div><template shadowrootmode=\"closed\">b</template></div>";
    assert_eq!(html(false, &[closed_root]), format!("<div>luz</div>{closed_html}"));
    assert_eq!(html(true, &[closed_root]), format!("<div>{open_tag}a</template>luz</div>{closed_html}"));
}
