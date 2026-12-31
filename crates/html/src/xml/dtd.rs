//! Las declaraciones que puede traer `<!DOCTYPE … [ … ]>`.
//!
//! De ellas solo cuentan las entidades, que usan los SVG de Adobe Illustrator para sus espacios de nombres, y los valores por defecto de los
//! atributos. El resto describe qué documentos son válidos, y ningún navegador lo comprueba.

use std::collections::HashMap;

use super::cursor::Cursor;
use super::{Outcome, Shared};
use crate::tokenizer::find_entity;

#[derive(Debug, Default)]
pub(super) struct Declarations {
    entities: HashMap<String, Option<Shared>>,
    /// Por cada elemento, los atributos que tiene aunque no se escriban.
    defaults: HashMap<String, Vec<(String, String)>>,
    /// Es un documento XHTML: `&nbsp;` y compañía están declaradas en su DTD, que los navegadores se saben de memoria.
    pub knows_html_entities: bool,
}

/// Lo que vale una referencia.
pub(super) enum Entity {
    /// Unos caracteres que no hay que volver a leer.
    Char(&'static str),
    /// Un trozo de XML.
    Internal(Shared),
    /// Está en otro archivo, que no se lee.
    External,
    /// Ninguna de las de XHTML. Los navegadores no protestan.
    Unknown,
}

impl Declarations {
    pub fn entity(&self, name: &str) -> Outcome<Entity> {
        let predefined = match name {
            "lt" => "<",
            "gt" => ">",
            "amp" => "&",
            "quot" => "\"",
            "apos" => "'",
            _ => "",
        };
        if !predefined.is_empty() {
            return Ok(Entity::Char(predefined));
        }
        match self.entities.get(name) {
            Some(Some(value)) => return Ok(Entity::Internal(value.clone())),
            Some(None) => return Ok(Entity::External),
            None if !self.knows_html_entities => return Err(format!("&{name}; no está declarada")),
            None => {}
        }
        let name = format!("{name};");
        Ok(find_entity(name.as_bytes())
            .entity
            .filter(|(found, _)| *found == name)
            .map_or(Entity::Unknown, |(_, value)| Entity::Char(value)))
    }

    pub fn defaults(&self, element: &str) -> &[(String, String)] {
        self.defaults.get(element).map_or(&[], Vec::as_slice)
    }

    /// Lee una declaración.
    pub fn read(&mut self, cursor: &mut Cursor) -> Outcome<()> {
        if cursor.eat("<!ENTITY") {
            self.entity_declaration(cursor)
        } else if cursor.eat("<!ATTLIST") {
            self.attribute_list(cursor)
        } else if cursor.eat("<!ELEMENT") || cursor.eat("<!NOTATION") {
            skip_declaration(cursor)
        } else if cursor.eat("%") {
            // Lo que contenga una entidad de parámetro no se lee: casi siempre está en otro archivo.
            cursor.entity_name().map(drop)
        } else {
            Err("declaración desconocida en <!DOCTYPE>".into())
        }
    }

    /// `<!ENTITY nombre "valor">` o `<!ENTITY nombre SYSTEM "archivo">`.
    fn entity_declaration(&mut self, cursor: &mut Cursor) -> Outcome<()> {
        cursor.need_spaces()?;
        let is_parameter = cursor.eat("%");
        if is_parameter {
            cursor.need_spaces()?;
        }
        let name = cursor.name().ok_or("entidad sin nombre")?;
        cursor.need_spaces()?;
        let value = match cursor.quoted() {
            Some(raw) => {
                super::check_chars(raw)?;
                Some(Shared::from(resolve_characters(raw)?))
            }
            None if cursor.external_id()?.is_some() => None,
            None => return Err(format!("la entidad {name} no tiene valor")),
        };
        // Si se declara dos veces vale la primera.
        if !is_parameter {
            self.entities.entry(name.to_owned()).or_insert(value);
        }
        skip_declaration(cursor)
    }

    /// `<!ATTLIST elemento atributo CDATA "valor" …>`.
    fn attribute_list(&mut self, cursor: &mut Cursor) -> Outcome<()> {
        cursor.need_spaces()?;
        let element = cursor.name().ok_or("<!ATTLIST> sin elemento")?;
        loop {
            cursor.skip_spaces();
            if cursor.eat(">") {
                return Ok(());
            }
            let attr = cursor.name().ok_or("<!ATTLIST> mal escrito")?;
            cursor.need_spaces()?;
            // El tipo: una palabra, una lista entre paréntesis, o las dos cosas.
            cursor.name();
            cursor.skip_spaces();
            if cursor.eat("(") {
                cursor.until(")").ok_or("falta )")?;
                cursor.skip_spaces();
            }
            if cursor.eat("#REQUIRED") || cursor.eat("#IMPLIED") {
                continue;
            }
            cursor.eat("#FIXED");
            cursor.skip_spaces();
            let raw = cursor.quoted().ok_or("falta el valor por defecto en <!ATTLIST>")?;
            if raw.contains(['<', '&']) {
                return Err("los valores por defecto con referencias no están admitidos".into());
            }
            super::check_chars(raw)?;
            let defaults = self.defaults.entry(element.to_owned()).or_default();
            if defaults.iter().all(|(known, _)| known != attr) {
                defaults.push((attr.to_owned(), raw.replace(['\n', '\t'], " ")));
            }
        }
    }
}

/// Salta hasta el `>`, sin confundirse con los que haya entre comillas.
fn skip_declaration(cursor: &mut Cursor) -> Outcome<()> {
    loop {
        let rest = cursor.rest();
        let at = rest.find(['>', '"', '\'', '<']).ok_or("declaración sin cerrar")?;
        cursor.take(at);
        if cursor.eat(">") {
            return Ok(());
        }
        cursor.quoted().ok_or("declaración mal escrita")?;
    }
}

/// En el valor de una entidad las referencias numéricas se resuelven al declararla, y las demás al usarla.
fn resolve_characters(raw: &str) -> Outcome<String> {
    let mut out = String::with_capacity(raw.len());
    let mut cursor = Cursor::new(raw);
    while let Some(text) = cursor.until("&") {
        out.push_str(text);
        match cursor.character_reference()? {
            Some(c) => out.push(c),
            None => out.extend(["&", cursor.entity_name()?, ";"]),
        }
    }
    out.push_str(cursor.rest());
    Ok(out)
}

/// Si un identificador público es de alguna versión de XHTML.
pub(super) fn is_xhtml(public_id: &str) -> bool {
    const KNOWN: [&str; 9] = [
        "-//W3C//DTD XHTML 1.0 Transitional//EN",
        "-//W3C//DTD XHTML 1.1//EN",
        "-//W3C//DTD XHTML 1.0 Strict//EN",
        "-//W3C//DTD XHTML 1.0 Frameset//EN",
        "-//W3C//DTD XHTML Basic 1.0//EN",
        "-//W3C//DTD XHTML 1.1 plus MathML 2.0//EN",
        "-//W3C//DTD XHTML 1.1 plus MathML 2.0 plus SVG 1.1//EN",
        "-//W3C//DTD MathML 2.0//EN",
        "-//WAPFORUM//DTD XHTML Mobile 1.0//EN",
    ];
    KNOWN.contains(&public_id)
}
