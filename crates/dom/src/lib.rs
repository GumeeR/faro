//! El árbol DOM, en una arena.
//!
//! [`Document`] guarda todos los nodos y [`NodeId`] los señala. Un identificador es un número que se copia sin más, así que no hay `Rc`
//! ni ciclos, y pasar un nodo a otra crate no cuesta nada.
//!
//! ```
//! use faro_dom::{Document, names};
//!
//! let mut doc = Document::new();
//! let list = doc.create_element("ul");
//! doc.append_child(doc.root(), list)?;
//! for label in ["uno", "dos"] {
//!     let item = doc.create_element("li");
//!     doc.set_text_content(item, label);
//!     doc.set_attr(item, names::CLASS, "punto activo");
//!     doc.append_child(list, item)?;
//! }
//!
//! let last = doc.last_child(list).unwrap();
//! assert!(doc.element(last).unwrap().has_class("activo"));
//! assert_eq!(doc.text_content(list).unwrap(), "unodos");
//!
//! // Las reglas de la norma se cumplen siempre, y los errores son los de un navegador.
//! let error = doc.append_child(last, list).unwrap_err();
//! assert_eq!(error.kind.name(), "HierarchyRequestError");
//! # Ok::<(), faro_dom::DomError>(())
//! ```
//!
//! # Lo que conviene saber
//!
//! - **Nada se libera solo.** Quitar un nodo del árbol lo deja suelto, porque JavaScript puede volver a ponerlo. La memoria se recupera con
//!   [`Document::free`] y [`Document::collect_garbage`]. Un identificador de un nodo liberado deja de valer: su hueco puede pasar a
//!   otro nodo, pero no se confunden, y consultarlo da «nada» en vez de fallar.
//! - **Los nombres son enteros.** [`Name`] compara `"table"` con [`names::TABLE`] como dos números y sirve en un `match`.
//! - **Todo cambio pasa por un método**, que mantiene el índice de `id` y las clases y, si se le pide ([`Document::set_recording`]), lo
//!   apunta en un registro del que salen la invalidación de estilos y `MutationObserver`.
//! - **Una arena, varios documentos.** El principal es [`Document::root`]; `DOMParser` y las plantillas crean otros dentro de la misma arena,
//!   y un nodo pasa de uno a otro conservando su identificador. Entre arenas distintas hay que copiar ([`Document::import_node`]).
//! - **Lo que se dibuja es el árbol plano** ([`Document::flat_children`]): con raíces de sombra no coincide con el del documento.
//!
//! # Lo que no hace
//!
//! - Eventos, rangos, selección, `TreeWalker` y las colecciones vivas son cosa de `faro-web`: aquí están los recorridos y el
//!   [número de versión](Document::version) con los que se construyen.
//! - Los textos son UTF-8. Un sustituto de UTF-16 suelto, que JavaScript sí puede crear, queda como U+FFFD.

mod attributes;
mod copy;
mod document;
mod error;
mod forms;
mod ids;
mod log;
mod mutate;
mod name;
pub mod names;
mod namespace;
mod node;
mod node_map;
mod outline;
mod shadow;
mod text;
mod traverse;
pub mod validate;

pub use document::{Document, Trees};
pub use error::{DomError, ErrorKind};
pub use log::{Mutation, Recording};
pub use name::Name;
pub use namespace::{Namespace, QualName};
pub use node::{
    Attr, Doctype, DocumentInfo, DocumentKind, Element, Meaning, Node, NodeId, NodeKind, ProcessingInstruction,
    QuirksMode, ShadowInit, ShadowRoot,
};
pub use node_map::NodeMap;
pub use traverse::{Children, Descendants, Position};
