//! De bytes a árbol y de árbol a texto: el analizador de HTML de WHATWG.
//!
//! ```
//! use faro_html::{Options, encoding::decode_page, parse_document, serialize};
//!
//! let (text, _) = decode_page("<title>Faros</title><p>Uno<p>Dos".as_bytes(), None);
//! let doc = parse_document(&text, Options::default());
//! let body = doc.body(doc.root()).unwrap();
//! assert_eq!(serialize(&doc, body), "<p>Uno</p><p>Dos</p>");
//! ```
//!
//! # Qué usar
//!
//! | Para | |
//! |---|---|
//! | Cargar una página según llega | [`encoding::PageDecoder`] y [`Parser`], que se para en cada guion y admite `document.write` |
//! | `DOMParser`, pruebas | [`parse_document`] |
//! | `innerHTML = …` | [`parse_fragment`] |
//! | Leer `innerHTML`, `outerHTML`, `getHTML()` | [`serialize`], [`serialize_outer`], [`Serializer`] |
//! | Un archivo SVG o XHTML | [`parse_xml`] |
//! | `XMLSerializer` | [`serialize_xml`] |
//!
//! # Cómo está hecho
//!
//! Los bytes se convierten en texto (`encoding`), el texto se guarda en trozos con sus puntos de inserción (`input`), de ellos salen etiquetas y
//! textos (`tokenizer`) y con cada uno se decide qué hacer según lo que haya abierto (`tree`). Todo funciona a trozos: da igual por dónde se
//! parta la entrada.
//!
//! # A quién se sigue
//!
//! A la norma, y donde Chromium 159 hace otra cosa, a Chromium: en él se comprueba el árbol. Los casos están señalados en el código. Los que más
//! se notan:
//!
//! - Un `<select>` puede contener casi cualquier elemento, y `<selectedcontent>` recibe una copia de la opción elegida.
//! - Con más de 512 elementos abiertos, los siguientes se ponen a su lado en vez de dentro.
//! - `<?destino datos?>` crea una instrucción de proceso, y no un comentario. Con `<?marker name="x"?>` y `<template for="x">` se rellenan
//!   huecos de la página, que todavía no está en la norma.
//!
//! Se han puesto límites donde los navegadores se quedan sin memoria o sin tiempo: a los elementos abiertos (2048), a los de formato que se
//! recuerdan (256) y a las copias que se hacen de ellos. Ninguna página corriente los alcanza.
//!
//! # Lo que no hace
//!
//! - No informa de los errores de sintaxis del HTML, que siempre se arreglan de alguna manera.
//! - No adivina la codificación por la frecuencia de los bytes, como hace Chromium cuando nadie la dice: usa windows-1252.
//! - Decodifica todas las codificaciones, pero no escribe en ninguna. Lo que se escribe es UTF-8.
//! - Los elementos personalizados se crean como los demás: llamar a su constructor es cosa de quien ejecute JavaScript.
//! - En XML no se valida ni se leen archivos externos, y un documento con errores no da un árbol a medias.

pub mod encoding;
mod input;
mod parser;
mod serialize;
mod tokenizer;
mod tree;
mod xml;

pub use parser::{Options, Parser, Step, parse_document, parse_fragment};
pub use serialize::{Serializer, serialize, serialize_outer, serialize_xml};
pub use xml::{XmlError, parse_xml, read_xml};
