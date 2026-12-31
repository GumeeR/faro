//! Huecos que se rellenan después: `<?marker name="precio"?>` en su sitio y, más abajo, `<template for="precio">12 €</template>`.
//!
//! Es como un servidor puede mandar la página en el orden en que la va teniendo sin una línea de JavaScript. Todavía no está en la norma;
//! las reglas son las de Chromium. Con `<?start name="…"?>viejo<?end?>` se sustituye lo que hay entre las marcas.

use faro_dom::{NodeId, NodeKind, names};

use super::{Builder, MAX_DEPTH, Place, StartTag};

/// Un hueco que se está rellenando.
#[derive(Debug)]
pub(crate) struct Patch {
    /// La plantilla que lo rellena, en cuanto se crea.
    pub template: Option<NodeId>,
    /// `<?marker?>` o `<?start?>`.
    pub start: NodeId,
    /// `<?end?>`.
    pub end: Option<NodeId>,
}

impl Builder<'_> {
    /// Dónde va el contenido de una `<template for>`: delante de la marca, o entre las dos, una vez vaciado lo que había. Nada si no lleva
    /// `for` o no hay ninguna marca con ese nombre.
    pub(super) fn patch_place(&mut self, tag: &StartTag) -> Option<Place> {
        let name = tag.attr(&names::FOR).filter(|name| !name.is_empty())?;
        let start = self.find_mark(name)?;
        let parent = self.doc.parent(start)?;
        let NodeKind::ProcessingInstruction(mark) = self.doc.kind(start)? else { return None };
        if mark.target == "marker" {
            self.s.patches.push(Patch { template: None, start, end: None });
            return Some(Place { parent, before: Some(start) });
        }
        let end = self.find_end(start);
        let mut next = self.doc.next_sibling(start);
        while let Some(old) = next.filter(|_| next != end) {
            next = self.doc.next_sibling(old);
            self.doc.detach(old);
        }
        self.s.patches.push(Patch { template: None, start, end });
        Some(Place { parent, before: end })
    }

    /// La primera marca con ese nombre dentro del elemento en el que aparece la plantilla. Si es el `<body>`, también cuenta el `<head>`.
    fn find_mark(&mut self, name: &str) -> Option<NodeId> {
        let mut scope = self.place(MAX_DEPTH).parent;
        if self.s.context.is_none()
            && self.s.stack.get(1).is_some_and(|open| open.is_html(&names::BODY) && open.id == scope)
        {
            scope = self.s.stack.get(0)?.id;
        }
        let budget = self.s.search_budget();
        for id in self.doc.descendants(scope) {
            self.s.searched += 1;
            if self.s.searched > budget {
                return None;
            }
            if let Some(NodeKind::ProcessingInstruction(mark)) = self.doc.kind(id) {
                let is_mark = mark.target == "marker" || mark.target == "start";
                if is_mark && pseudo_attribute(&mark.data, "name").is_some_and(|found| found == name) {
                    return Some(id);
                }
            }
        }
        None
    }

    /// El `<?end?>` que corresponde a un `<?start?>`: tienen que ser hermanos.
    fn find_end(&self, start: NodeId) -> Option<NodeId> {
        let mut depth = 0;
        let mut next = self.doc.next_sibling(start);
        while let Some(id) = next {
            if let Some(NodeKind::ProcessingInstruction(mark)) = self.doc.kind(id) {
                match &*mark.target {
                    "start" => depth += 1,
                    "end" if depth == 0 => return Some(id),
                    "end" => depth -= 1,
                    _ => {}
                }
            }
            next = self.doc.next_sibling(id);
        }
        None
    }
}

/// El valor de un atributo dentro de una instrucción de proceso. No los hay de verdad: es texto que se lee con la sintaxis de XML, así que las
/// comillas son obligatorias y un solo error los invalida todos.
fn pseudo_attribute(data: &str, wanted: &str) -> Option<String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut found = None;
    let mut rest = data.trim_start_matches(is_xml_space);
    while !rest.is_empty() {
        let (name, after) = rest.split_once('=')?;
        let name = name.trim_end_matches(is_xml_space);
        let after = after.trim_start_matches(is_xml_space);
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, after) = after[1..].split_once(quote)?;
        if !is_xml_name(name) || seen.contains(&name) || !(after.is_empty() || after.starts_with(is_xml_space)) {
            return None;
        }
        let value = decode(value)?;
        if name == wanted {
            found = Some(value);
        }
        seen.push(name);
        rest = after.trim_start_matches(is_xml_space);
    }
    found
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn is_xml_name(name: &str) -> bool {
    let is_start = |c: char| c.is_alphabetic() || matches!(c, '_' | ':');
    let is_inner = |c: char| c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '\u{b7}');
    name.starts_with(is_start) && name.chars().all(is_inner)
}

/// Resuelve las referencias de XML: las cinco con nombre y las numéricas. Un `&` o un `<` sueltos son un error.
fn decode(value: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = value;
    while let Some((before, after)) = rest.split_once('&') {
        let (name, after) = after.split_once(';')?;
        out.push_str(before);
        out.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let digits = name.strip_prefix('#')?;
                let (digits, radix) = digits.strip_prefix('x').map_or((digits, 10), |hex| (hex, 16));
                char::from_u32(u32::from_str_radix(digits, radix).ok()?).filter(|&c| c != '\0')?
            }
        });
        rest = after;
    }
    out.push_str(rest);
    (!value.contains('<')).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::pseudo_attribute;

    #[test]
    fn los_atributos_de_una_instruccion_siguen_la_sintaxis_de_xml() {
        let name = |data| pseudo_attribute(data, "name");
        assert_eq!(name(r#"name="x""#).as_deref(), Some("x"));
        assert_eq!(name("a = '1'\tname = 'x y'  ").as_deref(), Some("x y"));
        assert_eq!(name(r#"é="1" a:b="2" name="&#120;&amp;&#x41;""#).as_deref(), Some("x&A"));
        for bad in
            ["", "x", "name=x", "name", r#"name="x"#, r#"name="x"b="1""#, r#"name="x" name="y""#, r#"name="a&b""#]
        {
            assert_eq!(name(bad), None, "{bad}");
        }
        for bad in [
            r#"name="a<b""#,
            r#"1="1" name="x""#,
            r#"="1" name="x""#,
            r#"name="x" /"#,
            r#"name="x"?"#,
            r#"name="&eacute;""#,
        ] {
            assert_eq!(name(bad), None, "{bad}");
        }
    }
}
