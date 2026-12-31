//! Construcción del árbol: qué hacer con cada etiqueta según lo que hay abierto.
//!
//! Sigue la sección «Tree construction» de la norma. Cada modo de inserción es un método que recibe el token y dice si ya está o si hay que
//! volver a procesarlo, casi siempre porque el modo ha cambiado. Están repartidos por la parte del documento en la que actúan:
//!
//! - [`head`]: del principio del documento al `<body>`.
//! - [`body`]: el cuerpo, donde pasa casi todo el tiempo.
//! - [`table`]: tablas, con lo que no cabe en ellas y hay que sacar fuera.
//! - [`after`]: `<frameset>`, plantillas y lo que viene detrás del `</body>`.
//! - [`foreign`]: SVG y MathML.
//!
//! Y tres piezas que se usan desde varios: [`template`], [`select`] y [`formatting`], con lo más enrevesado de todo, que es qué hacer cuando
//! `<b>` e `<i>` se cierran en otro orden.

mod after;
mod body;
mod foreign;
mod formatting;
mod head;
mod patch;
mod quirks;
mod select;
mod stack;
mod table;
mod template;

use faro_dom::{Attr, Doctype, Document, Name, NodeId, QualName, names};

use crate::Options;
use crate::tokenizer::{DoctypeToken, RawText, Reaction, Sink, Tag};
use formatting::Formatting;
use patch::Patch;
use select::Selection;
use stack::{Open, Scope, Space, Stack};

/// Cuántos elementos puede haber abiertos antes de que los siguientes dejen de anidarse, los mismos que en Blink. Todo lo que recorre el árbol
/// después (estilos, maquetación, pintado) puede ser recursivo gracias a él.
const MAX_DEPTH: usize = 512;

/// Modo de inserción.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

/// Lo que recibe un modo.
#[derive(Debug)]
pub(crate) enum Token<'t> {
    /// Texto que solo tiene espacios.
    Space(&'t str),
    /// Texto que empieza por algo que no es un espacio.
    Text(&'t str),
    /// Un U+0000 dentro de SVG o MathML. En el resto se descarta antes de llegar aquí.
    Null,
    Comment(&'t str),
    Instruction(&'t str, &'t str),
    Doctype(DoctypeToken),
    Start(StartTag),
    End(Name),
    Eof,
}

/// Etiqueta de apertura.
#[derive(Debug)]
pub(crate) struct StartTag {
    pub name: Name,
    pub attrs: Vec<Attr>,
    pub self_closing: bool,
}

impl StartTag {
    /// Una que no está escrita pero la norma manda actuar como si lo estuviera.
    fn implied(name: Name) -> StartTag {
        StartTag { name, attrs: Vec::new(), self_closing: false }
    }

    fn attr(&self, name: &Name) -> Option<&str> {
        self.attrs.iter().find(|attr| attr.local_name() == name).map(Attr::value)
    }
}

/// Qué pasa con el token después de un modo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub(crate) enum Flow {
    Done,
    /// Hay que procesarlo otra vez.
    Again,
}
use Flow::{Again, Done};

/// Un sitio del árbol: entre los hijos de `parent`, delante de `before` o al final.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place {
    parent: NodeId,
    before: Option<NodeId>,
}

