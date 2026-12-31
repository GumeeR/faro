//! El analizador visto desde fuera: a trozos, con paradas en cada guion, o de una vez.

use faro_dom::{Document, NodeId, Recording, names};

use crate::input::Input;
use crate::tokenizer::{RawText, Stop, Tokenizer};
use crate::tree::{Builder, State};

/// Cómo se analiza. Por defecto, como `DOMParser`: sin guiones ni nada que dependa de una página viva.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// Si en el documento se ejecutan guiones. Entonces el analizador se para en cada `</script>`, y lo que hay dentro de `<noscript>` es
    /// texto en vez de elementos.
    pub scripting: bool,
    /// Si `<template shadowrootmode>` crea una raíz de sombra. Lo hace en las páginas y con `setHTMLUnsafe`, y no con `innerHTML` ni con
    /// `DOMParser`.
    pub declarative_shadow_roots: bool,
    /// Si el texto viene de `<iframe srcdoc>`, que nunca va en modo quirks aunque no lleve `<!DOCTYPE>`.
    pub iframe_srcdoc: bool,
}

/// Por qué se ha parado [`Parser::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Se acaba de cerrar este `<script>`, de HTML o de SVG, y ya está en el árbol. Es el momento de ejecutarlo.
    Script(NodeId),
    /// No queda texto por leer. Dentro de [`Parser::begin_script`], quiere decir que se ha analizado todo lo escrito.
    Waiting,
    /// Se ha llegado al final del documento y el árbol está completo.
    Finished,
}

/// Cuántos guiones pueden escribirse unos dentro de otros con `document.write`. El límite es el de Chromium, y sin él un guion que se
/// escriba a sí mismo no acabaría nunca.
const MAX_NESTED_WRITES: usize = 21;

/// Analizador de documentos que se puede interrumpir.
///
/// No guarda el documento ni ejecuta nada: construye el árbol a medida que recibe texto y devuelve el control cada vez que cierra un
/// `<script>`, para que quien lo usa lo ejecute con el árbol tal como está en ese momento. Entre paso y paso se puede hacer lo que sea con el
/// documento, también borrar elementos que el analizador tiene abiertos.
///
/// # Un guion que escribe
///
/// Mientras se ejecuta un guion, lo que escribe `document.write` va justo detrás de su `</script>` y se analiza antes de que la llamada
/// vuelva. Lo escrito puede traer otros guiones que a su vez escriban:
///
/// ```
/// use faro_dom::{Document, NodeId};
/// use faro_html::{Options, Parser, Step};
///
/// /// Aquí, el «lenguaje» de los guiones consiste en que su contenido se escribe tal cual.
/// fn run(script: NodeId, parser: &mut Parser, doc: &mut Document) {
///     let source = doc.text_content(script).unwrap_or_default();
///     parser.begin_script();
///     // Esto es lo que hace cada llamada a `document.write`.
///     parser.write(&source);
///     while let Step::Script(inner) = parser.step(doc) {
///         run(inner, parser, doc);
///     }
///     parser.end_script();
/// }
///
/// let mut doc = Document::new();
/// let mut parser = Parser::new(doc.root(), Options { scripting: true, ..Options::default() });
/// // Los trozos llegan de la red partidos por cualquier sitio.
/// parser.feed("<p>uno<scr");
/// assert_eq!(parser.step(&mut doc), Step::Waiting);
/// parser.feed("ipt><b>dos</script>tres");
/// parser.close();
/// while let Step::Script(script) = parser.step(&mut doc) {
///     run(script, &mut parser, &mut doc);
/// }
/// let body = doc.body(doc.root()).unwrap();
/// assert_eq!(faro_html::serialize(&doc, body), "<p>uno<script><b>dos</script><b>dostres</b></p>");
/// ```
///
/// Un `<script src>` que hay que esperar no cambia nada: se deja de llamar a [`Parser::step`] hasta tenerlo. Si aparece dentro de lo
/// escrito por otro guion, la norma manda que `document.write` vuelva y que se ejecute cuando acabe el de fuera: después de su
/// [`Parser::end_script`] y antes del siguiente paso.
#[derive(Debug)]
pub struct Parser {
    input: Input,
    tokenizer: Tokenizer,
    state: State,
    /// Guiones en marcha, unos dentro de otros.
    running: usize,
    /// Se ha pasado de [`MAX_NESTED_WRITES`], y no se escribe nada más hasta volver al guion de fuera.
    is_too_deep: bool,
}

impl Parser {
    /// Empieza un documento. `document` es un nodo documento sin hijos: el [`Document::root`] de la arena o uno de
    /// [`Document::create_document`].
    pub fn new(document: NodeId, options: Options) -> Parser {
        Parser::with(Tokenizer::new(), State::for_document(document, options))
    }

    fn with(tokenizer: Tokenizer, state: State) -> Parser {
        Parser { input: Input::default(), tokenizer, state, running: 0, is_too_deep: false }
    }

    /// Añade texto al final del documento, detrás de todo lo que falte por leer. Es lo que llega de la red, y también lo que se escribe
    /// después de un `document.open`.
    pub fn feed(&mut self, text: impl Into<String>) {
        self.input.push(text.into());
    }

