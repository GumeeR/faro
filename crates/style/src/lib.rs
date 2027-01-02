//! Resolución de estilos de un documento: cascada sobre el DOM, y qué hay que rehacer cuando algo cambia.
//!
//! `faro-css` sabe calcular el estilo de **un** elemento si se le da todo lo que lo rodea. Esta crate recorre el documento, se lo da y guarda
//! el resultado en un [`StyleTree`]. También traduce los atributos que son estilo, como `bgcolor` ([`hints`]), y dice qué estados tiene un
//! elemento sin que nadie lo toque ([`document_state`]).
//!
//! ```
//! use faro_css::{Device, ParseContext, SheetSource, Stylesheet};
//! use faro_dom::Document;
//! use faro_style::StyleTree;
//! use faro_base::Size;
//!
//! let mut document = Document::new();
//! let p = document.create_element("p");
//! document.append_child(document.root(), p)?;
//!
//! let mut styles = StyleTree::new(Device::new(Size::new(800.0, 600.0)), false, None);
//! let sheet = Stylesheet::parse("p { color: red; font-size: 2em }", &ParseContext::default());
//! styles.set_sheets(document.root(), &[SheetSource { sheet: &sheet, media: None, owner: None }]);
//! styles.update(&document, &());
//! assert_eq!(styles.style(p).unwrap().resolved_value("font-size", None), "32px");
//! # Ok::<(), faro_dom::DomError>(())
//! ```
//!
//! # Qué se recalcula
//!
//! Con [`Document::set_recording`](faro_dom::Document::set_recording) el documento apunta lo que cambia. [`StyleTree::note`] lee ese registro y
//! pregunta a las reglas a quién puede afectar cada cosa; [`StyleTree::update`] recalcula solo esos elementos y los que hereden de ellos
//! algo que haya cambiado de verdad, y devuelve un [`Damage`] con lo que hay que volver a maquetar o a pintar.
//!
//! # Lo que se mueve
//!
//! Con [`StyleTree::update_moving`], alguien que implementa [`Mover`] dice qué imponen las animaciones y las transiciones a cada elemento.
//! Cuando solo ha pasado el tiempo basta con avisar de los que se mueven ([`StyleTree::note_time`]): los demás ni se miran.

mod apart;
mod compute;
mod element;
pub mod hints;
mod motion;
mod placement;
mod scopes;
mod tree;

use faro_base::Size;
use faro_css::{ComputedStyle, ElementState, FontMetrics};
use faro_dom::{Document, NodeId};

pub use element::{ElementRef, document_state};
pub use motion::{Cause, Imposed, Moment, Mover};
pub use tree::{Damage, StyleTree};

/// Lo que hace falta saber para dar estilo y no está en el documento ni en las hojas. Todo tiene una respuesta por omisión: `()` vale como
/// anfitrión de una página quieta y sin fuentes propias.
pub trait Host {
    /// Los estados de un elemento. Quien lleva el ratón, el foco y los formularios los añade a los que se deducen del documento.
    fn state(&self, document: &Document, node: NodeId) -> ElementState {
        document_state(document, node)
    }

    /// Medidas de la fuente que le toca a un estilo, para unidades como `ex` y `ch`.
    fn font_metrics(&self, style: &ComputedStyle) -> FontMetrics {
        FontMetrics::fallback(style.font_size().px)
    }

    /// Lo que mide por dentro un contenedor de consultas según la última maquetación, o `None` si todavía no se sabe.
    fn container_size(&self, node: NodeId) -> Option<Size> {
        let _ = node;
        None
    }
}

impl Host for () {}
