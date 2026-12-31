//! Nombres que elige el autor: de una línea, un área, una animación, un contador…

use std::sync::Arc;

use super::{CssWriter, Parse, ToCss};
use crate::context::ParseContext;
use crate::properties::WideKeyword;
use crate::syntax::Parser;

/// Verdadero si la palabra vale en todas las propiedades, y por eso no puede ser un nombre. `default` no hace nada, pero está vedada por
/// si algún día lo hace.
pub(crate) fn is_global_word(word: &str) -> bool {
    WideKeyword::from_keyword(word).is_some() || word.eq_ignore_ascii_case("default")
}

/// Nombre elegido por el autor. Distingue mayúsculas.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CustomIdent(pub Arc<str>);

impl CustomIdent {
    /// Lee un nombre que no sea ninguna de las palabras vedadas. Las globales lo están siempre.
    pub(crate) fn parse_except(p: &mut Parser<'_>, reserved: &[&str]) -> Option<CustomIdent> {
        p.attempt(|p| {
            let name = p.ident()?;
            let forbidden = is_global_word(name) || reserved.iter().any(|word| name.eq_ignore_ascii_case(word));
            (!forbidden).then(|| CustomIdent(name.into()))
        })
    }

    /// Si es una de esas palabras escrita con otras mayúsculas, la palabra. Los nombres del autor las distinguen, pero las palabras del
    /// lenguaje no.
    pub(crate) fn or_keyword(self, keywords: &[&str]) -> CustomIdent {
        match keywords.iter().find(|keyword| self.0.eq_ignore_ascii_case(keyword)) {
            Some(keyword) => CustomIdent((*keyword).into()),
            None => self,
        }
    }
}

impl Parse for CustomIdent {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        CustomIdent::parse_except(p, &[])
    }
}

impl ToCss for CustomIdent {
    fn to_css(&self, w: &mut CssWriter) {
        w.ident(&self.0);
    }
}

super::macros::plain! { CustomIdent }
