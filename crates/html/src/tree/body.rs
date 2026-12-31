//! El cuerpo del documento.

use faro_dom::{Name, NodeId, QuirksMode, names};

use super::Flow::{Again, Done};
use super::head::belongs_in_head;
use super::stack::{Scope, Space};
use super::{Builder, Flow, Mode, StartTag, Token, is_blank};
use crate::tokenizer::{RawText, Reaction};

const HEADINGS: [Name; 6] = [names::H1, names::H2, names::H3, names::H4, names::H5, names::H6];

impl Builder<'_> {
    pub(super) fn in_body(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Doctype(_) | Token::Null => {}
            Token::Space(text) => {
                self.reconstruct_formatting();
                self.insert_text(text);
            }
            Token::Text(text) => {
                self.reconstruct_formatting();
                self.insert_text(text);
                self.s.frameset_ok = self.s.frameset_ok && is_blank(text);
            }
            Token::Comment(data) => return self.insert_comment(data),
            Token::Instruction(target, data) => return self.insert_instruction(target, data),
            Token::Start(tag) if belongs_in_head(&tag.name) => return self.in_head(token),
            Token::Start(tag) => return self.start_in_body(tag),
            Token::End(name) if *name == names::TEMPLATE => return self.in_head(token),
            Token::End(name) => return self.end_in_body(&name.clone()),
            Token::Eof if !self.s.template_modes.is_empty() => return self.in_template(token),
            Token::Eof => {}
        }
        Done
    }

    fn start_in_body(&mut self, tag: &mut StartTag) -> Flow {
        match tag.name {
            names::HTML => {
                if !self.s.stack.has(&names::TEMPLATE)
                    && let Some(root) = self.s.stack.get(0).map(|open| open.id)
                {
                    self.merge_attributes(root, std::mem::take(&mut tag.attrs));
                }
            }
            names::BODY => {
                let body = self.s.stack.get(1).filter(|open| open.is_html(&names::BODY)).map(|open| open.id);
                if let Some(body) = body.filter(|_| !self.s.stack.has(&names::TEMPLATE)) {
                    self.s.frameset_ok = false;
                    self.merge_attributes(body, std::mem::take(&mut tag.attrs));
                }
            }
            names::FRAMESET => {
                // Solo sustituye al `<body>` si en él todavía no se ha visto nada.
                let body = self.s.stack.get(1).filter(|open| open.is_html(&names::BODY)).map(|open| open.id);
                if let Some(body) = body.filter(|_| self.s.frameset_ok) {
                    self.doc.detach(body);
                    self.pop_to(1);
                    self.insert(tag);
                    self.s.mode = Mode::InFrameset;
                }
            }
            names::ADDRESS
            | names::ARTICLE
            | names::ASIDE
            | names::BLOCKQUOTE
            | names::CENTER
            | names::DETAILS
            | names::DIALOG
            | names::DIR
            | names::DIV
            | names::DL
            | names::FIELDSET
            | names::FIGCAPTION
            | names::FIGURE
            | names::FOOTER
            | names::HEADER
            | names::HGROUP
            | names::MAIN
            | names::MENU
            | names::NAV
            | names::OL
            | names::P
            | names::SEARCH
            | names::SECTION
            | names::SUMMARY
            | names::UL => {
                self.close_p();
                self.insert(tag);
            }
            names::H1 | names::H2 | names::H3 | names::H4 | names::H5 | names::H6 => {
                self.close_p();
                if self.s.stack.current().is_some_and(|open| open.is_any(&HEADINGS)) {
                    self.pop();
                }
                self.insert(tag);
            }
            names::PRE | names::LISTING => {
                self.close_p();
                self.insert(tag);
                self.s.skip_newline = true;
                self.s.frameset_ok = false;
            }
            names::FORM => {
                let in_template = self.s.stack.has(&names::TEMPLATE);
                if self.s.form.is_none() || in_template {
                    self.close_p();
                    let form = self.insert(tag);
                    if !in_template {
                        self.s.form = Some(form);
                    }
                }
            }
            names::LI => self.open_item(tag, &[names::LI]),
            names::DD | names::DT => self.open_item(tag, &[names::DD, names::DT]),
            names::PLAINTEXT => {
                self.close_p();
                self.insert(tag);
                self.s.reaction = Reaction::Raw(RawText::PlainText);
            }
            names::BUTTON => {
                if self.s.stack.in_scope(&names::BUTTON, Scope::Default) {
                    self.close_implied(None);
                    self.pop_until(&names::BUTTON);
                }
                self.reconstruct_formatting();
                self.insert(tag);
                self.s.frameset_ok = false;
            }
            names::A => {
                if let Some((_, open)) = self.s.formatting.last_named(&names::A) {
                    self.adoption_agency(&names::A);
                    self.s.formatting.remove_node(open);
                    if let Some(index) = self.s.stack.position(open) {
                        self.s.stack.remove(index);
                    }
                }
                self.open_formatting(tag);
            }
            names::B
            | names::BIG
            | names::CODE
            | names::EM
            | names::FONT
            | names::I
            | names::S
            | names::SMALL
            | names::STRIKE
            | names::STRONG
            | names::TT
            | names::U => self.open_formatting(tag),
            names::NOBR => {
                self.reconstruct_formatting();
                if self.s.stack.in_scope(&names::NOBR, Scope::Default) {
                    self.adoption_agency(&names::NOBR);
                }
                self.open_formatting(tag);
            }
            names::APPLET | names::MARQUEE | names::OBJECT => {
                self.reconstruct_formatting();
                self.insert(tag);
                self.s.formatting.push_marker();
                self.s.frameset_ok = false;
            }
            names::TABLE => {
                // En modo quirks, un `<p>` puede contener tablas.
                if self.doc.document_info(self.s.document).quirks != QuirksMode::Quirks {
                    self.close_p();
                }
                self.insert(tag);
                self.s.frameset_ok = false;
                self.s.mode = Mode::InTable;
            }
            names::AREA | names::BR | names::EMBED | names::IMG | names::KEYGEN | names::WBR => {
                self.reconstruct_formatting();
                self.s.frameset_ok = false;
                return self.insert_void(tag);
            }
            names::INPUT => return self.open_input(tag),
            names::PARAM | names::SOURCE | names::TRACK => return self.insert_void(tag),
            names::HR => {
                self.close_p();
                if self.s.stack.in_scope(&names::SELECT, Scope::Default) {
                    self.close_implied(None);
                }
                self.s.frameset_ok = false;
                return self.insert_void(tag);
            }
            names::IMAGE => {
                tag.name = names::IMG;
                return Again;
            }
            names::TEXTAREA => {
                self.s.frameset_ok = false;
                self.s.skip_newline = true;
                return self.insert_raw(tag, RawText::RcData);
            }
            names::XMP => {
                self.close_p();
                self.reconstruct_formatting();
                self.s.frameset_ok = false;
                return self.insert_raw(tag, RawText::RawText);
            }
            names::IFRAME => {
                self.s.frameset_ok = false;
                return self.insert_raw(tag, RawText::RawText);
            }
            names::NOEMBED => return self.insert_raw(tag, RawText::RawText),
            names::NOSCRIPT if self.s.options.scripting => return self.insert_raw(tag, RawText::RawText),
            names::SELECT => self.open_select(tag),
            names::OPTION => self.open_option(tag),
            names::OPTGROUP => self.open_optgroup(tag),
            names::SELECTEDCONTENT => self.open_selected_content(tag),
            names::RB | names::RTC => {
                if self.s.stack.in_scope(&names::RUBY, Scope::Default) {
                    self.close_implied(None);
                }
                self.insert(tag);
            }
            names::RP | names::RT => {
                if self.s.stack.in_scope(&names::RUBY, Scope::Default) {
                    self.close_implied(Some(&names::RTC));
                }
                self.insert(tag);
            }
            names::MATH => {
                self.reconstruct_formatting();
                self.insert_foreign(tag, Space::MathMl);
            }
            names::SVG => {
                self.reconstruct_formatting();
                self.insert_foreign(tag, Space::Svg);
            }
            names::CAPTION
            | names::COL
            | names::COLGROUP
            | names::FRAME
            | names::HEAD
            | names::TBODY
            | names::TD
            | names::TFOOT
            | names::TH
            | names::THEAD
            | names::TR => {}
            _ => {
                self.reconstruct_formatting();
                self.insert(tag);
            }
        }
        Done
    }

    /// Abre un `<li>`, `<dt>` o `<dd>` cerrando el anterior, salvo que por medio haya algo que delimite otra lista.
    fn open_item(&mut self, tag: &mut StartTag, siblings: &[Name]) {
        self.s.frameset_ok = false;
        for index in (0..self.s.stack.len()).rev() {
            let open = &self.s.stack.as_slice()[index];
            if open.is_any(siblings) {
                self.pop_to(index);
                break;
            }
            if open.is_special() && !open.is_any(&[names::ADDRESS, names::DIV, names::P]) {
                break;
            }
        }
        self.close_p();
        self.insert(tag);
    }

    fn open_formatting(&mut self, tag: &mut StartTag) {
        self.reconstruct_formatting();
        self.insert(tag);
        self.push_formatting();
    }

    fn end_in_body(&mut self, name: &Name) -> Flow {
        match *name {
            names::BODY | names::HTML => {
                if !self.s.stack.in_scope(&names::BODY, Scope::Default) {
                    return Done;
                }
                self.s.mode = Mode::AfterBody;
                if *name == names::HTML { Again } else { Done }
            }
            names::ADDRESS
            | names::ARTICLE
            | names::ASIDE
            | names::BLOCKQUOTE
            | names::BUTTON
            | names::CENTER
            | names::DETAILS
            | names::DIALOG
            | names::DIR
            | names::DIV
            | names::DL
            | names::FIELDSET
            | names::FIGCAPTION
            | names::FIGURE
            | names::FOOTER
            | names::HEADER
            | names::HGROUP
            | names::LISTING
            | names::MAIN
            | names::MENU
            | names::NAV
            | names::OL
            | names::PRE
            | names::SEARCH
            | names::SECTION
            | names::SELECT
            | names::SUMMARY
            | names::UL
            | names::DD
            | names::DT => self.close_block(name, Scope::Default),
            names::LI => self.close_block(name, Scope::ListItem),
            names::FORM => self.close_form(),
            names::P => {
                if !self.s.stack.in_scope(&names::P, Scope::Button) {
                    // Un `</p>` sin nada que cerrar crea un párrafo vacío.
                    self.insert_html(names::P, Vec::new());
                }
                self.close_p();
                Done
            }
            names::H1 | names::H2 | names::H3 | names::H4 | names::H5 | names::H6 => {
                // Un `</h2>` cierra también un `<h1>`.
                if self.s.stack.any_in_scope(&HEADINGS, Scope::Default) {
                    self.close_implied(None);
                    self.pop_until_any(&HEADINGS);
                }
                Done
            }
            names::A
            | names::B
            | names::BIG
            | names::CODE
            | names::EM
            | names::FONT
            | names::I
            | names::NOBR
            | names::S
            | names::SMALL
            | names::STRIKE
            | names::STRONG
            | names::TT
            | names::U => {
                if self.adoption_agency(name) {
                    self.close_any(name)
                } else {
                    Done
                }
            }
            names::APPLET | names::MARQUEE | names::OBJECT => {
                if self.s.stack.in_scope(name, Scope::Default) {
                    self.close_implied(None);
                    self.pop_until(name);
                    self.s.formatting.clear_to_marker();
                }
                Done
            }
            names::BR => self.start_in_body(&mut StartTag::implied(names::BR)),
            _ => self.close_any(name),
        }
    }

    fn close_block(&mut self, name: &Name, scope: Scope) -> Flow {
        if self.s.stack.in_scope(name, scope) {
            self.close_implied(Some(name));
            self.pop_until(name);
        }
        Done
    }

    fn close_form(&mut self) -> Flow {
        if self.s.stack.has(&names::TEMPLATE) {
            return self.close_block(&names::FORM, Scope::Default);
        }
        let Some(form) = self.s.form.take().filter(|&form| self.s.stack.node_in_scope(form)) else { return Done };
        self.close_implied(None);
        // Solo se quita el formulario: lo que quedara abierto dentro sigue abierto.
        if let Some(index) = self.s.stack.position(form) {
            self.s.stack.remove(index);
        }
        Done
    }

    /// «Any other end tag»: cierra el último elemento con ese nombre, si no hay por medio ninguno de los especiales.
    pub(super) fn close_any(&mut self, name: &Name) -> Flow {
        let open = self.s.stack.as_slice();
        for index in (0..open.len()).rev() {
            if open[index].is_html(name) {
                self.close_implied(Some(name));
                self.pop_to(index);
                break;
            }
            if open[index].is_special() {
                break;
            }
        }
        Done
    }

    /// «Text»: el contenido de `<title>`, `<script>` y otros elementos que solo tienen texto.
    pub(super) fn raw_text(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(text) | Token::Text(text) => {
                self.insert_text(text);
                return Done;
            }
            Token::Eof => {
                // Un guion a medias no se ejecuta.
                if let Some(script) = self.s.stack.current().filter(|open| open.is_html(&names::SCRIPT)) {
                    self.doc.set_already_started(script.id, true);
                }
                self.pop();
                self.s.mode = self.s.original_mode;
                return Again;
            }
            Token::End(_) => {
                let closed = self.pop();
                self.s.mode = self.s.original_mode;
                if let Some(script) = closed.filter(|open| open.is_html(&names::SCRIPT)) {
                    self.run_script(script.id);
                }
            }
            _ => {}
        }
        Done
    }

    /// Para el analizador hasta que se ejecute un guion, si en este documento se ejecutan.
    pub(super) fn run_script(&mut self, script: NodeId) {
        if self.s.options.scripting && self.s.context.is_none() {
            self.s.reaction = Reaction::Pause(script);
        }
    }
}
