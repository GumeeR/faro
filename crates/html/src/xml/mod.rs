//! Analizador de XML: para los archivos SVG, XHTML y lo que se pida con `DOMParser` y `XMLHttpRequest`.
//!
//! Sigue XML 1.0 y «Namespaces in XML», sin validar. Al contrario que en HTML, cualquier error acaba con el documento.
//!
//! - [`cursor`]: leer nombres, comillas y espacios.
//! - [`dtd`]: lo que hay entre `<!DOCTYPE` y el elemento raíz, con las entidades que declara.
//! - Este archivo: elementos, atributos, espacios de nombres y texto.

mod cursor;
mod dtd;

use std::fmt;
use std::rc::Rc;

use faro_dom::{Attr, Doctype, Document, DocumentKind, Name, Namespace, NodeId, QualName, names};

use cursor::{Cursor, is_xml_char};
use dtd::{Declarations, Entity};

/// Por qué un texto no es XML bien formado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlError {
    /// Línea en la que se ha visto, desde 1.
    pub line: usize,
    /// Carácter dentro de la línea, desde 1.
    pub column: usize,
    /// Qué pasa.
    pub message: String,
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "línea {}, columna {}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for XmlError {}

/// Un error sin saber aún en qué línea está.
type Outcome<T> = Result<T, String>;

/// Elementos que puede haber unos dentro de otros, los mismos que en HTML. Aplanar un documento XML cambiaría lo que dice, así que más es un
/// error.
const MAX_DEPTH: usize = 512;
/// Entidades dentro de entidades.
const MAX_NESTED_ENTITIES: usize = 20;
/// Cuánto texto pueden dar las entidades, además de lo que ocupe el archivo. Sin tope, unas líneas bastan para pedir gigas.
const MAX_EXPANSION: usize = 1 << 20;

/// Analiza un documento XML. Los guiones que tenga no se ejecutan ni detienen el análisis: quien lo cargue los encontrará en el árbol.
///
/// Las entidades que declara el propio documento valen; lo que habría que ir a buscar fuera no se lee.
///
/// ```
/// use faro_html::parse_xml;
/// use faro_dom::names;
///
/// let doc = parse_xml("<svg xmlns='http://www.w3.org/2000/svg'><path d='M0 0h9'/></svg>")?;
/// let svg = doc.document_element(doc.root()).unwrap();
/// assert!(doc.element(svg).unwrap().is_svg(&names::SVG));
///
/// let error = parse_xml("<a>\n<b></a>").unwrap_err();
/// assert_eq!((error.line, error.column), (2, 4));
/// # Ok::<(), faro_html::XmlError>(())
/// ```
///
/// # Errors
///
/// [`XmlError`] si no está bien formado, o si anida o expande más de lo razonable.
pub fn parse_xml(xml: &str) -> Result<Document, XmlError> {
    let (document, error) = read_xml(xml);
    error.map_or(Ok(document), Err)
}

/// Lo mismo, sin perder lo que había antes del error, si lo hay.
///
/// ```
/// let (doc, error) = faro_html::read_xml("<a><b id='c'/><d></a>");
/// assert!(error.is_some());
/// assert!(doc.element_by_id("c").is_some());
/// ```
pub fn read_xml(xml: &str) -> (Document, Option<XmlError>) {
    let normalized;
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let text = if xml.contains('\r') {
        normalized = xml.replace("\r\n", "\n").replace('\r', "\n");
        &normalized
    } else {
        xml
    };
    let mut cursor = Cursor::new(text);
    let mut parser = Parser {
        doc: Document::with_kind(DocumentKind::Xml),
        open: Vec::new(),
        bindings: vec![("xml".into(), Namespace::Xml)],
        declarations: Declarations::default(),
        expanded: 0,
        budget: MAX_EXPANSION + 10 * text.len(),
    };
    let error = parser.document(&mut cursor).err().map(|message| {
        let read = &text[..cursor.at()];
        let line_start = read.rfind('\n').map_or(0, |at| at + 1);
        let line = read.matches('\n').count() + 1;
        XmlError { line, column: read[line_start..].chars().count() + 1, message }
    });
    (parser.doc, error)
}

