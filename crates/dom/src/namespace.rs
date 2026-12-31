//! Espacios de nombres y nombres cualificados.

use std::borrow::Cow;
use std::sync::Arc;

use crate::error::DomError;
use crate::name::Name;
use crate::validate;

/// Espacio de nombres de un elemento o de un atributo.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum Namespace {
    /// Ninguno: lo normal en los atributos y en el XML sin `xmlns`.
    #[default]
    None,
    /// `http://www.w3.org/1999/xhtml`
    Html,
    /// `http://www.w3.org/2000/svg`
    Svg,
    /// `http://www.w3.org/1998/Math/MathML`
    MathMl,
    /// `http://www.w3.org/1999/xlink`
    XLink,
    /// `http://www.w3.org/XML/1998/namespace`
    Xml,
    /// `http://www.w3.org/2000/xmlns/`
    Xmlns,
    /// Cualquier otro, con su dirección.
    Other(Arc<str>),
}

const URLS: [(Namespace, &str); 6] = [
    (Namespace::Html, "http://www.w3.org/1999/xhtml"),
    (Namespace::Svg, "http://www.w3.org/2000/svg"),
    (Namespace::MathMl, "http://www.w3.org/1998/Math/MathML"),
    (Namespace::XLink, "http://www.w3.org/1999/xlink"),
    (Namespace::Xml, "http://www.w3.org/XML/1998/namespace"),
    (Namespace::Xmlns, "http://www.w3.org/2000/xmlns/"),
];

impl Namespace {
    /// El de una dirección. La cadena vacía es [`Namespace::None`], como el `null` de JavaScript.
    pub fn from_url(url: &str) -> Namespace {
        if url.is_empty() {
            return Namespace::None;
        }
        match URLS.iter().find(|(_, known)| *known == url) {
            Some((namespace, _)) => namespace.clone(),
            None => Namespace::Other(Arc::from(url)),
        }
    }

    /// Su dirección, o nada si es [`Namespace::None`].
    pub fn url(&self) -> Option<&str> {
        match self {
            Namespace::None => None,
            Namespace::Other(url) => Some(url),
            known => URLS.iter().find(|(namespace, _)| namespace == known).map(|(_, url)| *url),
        }
    }
}

/// Nombre completo: espacio de nombres, prefijo y nombre local.
///
/// Un texto o un [`Name`] sueltos se convierten en un elemento de HTML, así que `doc.create_element("p")` hace lo que parece.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QualName {
    /// Espacio de nombres.
    pub namespace: Namespace,
    /// Lo que va antes de los dos puntos. No interviene al comparar elementos: solo se ve al escribirlos.
    pub prefix: Option<Name>,
    /// Lo que va después.
    pub local: Name,
}

impl QualName {
    /// Elemento de HTML.
    pub fn html(local: impl Into<Name>) -> QualName {
        QualName { namespace: Namespace::Html, prefix: None, local: local.into() }
    }

    /// Elemento de SVG.
    pub fn svg(local: impl Into<Name>) -> QualName {
        QualName { namespace: Namespace::Svg, prefix: None, local: local.into() }
    }

    /// Elemento de MathML.
    pub fn mathml(local: impl Into<Name>) -> QualName {
        QualName { namespace: Namespace::MathMl, prefix: None, local: local.into() }
    }

    /// Nombre sin espacio de nombres, como los atributos corrientes.
    pub fn plain(local: impl Into<Name>) -> QualName {
        QualName { namespace: Namespace::None, prefix: None, local: local.into() }
    }

    /// «Validate and extract», lo que hace `createElementNS`: parte `prefijo:nombre` y comprueba que casa con su espacio de nombres.
    ///
    /// # Errors
    ///
    /// `InvalidCharacterError` si el nombre no vale y `NamespaceError` si el prefijo no corresponde a ese espacio de nombres.
    pub fn for_element(namespace: &str, qualified: &str) -> Result<QualName, DomError> {
        validate::extract(namespace, qualified, validate::bad_in_element)?.map_err(|_| {
            DomError::namespace(format!(
                "The namespace URI provided ('{namespace}') is not valid for the qualified name provided ('{qualified}')."
            ))
        })
    }

    /// Lo mismo para un atributo, con las reglas de `setAttributeNS`.
    ///
    /// # Errors
    ///
    /// Los mismos que [`QualName::for_element`].
    pub fn for_attribute(namespace: &str, qualified: &str) -> Result<QualName, DomError> {
        validate::extract(namespace, qualified, validate::bad_in_attribute)?
            .map_err(|_| DomError::namespace(format!("'{namespace}' is an invalid namespace for attributes.")))
    }

    /// `prefijo:nombre`, o solo el nombre si no hay prefijo.
    pub fn qualified(&self) -> Cow<'_, str> {
        match &self.prefix {
            Some(prefix) => Cow::Owned(format!("{prefix}:{}", self.local)),
            None => Cow::Borrowed(&self.local),
        }
    }
}

impl From<Name> for QualName {
    fn from(local: Name) -> QualName {
        QualName::html(local)
    }
}

impl From<&str> for QualName {
    fn from(local: &str) -> QualName {
        QualName::html(local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta_de_las_direcciones() {
        for (namespace, url) in URLS {
            assert_eq!(Namespace::from_url(url), namespace);
            assert_eq!(namespace.url(), Some(url));
        }
        assert_eq!(Namespace::from_url(""), Namespace::None);
        assert_eq!(Namespace::None.url(), None);
        assert_eq!(Namespace::from_url("urn:x").url(), Some("urn:x"));
    }

    #[test]
    fn el_nombre_cualificado_lleva_el_prefijo() {
        let mut name = QualName::svg("a");
        assert_eq!(name.qualified(), "a");
        name.prefix = Some(Name::new("s"));
        assert_eq!(name.qualified(), "s:a");
    }
}
