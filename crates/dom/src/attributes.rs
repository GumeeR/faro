//! Leer y cambiar atributos.

use std::borrow::Cow;

use crate::document::Document;
use crate::error::DomError;
use crate::ids::Key;
use crate::log::Mutation;
use crate::name::Name;
use crate::names;
use crate::namespace::{Namespace, QualName};
use crate::node::{Attr, DocumentKind, Element, Meaning, NodeId};
use crate::validate;

/// Atributos. Hay dos juegos: `attr` y `set_attr` son para el código de Rust y buscan por nombre local; `get_attribute` y los demás
/// siguen las reglas de los métodos de JavaScript, que buscan por nombre cualificado y en HTML no distinguen mayúsculas.
impl Document {
    /// Valor del atributo sin espacio de nombres llamado así. Es la forma barata: compara enteros.
    pub fn attr(&self, id: NodeId, name: &Name) -> Option<&str> {
        self.element(id)?.attr(name)
    }

    /// Pone o cambia un atributo sin espacio de nombres. No comprueba el nombre. Si `id` no es un elemento no hace nada.
    pub fn set_attr(&mut self, id: NodeId, name: impl Into<Name>, value: impl Into<String>) {
        let name = name.into();
        let at = self.position(id, |attr| attr.is_plain(&name));
        self.write(id, at, QualName::plain(name), value.into());
    }

    /// Pone el atributo `style` y guarda con él lo que quiere decir, para quien lo entienda. Hace falta porque su texto lleva los números redondeados,
    /// igual que en Chromium, y leyéndolo saldrían otras medidas. Se olvida en cuanto cambia el texto, y las copias del elemento también lo llevan.
    pub fn set_style(&mut self, id: NodeId, text: impl Into<String>, meaning: Meaning) {
        self.set_attr(id, names::STYLE, text);
        if let Some(element) = self.element_mut(id) {
            element.style = Some(meaning);
        }
    }

    /// Quita un atributo sin espacio de nombres y devuelve lo que valía.
    pub fn remove_attr(&mut self, id: NodeId, name: &Name) -> Option<String> {
        let at = self.position(id, |attr| attr.is_plain(name))?;
        self.erase(id, at)
    }

    /// `element.getAttribute(name)`.
    pub fn get_attribute(&self, id: NodeId, name: &str) -> Option<&str> {
        let name = self.attribute_key(id, name);
        self.element(id)?.attrs.iter().find(|attr| attr.is_qualified(&name)).map(|attr| &*attr.value)
    }

    /// `element.setAttribute(name, value)`.
    ///
    /// # Errors
    ///
    /// `InvalidCharacterError` si el nombre no vale.
    pub fn set_attribute(&mut self, id: NodeId, name: &str, value: impl Into<String>) -> Result<(), DomError> {
        check_attribute_name(name)?;
        let name = self.attribute_key(id, name);
        let at = self.position(id, |attr| attr.is_qualified(&name));
        self.write(id, at, QualName::plain(&*name), value.into());
        Ok(())
    }

    /// `element.removeAttribute(name)`. Dice si estaba.
    pub fn remove_attribute(&mut self, id: NodeId, name: &str) -> bool {
        let name = self.attribute_key(id, name);
        let at = self.position(id, |attr| attr.is_qualified(&name));
        at.and_then(|at| self.erase(id, at)).is_some()
    }

    /// `element.toggleAttribute(name, force)`. Dice si al final está puesto.
    ///
    /// # Errors
    ///
    /// `InvalidCharacterError` si el nombre no vale.
    pub fn toggle_attribute(&mut self, id: NodeId, name: &str, force: Option<bool>) -> Result<bool, DomError> {
        check_attribute_name(name)?;
        let is_set = self.get_attribute(id, name).is_some();
        let wanted = force.unwrap_or(!is_set);
        if wanted && !is_set {
            self.set_attribute(id, name, "")?;
        } else if !wanted && is_set {
            self.remove_attribute(id, name);
        }
        Ok(wanted)
    }

    /// `element.getAttributeNS(namespace, local)`.
    pub fn attr_ns(&self, id: NodeId, namespace: &Namespace, local: &str) -> Option<&str> {
        self.element(id)?.attr_ns(namespace, local)
    }