struct Parser {
    doc: Document,
    open: Vec<Open>,
    /// Los prefijos declarados hasta aquí. El de `xmlns="…"` es la cadena vacía. Si uno se repite, vale el último.
    bindings: Vec<(String, Namespace)>,
    declarations: Declarations,
    /// Bytes que han salido de entidades, y cuántos pueden salir.
    expanded: usize,
    budget: usize,
}

/// Un elemento que falta por cerrar.
struct Open {
    /// Dónde van sus hijos: en él, o en su contenido si es una `<template>`.
    inside: NodeId,
    /// Su nombre como está escrito.
    name: String,
    /// Cuántos prefijos había declarados fuera de él.
    outer_bindings: usize,
}

impl Parser {
    fn document(&mut self, cursor: &mut Cursor) -> Outcome<()> {
        xml_declaration(cursor)?;
        self.misc(cursor)?;
        if cursor.eat("<!DOCTYPE") {
            self.doctype(cursor)?;
            self.misc(cursor)?;
        }
        if !cursor.rest().starts_with('<') {
            return Err("falta el elemento raíz".into());
        }
        self.start_tag(cursor)?;
        if !self.open.is_empty() {
            self.content(cursor, 0, 0)?;
        }
        self.misc(cursor)?;
        if cursor.rest().is_empty() { Ok(()) } else { Err("sobra algo detrás del elemento raíz".into()) }
    }

    /// Lo que puede haber fuera del elemento raíz: espacios, comentarios e instrucciones.
    fn misc(&mut self, cursor: &mut Cursor) -> Outcome<()> {
        loop {
            cursor.skip_spaces();
            if !self.comment_or_instruction(cursor)? {
                return Ok(());
            }
        }
    }

    /// Lee un comentario o una instrucción de proceso, si es lo que viene.
    fn comment_or_instruction(&mut self, cursor: &mut Cursor) -> Outcome<bool> {
        let node = if cursor.eat("<!--") {
            let data = cursor.until("--").ok_or("comentario sin cerrar")?;
            if !cursor.eat(">") {
                return Err("un comentario no puede contener --".into());
            }
            check_chars(data)?;
            self.doc.create_comment(data)
        } else if cursor.eat("<?") {
            let target = cursor.name().filter(|name| !name.contains(':')).ok_or("instrucción de proceso sin nombre")?;
            if target.eq_ignore_ascii_case("xml") {
                return Err("la declaración <?xml?> solo puede ir al principio".into());
            }
            let has_space = cursor.skip_spaces();
            let data = cursor.until("?>").ok_or("instrucción de proceso sin cerrar")?;
            if !has_space && !data.is_empty() {
                return Err("falta un espacio en la instrucción de proceso".into());
            }
            check_chars(data)?;
            self.doc.create_processing_instruction(target, data)
        } else {
            return Ok(false);
        };
        self.append(node);
        Ok(true)
    }

    fn doctype(&mut self, cursor: &mut Cursor) -> Outcome<()> {
        cursor.need_spaces()?;
        let name = cursor.name().ok_or("falta el nombre en <!DOCTYPE>")?;
        let has_space = cursor.skip_spaces();
        let (public_id, system_id) = if has_space { cursor.external_id()? } else { None }.unwrap_or_default();
        self.declarations.knows_html_entities = dtd::is_xhtml(&public_id);
        let doctype = self.doc.create_doctype(Doctype { name: name.into(), public_id, system_id });
        self.append(doctype);
        cursor.skip_spaces();
        if cursor.eat("[") {
            loop {
                cursor.skip_spaces();
                if cursor.eat("]") {
                    break;
                }
                // Los comentarios de aquí dentro acaban en el documento, como en los navegadores.
                if !self.comment_or_instruction(cursor)? {
                    self.declarations.read(cursor)?;
                }
            }
            cursor.skip_spaces();
        }
        if cursor.eat(">") { Ok(()) } else { Err("<!DOCTYPE> sin cerrar".into()) }
    }

