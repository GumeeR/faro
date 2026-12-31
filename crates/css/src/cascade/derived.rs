//! Estilos para las cajas que no son de ningún elemento ni pseudoelemento.

use faro_base::Size;

use super::apply::{Registry, Surroundings, compute_block};
use crate::conditions::Device;
use crate::context::FontMetrics;
use crate::declarations::DeclarationBlock;
use crate::properties::ComputedStyle;

impl ComputedStyle {
    /// Este estilo con unas pocas propiedades cambiadas, como el de una caja que fabrica el propio navegador. No hay cascada ni hojas: las
    /// declaraciones se calculan y se ponen encima, y las que llevan `!important` no cuentan.
    ///
    /// Lo que se hereda y lo que es relativo se refiere a este mismo estilo: `font-size: 2em` dobla su letra. No se sabe nada de la
    /// ventana, de la raíz ni de la fuente, así que no es sitio para `vw`, `rem` ni `ch`. Tampoco se vuelve a retocar lo que depende de
    /// varias propiedades a la vez: quien ponga `float: left` tiene que poner también `display: block`.
    ///
    /// ```
    /// use faro_css::properties::LonghandId;
    /// use faro_css::{ComputedStyle, DeclarationBlock, ParseContext};
    ///
    /// // El texto de dentro de un campo ni se parte ni hace caso del alto de línea de la página.
    /// let inside = DeclarationBlock::parse("line-height: normal; white-space: pre", &ParseContext::default());
    /// let field = DeclarationBlock::parse("font-size: 20px; line-height: 3", &ParseContext::default());
    /// let field = ComputedStyle::initial().with(&field);
    /// let text = field.with(&inside);
    /// assert_eq!(field.computed_text(LonghandId::LineHeight), "3");
    /// assert_eq!(text.computed_text(LonghandId::LineHeight), "normal");
    /// assert_eq!(text.font_size(), field.font_size());
    /// ```
    #[must_use]
    pub fn with(&self, declarations: &DeclarationBlock) -> ComputedStyle {
        let device = Device::new(Size::default());
        let natural = self.natural();
        let around = Surroundings {
            parent: natural,
            outer_zoom: self.effective_zoom() / self.zoom(),
            highlight: None,
            root: None,
            body: None,
            device: &device,
            quirks: false,
            container: device.viewport,
            registry: &Registry::default(),
            accepted: None,
            siblings: &|| (1, 1),
            attribute: &|_| None,
            metrics: &|style| FontMetrics::fallback(style.font_size().px),
        };
        let (_, mut style) = compute_block(declarations, natural, &around);
        if style.computed_display() != self.computed_display() {
            (style.display, style.original_display) = (*style.computed_display(), *style.computed_display());
        }
        style.magnified_like(self, &device)
    }
}
