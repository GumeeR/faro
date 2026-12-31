//! `url()`: la dirección escrita y la absoluta.

use std::sync::Arc;

use super::macros::plain;
use super::{CssWriter, Parse, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::{Parser, Token};

/// Dirección calculada: absoluta, salvo que sea solo un fragmento (`#sombra`), que apunta al propio documento.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Url(Arc<str>);

impl Url {
    /// El texto de la dirección.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Lo que sigue a `#` si la dirección apunta dentro del propio documento.
    pub fn local_fragment(&self) -> Option<&str> {
        self.0.strip_prefix('#')
    }
}

impl ToCss for Url {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw("url(");
        w.string(&self.0);
        w.char(')');
    }
}

plain! { Url }

/// Dirección como se escribió. Al serializar una hoja se conserva la relativa.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SpecifiedUrl {
    original: Arc<str>,
    absolute: Option<Arc<str>>,
}

impl SpecifiedUrl {
    pub fn new(text: &str, cx: &ParseContext) -> SpecifiedUrl {
        let absolute = match &cx.resolver {
            Some(resolve) if !text.is_empty() && !text.starts_with('#') => resolve(text).map(Arc::from),
            _ => None,
        };
        SpecifiedUrl { original: text.into(), absolute }
    }

    pub fn computed(&self) -> Url {
        Url(self.absolute.as_ref().unwrap_or(&self.original).clone())
    }
}

impl Parse for SpecifiedUrl {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<SpecifiedUrl> {
        p.attempt(|p| {
            if let Some(mut args) = p.function_named("url") {
                // `url("…")` puede llevar modificadores detrás (CSS Values 4 §4.5), pero ninguno está definido.
                let text = args.string()?;
                args.finish()?;
                return Some(SpecifiedUrl::new(text, cx));
            }
            match p.next()? {
                Token::Url(text) => Some(SpecifiedUrl::new(text, cx)),
                _ => None,
            }
        })
    }
}

impl ToCss for SpecifiedUrl {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw("url(");
        w.string(&self.original);
        w.char(')');
    }
}

impl ToComputed for SpecifiedUrl {
    type Computed = Url;
    fn to_computed(&self, _: &ComputeContext<'_>) -> Url {
        self.computed()
    }
}