    /// Lo que hay dentro de un elemento, hasta que se cierra el que hacía `base + 1` o se acaba el texto de una entidad.
    fn content(&mut self, cursor: &mut Cursor, base: usize, nested: usize) -> Outcome<()> {
        let is_entity = nested > 0;
        loop {
            let rest = cursor.rest();
            let end = rest.find(['<', '&']).unwrap_or(rest.len());
            if end > 0 {
                let text = cursor.take(end);
                if text.contains("]]>") {
                    return Err("]]> no puede aparecer en el texto".into());
                }
                check_chars(text)?;
                self.text(text);
            }
            if cursor.rest().is_empty() {
                return if self.open.len() == base && is_entity {
                    Ok(())
                } else {
                    let name = self.open.last().map_or("", |open| &open.name);
                    Err(format!("falta </{name}>"))
                };
            }
            if cursor.eat("&") {
                self.reference(cursor, nested)?;
            } else if cursor.rest().starts_with("</") {
                if self.open.len() == base {
                    return Err("una entidad no puede cerrar un elemento de fuera".into());
                }
                self.end_tag(cursor)?;
                if self.open.len() == base && !is_entity {
                    return Ok(());
                }
            } else if cursor.eat("<![CDATA[") {
                let data = cursor.until("]]>").ok_or("sección CDATA sin cerrar")?;
                check_chars(data)?;
                let node = self.doc.create_cdata(data);
                self.append(node);
            } else if !self.comment_or_instruction(cursor)? {
                self.start_tag(cursor)?;
            }
        }
    }

    /// Una referencia dentro del texto. El `&` ya se ha leído.
    fn reference(&mut self, cursor: &mut Cursor, nested: usize) -> Outcome<()> {
        if let Some(c) = cursor.character_reference()? {
            self.text(c.encode_utf8(&mut [0; 4]));
            return Ok(());
        }
        let name = cursor.entity_name()?;
        match self.declarations.entity(name)? {
            Entity::Char(text) => self.text(text),
            Entity::External | Entity::Unknown => {}
            Entity::Internal(value) => {
                self.expand(value.len(), nested)?;
                self.content(&mut Cursor::new(&value), self.open.len(), nested + 1)
                    .map_err(|e| format!("en &{name};: {e}"))?;
            }
        }
        Ok(())
    }

    /// Cuenta lo que ocupa una entidad antes de leerla.
    fn expand(&mut self, bytes: usize, nested: usize) -> Outcome<()> {
        // El más vacío de los valores también cuesta.
        self.expanded += bytes + 16;
        if nested >= MAX_NESTED_ENTITIES {
            Err("hay demasiadas entidades unas dentro de otras".into())
        } else if self.expanded > self.budget {
            Err("las entidades ocupan demasiado".into())
        } else {
            Ok(())
        }
    }

    fn start_tag(&mut self, cursor: &mut Cursor) -> Outcome<()> {
        if !cursor.eat("<") {
            return Err("se esperaba una etiqueta".into());
        }
        let name = cursor.name().ok_or("< sin un nombre detrás")?;
        if self.open.len() >= MAX_DEPTH {
            return Err(format!("más de {MAX_DEPTH} elementos anidados"));
        }
        let mut attrs: Vec<(String, String)> = Vec::new();
        let is_empty = loop {
            let has_space = cursor.skip_spaces();
            if cursor.eat("/>") {
                break true;
            } else if cursor.eat(">") {
                break false;
            }
            let attr =
                cursor.name().filter(|_| has_space).ok_or_else(|| format!("la etiqueta <{name}> está mal escrita"))?;
            cursor.skip_spaces();
            if !cursor.eat("=") {
                return Err(format!("el atributo {attr} no tiene valor"));
            }
            cursor.skip_spaces();
            let raw = cursor.quoted().ok_or_else(|| format!("el valor de {attr} no está entre comillas"))?;
            let mut value = String::new();
            self.attribute_value(raw, 0, &mut value)?;
            attrs.push((attr.to_owned(), value));
        };
        for (attr, value) in self.declarations.defaults(name) {
            if attrs.iter().all(|(present, _)| present != attr) {
                attrs.push((attr.clone(), value.clone()));
            }
        }

        let outer_bindings = self.bindings.len();
        self.declare_prefixes(&attrs)?;
        let qualified = self.resolve(name, true)?;
        let attrs = self.resolve_attributes(attrs)?;
        let is_script = qualified.local == names::SCRIPT;
        let element = self.doc.create_element_with(qualified, attrs);
        if is_script {
            self.doc.set_force_async(element, false);
        }
        self.append(element);
        if is_empty {
            self.bindings.truncate(outer_bindings);
        } else {
            let inside = self.doc.element(element).and_then(|element| element.template_contents()).unwrap_or(element);
            self.open.push(Open { inside, name: name.to_owned(), outer_bindings });
        }
        Ok(())
    }

