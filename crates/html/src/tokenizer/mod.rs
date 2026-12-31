//! Tokenizador: de texto a etiquetas, comentarios y texto.
//!
//! Es la máquina de estados de la norma, con dos diferencias que no se notan desde fuera. Una, que avanza por tramos y no carácter a
//! carácter. Otra, que cuando necesita ver más de un carácter para decidir (`<!DOCTYPE`, `&notin;`, `</script`) no los va guardando en un
//! búfer: si no han llegado todos dice que [le falta entrada](Progress::Short) y vuelve a empezar desde el mismo sitio cuando los haya. Esa
//! mirada adelante es siempre corta. Lo que puede ser tan largo como quiera la página (un valor, un comentario, las cifras de `&#…;`)
//! sí se consume a medida que llega.

mod entities;
mod markup;
mod references;
mod script;
mod tag;

use faro_dom::{Attr, Name, NodeId};

use crate::input::Input;
pub(crate) use references::find_entity;

pub(crate) use markup::DoctypeToken;

/// Una etiqueta de apertura o de cierre.
#[derive(Debug, Default)]
pub(crate) struct Tag {
    /// En minúsculas.
    pub name: String,
    /// Sin repetidos. Quien crea el elemento se los lleva.
    pub attrs: Vec<Attr>,
    /// Acaba en `/>`.
    pub self_closing: bool,
}

/// Quien recibe lo que se va reconociendo.
pub(crate) trait Sink {
    /// Texto sin ningún U+0000. El mismo texto puede llegar partido en varias llamadas.
    fn text(&mut self, text: &str);
    /// Un U+0000 en un contexto en el que qué hacer con él depende del árbol.
    fn null(&mut self);
    fn start_tag(&mut self, name: Name, tag: &mut Tag) -> Reaction;
    fn end_tag(&mut self, name: Name) -> Reaction;
    fn comment(&mut self, data: &str);
    fn instruction(&mut self, target: &str, data: &str);
    fn doctype(&mut self, doctype: DoctypeToken);
    /// Si `<![CDATA[` abre una sección: solo dentro de SVG y MathML.
    fn allows_cdata(&self) -> bool;
    fn end_of_file(&mut self);
}

/// Qué ha de hacer el tokenizador después de entregar una etiqueta.
#[derive(Debug)]
pub(crate) enum Reaction {
    /// Seguir leyendo HTML.
    Continue,
    /// Lo que sigue es texto hasta la etiqueta de cierre.
    Raw(RawText),
    /// Parar: hay que ejecutar este guion antes de seguir.
    Pause(NodeId),
}

/// Contenido que no se lee como HTML corriente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)] // RAWTEXT es el nombre que le da la norma.
pub(crate) enum RawText {
    /// `<title>` y `<textarea>`: solo se reconocen las referencias de carácter.
    RcData,
    /// `<style>`, `<iframe>` y otros: nada.
    RawText,
    /// `<script>`: nada, salvo la vieja costumbre de encerrarlo en `<!-- … -->`.
    Script,
    /// `<plaintext>`: nada, y no se cierra nunca.
    PlainText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Data,
    Raw(RawText),
    /// Las cifras de `&#…;` o de `&#x…;`.
    Digits(references::Radix),
    TagName,
    BeforeAttrName,
    AttrName,
    AfterAttrName,
    BeforeAttrValue,
    /// Valor entre comillas de esa clase, o sin ellas si es un cero.
    AttrValue(u8),
    AfterAttrValue,
    SelfClosing,
    Comment(markup::CommentState),
    BogusComment,
    Doctype,
    Instruction,
    Cdata,
}

/// Cuánto ha avanzado un estado.
enum Progress {
    /// Bytes leídos.
    Taken(usize),
    /// Con lo que hay no se puede decidir. Nunca ocurre cuando no va a llegar más.
    Short,
    /// Bytes leídos hasta el final de una etiqueta que obliga a parar.
    Paused(usize, NodeId),
}

/// Por qué se ha detenido [`Tokenizer::run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// Hay que ejecutar un guion.
    Script(NodeId),
    /// No queda texto hasta el punto de inserción, o hasta que llegue más.
    Starved,
    /// Se ha entregado el final del archivo.
    End,
}

/// Estado entre un trozo de entrada y el siguiente.
#[derive(Debug)]
pub(crate) struct Tokenizer {
    state: State,
    /// Adónde se vuelve después de una referencia numérica.
    back: State,
    code: u32,
    /// Nombre de la etiqueta de cierre que acaba un [`State::Raw`]. Nada si ninguna: es lo que pasa en `title.innerHTML = '…'`.
    raw_end: Option<String>,
    script: script::Escape,
    tag: Tag,
    is_end_tag: bool,
    attr_name: String,
    attr_value: String,
    /// Los nombres de `tag.attrs`, cuando son tantos que buscarlos uno a uno saldría caro.
    many_attrs: std::collections::HashSet<Name>,
    /// Lo que se lleva de un comentario, de un `<!DOCTYPE>` o de una instrucción de proceso.
    buffer: String,
    ended: bool,
}

