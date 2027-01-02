//! Las alternativas de una caja anclada que están en una regla (`@position-try`).

use std::sync::Arc;

use faro_css::{ComputedStyle, PseudoElement, StyleRequest, Stylist};
use faro_dom::{Document, NodeId};

use crate::compute::{Inherited, Pass};
use crate::tree::StyleTree;
use crate::{ElementRef, Host};

impl StyleTree {
    /// El estilo de un elemento, o de uno de sus pseudoelementos, con lo que diga encima el `@position-try` de ese nombre. `base` es el que tiene sin él.
    /// `None` si no hay ninguno.
    pub fn placement(
        &self,
        document: &Document,
        host: &dyn Host,
        node: NodeId,
        pseudo: Option<&PseudoElement>,
        base: &ComputedStyle,
        name: &str,
    ) -> Option<ComputedStyle> {
        self.with_own_request(document, host, node, pseudo, |stylist, request| stylist.placement(request, base, name))?
    }

    /// Una de las alternativas de un elemento, o de uno de sus pseudoelementos, con lo que no cambia ninguna porque sus reglas lo dicen con `!important`.
    pub fn insisting(
        &self,
        document: &Document,
        host: &dyn Host,
        node: NodeId,
        pseudo: Option<&PseudoElement>,
        base: &ComputedStyle,
        option: ComputedStyle,
    ) -> ComputedStyle {
        let own = |stylist: &Stylist, request: &StyleRequest<'_, ElementRef<'_>>| {
            stylist.insisting(request, pseudo, base, option.clone())
        };
        self.with_own_request(document, host, node, pseudo, own).unwrap_or(option)
    }

    fn with_own_request<T>(
        &self,
        document: &Document,
        host: &dyn Host,
        node: NodeId,
        pseudo: Option<&PseudoElement>,
        answer: impl FnOnce(&Stylist, &StyleRequest<'_, ElementRef<'_>>) -> T,
    ) -> Option<T> {
        let own = |id: Option<NodeId>| id.and_then(|id| self.style(id)).cloned();
        let mut pass = Pass::new(document, host);
        pass.root = own(document.document_element(document.root()));
        pass.body = own(document.body(document.root()));
        let parent = own(if pseudo.is_some() { Some(node) } else { document.flat_parent(node) });
        let up = Inherited::nothing(parent.unwrap_or_else(|| Arc::new(ComputedStyle::initial().clone())));
        self.with_request(&pass, node, &up, answer)
    }
}