    /// Avisa de que ya no habrá más [`Parser::feed`]. El árbol no se completa hasta que [`Parser::step`] dice que ha acabado.
    pub fn close(&mut self) {
        self.input.close();
    }

    /// Analiza todo lo que puede y dice por qué se ha parado. `doc` ha de ser siempre el mismo.
    pub fn step(&mut self, doc: &mut Document) -> Step {
        let mut builder = Builder { doc, s: &mut self.state };
        let stop = self.tokenizer.run(&mut self.input, &mut builder);
        builder.snapshot_formatting();
        match stop {
            Stop::Script(node) => Step::Script(node),
            Stop::Starved => Step::Waiting,
            Stop::End => Step::Finished,
        }
    }

    /// Va a ejecutarse un guion: abre un punto de inserción donde está leyendo, y aparta lo que queda del documento.
    pub fn begin_script(&mut self) {
        self.running += 1;
        self.input.open_insertion_point();
    }

    /// Inserta texto en el punto de inserción, detrás de lo que ya se haya escrito en él. Sin ningún guion en marcha es como
    /// [`Parser::feed`].
    ///
    /// Los guiones que escriben guiones que escriben guiones tienen un límite, el de Chromium: a los 21 niveles esto deja de hacer nada
    /// hasta que se vuelve al de fuera.
    pub fn write(&mut self, text: &str) {
        self.is_too_deep = self.running > MAX_NESTED_WRITES || (self.is_too_deep && self.running > 1);
        if !self.is_too_deep {
            self.input.insert(text.to_owned());
        }
    }

    /// El guion ha terminado: detrás de lo que haya escrito, vuelve a venir el resto del documento.
    pub fn end_script(&mut self) {
        self.running = self.running.saturating_sub(1);
        self.input.close_insertion_point();
    }

    /// Los nodos que el analizador tiene entre manos, que pueden no estar en el árbol si un guion los ha sacado. Hay que conservarlos al llamar
    /// a [`Document::collect_garbage`].
    pub fn retained(&self) -> impl Iterator<Item = NodeId> {
        self.state.nodes()
    }
}

/// Analiza un documento entero, sin parar en los guiones.
///
/// ```
/// use faro_html::{Options, parse_document};
///
/// let doc = parse_document("<!DOCTYPE html><title>Hola</title><p>¿Qué tal?", Options::default());
/// assert_eq!(doc.outline(doc.root()), "\
/// | <!DOCTYPE html>
/// | <html>
/// |   <head>
/// |     <title>
/// |       \"Hola\"
/// |   <body>
/// |     <p>
/// |       \"¿Qué tal?\"
/// ");
/// ```
pub fn parse_document(html: &str, options: Options) -> Document {
    let mut doc = Document::new();
    let mut parser = Parser::new(doc.root(), options);
    parser.feed(html);
    parser.close();
    while let Step::Script(_) = parser.step(&mut doc) {}
    doc
}

/// Analiza un trozo de HTML como si estuviera dentro de `context`, que es lo que hace `context.innerHTML = html`. Devuelve un fragmento con lo
/// que ha salido; `context` no cambia.
///
/// El contexto importa: `<td>` no es nada en un `<div>` y es una celda en un `<tr>`. Los guiones quedan marcados para que no se ejecuten.
///
/// ```
/// use faro_dom::{Document, names};
/// use faro_html::{Options, parse_fragment, serialize};
///
/// let mut doc = Document::new();
/// let row = doc.create_element(names::TR);
/// let cells = parse_fragment(&mut doc, row, "<td>1<td>2", Options::default());
/// doc.replace_children(row, Some(cells))?;
/// assert_eq!(serialize(&doc, row), "<td>1</td><td>2</td>");
/// # Ok::<(), faro_dom::DomError>(())
/// ```
pub fn parse_fragment(doc: &mut Document, context: NodeId, html: &str, options: Options) -> NodeId {
    // Lo que se construye aparte no es un cambio del documento hasta que alguien lo inserta.
    let recording = doc.recording();
    doc.set_recording(Recording::Off);
    let document = doc.owner_document(context).unwrap_or(doc.root());
    let root = doc.create_element_in(document, names::HTML.into(), Vec::new());
    let tokenizer = Tokenizer::for_fragment(raw_text_of(doc, context, options));
    let mut parser = Parser::with(tokenizer, State::for_fragment(doc, context, root, options));
    parser.feed(html);
    parser.close();
    while let Step::Script(_) = parser.step(doc) {}
    let fragment = doc.create_fragment_in(document);
    while let Some(child) = doc.first_child(root) {
        if doc.append_child(fragment, child).is_err() {
            break;
        }
    }
    doc.free(root);
    doc.set_recording(recording);
    fragment
}

/// Cómo se lee el contenido de un elemento, si no es HTML corriente.
fn raw_text_of(doc: &Document, context: NodeId, options: Options) -> Option<RawText> {
    match *doc.html_name(context)? {
        names::TITLE | names::TEXTAREA => Some(RawText::RcData),
        names::STYLE | names::XMP | names::IFRAME | names::NOEMBED | names::NOFRAMES => Some(RawText::RawText),
        names::NOSCRIPT if options.scripting => Some(RawText::RawText),
        names::SCRIPT => Some(RawText::Script),
        names::PLAINTEXT => Some(RawText::PlainText),
        _ => None,
    }
}
