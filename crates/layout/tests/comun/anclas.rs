//! Lo que pregunta una caja anclada, contestado sin página.

use faro_css::ComputedStyle;
use faro_dom::Document;
use faro_layout::{ContentSource, Source};
use faro_style::StyleTree;

use super::fuentes::Fonts;

/// Una página sin imágenes ni nada escrito, de la que se sabe qué reglas tiene.
pub struct Rules<'a> {
    pub document: &'a Document,
    pub styles: &'a StyleTree,
    pub fonts: &'a Fonts,
}

impl ContentSource for Rules<'_> {
    fn placement(&self, source: Source, base: &ComputedStyle, name: &str) -> Option<ComputedStyle> {
        let (node, pseudo) = source.styled()?;
        self.styles.placement(self.document, self.fonts, node, pseudo.as_ref(), base, name)
    }

    fn insisting(&self, source: Source, base: &ComputedStyle, option: ComputedStyle) -> ComputedStyle {
        let Some((node, pseudo)) = source.styled() else { return option };
        self.styles.insisting(self.document, self.fonts, node, pseudo.as_ref(), base, option)
    }
}
