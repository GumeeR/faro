//! Del principio del documento al `<body>`.

use faro_dom::{Attr, Name, NodeId, names};

use super::Flow::{Again, Done};
use super::stack::Open;
use super::{Builder, Flow, Mode, StartTag, Token, doctype_node, quirks};
use crate::tokenizer::RawText;

impl Builder<'_> {
    /// «Initial»: solo aquí cuenta el `<!DOCTYPE>`.
    pub(super) fn initial(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(_) => return Done,
            Token::Comment(data) => return self.insert_comment(data),
            Token::Instruction(target, data) => return self.insert_instruction(target, data),
            Token::Doctype(doctype) => {
                let mode = quirks::mode(doctype, self.s.options.iframe_srcdoc);
                let node = self.doc.create_doctype(doctype_node(doctype));
                let _ = self.doc.append_child(self.s.document, node);
                self.doc.set_quirks(self.s.document, mode);
                self.s.mode = Mode::BeforeHtml;
                return Done;
            }
            _ => {}
        }
        if !self.s.options.iframe_srcdoc {
            self.doc.set_quirks(self.s.document, faro_dom::QuirksMode::Quirks);
        }
        self.s.mode = Mode::BeforeHtml;
        Again
    }

    pub(super) fn before_html(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(_) | Token::Doctype(_) => return Done,
            Token::Comment(data) => return self.insert_comment(data),
            Token::Instruction(target, data) => return self.insert_instruction(target, data),
            Token::Start(tag) if tag.name == names::HTML => {
                self.insert(tag);
                self.s.mode = Mode::BeforeHead;
                return Done;
            }
            Token::End(name) if !matches!(*name, names::HEAD | names::BODY | names::HTML | names::BR) => return Done,
            _ => {}
        }
        self.insert_html(names::HTML, Vec::new());
        self.s.mode = Mode::BeforeHead;
        Again
    }

    pub(super) fn before_head(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(_) | Token::Doctype(_) => return Done,
            Token::Comment(data) => return self.insert_comment(data),
            Token::Instruction(target, data) => return self.insert_instruction(target, data),
            Token::Start(tag) if tag.name == names::HTML => return self.in_body(token),
            Token::Start(tag) if tag.name == names::HEAD => {
                let attrs = std::mem::take(&mut tag.attrs);
                self.open_head(attrs);
                return Done;
            }
            Token::End(name) if !matches!(*name, names::HEAD | names::BODY | names::HTML | names::BR) => return Done,
            _ => {}
        }
        self.open_head(Vec::new());
        Again
    }

    fn open_head(&mut self, attrs: Vec<Attr>) {
        self.s.head = Some(self.insert_html(names::HEAD, attrs));
        self.s.mode = Mode::InHead;
    }

    pub(super) fn in_head(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(text) => {
                self.insert_text(text);
                return Done;
            }
            Token::Comment(data) => return self.insert_comment(data),
            Token::Instruction(target, data) => return self.insert_instruction(target, data),
            Token::Doctype(_) => return Done,
            Token::Start(tag) => match tag.name {
                names::HTML => return self.in_body(token),
                names::BASE | names::BASEFONT | names::BGSOUND | names::LINK | names::META => {
                    return self.insert_void(tag);
                }
                names::TITLE => return self.insert_raw(tag, RawText::RcData),
                names::NOFRAMES | names::STYLE => return self.insert_raw(tag, RawText::RawText),
                names::NOSCRIPT if self.s.options.scripting => return self.insert_raw(tag, RawText::RawText),
                names::NOSCRIPT => {
                    self.insert(tag);
                    self.s.mode = Mode::InHeadNoscript;
                    return Done;
                }
                names::SCRIPT => return self.insert_script(tag),
                names::TEMPLATE => return self.open_template(tag),
                names::HEAD => return Done,
                _ => {}
            },
            Token::End(name) => match *name {
                names::HEAD => {
                    self.pop();
                    self.s.mode = Mode::AfterHead;
                    return Done;
                }
                names::TEMPLATE => return self.close_template(),
                names::BODY | names::HTML | names::BR => {}
                _ => return Done,
            },
            _ => {}
        }
        self.pop();
        self.s.mode = Mode::AfterHead;
        Again
    }

    fn insert_script(&mut self, tag: &mut StartTag) -> Flow {
        let attrs = std::mem::take(&mut tag.attrs);
        let id = self.insert_html(names::SCRIPT, attrs);
        self.mark_script(id);
        self.s.reaction = crate::tokenizer::Reaction::Raw(RawText::Script);
        self.s.original_mode = self.s.mode;
        self.s.mode = Mode::Text;
        Done
    }

    /// Apunta en un `<script>` lo que necesita quien vaya a ejecutarlo.
    pub(super) fn mark_script(&mut self, id: NodeId) {
        self.doc.set_force_async(id, !self.s.options.scripting && self.s.context.is_none());
        // Los que llegan con `innerHTML` no se ejecutan nunca.
        self.doc.set_already_started(id, self.s.context.is_some());
    }

    /// «In head noscript»: con los guiones desactivados, en el `<head>` solo valen los elementos que no se ven.
    pub(super) fn in_head_noscript(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Doctype(_) => return Done,
            Token::Space(_) | Token::Comment(_) | Token::Instruction(..) => return self.in_head(token),
            Token::Start(tag) => match tag.name {
                names::HTML => return self.in_body(token),
                names::BASEFONT | names::BGSOUND | names::LINK | names::META | names::NOFRAMES | names::STYLE => {
                    return self.in_head(token);
                }
                names::HEAD | names::NOSCRIPT => return Done,
                _ => {}
            },
            Token::End(name) if *name == names::NOSCRIPT => {
                self.pop();
                self.s.mode = Mode::InHead;
                return Done;
            }
            Token::End(name) if *name != names::BR => return Done,
            _ => {}
        }
        self.pop();
        self.s.mode = Mode::InHead;
        Again
    }

    pub(super) fn after_head(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(text) => {
                self.insert_text(text);
                return Done;
            }
            Token::Comment(data) => return self.insert_comment(data),
            Token::Instruction(target, data) => return self.insert_instruction(target, data),
            Token::Doctype(_) => return Done,
            Token::Start(tag) => match tag.name {
                names::HTML => return self.in_body(token),
                names::BODY => {
                    self.insert(tag);
                    self.s.frameset_ok = false;
                    self.s.mode = Mode::InBody;
                    return Done;
                }
                names::FRAMESET => {
                    self.insert(tag);
                    self.s.mode = Mode::InFrameset;
                    return Done;
                }
                ref name if belongs_in_head(name) => return self.back_in_head(token),
                names::HEAD => return Done,
                _ => {}
            },
            Token::End(name) => match *name {
                names::TEMPLATE => return self.close_template(),
                names::BODY | names::HTML | names::BR => {}
                _ => return Done,
            },
            _ => {}
        }
        self.insert_html(names::BODY, Vec::new());
        self.s.mode = Mode::InBody;
        Again
    }

    /// Un `<title>` o un `<script>` después de `</head>` acaba dentro del `<head>`, que se vuelve a abrir un momento.
    fn back_in_head(&mut self, token: &mut Token) -> Flow {
        let Some(head) = self.s.head else { return Done };
        self.s.stack.push(Open::html(head, names::HEAD));
        let flow = self.in_head(token);
        if let Some(index) = self.s.stack.position(head) {
            self.s.stack.remove(index);
        }
        flow
    }
}

/// Lo que se trata con las reglas del `<head>` esté donde esté.
pub(super) fn belongs_in_head(name: &Name) -> bool {
    matches!(
        *name,
        names::BASE
            | names::BASEFONT
            | names::BGSOUND
            | names::LINK
            | names::META
            | names::NOFRAMES
            | names::SCRIPT
            | names::STYLE
            | names::TEMPLATE
            | names::TITLE
    )
}
