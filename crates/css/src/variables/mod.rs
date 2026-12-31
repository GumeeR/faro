//! Variables: propiedades que se inventa el autor (CSS Custom Properties 1) y su registro con `@property`.

mod branch;
mod resolve;
mod substitute;
mod syntax;
mod values;

pub use values::CustomProperties;

pub(crate) use resolve::{CustomDeclaration, compute_registered, hypothetical_value, resolve};
pub(crate) use substitute::{References, has_references, substitute};
pub(crate) use syntax::Syntax;

use faro_base::hash::HashMap;
use std::cell::Cell;
use std::sync::Arc;

use crate::conditions::Device;
use crate::context::{Dependencies, with_absolute_context};
use crate::declarations::wide_keyword;
use crate::syntax::{Parser, with_parser};

/// Lo que hay alrededor de las variables de un elemento cuando se sustituyen.
#[derive(Clone, Copy)]
pub(crate) struct Environment<'a> {
    /// Las registradas, por nombre.
    pub registry: &'a HashMap<Arc<str>, RegisteredProperty>,
    pub device: &'a Device,
    /// Atributos del elemento.
    pub attribute: &'a dyn Fn(&str) -> Option<String>,
    /// Texto que se ha copiado ya en este elemento.
    pub copied: &'a Cell<usize>,
}

/// Texto que se copia como mucho en un elemento al sustituir. Una variable puede medir lo que una imagen metida en la hoja, y mil
/// declaraciones que la citen son mil copias.
const MAX_COPIED: usize = 4 << 20;

impl Environment<'_> {
    /// Apunta que se va a copiar un valor. `None` si ya se ha copiado demasiado.
    fn charge(&self, value: &str) -> Option<()> {
        self.copied.set(self.copied.get().saturating_add(value.len()));
        (self.copied.get() <= MAX_COPIED).then_some(())
    }

    /// Valor de un atributo, para copiarlo.
    pub fn attribute(&self, name: &str) -> Option<String> {
        let value = (self.attribute)(name)?;
        self.charge(&value).map(|()| value)
    }

    /// El valor de una variable, para copiarlo.
    pub fn variable<'v>(&self, name: &str, values: &'v CustomProperties) -> Option<&'v str> {
        let value = values.get(name)?;
        self.charge(value).map(|()| value)
    }
}

/// Variable registrada con `@property` o con `CSS.registerProperty()`.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisteredProperty {
    pub(crate) name: Arc<str>,
    pub(crate) syntax: Syntax,
    /// Los hijos toman su valor.
    pub(crate) inherits: bool,
    /// Valor cuando nadie dice otro, ya calculado. Solo puede faltar con la sintaxis `*`.
    pub(crate) initial: Option<Arc<str>>,
}

impl RegisteredProperty {
    /// Comprueba el registro. `None` si la sintaxis no se entiende, si falta el valor inicial o si no encaja con ella.
    pub fn new(name: &str, syntax: &str, inherits: bool, initial: Option<&str>) -> Option<RegisteredProperty> {
        if name.len() < 3 || !name.starts_with("--") {
            return None;
        }
        let syntax = Syntax::parse(syntax)?;
        let initial = match initial {
            None if syntax.is_universal() => None,
            None => return None,
            Some(text) => Some(with_parser(text.trim(), |p| independent_value(&syntax, *p))?.into()),
        };
        Some(RegisteredProperty { name: name.into(), syntax, inherits, initial })
    }

    /// Nombre, con sus guiones.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Verdadero si los hijos toman su valor.
    pub fn inherits(&self) -> bool {
        self.inherits
    }

    /// Verdadero si con ese valor lo que mide depende de la letra: no puede servir a la vez para decir de qué tamaño es la letra.
    pub(crate) fn measures_font(&self, value: &str) -> bool {
        let font = Dependencies::FONT.union(Dependencies::FONT_METRICS);
        !self.syntax.is_universal() && with_parser(value, |p| dependencies(&self.syntax, *p).intersects(font))
    }

    /// Lo que vale en un elemento cuya declaración no es válida.
    pub(crate) fn fallback<'a>(&'a self, parent: &'a CustomProperties) -> Option<&'a str> {
        if self.inherits { parent.get(&self.name) } else { self.initial.as_deref() }
    }
}

/// Lo que vale algo que es lo mismo en todas partes, ya calculado: `1in` son `96px`. `None` si no lo es, como `1em` o `var(--x)`, o si no
/// encaja con la sintaxis.
fn independent_value(syntax: &Syntax, value: Parser<'_>) -> Option<String> {
    if wide_keyword(value).is_some() || has_references(value) != Some(false) {
        return None;
    }
    with_absolute_context(|cx| {
        let computed = syntax.compute(value, cx)?;
        (syntax.is_universal() || cx.dependencies.get() == Dependencies::default()).then_some(computed)
    })
}

/// De qué depende lo que mide un valor.
fn dependencies(syntax: &Syntax, value: Parser<'_>) -> Dependencies {
    with_absolute_context(|cx| {
        syntax.compute(value, cx);
        cx.dependencies.get()
    })
}
