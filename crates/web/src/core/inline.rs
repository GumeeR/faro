//! Los atributos `style` que lee y escribe un guion.
//!
//! Lo que hay escrito en el documento es un texto, y `element.style` tiene que entenderlo entero para decir una sola propiedad. Lo que escribe un guion
//! se queda entendido en su elemento, que es además donde no pierde decimales. De lo que llegó en el HTML se recuerda lo último que se ha leído: quien
//! pregunta por una propiedad suele preguntar por más. Se busca por lo que dice el atributo en ese momento, así que da igual por dónde haya cambiado.

use std::sync::Arc;

use faro_css::{DeclarationBlock, ParseContext};
use faro_dom::{NodeId, names};
use faro_url::Url;

use super::Core;

/// Cuántos se recuerdan, y lo más largo que puede ser uno.
const COUNT: usize = 8;
const MAX_LENGTH: usize = 1 << 14;

/// Los últimos atributos `style`, ya entendidos.
#[derive(Default)]
pub(super) struct Inlines {
    /// Con qué reglas se han leído: cambian si cambia la dirección de la página o su modo de compatibilidad.
    context: Option<(Url, bool, ParseContext)>,
    known: Vec<(String, DeclarationBlock)>,
    /// El siguiente que se olvida.
    next: usize,
}

impl Inlines {
    fn context(&mut self, url: &Url, quirks: bool) -> ParseContext {
        if let Some((known, mode, cx)) = &self.context
            && *mode == quirks
            && known == url
        {
            return cx.clone();
        }
        let cx = crate::sheets::context(url, quirks);
        self.known.clear();
        self.context = Some((url.clone(), quirks, cx.clone()));
        cx
    }

    /// Lo que dice un texto, si es de los últimos.
    fn find(&self, text: &str) -> Option<&DeclarationBlock> {
        self.known.iter().find(|(known, _)| known == text).map(|(_, block)| block)
    }

    fn keep(&mut self, text: &str, block: DeclarationBlock) {
        if text.len() > MAX_LENGTH {
            return;
        }
        if self.known.len() < COUNT {
            self.known.push((text.to_owned(), block));
            return;
        }
        self.next = (self.next + 1) % COUNT;
        self.known[self.next] = (text.to_owned(), block);
    }
}

impl Core {
    /// Con qué reglas se lee el CSS que escribe un guion.
    pub fn style_context(&self) -> ParseContext {
        self.inlines.borrow_mut().context(&self.url, self.is_quirky())
    }

    /// Lo que un guion dejó dicho en un elemento.
    fn written(&self, node: NodeId) -> Option<&DeclarationBlock> {
        self.document.element(node)?.style()?.downcast_ref()
    }

    /// Lee las declaraciones del atributo `style` de un elemento.
    pub fn read_inline<T>(&self, node: NodeId, read: impl FnOnce(&DeclarationBlock) -> T) -> T {
        if let Some(block) = self.written(node) {
            return read(block);
        }
        let cx = self.style_context();
        let text = self.document.attr(node, &names::STYLE).unwrap_or("");
        let mut inlines = self.inlines.borrow_mut();
        if let Some(block) = inlines.find(text) {
            return read(block);
        }
        let block = DeclarationBlock::parse(text, &cx);
        let answer = read(&block);
        inlines.keep(text, block);
        answer
    }

    /// Cambia esas declaraciones y devuelve lo que hay que escribir en el atributo, con lo que quiere decir. Nada si `change` dice que no ha cambiado nada.
    pub fn change_inline(
        &self,
        node: NodeId,
        change: impl FnOnce(&mut DeclarationBlock, &ParseContext) -> bool,
    ) -> Option<(String, Arc<DeclarationBlock>)> {
        let cx = self.style_context();
        let mut block = self.written(node).cloned().unwrap_or_else(|| {
            let text = self.document.attr(node, &names::STYLE).unwrap_or("");
            self.inlines.borrow().find(text).cloned().unwrap_or_else(|| DeclarationBlock::parse(text, &cx))
        });
        change(&mut block, &cx).then(|| (block.css_text(), Arc::new(block)))
    }
}
