//! Símbolos: claves de propiedad que solo son iguales a sí mismas.

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};

use crate::memory::Reservation;
use crate::object::Finalizers;
use crate::{JsString, Value};

/// Símbolo. Clonarlo da el mismo símbolo, no otro igual.
#[derive(Clone)]
pub struct Symbol(Rc<SymbolInner>);

/// Interior de un símbolo. Solo es visible para poder guardar referencias débiles a él.
pub(crate) struct SymbolInner {
    description: Option<JsString>,
    kind: SymbolKind,
    /// Valores que le asocian los `WeakMap`, por el número del mapa. El recolector no sigue estas referencias.
    pub(crate) weak_entries: RefCell<HashMap<u64, Value>>,
    pub(crate) finalizers: RefCell<Finalizers>,
    _memory: Reservation,
}

/// De dónde sale un símbolo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SymbolKind {
    /// `Symbol()` y los conocidos, como `Symbol.iterator`.
    Unique,
    /// `Symbol.for()`: se puede volver a obtener por su texto, así que no sirve como clave débil.
    Registered,
    /// Nombre privado de una clase, como `#x`. Nunca llega a JavaScript.
    Private,
}

impl Symbol {
    /// Símbolo nuevo, distinto de todos los demás.
    pub fn new(description: Option<JsString>) -> Symbol {
        Symbol::with_kind(description, SymbolKind::Unique)
    }

    pub(crate) fn with_kind(description: Option<JsString>, kind: SymbolKind) -> Symbol {
        Symbol(Rc::new(SymbolInner {
            description,
            kind,
            weak_entries: RefCell::default(),
            finalizers: RefCell::default(),
            _memory: Reservation::new(size_of::<SymbolInner>()),
        }))
    }

    /// Texto con el que se creó.
    pub fn description(&self) -> Option<&JsString> {
        self.0.description.as_ref()
    }

    pub(crate) fn kind(&self) -> SymbolKind {
        self.0.kind
    }

    pub(crate) fn is_private(&self) -> bool {
        self.0.kind == SymbolKind::Private
    }

    pub(crate) fn address(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }

    pub(crate) fn inner(&self) -> &SymbolInner {
        &self.0
    }

    pub(crate) fn downgrade(&self) -> Weak<SymbolInner> {
        Rc::downgrade(&self.0)
    }

    pub(crate) fn upgrade(weak: &Weak<SymbolInner>) -> Option<Symbol> {
        weak.upgrade().map(Symbol)
    }
}

impl PartialEq for Symbol {
    fn eq(&self, other: &Symbol) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Symbol {}

impl Hash for Symbol {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.address().hash(state);
    }
}

impl fmt::Display for Symbol {
    /// `Symbol(descripción)`, como `String(símbolo)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.description() {
            Some(text) => write!(f, "Symbol({text})"),
            None => f.write_str("Symbol()"),
        }
    }
}

impl fmt::Debug for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
