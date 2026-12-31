//! Qué nombres admite el DOM.
//!
//! Son las reglas que la norma relajó en 2025: `createElement` acepta casi todo lo que el analizador de HTML podría producir.

use crate::error::DomError;
use crate::namespace::{Namespace, QualName};

fn breaks_a_tag(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ' | '\0' | '/' | '>')
}

/// El primer carácter que no vale en el nombre de un elemento. Si empieza por letra ASCII solo estorba lo que cerraría la etiqueta; si no,
/// ha de parecerse a un nombre de XML.
pub(crate) fn bad_in_element(name: &str) -> Option<char> {
    let first = name.chars().next()?;
    if first.is_ascii_alphabetic() {
        return name.chars().find(|&c| breaks_a_tag(c));
    }
    if !matches!(first, ':' | '_' | '\u{80}'..) {
        return Some(first);
    }
    name.chars().find(|&c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '_' | '\u{80}'..)))
}

/// El primer carácter que no vale en el nombre de un atributo.
pub(crate) fn bad_in_attribute(name: &str) -> Option<char> {
    name.chars().find(|&c| breaks_a_tag(c) || c == '=')
}

/// «Valid element local name».
pub fn is_element_name(name: &str) -> bool {
    !name.is_empty() && bad_in_element(name).is_none()
}

/// «Valid attribute local name».
pub fn is_attribute_name(name: &str) -> bool {
    !name.is_empty() && bad_in_attribute(name).is_none()
}

/// «Valid doctype name». La cadena vacía vale.
pub fn is_doctype_name(name: &str) -> bool {
    !name.contains(|c| breaks_a_tag(c) && c != '/')
}

/// «Valid custom element name»: el de un elemento que puede definir la página.
pub fn is_custom_element_name(name: &str) -> bool {
    // Nombres con guion que SVG y MathML ya usaban.
    const RESERVED: [&str; 8] = [
        "annotation-xml",
        "color-profile",
        "font-face",
        "font-face-src",
        "font-face-uri",
        "font-face-format",
        "font-face-name",
        "missing-glyph",
    ];
    is_element_name(name)
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.contains(|c: char| c.is_ascii_uppercase())
        && name.contains('-')
        && !RESERVED.contains(&name)
}

/// «Validate and extract»: parte `prefijo:nombre` y comprueba las dos mitades. `bad` busca lo que no vale en el nombre local, que no es lo
/// mismo en un elemento que en un atributo. El error interior es que el prefijo no corresponde al espacio de nombres: cada método lo
/// explica con sus palabras.
pub(crate) fn extract(
    namespace: &str,
    qualified: &str,
    bad: fn(&str) -> Option<char>,
) -> Result<Result<QualName, NamespaceMismatch>, DomError> {
    let fail = |why: &str| Err(DomError::invalid_character(format!("The qualified name provided {why}.")));
    let (prefix, local) = match qualified.split_once(':') {
        Some((prefix, local)) => (Some(prefix), local),
        None => (None, qualified),
    };
    if qualified.is_empty() {
        return fail("is empty");
    }
    if prefix == Some("") {
        return fail(&format!("('{qualified}') has an empty namespace prefix"));
    }
    if local.is_empty() {
        return fail(&format!("('{qualified}') has an empty local name"));
    }
    if let Some(c) = prefix.and_then(|p| p.chars().find(|&c| breaks_a_tag(c))).or_else(|| bad(local)) {
        return fail(&format!("('{qualified}') contains the invalid character '{c}'"));
    }
    let namespace = Namespace::from_url(namespace);
    let is_xmlns = prefix == Some("xmlns") || qualified == "xmlns";
    let mismatch = (prefix.is_some() && namespace == Namespace::None)
        || (prefix == Some("xml") && namespace != Namespace::Xml)
        || is_xmlns != (namespace == Namespace::Xmlns);
    if mismatch {
        return Ok(Err(NamespaceMismatch));
    }
    Ok(Ok(QualName { namespace, prefix: prefix.map(Into::into), local: local.into() }))
}

/// El prefijo no corresponde al espacio de nombres.
pub(crate) struct NamespaceMismatch;