impl Default for Tokenizer {
    fn default() -> Tokenizer {
        Tokenizer::new()
    }
}

impl Tokenizer {
    pub fn new() -> Tokenizer {
        Tokenizer {
            state: State::Data,
            back: State::Data,
            code: 0,
            raw_end: None,
            script: script::Escape::default(),
            tag: Tag::default(),
            is_end_tag: false,
            attr_name: String::new(),
            attr_value: String::new(),
            many_attrs: std::collections::HashSet::new(),
            buffer: String::new(),
            ended: false,
        }
    }

    /// Empieza en un contexto de texto que ninguna etiqueta de cierre puede acabar.
    pub fn for_fragment(raw: Option<RawText>) -> Tokenizer {
        Tokenizer { state: raw.map_or(State::Data, State::Raw), ..Tokenizer::new() }
    }

    /// Si se ha leído parte de una etiqueta, de un comentario o de algo que aún no se ha entregado.
    pub fn is_inside_token(&self) -> bool {
        !matches!(self.state, State::Data | State::Raw(_))
    }

    /// Lee todo lo que puede.
    pub fn run(&mut self, input: &mut Input, sink: &mut impl Sink) -> Stop {
        if self.ended {
            return Stop::End;
        }
        loop {
            let (rest, last) = (input.rest(), input.is_last());
            match if rest.is_empty() { Progress::Short } else { self.step(rest, last, sink) } {
                Progress::Taken(n) => input.advance(n),
                Progress::Paused(n, script) => {
                    input.advance(n);
                    return Stop::Script(script);
                }
                Progress::Short if input.extend() => {}
                Progress::Short if last => {
                    self.finish(sink);
                    return Stop::End;
                }
                Progress::Short => return Stop::Starved,
            }
        }
    }

    /// Avanza un estado. `rest` no está vacío. Con `last` no vendrá nada detrás.
    fn step(&mut self, rest: &str, last: bool, sink: &mut impl Sink) -> Progress {
        match self.state {
            State::Data => self.data(rest, last, sink),
            State::Raw(RawText::RcData) => self.raw_text(rest, last, sink, true),
            State::Raw(RawText::RawText) => self.raw_text(rest, last, sink, false),
            State::Raw(RawText::Script) => self.script_data(rest, last, sink),
            State::Raw(RawText::PlainText) => Progress::Taken(text_run(rest, |_| false, sink)),
            State::Digits(radix) => self.digits(rest, radix, sink),
            State::TagName => self.tag_name(rest, sink),
            State::BeforeAttrName => self.before_attr_name(rest),
            State::AttrName => self.attr_name(rest),
            State::AfterAttrName => self.after_attr_name(rest, sink),
            State::BeforeAttrValue => self.before_attr_value(rest, sink),
            State::AttrValue(quote) => self.attr_value(rest, last, quote, sink),
            State::AfterAttrValue => self.after_attr_value(rest, sink),
            State::SelfClosing => self.self_closing(rest, sink),
            State::Comment(state) => self.comment(rest, state, sink),
            State::BogusComment | State::Doctype | State::Instruction => self.until_gt(rest, sink),
            State::Cdata => self.cdata(rest, last, sink),
        }
    }

    fn data(&mut self, rest: &str, last: bool, sink: &mut impl Sink) -> Progress {
        let end = rest.bytes().position(|b| matches!(b, b'<' | b'&' | 0)).unwrap_or(rest.len());
        if end > 0 {
            sink.text(&rest[..end]);
            return Progress::Taken(end);
        }
        match rest.as_bytes()[0] {
            b'<' => self.tag_open(rest, last, sink),
            b'&' => self.reference(rest, last, sink),
            _ => {
                sink.null();
                Progress::Taken(1)
            }
        }
    }

    /// Lo que sigue a un `<` en HTML corriente.
    fn tag_open(&mut self, rest: &str, last: bool, sink: &mut impl Sink) -> Progress {
        let bytes = rest.as_bytes();
        match (bytes.get(1), bytes.get(2)) {
            (Some(b'a'..=b'z' | b'A'..=b'Z'), _) => self.begin_tag(false, 1),
            (Some(b'/'), Some(b'a'..=b'z' | b'A'..=b'Z')) => self.begin_tag(true, 2),
            // `</>` desaparece.
            (Some(b'/'), Some(b'>')) => Progress::Taken(3),
            (Some(b'/'), Some(_)) => self.begin_buffer(State::BogusComment, 2),
            (Some(b'!'), _) => self.markup_declaration(rest, last, sink),
            (Some(b'?'), _) => self.begin_buffer(State::Instruction, 2),
            (None, _) | (Some(b'/'), None) if !last => Progress::Short,
            _ => literal_lt(rest, last, sink),
        }
    }