/// Lo que el constructor recuerda de un token al siguiente.
#[derive(Debug)]
pub(crate) struct State {
    options: Options,
    /// Documento en el que se construye.
    document: NodeId,
    /// El elemento sobre el que se asigna `innerHTML`, si es eso lo que se analiza.
    context: Option<Open>,
    mode: Mode,
    /// Modo al que se vuelve desde [`Mode::Text`] y [`Mode::InTableText`].
    original_mode: Mode,
    /// Un modo por cada `<template>` abierta.
    template_modes: Vec<Mode>,
    stack: Stack,
    formatting: Formatting,
    head: Option<NodeId>,
    form: Option<NodeId>,
    /// Si un `<frameset>` aún podría sustituir al `<body>`.
    frameset_ok: bool,
    /// Se está tratando algo que no cabe en una tabla.
    foster: bool,
    /// Hay que saltarse el salto de línea que siga a un `<pre>` o a un `<textarea>`.
    skip_newline: bool,
    /// Los `<select>` abiertos.
    selections: Vec<Selection>,
    /// Las `<template for>` abiertas.
    patches: Vec<Patch>,
    /// Nodos recorridos buscando algo por el árbol.
    searched: usize,
    /// Texto suelto dentro de una tabla, hasta saber si son solo espacios.
    table_text: String,
    /// Lo que se le contestará al tokenizador por la etiqueta que se está tratando.
    reaction: Reaction,
    /// Etiquetas y textos vistos, y lo que han ocupado las copias de elementos de formato: el segundo no puede desbocarse respecto al primero.
    tokens: usize,
    copied: usize,
}

impl State {
    pub fn for_document(document: NodeId, options: Options) -> State {
        State {
            options,
            document,
            context: None,
            mode: Mode::Initial,
            original_mode: Mode::Initial,
            template_modes: Vec::new(),
            stack: Stack::default(),
            formatting: Formatting::default(),
            head: None,
            form: None,
            frameset_ok: true,
            foster: false,
            skip_newline: false,
            selections: Vec::new(),
            patches: Vec::new(),
            searched: 0,
            table_text: String::new(),
            reaction: Reaction::Continue,
            tokens: 0,
            copied: 0,
        }
    }

    /// Para analizar un fragmento como contenido de `context`. El árbol se construye dentro de `root`, un `<html>` suelto.
    pub fn for_fragment(doc: &Document, context: NodeId, root: NodeId, options: Options) -> State {
        let document = doc.owner_document(context).unwrap_or(doc.root());
        let mut state = State::for_document(document, options);
        state.context = foreign::open_existing(doc, context);
        state.stack.push(Open::html(root, names::HTML));
        if state.context.as_ref().is_some_and(|open| open.is_html(&names::TEMPLATE)) {
            state.template_modes.push(Mode::InTemplate);
        }
        state.form = doc.inclusive_ancestors(context).find(|&id| doc.is_html(id, &names::FORM));
        state.reset_mode();
        state
    }

    /// Los nodos que el analizador tiene entre manos aunque ya no estén en el árbol.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> {
        let open =
            self.stack.as_slice().iter().flat_map(|open| [Some(open.id), open.contents.map(|place| place.parent)]);
        open.chain([self.head, self.form]).flatten().chain(self.formatting.nodes())
    }

    /// Cuántos nodos se pueden recorrer buscando por el árbol, contando todas las veces. Lo que obliga a buscar es raro, y una página que lo repita
    /// decenas de miles de veces no puede hacer que analizarla cueste horas: agotado esto, se deja de buscar.
    fn search_budget(&self) -> usize {
        1_000_000 + 100 * self.tokens
    }

    /// «Adjusted current node»: el último elemento abierto, o el de contexto si solo queda la raíz de un fragmento.
    fn adjusted_current(&self) -> Option<&Open> {
        match &self.context {
            Some(context) if self.stack.len() == 1 => Some(context),
            _ => self.stack.current(),
        }
    }

    /// «Reset the insertion mode appropriately»: deduce el modo de lo que hay abierto.
    fn reset_mode(&mut self) {
        let open = self.stack.as_slice();
        for (index, item) in open.iter().enumerate().rev() {
            let last = index == 0;
            let item = if last { self.context.as_ref().unwrap_or(item) } else { item };
            let mode = if item.space != Space::Html {
                None
            } else {
                match item.name {
                    names::TD | names::TH if !last => Some(Mode::InCell),
                    names::TR => Some(Mode::InRow),
                    names::TBODY | names::THEAD | names::TFOOT => Some(Mode::InTableBody),
                    names::CAPTION => Some(Mode::InCaption),
                    names::COLGROUP => Some(Mode::InColumnGroup),
                    names::TABLE => Some(Mode::InTable),
                    names::TEMPLATE => Some(self.template_modes.last().copied().unwrap_or(Mode::InTemplate)),
                    names::HEAD if !last => Some(Mode::InHead),
                    names::BODY => Some(Mode::InBody),
                    names::FRAMESET => Some(Mode::InFrameset),
                    names::HTML if self.head.is_none() => Some(Mode::BeforeHead),
                    names::HTML => Some(Mode::AfterHead),
                    _ => None,
                }
            };
            if let Some(mode) = mode {
                self.mode = mode;
                return;
            }
        }
        self.mode = Mode::InBody;
    }
}

