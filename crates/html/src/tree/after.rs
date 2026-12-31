//! Plantillas, `<frameset>` y lo que viene detrás del final del documento.

use faro_dom::names;

use super::Flow::{Again, Done};
use super::{Builder, Flow, Mode, Token, is_space};

impl Builder<'_> {
    /// Dentro de una `<template>` puede haber filas de tabla sueltas, columnas o cualquier otra cosa: la primera etiqueta decide el modo.
    pub(super) fn in_template(&mut self, token: &mut Token) -> Flow {
        let mode = match token {
            Token::End(name) if *name == names::TEMPLATE => return self.in_head(token),
            Token::End(_) => return Done,
            Token::Start(tag) => match tag.name {
                // La norma añade `<base>`, `<title>` y otros del `<head>`. En Chromium, esos ya deciden que lo que sigue no es una tabla.
                names::LINK | names::META | names::SCRIPT | names::STYLE | names::TEMPLATE => {
                    return self.in_head(token);
                }
                names::CAPTION | names::COLGROUP | names::TBODY | names::TFOOT | names::THEAD => Mode::InTable,
                names::COL => Mode::InColumnGroup,
                names::TR => Mode::InTableBody,
                names::TD | names::TH => Mode::InRow,
                _ => Mode::InBody,
            },
            Token::Eof => {
                if !self.s.stack.has(&names::TEMPLATE) {
                    return Done;
                }
                self.leave_template();
                return Again;
            }
            _ => return self.in_body(token),
        };
        if let Some(last) = self.s.template_modes.last_mut() {
            *last = mode;
        }
        self.s.mode = mode;
        Again
    }

    pub(super) fn after_body(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(_) => return self.in_body(token),
            // Va al final de `<html>`, detrás del `<body>`.
            Token::Comment(data) => {
                let root = self.s.stack.get(0).map_or(self.s.document, |open| open.id);
                return self.insert_comment_in(root, data);
            }
            Token::Instruction(target, data) => {
                let root = self.s.stack.get(0).map_or(self.s.document, |open| open.id);
                return self.insert_instruction_in(root, target, data);
            }
            Token::Doctype(_) | Token::Eof => return Done,
            Token::Start(tag) if tag.name == names::HTML => return self.in_body(token),
            Token::End(name) if *name == names::HTML => {
                if self.s.context.is_none() {
                    self.s.mode = Mode::AfterAfterBody;
                }
                return Done;
            }
            _ => {}
        }
        self.s.mode = Mode::InBody;
        Again
    }

    pub(super) fn after_after_body(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Comment(data) => return self.insert_comment_in(self.s.document, data),
            Token::Instruction(target, data) => return self.insert_instruction_in(self.s.document, target, data),
            Token::Space(_) | Token::Doctype(_) => return self.in_body(token),
            Token::Start(tag) if tag.name == names::HTML => return self.in_body(token),
            Token::Eof => return Done,
            _ => {}
        }
        self.s.mode = Mode::InBody;
        Again
    }

    pub(super) fn in_frameset(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(text) | Token::Text(text) => return self.insert_only_spaces(text),
            Token::Comment(data) => return self.insert_comment(data),
            Token::Instruction(target, data) => return self.insert_instruction(target, data),
            Token::Start(tag) => match tag.name {
                names::HTML => return self.in_body(token),
                names::FRAMESET => {
                    self.insert(tag);
                }
                names::FRAME => return self.insert_void(tag),
                names::NOFRAMES => return self.in_head(token),
                _ => {}
            },
            Token::End(name) if *name == names::FRAMESET && self.s.stack.len() > 1 => {
                self.pop();
                let is_outermost = !self.s.stack.current().is_some_and(|open| open.is_html(&names::FRAMESET));
                if self.s.context.is_none() && is_outermost {
                    self.s.mode = Mode::AfterFrameset;
                }
            }
            _ => {}
        }
        Done
    }

    pub(super) fn after_frameset(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(text) | Token::Text(text) => self.insert_only_spaces(text),
            Token::Comment(data) => self.insert_comment(data),
            Token::Instruction(target, data) => self.insert_instruction(target, data),
            Token::Start(tag) if tag.name == names::HTML => self.in_body(token),
            Token::Start(tag) if tag.name == names::NOFRAMES => self.in_head(token),
            Token::End(name) if *name == names::HTML => {
                self.s.mode = Mode::AfterAfterFrameset;
                Done
            }
            _ => Done,
        }
    }

    pub(super) fn after_after_frameset(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Comment(data) => self.insert_comment_in(self.s.document, data),
            Token::Instruction(target, data) => self.insert_instruction_in(self.s.document, target, data),
            Token::Space(_) => self.in_body(token),
            Token::Text(text) => {
                let spaces: String = text.chars().filter(|&c| is_space(c)).collect();
                if spaces.is_empty() { Done } else { self.in_body(&mut Token::Space(&spaces)) }
            }
            Token::Start(tag) if tag.name == names::HTML => self.in_body(token),
            Token::Start(tag) if tag.name == names::NOFRAMES => self.in_head(token),
            _ => Done,
        }
    }

    /// Inserta los espacios de un texto y tira lo demás: es lo que pasa en un `<frameset>`.
    pub(super) fn insert_only_spaces(&mut self, text: &str) -> Flow {
        let spaces: String = text.chars().filter(|&c| is_space(c)).collect();
        if !spaces.is_empty() {
            self.insert_text(&spaces);
        }
        Done
    }
}