    /// Empieza a acumular algo que acaba en `>`.
    fn begin_buffer(&mut self, state: State, taken: usize) -> Progress {
        self.buffer.clear();
        self.state = state;
        Progress::Taken(taken)
    }

    /// Texto de `<title>`, `<style>` y compañía, hasta su etiqueta de cierre.
    fn raw_text(&mut self, rest: &str, last: bool, sink: &mut impl Sink, references: bool) -> Progress {
        // En `textarea.innerHTML` los navegadores descartan los U+0000, y en un `<textarea>` de la página los cambian por U+FFFD.
        if references && self.raw_end.is_none() && rest.starts_with('\0') {
            return Progress::Taken(1);
        }
        let taken = text_run(rest, |b| b == b'<' || (references && b == b'&'), sink);
        if taken > 0 {
            return Progress::Taken(taken);
        }
        if rest.starts_with('&') {
            return self.reference(rest, last, sink);
        }
        match self.matches_raw_end(rest, last) {
            Matched::Yes(_) => self.begin_raw_end(),
            Matched::Unknown => Progress::Short,
            Matched::No => literal_lt(rest, last, sink),
        }
    }

    /// Si `rest` empieza por la etiqueta que cierra el texto actual.
    fn matches_raw_end(&self, rest: &str, last: bool) -> Matched {
        match &self.raw_end {
            Some(name) => matches_name(rest, "</", name, last),
            None => Matched::No,
        }
    }

    /// Lee `</` y deja que la etiqueta de cierre siga su curso normal.
    fn begin_raw_end(&mut self) -> Progress {
        self.begin_tag(true, 2)
    }

    /// Se ha acabado la entrada: entrega lo que hubiera a medias, si la norma lo aprovecha, y el final del archivo.
    fn finish(&mut self, sink: &mut impl Sink) {
        match self.state {
            State::Digits(_) => self.finish_digits(sink),
            State::Comment(_) => sink.comment(&self.buffer),
            State::BogusComment | State::Doctype | State::Instruction => self.finish_buffer(sink, true),
            _ => {}
        }
        self.ended = true;
        sink.end_of_file();
    }
}

/// Resultado de comparar con algo de lo que quizá no ha llegado todo.
enum Matched {
    /// Coincide, y ocupa tantos bytes con el carácter que lo termina.
    Yes(usize),
    No,
    /// Coincide hasta donde se ve.
    Unknown,
}

/// Compara `rest` con `prefix`, el nombre de una etiqueta (sin distinguir mayúsculas) y lo que ha de seguir a un nombre entero.
fn matches_name(rest: &str, prefix: &str, name: &str, last: bool) -> Matched {
    let mut bytes = rest.bytes();
    for expected in prefix.bytes().chain(name.bytes()) {
        match bytes.next() {
            Some(b) if b.eq_ignore_ascii_case(&expected) => {}
            None if !last => return Matched::Unknown,
            _ => return Matched::No,
        }
    }
    match bytes.next() {
        Some(b) if is_space(b) || b == b'/' || b == b'>' => Matched::Yes(prefix.len() + name.len() + 1),
        None if !last => Matched::Unknown,
        _ => Matched::No,
    }
}

/// Un `<` que no abre nada es texto. Para saberlo los navegadores ya han leído el carácter siguiente y, si era un U+0000, lo han cambiado:
/// por eso este no se descarta como los demás.
fn literal_lt(rest: &str, last: bool, sink: &mut impl Sink) -> Progress {
    match rest.as_bytes().get(1) {
        None if !last => Progress::Short,
        Some(0) => {
            sink.text("<\u{fffd}");
            Progress::Taken(2)
        }
        _ => {
            sink.text("<");
            Progress::Taken(1)
        }
    }
}

/// Entrega texto hasta el primer byte que cumpla `stops`, cambiando cada U+0000 por U+FFFD. Devuelve cuánto ha leído.
fn text_run(rest: &str, stops: impl Fn(u8) -> bool, sink: &mut impl Sink) -> usize {
    let end = rest.bytes().position(|b| b == 0 || stops(b)).unwrap_or(rest.len());
    if end > 0 {
        sink.text(&rest[..end]);
        end
    } else if rest.starts_with('\0') {
        sink.text("\u{fffd}");
        1
    } else {
        0
    }
}

/// Espacio entre atributos. El `\r` ya se ha convertido en `\n` al entrar.
fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\x0c' | b' ')
}