/// El estado y el documento, juntos mientras se analiza.
pub(crate) struct Builder<'a> {
    pub doc: &'a mut Document,
    pub s: &'a mut State,
}

impl Sink for Builder<'_> {
    fn text(&mut self, text: &str) {
        let skip = std::mem::take(&mut self.s.skip_newline);
        let text = if skip { text.strip_prefix('\n').unwrap_or(text) } else { text };
        self.s.tokens += 1;
        let mut rest = text;
        while !rest.is_empty() {
            let spaces = rest.find(|c| !is_space(c)).unwrap_or(rest.len());
            // Donde los espacios no se distinguen de lo demás no hace falta separarlos.
            let whole = matches!(
                self.s.mode,
                Mode::InBody | Mode::InCell | Mode::InCaption | Mode::InTemplate | Mode::Text | Mode::InTableText
            );
            let (token, after) = match spaces {
                0 => (Token::Text(rest), ""),
                _ if spaces == rest.len() || !whole => (Token::Space(&rest[..spaces]), &rest[spaces..]),
                _ => (Token::Text(rest), ""),
            };
            self.process(token);
            rest = after;
        }
    }

    fn null(&mut self) {
        // La norma lo trata como texto que casi todos los modos ignoran, pero que antes del `<body>` lo abriría. Los navegadores lo
        // descartan como si no estuviera.
        if !self.uses_html_rules(&Token::Null) {
            self.process(Token::Null);
        }
    }

    fn start_tag(&mut self, name: Name, tag: &mut Tag) -> Reaction {
        self.s.skip_newline = false;
        self.s.tokens += 1;
        let tag = StartTag { name, attrs: std::mem::take(&mut tag.attrs), self_closing: tag.self_closing };
        self.process(Token::Start(tag));
        std::mem::replace(&mut self.s.reaction, Reaction::Continue)
    }

    fn end_tag(&mut self, name: Name) -> Reaction {
        self.s.skip_newline = false;
        self.process(Token::End(name));
        std::mem::replace(&mut self.s.reaction, Reaction::Continue)
    }

    fn comment(&mut self, data: &str) {
        self.s.skip_newline = false;
        self.process(Token::Comment(data));
    }

    fn instruction(&mut self, target: &str, data: &str) {
        self.s.skip_newline = false;
        self.process(Token::Instruction(target, data));
    }

    fn doctype(&mut self, doctype: DoctypeToken) {
        self.s.skip_newline = false;
        self.process(Token::Doctype(doctype));
    }

    fn allows_cdata(&self) -> bool {
        self.s.adjusted_current().is_some_and(|open| open.space != Space::Html)
    }

    fn end_of_file(&mut self) {
        self.process(Token::Eof);
        self.finish();
    }
}

