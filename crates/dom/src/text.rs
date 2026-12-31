//! El texto de los nodos: leerlo, editarlo con posiciones de JavaScript y juntar trozos.

use crate::document::Document;
use crate::error::{DomError, ErrorKind};
use crate::log::{Mutation, Recording};
use crate::node::{NodeId, NodeKind};

/// Texto. Los métodos de JavaScript cuentan en unidades de UTF-16, y aquí el texto es UTF-8: un sustituto suelto no se puede representar.
/// Si una posición parte en dos un carácter de fuera del plano básico, cada mitad queda como U+FFFD.
impl Document {
    /// El texto de un nodo de texto, de un comentario o de una instrucción de proceso.
    pub fn data(&self, id: NodeId) -> Option<&str> {
        match self.kind(id)? {
            NodeKind::Text(data) | NodeKind::Comment(data) => Some(data),
            NodeKind::ProcessingInstruction(instruction) => Some(&instruction.data),
            _ => None,
        }
    }

    /// Cambia el texto entero. En los nodos que no lo tienen no hace nada.
    pub fn set_data(&mut self, id: NodeId, data: impl Into<String>) {
        self.edit_data(id, |old| *old = data.into());
    }

    /// Añade texto al final.
    pub fn append_data(&mut self, id: NodeId, data: &str) {
        self.edit_data(id, |old| old.push_str(data));
    }

    /// «Insert a character», como lo hace el analizador: pone texto entre los hijos de `parent`, justo antes de `before` o al final. Si ahí ya
    /// acaba un nodo de texto, lo alarga en vez de crear otro.
    ///
    /// Alargar un texto que se acaba de crear o de cambiar no añade nada al registro: quien lo lea lo verá ya entero. Así un párrafo con mil
    /// `&nbsp;` no deja mil copias de lo que decía.
    pub fn insert_text(&mut self, parent: NodeId, before: Option<NodeId>, data: &str) {
        let previous = match before {
            Some(before) => self.previous_sibling(before),
            None => self.last_child(parent),
        };
        let Some(text) = previous.filter(|&id| self.text(id).is_some()) else {
            let Some(owner) = self.owner_document(parent) else { return };
            let text = self.create(owner, NodeKind::Text(data.to_owned()));
            if self.insert_before(parent, text, before).is_err() {
                self.free(text);
            }
            return;
        };
        let is_fresh = match self.log.last() {
            Some(Mutation::Children { added, .. }) => added.contains(&text),
            Some(Mutation::Text { node, .. }) => *node == text,
            _ => false,
        };
        if is_fresh && self.recording != Recording::Off {
            if let NodeKind::Text(old) = &mut self.slot(text).kind {
                old.push_str(data);
            }
            self.version += 1;
        } else {
            self.append_data(text, data);
        }
    }

    /// `node.length` de JavaScript: unidades de UTF-16.
    pub fn data_length(&self, id: NodeId) -> usize {
        self.data(id).map_or(0, utf16_len)
    }

    /// `node.substringData(offset, count)`.
    ///
    /// # Errors
    ///
    /// `IndexSizeError` si `offset` pasa del final.
    pub fn substring_data(&self, id: NodeId, offset: usize, count: usize) -> Result<String, DomError> {
        let data = self.data(id).ok_or_else(not_text)?;
        let (_, from) = split(data, offset).ok_or_else(|| DomError::index_size(offset, utf16_len(data)))?;
        Ok(split(&from, count).map_or(from, |(wanted, _)| wanted))
    }

    /// `node.replaceData(offset, count, with)`. También sirve para insertar (`count` cero) y para borrar (`with` vacío).
    ///
    /// # Errors
    ///
    /// `IndexSizeError` si `offset` pasa del final.
    pub fn replace_data(&mut self, id: NodeId, offset: usize, count: usize, with: &str) -> Result<(), DomError> {
        let data = self.data(id).ok_or_else(not_text)?;
        let (mut result, rest) = split(data, offset).ok_or_else(|| DomError::index_size(offset, utf16_len(data)))?;
        result.push_str(with);
        if let Some((_, after)) = split(&rest, count) {
            result.push_str(&after);
        }
        self.set_data(id, result);
        Ok(())
    }

    /// `text.splitText(offset)`: parte el nodo en dos y devuelve el segundo, ya colocado detrás del primero si este tenía padre.
    ///
    /// # Errors
    ///
    /// `IndexSizeError` si `offset` pasa del final.
    pub fn split_text(&mut self, id: NodeId, offset: usize) -> Result<NodeId, DomError> {
        let data = self.text(id).ok_or_else(not_text)?;
        let (before, after) = split(data, offset).ok_or_else(|| {
            let message = format!("The offset {offset} is larger than the Text node's length.");
            DomError::new(ErrorKind::IndexSize, message)
        })?;
        let (owner, flags) = (self[id].owner, self[id].flags);
        let new = self.create(owner, NodeKind::Text(after));
        self.slot(new).flags.cdata = flags.cdata;
        // La norma inserta primero y recorta después. Los navegadores lo hacen al revés, y `MutationObserver` lo nota.
        self.set_data(id, before);
        if let Some(parent) = self.parent(id) {
            self.insert_before(parent, new, self.next_sibling(id))?;
        }
        Ok(new)
    }

