//! Etiquetas y atributos.

use faro_dom::{Attr, Name};

use super::markup::push_without_nulls;
use super::{Progress, RawText, Reaction, Sink, State, Tokenizer, is_space};

/// A partir de cuántos atributos se buscan los repetidos en un conjunto y no uno a uno.
const MANY: usize = 24;

impl Tokenizer {
    pub(super) fn begin_tag(&mut self, is_end: bool, taken: usize) -> Progress {
        self.tag.name.clear();
        self.tag.attrs.clear();
        self.tag.self_closing = false;
        self.many_attrs.clear();
        self.is_end_tag = is_end;
        self.state = State::TagName;
        Progress::Taken(taken)
    }

    pub(super) fn tag_name(&mut self, rest: &str, sink: &mut impl Sink) -> Progress {
        let end = rest.bytes().position(|b| is_space(b) || matches!(b, b'/' | b'>')).unwrap_or(rest.len());
        push_lowercase(&mut self.tag.name, &rest[..end]);
        if end == rest.len() {
            return Progress::Taken(end);
        }
        self.after_name(rest.as_bytes()[end], end + 1, sink)
    }

    /// El carácter que sigue al nombre de la etiqueta o a un valor entre comillas.
    fn after_name(&mut self, next: u8, taken: usize, sink: &mut impl Sink) -> Progress {
        match next {
            b'>' => self.emit_tag(taken, sink),
            b'/' => self.go(State::SelfClosing, taken),
            _ => self.go(State::BeforeAttrName, taken),
        }
    }

    fn go(&mut self, state: State, taken: usize) -> Progress {
        self.state = state;
        Progress::Taken(taken)
    }

    pub(super) fn before_attr_name(&mut self, rest: &str) -> Progress {
        let start = spaces(rest);
        match rest.as_bytes().get(start) {
            None => Progress::Taken(start),
            Some(b'/' | b'>') => self.go(State::AfterAttrName, start),
            // Un `=` aquí es parte del nombre: `<a =b>` tiene un atributo llamado `=b`.
            Some(b'=') => {
                self.attr_name.push('=');
                self.go(State::AttrName, start + 1)
            }
            Some(_) => self.go(State::AttrName, start),
        }
    }

    pub(super) fn attr_name(&mut self, rest: &str) -> Progress {
        let end = rest.bytes().position(|b| is_space(b) || matches!(b, b'/' | b'>' | b'=')).unwrap_or(rest.len());
        push_lowercase(&mut self.attr_name, &rest[..end]);
        match rest.as_bytes().get(end) {
            None => Progress::Taken(end),
            Some(b'=') => self.go(State::BeforeAttrValue, end + 1),
            Some(_) => self.go(State::AfterAttrName, end),
        }
    }

    pub(super) fn after_attr_name(&mut self, rest: &str, sink: &mut impl Sink) -> Progress {
        let start = spaces(rest);
        match rest.as_bytes().get(start) {
            None => Progress::Taken(start),
            Some(b'=') => self.go(State::BeforeAttrValue, start + 1),
            Some(b'/') => {
                self.finish_attr();
                self.go(State::SelfClosing, start + 1)
            }
            Some(b'>') => {
                self.finish_attr();
                self.emit_tag(start + 1, sink)
            }
            Some(_) => {
                self.finish_attr();
                self.go(State::BeforeAttrName, start)
            }
        }
    }

    pub(super) fn before_attr_value(&mut self, rest: &str, sink: &mut impl Sink) -> Progress {
        let start = spaces(rest);
        match rest.as_bytes().get(start) {
            None => Progress::Taken(start),
            Some(&quote @ (b'"' | b'\'')) => self.go(State::AttrValue(quote), start + 1),
            Some(b'>') => {
                self.finish_attr();
                self.emit_tag(start + 1, sink)
            }
            Some(_) => self.go(State::AttrValue(0), start),
        }
    }

    pub(super) fn attr_value(&mut self, rest: &str, last: bool, quote: u8, sink: &mut impl Sink) -> Progress {
        let is_end = |b: u8| if quote == 0 { is_space(b) || b == b'>' } else { b == quote };
        let end = rest.bytes().position(|b| b == b'&' || is_end(b)).unwrap_or(rest.len());
        push_without_nulls(&mut self.attr_value, &rest[..end]);
        match rest.as_bytes().get(end) {
            None => Progress::Taken(end),
            Some(b'&') if end > 0 => Progress::Taken(end),
            Some(b'&') => self.reference(rest, last, sink),
            Some(b'>') if quote == 0 => {
                self.finish_attr();
                self.emit_tag(end + 1, sink)
            }
            Some(_) => {
                self.finish_attr();
                self.go(if quote == 0 { State::BeforeAttrName } else { State::AfterAttrValue }, end + 1)
            }
        }
    }

    /// Tras las comillas de un valor debería venir un espacio. Si falta, se sigue como si estuviera.
    pub(super) fn after_attr_value(&mut self, rest: &str, sink: &mut impl Sink) -> Progress {
        match rest.as_bytes()[0] {
            b if is_space(b) || matches!(b, b'/' | b'>') => self.after_name(b, 1, sink),
            _ => self.go(State::BeforeAttrName, 0),
        }
    }

    pub(super) fn self_closing(&mut self, rest: &str, sink: &mut impl Sink) -> Progress {
        if rest.starts_with('>') {
            self.tag.self_closing = true;
            return self.emit_tag(1, sink);
        }
        self.go(State::BeforeAttrName, 0)
    }

    /// Guarda el atributo que se acaba de leer, salvo que ya hubiera uno con el mismo nombre: gana el primero.
    fn finish_attr(&mut self) {
        if !self.attr_name.is_empty() && !self.is_end_tag {
            let name = Name::new(&self.attr_name);
            let attrs = &mut self.tag.attrs;
            if attrs.len() == MANY {
                self.many_attrs.extend(attrs.iter().map(|attr| attr.local_name().clone()));
            }
            let is_new = if attrs.len() < MANY {
                attrs.iter().all(|attr| *attr.local_name() != name)
            } else {
                self.many_attrs.insert(name.clone())
            };
            if is_new {
                attrs.push(Attr::new(name, &*self.attr_value));
            }
        }
        self.attr_name.clear();
        self.attr_value.clear();
    }

    fn emit_tag(&mut self, taken: usize, sink: &mut impl Sink) -> Progress {
        self.state = State::Data;
        let name = Name::new(&self.tag.name);
        let reaction = if self.is_end_tag { sink.end_tag(name) } else { sink.start_tag(name, &mut self.tag) };
        match reaction {
            Reaction::Continue => {}
            Reaction::Raw(raw) => {
                self.state = State::Raw(raw);
                self.script = Default::default();
                self.raw_end = (raw != RawText::PlainText).then(|| self.tag.name.clone());
            }
            Reaction::Pause(script) => return Progress::Paused(taken, script),
        }
        Progress::Taken(taken)
    }
}

fn spaces(text: &str) -> usize {
    text.bytes().position(|b| !is_space(b)).unwrap_or(text.len())
}

fn push_lowercase(out: &mut String, text: &str) {
    let start = out.len();
    push_without_nulls(out, text);
    out[start..].make_ascii_lowercase();
}