impl Builder<'_> {
    /// «Tree construction dispatcher».
    fn process(&mut self, mut token: Token) {
        while self.dispatch(&mut token) == Again {}
        #[cfg(debug_assertions)]
        self.check_stack();
    }

    fn dispatch(&mut self, token: &mut Token) -> Flow {
        if self.uses_html_rules(token) { self.by_mode(token) } else { self.foreign_content(token) }
    }

    fn uses_html_rules(&self, token: &Token) -> bool {
        let Some(open) = self.s.adjusted_current() else { return true };
        if open.space == Space::Html {
            return true;
        }
        match token {
            Token::Eof => true,
            Token::Space(_) | Token::Text(_) | Token::Null => {
                open.is_text_integration_point() || open.is_html_integration_point()
            }
            Token::Start(tag) => {
                open.is_html_integration_point()
                    || (open.is_text_integration_point() && !matches!(tag.name, names::MGLYPH | names::MALIGNMARK))
                    || (open.space == Space::MathMl && open.name == names::ANNOTATION_XML && tag.name == names::SVG)
            }
            _ => false,
        }
    }

    /// Las reglas del modo de inserción actual.
    fn by_mode(&mut self, token: &mut Token) -> Flow {
        match self.s.mode {
            Mode::Initial => self.initial(token),
            Mode::BeforeHtml => self.before_html(token),
            Mode::BeforeHead => self.before_head(token),
            Mode::InHead => self.in_head(token),
            Mode::InHeadNoscript => self.in_head_noscript(token),
            Mode::AfterHead => self.after_head(token),
            Mode::InBody => self.in_body(token),
            Mode::Text => self.raw_text(token),
            Mode::InTable => self.in_table(token),
            Mode::InTableText => self.in_table_text(token),
            Mode::InCaption => self.in_caption(token),
            Mode::InColumnGroup => self.in_column_group(token),
            Mode::InTableBody => self.in_table_body(token),
            Mode::InRow => self.in_row(token),
            Mode::InCell => self.in_cell(token),
            Mode::InTemplate => self.in_template(token),
            Mode::AfterBody => self.after_body(token),
            Mode::InFrameset => self.in_frameset(token),
            Mode::AfterFrameset => self.after_frameset(token),
            Mode::AfterAfterBody => self.after_after_body(token),
            Mode::AfterAfterFrameset => self.after_after_frameset(token),
        }
    }

    // ------------------------------------------------------------------ dónde se inserta

    /// «Appropriate place for inserting a node». Con más de `max_depth` elementos abiertos, lo nuevo no va dentro del último sino a su lado.
    fn place(&self, max_depth: usize) -> Place {
        let Some(open) = self.s.stack.current() else {
            return Place { parent: self.s.document, before: None };
        };
        if self.s.foster && open.fosters() {
            return self.foster_place();
        }
        if self.s.stack.len() > max_depth
            && let Some(parent) = self.doc.parent(open.id)
        {
            return Place { parent, before: None };
        }
        self.inside(open)
    }

    /// Dónde van los hijos de un elemento abierto.
    fn inside(&self, open: &Open) -> Place {
        let place = open.inside();
        // La marca delante de la que iban puede haberla quitado un guion. Entonces van al final.
        Place { before: place.before.filter(|&mark| self.doc.parent(mark) == Some(place.parent)), ..place }
    }

    /// El sitio de lo que no cabe en una tabla: justo delante de ella.
    fn foster_place(&self) -> Place {
        let whole = Place { parent: self.s.document, before: None };
        let inside = |index| self.s.stack.get(index).map_or(whole, |open| self.inside(open));
        let table = self.s.stack.last_index(&names::TABLE);
        let template = self.s.stack.last_index(&names::TEMPLATE);
        // Una plantilla dentro de la tabla tiene su propio contenido, del que nada sale.
        if let Some(template) = template.filter(|&template| table.is_none_or(|table| template > table)) {
            return inside(template);
        }
        let Some(table) = table else { return inside(0) };
        let id = self.s.stack.as_slice()[table].id;
        match self.doc.parent(id) {
            Some(parent) => Place { parent, before: Some(id) },
            // Un guion ha sacado la tabla del documento.
            None => inside(table.saturating_sub(1)),
        }
    }

    /// Ejecuta algo sacando de las tablas lo que no quepa en ellas.
    fn with_foster(&mut self, action: impl FnOnce(&mut Self) -> Flow) -> Flow {
        self.s.foster = true;
        let flow = action(self);
        self.s.foster = false;
        flow
    }

    // ------------------------------------------------------------------ insertar

    fn insert_text(&mut self, text: &str) {
        // El texto no hace el árbol más hondo.
        let place = self.place(usize::MAX);
        if place.parent != self.s.document {
            self.doc.insert_text(place.parent, place.before, text);
        }
    }

    /// Coloca un nodo que ya tiene todo lo que va a tener.
    fn insert_leaf(&mut self, node: NodeId) {
        self.insert_at(self.place(MAX_DEPTH + 1), node);
    }

    fn insert_at(&mut self, place: Place, node: NodeId) {
        // Un guion puede haber cambiado el árbol de modo que ya no quepa. La norma dice que entonces no se inserta.
        let _ = self.doc.insert_before(place.parent, node, place.before);
    }

    fn insert_comment(&mut self, data: &str) -> Flow {
        let comment = self.doc.create_comment(data);
        self.insert_leaf(comment);
        Done
    }

    fn insert_comment_in(&mut self, parent: NodeId, data: &str) -> Flow {
        let comment = self.doc.create_comment(data);
        let _ = self.doc.append_child(parent, comment);
        Done
    }

    fn insert_instruction_in(&mut self, parent: NodeId, target: &str, data: &str) -> Flow {
        let instruction = self.doc.create_processing_instruction(target, data);
        let _ = self.doc.append_child(parent, instruction);
        Done
    }

    fn insert_instruction(&mut self, target: &str, data: &str) -> Flow {
        let instruction = self.doc.create_processing_instruction(target, data);
        self.insert_leaf(instruction);
        Done
    }

    /// Crea un elemento de HTML sin colocarlo.
    fn create_html(&mut self, name: Name, attrs: Vec<Attr>) -> NodeId {
        self.doc.create_element_in(self.s.document, QualName::html(name), attrs)
    }

    /// «Insert an HTML element»: lo crea, lo coloca y lo deja abierto.
    fn insert_html(&mut self, name: Name, attrs: Vec<Attr>) -> NodeId {
        let id = self.create_html(name.clone(), attrs);
        self.insert_at(self.place(MAX_DEPTH), id);
        self.associate_form(id, &name);
        let contents = match name {
            names::TEMPLATE => self.doc.element(id).and_then(|element| element.template_contents()),
            _ => None,
        };
        let contents = contents.map(|parent| Place { parent, before: None });
        self.s.stack.push(Open { contents, ..Open::html(id, name) });
        id
    }

    fn insert(&mut self, tag: &mut StartTag) -> NodeId {
        self.insert_html(tag.name.clone(), std::mem::take(&mut tag.attrs))
    }

    /// Inserta un elemento sin contenido, como `<br>`: no llega a abrirse.
    fn insert_void(&mut self, tag: &mut StartTag) -> Flow {
        let id = self.create_html(tag.name.clone(), std::mem::take(&mut tag.attrs));
        self.insert_leaf(id);
        self.associate_form(id, &tag.name);
        Done
    }

    /// Inserta un elemento cuyo contenido es texto y avisa al tokenizador.
    fn insert_raw(&mut self, tag: &mut StartTag, raw: RawText) -> Flow {
        self.insert(tag);
        self.s.reaction = Reaction::Raw(raw);
        self.s.original_mode = self.s.mode;
        self.s.mode = Mode::Text;
        Done
    }

    /// Recuerda a qué formulario pertenece un control que no ha quedado dentro de él.
    fn associate_form(&mut self, control: NodeId, name: &Name) {
        let Some(form) = self.s.form else { return };
        let is_control = matches!(
            *name,
            names::BUTTON
                | names::FIELDSET
                | names::IMG
                | names::INPUT
                | names::OBJECT
                | names::OUTPUT
                | names::SELECT
                | names::TEXTAREA
        );
        if !is_control || self.s.stack.has(&names::TEMPLATE) {
            return;
        }
        let is_inside = self.s.stack.position(form).is_some() && self.doc.contains(form, control);
        if !is_inside && self.doc.tree_root(form) == self.doc.tree_root(control) {
            self.doc.associate_form(control, form);
        }
    }

    /// Añade a un elemento ya abierto los atributos que no tenga: `<html>` y `<body>` pueden aparecer varias veces.
    fn merge_attributes(&mut self, id: NodeId, attrs: Vec<Attr>) {
        // Un elemento con tantos no los lleva a propósito, y buscar en ellos por cada etiqueta repetida saldría caro.
        const MAX: usize = 1000;
        for attr in attrs {
            let Some(element) = self.doc.element(id) else { return };
            if element.attrs().len() < MAX && !element.has_attr(attr.local_name()) {
                self.doc.set_attr(id, attr.local_name().clone(), attr.value());
            }
        }
    }

    // ------------------------------------------------------------------ cerrar

    fn pop(&mut self) -> Option<Open> {
        let open = self.s.stack.pop()?;
        self.closed(&open);
        Some(open)
    }

    /// Lo que pasa cuando un elemento deja de estar abierto.
    fn closed(&mut self, open: &Open) {
        if open.space != Space::Html {
            return;
        }
        match open.name {
            names::OPTION => self.option_closed(open.id),
            names::SELECT => self.select_closed(open.id),
            names::TEMPLATE => self.template_closed(open.id, open.contents),
            _ => {}
        }
    }

    /// Cierra elementos hasta que queden `depth` abiertos.
    fn pop_to(&mut self, depth: usize) {
        while self.s.stack.len() > depth {
            self.pop();
        }
    }

    /// Cierra hasta el último con ese nombre, incluido.
    fn pop_until(&mut self, name: &Name) {
        self.pop_until_any(std::slice::from_ref(name));
    }

    fn pop_until_any(&mut self, wanted: &[Name]) {
        while let Some(open) = self.pop() {
            if open.is_any(wanted) {
                return;
            }
        }
    }

    /// «Generate implied end tags»: cierra lo que no hace falta cerrar a mano. `except` se deja abierto.
    fn close_implied(&mut self, except: Option<&Name>) {
        const IMPLIED: [Name; 10] = [
            names::DD,
            names::DT,
            names::LI,
            names::OPTGROUP,
            names::OPTION,
            names::P,
            names::RB,
            names::RP,
            names::RT,
            names::RTC,
        ];
        while self.s.stack.current().is_some_and(|open| open.is_any(&IMPLIED) && except != Some(&open.name)) {
            self.pop();
        }
    }

    /// Cierra un `<p>` abierto, si lo hay.
    fn close_p(&mut self) {
        if self.s.stack.in_scope(&names::P, Scope::Button) {
            self.close_implied(Some(&names::P));
            self.pop_until(&names::P);
        }
    }

    /// El archivo se ha acabado: cierra todo lo que siga abierto.
    fn finish(&mut self) {
        self.pop_to(0);
    }

    /// Ningún elemento puede estar abierto dos veces.
    #[cfg(debug_assertions)]
    fn check_stack(&self) {
        let open = self.s.stack.as_slice();
        if open.len() < 64 {
            let is_unique = |(i, item): (usize, &Open)| open[..i].iter().all(|other| other.id != item.id);
            debug_assert!(open.iter().enumerate().all(is_unique), "hay un elemento abierto dos veces");
        }
    }
}

/// Si un texto no cuenta como contenido a la hora de decidir si un `<frameset>` puede sustituir al `<body>`. Los U+FFFD son U+0000 que ya
/// se han cambiado, y tampoco cuentan.
fn is_blank(text: &str) -> bool {
    text.chars().all(|c| is_space(c) || c == '\u{fffd}')
}

/// Los espacios que cuentan al construir el árbol. El `\r` solo puede venir de un `&#13;`.
fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}

fn doctype_node(token: &DoctypeToken) -> Doctype {
    let text = |id: &Option<String>| id.clone().unwrap_or_default();
    Doctype { name: text(&token.name), public_id: text(&token.public_id), system_id: text(&token.system_id) }
}
