//! Tablas. Dentro de `<table>` solo caben filas, columnas y títulos: lo demás se saca delante de ella.

use faro_dom::{Name, names};

use super::Flow::{Again, Done};
use super::stack::Scope;
use super::{Builder, Flow, Mode, StartTag, Token, is_space};

const SECTIONS: [Name; 3] = [names::TBODY, names::TFOOT, names::THEAD];
const CELLS: [Name; 2] = [names::TD, names::TH];

impl Builder<'_> {
    pub(super) fn in_table(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(_) | Token::Text(_)
                if self.s.stack.current().is_some_and(|open| open.fosters() || open.is_html(&names::TEMPLATE)) =>
            {
                self.s.table_text.clear();
                self.s.original_mode = self.s.mode;
                self.s.mode = Mode::InTableText;
                return Again;
            }
            Token::Comment(data) => return self.insert_comment(data),
            Token::Instruction(target, data) => return self.insert_instruction(target, data),
            Token::Doctype(_) => return Done,
            Token::Start(tag) => match tag.name {
                names::CAPTION => {
                    self.clear_to(&[names::TABLE]);
                    self.s.formatting.push_marker();
                    self.insert(tag);
                    self.s.mode = Mode::InCaption;
                    return Done;
                }
                names::COLGROUP => {
                    self.clear_to(&[names::TABLE]);
                    self.insert(tag);
                    self.s.mode = Mode::InColumnGroup;
                    return Done;
                }
                names::COL => {
                    self.clear_to(&[names::TABLE]);
                    self.insert_html(names::COLGROUP, Vec::new());
                    self.s.mode = Mode::InColumnGroup;
                    return Again;
                }
                names::TBODY | names::TFOOT | names::THEAD => {
                    self.clear_to(&[names::TABLE]);
                    self.insert(tag);
                    self.s.mode = Mode::InTableBody;
                    return Done;
                }
                names::TD | names::TH | names::TR => {
                    self.clear_to(&[names::TABLE]);
                    self.insert_html(names::TBODY, Vec::new());
                    self.s.mode = Mode::InTableBody;
                    return Again;
                }
                // Una tabla directamente dentro de otra la cierra.
                names::TABLE => return if self.close_table() { Again } else { Done },
                names::STYLE | names::SCRIPT | names::TEMPLATE => return self.in_head(token),
                names::INPUT if is_hidden(tag) => return self.insert_void(tag),
                names::FORM => {
                    // Se queda vacío: los controles que vengan se asocian con él aunque estén fuera. En una plantilla, donde no hay más de un
                    // formulario a la vez, la norma lo ignora y los navegadores no.
                    let in_template = self.s.stack.has(&names::TEMPLATE);
                    if in_template || self.s.form.is_none() {
                        let form = self.insert(tag);
                        self.pop();
                        if !in_template {
                            self.s.form = Some(form);
                        }
                    }
                    return Done;
                }
                _ => {}
            },
            Token::End(name) => match *name {
                names::TABLE => {
                    self.close_table();
                    return Done;
                }
                names::BODY
                | names::CAPTION
                | names::COL
                | names::COLGROUP
                | names::HTML
                | names::TBODY
                | names::TD
                | names::TFOOT
                | names::TH
                | names::THEAD
                | names::TR => return Done,
                names::TEMPLATE => return self.in_head(token),
                _ => {}
            },
            Token::Eof => return self.in_body(token),
            _ => {}
        }
        self.with_foster(|builder| builder.in_body(token))
    }

    /// Cierra la tabla abierta. Falso si no hay ninguna al alcance.
    fn close_table(&mut self) -> bool {
        let found = self.s.stack.in_scope(&names::TABLE, Scope::Table);
        if found {
            self.pop_until(&names::TABLE);
            self.s.reset_mode();
        }
        found
    }

    /// Cierra lo que haya abierto hasta llegar a uno de estos elementos, a una plantilla o a la raíz.
    fn clear_to(&mut self, context: &[Name]) {
        while self
            .s
            .stack
            .current()
            .is_some_and(|open| !open.is_any(context) && !open.is_any(&[names::TEMPLATE, names::HTML]))
        {
            self.pop();
        }
    }

    /// Junta el texto que hay directamente en una tabla: si son solo espacios se queda, y si no, sale fuera entero.
    pub(super) fn in_table_text(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Space(text) | Token::Text(text) => {
                self.s.table_text.push_str(text);
                return Done;
            }
            _ => {}
        }
        let text = std::mem::take(&mut self.s.table_text);
        self.s.mode = self.s.original_mode;
        if text.chars().all(is_space) {
            if !text.is_empty() {
                self.insert_text(&text);
            }
        } else {
            let _ = self.with_foster(|builder| builder.in_body(&mut Token::Text(&text)));
        }
        Again
    }

    pub(super) fn in_caption(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::End(name) if *name == names::CAPTION => {
                self.close_caption();
                return Done;
            }
            Token::Start(tag) if is_table_part(&tag.name) => return if self.close_caption() { Again } else { Done },
            Token::End(name) if *name == names::TABLE => return if self.close_caption() { Again } else { Done },
            Token::End(name) if *name == names::BODY || *name == names::HTML || is_table_part(name) => return Done,
            _ => {}
        }
        self.in_body(token)
    }

    fn close_caption(&mut self) -> bool {
        let found = self.s.stack.in_scope(&names::CAPTION, Scope::Table);
        if found {
            self.close_implied(None);
            self.pop_until(&names::CAPTION);
            self.s.formatting.clear_to_marker();
            self.s.mode = Mode::InTable;
        }
        found
    }

    pub(super) fn in_column_group(&mut self, token: &mut Token) -> Flow {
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
                names::COL => return self.insert_void(tag),
                names::TEMPLATE => return self.in_head(token),
                _ => {}
            },
            Token::End(name) => match *name {
                names::COLGROUP => {
                    self.close_column_group();
                    return Done;
                }
                names::COL => return Done,
                names::TEMPLATE => return self.in_head(token),
                _ => {}
            },
            Token::Eof => return self.in_body(token),
            // Al asignar `colgroup.innerHTML` no hay nada que cerrar: se pierde todo menos los espacios.
            Token::Text(text) if !self.is_column_group() => return self.insert_only_spaces(text),
            _ => {}
        }
        if self.close_column_group() { Again } else { Done }
    }

    fn is_column_group(&self) -> bool {
        self.s.stack.current().is_some_and(|open| open.is_html(&names::COLGROUP))
    }

    fn close_column_group(&mut self) -> bool {
        let found = self.is_column_group();
        if found {
            self.pop();
            self.s.mode = Mode::InTable;
        }
        found
    }

    pub(super) fn in_table_body(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Start(tag) => match tag.name {
                names::TR => {
                    self.clear_to(&SECTIONS);
                    self.insert(tag);
                    self.s.mode = Mode::InRow;
                    return Done;
                }
                names::TH | names::TD => {
                    self.clear_to(&SECTIONS);
                    self.insert_html(names::TR, Vec::new());
                    self.s.mode = Mode::InRow;
                    return Again;
                }
                names::CAPTION | names::COL | names::COLGROUP | names::TBODY | names::TFOOT | names::THEAD => {
                    return if self.close_section(&SECTIONS) { Again } else { Done };
                }
                _ => {}
            },
            Token::End(name) => match *name {
                names::TBODY | names::TFOOT | names::THEAD => {
                    self.close_section(std::slice::from_ref(name));
                    return Done;
                }
                names::TABLE => return if self.close_section(&SECTIONS) { Again } else { Done },
                names::BODY
                | names::CAPTION
                | names::COL
                | names::COLGROUP
                | names::HTML
                | names::TD
                | names::TH
                | names::TR => return Done,
                _ => {}
            },
            _ => {}
        }
        self.in_table(token)
    }

    fn close_section(&mut self, wanted: &[Name]) -> bool {
        let found = self.s.stack.any_in_scope(wanted, Scope::Table);
        if found {
            self.clear_to(&SECTIONS);
            self.pop();
            self.s.mode = Mode::InTable;
        }
        found
    }

    pub(super) fn in_row(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Start(tag) => match tag.name {
                names::TH | names::TD => {
                    self.clear_to(&[names::TR]);
                    self.insert(tag);
                    self.s.mode = Mode::InCell;
                    self.s.formatting.push_marker();
                    return Done;
                }
                ref name if is_table_part(name) => return if self.close_row() { Again } else { Done },
                _ => {}
            },
            Token::End(name) => match *name {
                names::TR => {
                    self.close_row();
                    return Done;
                }
                names::TABLE => return if self.close_row() { Again } else { Done },
                names::TBODY | names::TFOOT | names::THEAD => {
                    let is_open = self.s.stack.in_scope(name, Scope::Table);
                    return if is_open && self.close_row() { Again } else { Done };
                }
                names::BODY | names::CAPTION | names::COL | names::COLGROUP | names::HTML | names::TD | names::TH => {
                    return Done;
                }
                _ => {}
            },
            _ => {}
        }
        self.in_table(token)
    }

    fn close_row(&mut self) -> bool {
        let found = self.s.stack.in_scope(&names::TR, Scope::Table);
        if found {
            self.clear_to(&[names::TR]);
            self.pop();
            self.s.mode = Mode::InTableBody;
        }
        found
    }

    pub(super) fn in_cell(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Start(tag) if is_table_part(&tag.name) => return if self.close_cell() { Again } else { Done },
            Token::End(name) => match *name {
                names::TD | names::TH => {
                    if self.s.stack.in_scope(name, Scope::Table) {
                        self.close_implied(None);
                        self.pop_until(name);
                        self.s.formatting.clear_to_marker();
                        self.s.mode = Mode::InRow;
                    }
                    return Done;
                }
                names::BODY | names::CAPTION | names::COL | names::COLGROUP | names::HTML => return Done,
                names::TABLE | names::TBODY | names::TFOOT | names::THEAD | names::TR => {
                    let is_open = self.s.stack.in_scope(name, Scope::Table);
                    return if is_open && self.close_cell() { Again } else { Done };
                }
                _ => {}
            },
            _ => {}
        }
        self.in_body(token)
    }

    fn close_cell(&mut self) -> bool {
        let found = self.s.stack.any_in_scope(&CELLS, Scope::Table);
        if found {
            self.close_implied(None);
            self.pop_until_any(&CELLS);
            self.s.formatting.clear_to_marker();
            self.s.mode = Mode::InRow;
        }
        found
    }
}

/// Etiquetas que solo tienen sentido directamente dentro de una tabla: si aparecen en otro sitio, cierran lo que haya hasta llegar a ella.
fn is_table_part(name: &Name) -> bool {
    matches!(
        *name,
        names::CAPTION
            | names::COL
            | names::COLGROUP
            | names::TBODY
            | names::TD
            | names::TFOOT
            | names::TH
            | names::THEAD
            | names::TR
    )
}

/// `<input type=hidden>` no se ve, así que puede quedarse en la tabla.
fn is_hidden(tag: &StartTag) -> bool {
    tag.attr(&names::TYPE).is_some_and(|kind| kind.eq_ignore_ascii_case("hidden"))
}
