//! A qué formulario pertenece cada control.

use crate::document::Document;
use crate::name::Name;
use crate::names;
use crate::namespace::Namespace;
use crate::node::{Element, NodeId};

impl Document {
    /// El `<form>` de un control (`<input>`, `<button>`, `<select>`…). Nada si no tiene o si el elemento no puede tenerlo.
    ///
    /// Lo decide el atributo `form` si lo hay, y si no, el antecesor más cercano. En `<table><form><tr><td><input>` el formulario no puede
    /// contener las filas y queda vacío, pero el analizador recuerda a cuál pertenecía el control: muchas páginas antiguas dependen de ello.
    pub fn form_owner(&self, control: NodeId) -> Option<NodeId> {
        let element = self.element(control)?;
        if is_listed(element) && self.is_connected(control) {
            if let Some(id) = element.attr(&names::FORM) {
                let form = self.element_by_id_in(self.tree_root(control), id)?;
                return self.is_html(form, &names::FORM).then_some(form);
            }
        } else if !is_form_associated(element) {
            return None;
        }
        let ancestor = self.ancestors(control).find(|&id| self.is_html(id, &names::FORM));
        ancestor.or_else(|| {
            let form = *self.parsed_forms.get(&control)?;
            // El vínculo se pierde si alguno de los dos se va a otro árbol.
            (self.is_alive(form) && self.tree_root(form) == self.tree_root(control)).then_some(form)
        })
    }

    /// Asocia un control con un formulario que no lo contiene. Solo lo hace el analizador.
    pub fn associate_form(&mut self, control: NodeId, form: NodeId) {
        if self.element(control).is_some_and(is_form_associated) {
            self.parsed_forms.insert(control, form);
        }
    }
}

fn is_one_of(element: &Element, known: &[Name]) -> bool {
    *element.namespace() == Namespace::Html && known.contains(element.local_name())
}

/// «Listed elements»: los que salen en `form.elements` y admiten el atributo `form`.
pub(crate) fn is_listed(element: &Element) -> bool {
    is_one_of(
        element,
        &[names::BUTTON, names::FIELDSET, names::INPUT, names::OBJECT, names::OUTPUT, names::SELECT, names::TEXTAREA],
    )
}

/// «Form-associated elements»: los anteriores y `<img>`.
fn is_form_associated(element: &Element) -> bool {
    is_listed(element) || is_one_of(element, &[names::IMG])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Attr;

    #[test]
    fn el_formulario_de_un_control() {
        let mut doc = Document::new();
        let root = doc.create_element("body");
        doc.append_child(doc.root(), root).unwrap();
        let add = |doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]| {
            let attrs = attrs.iter().map(|&(name, value)| Attr::new(name, value)).collect();
            let id = doc.create_element_with(name, attrs);
            doc.append_child(parent, id).unwrap();
            id
        };
        let form = add(&mut doc, root, "form", &[("id", "f")]);
        let inside = add(&mut doc, form, "input", &[]);
        let outside = add(&mut doc, root, "button", &[("form", "f")]);
        let lost = add(&mut doc, form, "input", &[("form", "nadie")]);
        let plain = add(&mut doc, form, "p", &[]);
        let parsed = add(&mut doc, root, "select", &[]);
        assert_eq!((doc.form_owner(inside), doc.form_owner(outside)), (Some(form), Some(form)));
        assert_eq!((doc.form_owner(lost), doc.form_owner(plain), doc.form_owner(parsed)), (None, None, None));

        doc.associate_form(parsed, form);
        assert_eq!(doc.form_owner(parsed), Some(form));
        doc.detach(parsed);
        assert_eq!(doc.form_owner(parsed), None);
        doc.append_child(root, parsed).unwrap();
        doc.free(form);
        assert_eq!(doc.form_owner(parsed), None);
    }
}