    /// `element.setAttributeNS(namespace, qualified, value)`, con el nombre ya comprobado por [`QualName::for_attribute`]. Si el atributo
    /// existe conserva su prefijo.
    pub fn set_attr_ns(&mut self, id: NodeId, name: QualName, value: impl Into<String>) {
        let at = self.position(id, |attr| attr.is(&name.namespace, &name.local));
        self.write(id, at, name, value.into());
    }

    /// `element.removeAttributeNS(namespace, local)`. Dice si estaba.
    pub fn remove_attr_ns(&mut self, id: NodeId, namespace: &Namespace, local: &str) -> bool {
        let at = self.position(id, |attr| attr.is(namespace, local));
        at.and_then(|at| self.erase(id, at)).is_some()
    }

    /// En un elemento de HTML de un documento HTML, los nombres se buscan en minúsculas.
    fn attribute_key<'a>(&self, id: NodeId, name: &'a str) -> Cow<'a, str> {
        let ignores_case = name.bytes().any(|b| b.is_ascii_uppercase())
            && self.get(id).is_some_and(|node| {
                node.as_element().is_some_and(|e| *e.namespace() == Namespace::Html)
                    && self.document_info(node.owner).kind == DocumentKind::Html
            });
        if ignores_case { Cow::Owned(name.to_ascii_lowercase()) } else { Cow::Borrowed(name) }
    }

    fn position(&self, id: NodeId, wanted: impl Fn(&Attr) -> bool) -> Option<usize> {
        self.element(id)?.attrs.iter().position(wanted)
    }

    /// Cambia el atributo que está en `at`, o añade uno nuevo si no se da.
    fn write(&mut self, id: NodeId, at: Option<usize>, name: QualName, value: String) {
        match at {
            Some(at) => {
                let Some(name) = self.element(id).map(|element| element.attrs[at].name()) else { return };
                self.edit(id, &name, |attrs| Some(std::mem::replace(&mut attrs[at].value, value)));
            }
            None => {
                self.edit(id, &name, |attrs| {
                    attrs.push(Attr::with_name(name.clone(), value));
                    None
                });
            }
        }
    }

    fn erase(&mut self, id: NodeId, at: usize) -> Option<String> {
        let name = self.element(id)?.attrs[at].name();
        self.edit(id, &name, |attrs| Some(attrs.remove(at).value))
    }

    /// Todo cambio de un atributo acaba aquí: mantiene al día las clases y los índices y lo anota. `change` devuelve lo que valía.
    fn edit(
        &mut self,
        id: NodeId,
        name: &QualName,
        change: impl FnOnce(&mut Vec<Attr>) -> Option<String>,
    ) -> Option<String> {
        self.element(id)?;
        self.version += 1;
        let is_plain = name.namespace == Namespace::None;
        // El nombre de una imagen decide también si cuenta su `id`: se miran todos.
        let changes_index = is_plain && Key::depends_on(&name.local) && self.is_indexed(id);
        let read = |element: &Element| Key::ALL.map(|key| key.read(element).map(str::to_owned));
        let before = self.element(id).filter(|_| changes_index).map(read);
        let element = self.element_mut(id)?;
        let old = change(&mut element.attrs);
        if is_plain && name.local == names::CLASS {
            element.split_classes();
        } else if is_plain && name.local == names::STYLE {
            // Volver a escribir lo que ya ponía no cambia nada.
            element.style = element.style.take().filter(|_| old.as_deref() == element.attr(&names::STYLE));
        } else if is_plain && name.local == names::ASYNC && (old.is_some() || element.attr(&names::ASYNC).is_some()) {
            element.force_async = false;
        }
        if let (Some(before), Some(after)) = (before, self.element(id).map(read)) {
            let pairs = Key::ALL.into_iter().zip(before.into_iter().zip(after));
            for (key, (before, after)) in pairs.filter(|(_, (before, after))| before != after) {
                if let Some(before) = before {
                    self.drop_from_index(id, key, &before);
                }
                if after.is_some() {
                    self.add_to_index(id, key);
                }
            }
        }
        self.record(|| Mutation::Attribute {
            element: id,
            namespace: name.namespace.clone(),
            name: name.local.clone(),
            old: old.clone(),
        });
        old
    }
}

fn check_attribute_name(name: &str) -> Result<(), DomError> {
    if validate::is_attribute_name(name) {
        return Ok(());
    }
    Err(DomError::invalid_character(format!("'{name}' is not a valid attribute name.")))
}