    fn end_tag(&mut self, cursor: &mut Cursor) -> Outcome<()> {
        let Some(open) = self.open.last() else { return Err("sobra una etiqueta de cierre".into()) };
        let expected = &open.name;
        let start = cursor.clone();
        let is_right = cursor.eat("</") && cursor.name() == Some(expected);
        cursor.skip_spaces();
        if !is_right || !cursor.eat(">") {
            *cursor = start;
            return Err(format!("se esperaba </{expected}>"));
        }
        self.bindings.truncate(open.outer_bindings);
        self.open.pop();
        Ok(())
    }

    /// Resuelve las referencias de un valor y convierte sus saltos de línea y tabulaciones en espacios.
    fn attribute_value(&mut self, raw: &str, nested: usize, out: &mut String) -> Outcome<()> {
        if raw.contains('<') {
            return Err("un atributo no puede contener <".into());
        }
        check_chars(raw)?;
        let mut cursor = Cursor::new(raw);
        while !cursor.rest().is_empty() {
            let end = cursor.rest().find('&').unwrap_or(cursor.rest().len());
            out.extend(cursor.take(end).chars().map(|c| if matches!(c, '\n' | '\t') { ' ' } else { c }));
            if !cursor.eat("&") {
                break;
            }
            if let Some(c) = cursor.character_reference()? {
                out.push(c);
                continue;
            }
            let name = cursor.entity_name()?;
            match self.declarations.entity(name)? {
                Entity::Char(text) => out.push_str(text),
                Entity::Unknown => {}
                Entity::External => return Err(format!("&{name}; está en otro archivo y no puede ir en un atributo")),
                Entity::Internal(value) => {
                    self.expand(value.len(), nested)?;
                    self.attribute_value(&value, nested + 1, out)?;
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------ espacios de nombres

    fn declare_prefixes(&mut self, attrs: &[(String, String)]) -> Outcome<()> {
        for (name, value) in attrs {
            let prefix = match name.split_once(':') {
                Some(("xmlns", prefix)) => prefix,
                None if name == "xmlns" => "",
                _ => continue,
            };
            let namespace = Namespace::from_url(value);
            let is_wrong = match prefix {
                "xml" => namespace != Namespace::Xml,
                "xmlns" => true,
                "" => matches!(namespace, Namespace::Xml | Namespace::Xmlns),
                _ => matches!(namespace, Namespace::None | Namespace::Xml | Namespace::Xmlns),
            };
            if is_wrong {
                return Err(format!("{name}=\"{value}\" no está permitido"));
            }
            self.bindings.push((prefix.to_owned(), namespace));
        }
        Ok(())
    }

    /// El nombre completo de un elemento o de un atributo. Sin prefijo, un atributo no está en ningún espacio de nombres.
    fn resolve(&self, name: &str, is_element: bool) -> Outcome<QualName> {
        let (prefix, local) = name.split_once(':').map_or(("", name), |(prefix, local)| (prefix, local));
        if name.starts_with(':') || local.is_empty() || local.contains(':') {
            return Err(format!("{name} no es un nombre válido"));
        }
        if prefix.is_empty() && !is_element {
            return Ok(QualName::plain(local));
        }
        let namespace =
            self.bindings.iter().rev().find(|(bound, _)| bound == prefix).map(|(_, namespace)| namespace.clone());
        if namespace.is_none() && !prefix.is_empty() {
            return Err(format!("el prefijo {prefix} no está declarado"));
        }
        let prefix = (!prefix.is_empty()).then(|| Name::new(prefix));
        Ok(QualName { namespace: namespace.unwrap_or_default(), prefix, local: Name::new(local) })
    }

    fn resolve_attributes(&self, attrs: Vec<(String, String)>) -> Outcome<Vec<Attr>> {
        // Los `xmlns` van delante, como en los navegadores. El de `xml` no hace falta y no se guarda.
        let (declarations, others): (Vec<_>, Vec<_>) =
            attrs.into_iter().partition(|(name, _)| name == "xmlns" || name.starts_with("xmlns:"));
        let mut out = Vec::with_capacity(declarations.len() + others.len());
        let mut seen = std::collections::HashSet::new();
        for (name, value) in declarations {
            let (prefix, local) =
                name.split_once(':').map_or((None, &*name), |(prefix, local)| (Some(Name::new(prefix)), local));
            let qualified = QualName { namespace: Namespace::Xmlns, prefix, local: Name::new(local) };
            if !seen.insert((Namespace::Xmlns, qualified.local.clone())) {
                return Err(format!("el atributo {name} está repetido"));
            }
            if local != "xml" {
                out.push(Attr::with_name(qualified, value));
            }
        }
        for (name, value) in others {
            let qualified = self.resolve(&name, false)?;
            if !seen.insert((qualified.namespace.clone(), qualified.local.clone())) {
                return Err(format!("el atributo {name} está repetido"));
            }
            out.push(Attr::with_name(qualified, value));
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ construir

    fn parent(&self) -> NodeId {
        self.open.last().map_or(self.doc.root(), |open| open.inside)
    }

    fn append(&mut self, node: NodeId) {
        let parent = self.parent();
        self.doc.append_child(parent, node).expect("la gramática ya asegura que cabe");
    }

    fn text(&mut self, text: &str) {
        let parent = self.parent();
        // Una sección CDATA es otro nodo: el texto que la sigue no se le añade.
        if self.doc.last_child(parent).is_some_and(|last| self.doc[last].is_cdata()) {
            let node = self.doc.create_text(text);
            self.append(node);
        } else {
            self.doc.insert_text(parent, None, text);
        }
    }
}

/// `<?xml version="1.0" encoding="…" standalone="…"?>`, si está. Lo que dice de la codificación ya no importa: esto es texto.
fn xml_declaration(cursor: &mut Cursor) -> Outcome<()> {
    let is_declaration =
        cursor.rest().strip_prefix("<?xml").is_some_and(|rest| rest.starts_with([' ', '\t', '\n', '?']));
    if !is_declaration {
        return Ok(());
    }
    cursor.eat("<?xml");
    let mut pending: &[&str] = &["version", "encoding", "standalone"];
    loop {
        let has_space = cursor.skip_spaces();
        if cursor.eat("?>") {
            break;
        }
        let name = cursor.name().filter(|_| has_space).ok_or("la declaración <?xml?> está mal escrita")?;
        let at = pending.iter().position(|&known| known == name).ok_or_else(|| format!("{name} no va en <?xml?>"))?;
        cursor.skip_spaces();
        let value = if cursor.eat("=") {
            cursor.skip_spaces();
            cursor.quoted()
        } else {
            None
        };
        let value = value.ok_or_else(|| format!("falta el valor de {name}"))?;
        let is_valid = match name {
            "version" => value
                .strip_prefix("1.")
                .is_some_and(|minor| minor.bytes().all(|b| b.is_ascii_digit()) && !minor.is_empty()),
            "encoding" => pending.len() < 3 && value.starts_with(|c: char| c.is_ascii_alphabetic()),
            _ => pending.len() < 3 && matches!(value, "yes" | "no"),
        };
        if !is_valid {
            return Err(format!("{name}=\"{value}\" no vale en <?xml?>"));
        }
        pending = &pending[at + 1..];
    }
    if pending.len() == 3 { Err("falta la versión en <?xml?>".into()) } else { Ok(()) }
}

fn check_chars(text: &str) -> Outcome<()> {
    match text.chars().find(|&c| !is_xml_char(c)) {
        Some(c) => Err(format!("el carácter U+{:04X} no está permitido", u32::from(c))),
        None => Ok(()),
    }
}

/// El valor de una entidad se comparte: puede usarse mientras se lee otra cosa.
type Shared = Rc<str>;