    /// `node.textContent`: el texto de todo lo que cuelga de él, sin comentarios. Nada para un documento o un `<!DOCTYPE>`.
    pub fn text_content(&self, id: NodeId) -> Option<String> {
        match self.kind(id)? {
            NodeKind::Document(_) | NodeKind::Doctype(_) => None,
            NodeKind::Element(_) | NodeKind::Fragment(_) | NodeKind::ShadowRoot(_) => {
                Some(self.descendants(id).filter_map(|node| self.text(node)).collect())
            }
            _ => self.data(id).map(str::to_owned),
        }
    }

    /// Asigna `node.textContent`: cambia los hijos por un solo texto, o por nada si está vacío.
    pub fn set_text_content(&mut self, id: NodeId, text: &str) {
        match self.kind(id) {
            Some(NodeKind::Element(_) | NodeKind::Fragment(_) | NodeKind::ShadowRoot(_)) => {
                let child = (!text.is_empty()).then(|| {
                    let owner = self[id].owner;
                    self.create(owner, NodeKind::Text(text.to_owned()))
                });
                self.replace_all(id, child);
            }
            _ => self.set_data(id, text),
        }
    }

    /// `node.normalize()`: junta los textos contiguos y quita los vacíos. Las secciones CDATA no se tocan.
    pub fn normalize(&mut self, id: NodeId) {
        let is_plain_text = |doc: &Document, id: NodeId| doc.text(id).is_some() && !doc[id].is_cdata();
        let mut next = self.first_child(id);
        while let Some(at) = next {
            if !is_plain_text(self, at) {
                next = self.following(at, id);
                continue;
            }
            if self.data(at) == Some("") {
                next = self.following(at, id);
                self.detach(at);
                continue;
            }
            // La lista se corta en el primer hermano que no sea texto, así que cada nodo se mira una vez.
            let siblings = std::iter::successors(self.next_sibling(at), |&s| self.next_sibling(s));
            let run: Vec<NodeId> = siblings.take_while(|&s| is_plain_text(self, s)).collect();
            let joined: String = run.iter().filter_map(|&s| self.text(s)).collect();
            if !joined.is_empty() {
                self.append_data(at, &joined);
            }
            for sibling in run {
                self.detach(sibling);
            }
            next = self.following(at, id);
        }
    }

    fn edit_data(&mut self, id: NodeId, change: impl FnOnce(&mut String)) {
        let keep_old = self.recording == Recording::WithOldText;
        let Some(node) = self.nodes.get_mut(id.index()).filter(|node| node.generation == id.generation) else { return };
        let data = match &mut node.kind {
            NodeKind::Text(data) | NodeKind::Comment(data) => data,
            NodeKind::ProcessingInstruction(instruction) => &mut instruction.data,
            _ => return,
        };
        let old = keep_old.then(|| data.clone());
        change(data);
        self.version += 1;
        self.record(|| Mutation::Text { node: id, old });
    }
}

fn not_text() -> DomError {
    DomError::not_supported("This node type does not support this method.")
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Parte un texto en una posición contada en UTF-16. Nada si pasa del final.
fn split(text: &str, offset: usize) -> Option<(String, String)> {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        if units == offset {
            return Some((text[..at].to_owned(), text[at..].to_owned()));
        }
        units += c.len_utf16();
        if units > offset {
            // La posición cae entre los dos sustitutos de `c`.
            let rest = &text[at + c.len_utf8()..];
            return Some((format!("{}\u{fffd}", &text[..at]), format!("\u{fffd}{rest}")));
        }
    }
    (units == offset).then(|| (text.to_owned(), String::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partir_cuenta_en_utf16() {
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(split("ñu", 1), pair("ñ", "u"));
        assert_eq!(split("a😀b", 3), pair("a😀", "b"));
        assert_eq!(split("a😀b", 2), pair("a\u{fffd}", "\u{fffd}b"));
        assert_eq!(split("ab", 2), pair("ab", ""));
        assert_eq!(split("ab", 3), None);
        assert_eq!(split("", 0), pair("", ""));
    }

    #[test]
    fn editar_por_posiciones() {
        let mut doc = Document::new();
        let text = doc.create_text("a😀bc");
        assert_eq!(doc.data_length(text), 5);
        assert_eq!(doc.substring_data(text, 1, 2).unwrap(), "😀");
        assert_eq!(doc.substring_data(text, 3, 99).unwrap(), "bc");
        assert_eq!(doc.substring_data(text, 5, 1).unwrap(), "");
        assert_eq!(doc.substring_data(text, 6, 1).unwrap_err().kind, ErrorKind::IndexSize);
        doc.replace_data(text, 1, 2, "ñ").unwrap();
        assert_eq!(doc.data(text), Some("añbc"));
        doc.replace_data(text, 4, 0, "d").unwrap();
        doc.replace_data(text, 0, usize::MAX, "x").unwrap();
        assert_eq!(doc.data(text), Some("x"));
        assert!(doc.replace_data(text, 2, 0, "y").is_err());
    }
}
