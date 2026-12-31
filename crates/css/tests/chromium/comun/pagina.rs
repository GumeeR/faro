//! La página con la que contestó Chromium en las pruebas de un solo elemento: un `div` sin hermanos y sin dibujar, dentro de otro que fija
//! la letra y el color.

use faro_base::Size;
use faro_css::{
    ComputedStyle, DeclarationBlock, Device, Element, FontMetrics, Matcher, ParseContext, Relation, RuleSet,
    SheetSource, StyleRequest, Stylesheet, Stylist, Tree,
};

use super::arbol::{Handle, Tree as Document};

pub struct Page {
    document: Document,
    /// Posición del elemento.
    target: usize,
    rules: RuleSet,
    pub stylist: Stylist,
    matcher: Matcher,
    root: ComputedStyle,
    /// De quien hereda el elemento.
    pub parent: ComputedStyle,
}

/// Métricas de Times, la letra de la página.
fn times(style: &ComputedStyle) -> FontMetrics {
    let size = style.font_size().px;
    FontMetrics {
        x_height: size * 0.448_730_47,
        zero_advance: size * 0.5,
        cap_height: size * 0.661_621_1,
        ideograph_advance: size,
        line_height: (size * 1.125).round(),
    }
}

fn rules(css: &str, device: &Device) -> RuleSet {
    let sheet = Stylesheet::parse(&format!("div {{ display: none }} {css}"), &ParseContext::default());
    RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], device)
}

impl Page {
    /// Con esa hoja, además de la que esconde el elemento.
    pub fn new(css: &str) -> Page {
        let document = Document::load("arbol.json");
        let alone =
            |e: &Handle<'_>| e.local_name() == "div" && e.previous_sibling().is_none() && e.next_sibling().is_none();
        let target = document.elements().find(alone).expect("hay un `div` que es hijo único").index;
        let mut device = Device::new(Size { width: 800.0, height: 600.0 });
        device.dark = true;
        let rules = rules(css, &device);
        let mut stylist = Stylist::new(device, false);
        stylist.set_registered_properties(rules.registered_properties());
        let root = ComputedStyle::initial().clone();
        let own = "display: block; font-size: 20px; color: rgb(10, 20, 30); line-height: 30px; -webkit-locale: 'es'";
        let mut page =
            Page { document, target, rules, stylist, matcher: Matcher::new(false), parent: root.clone(), root };
        page.parent = page.style(&DeclarationBlock::parse(own, &ParseContext::default()));
        page
    }

    /// Cambia de hoja.
    pub fn set_css(&mut self, css: &str) {
        self.rules = rules(css, self.stylist.device());
    }

    /// La petición del estilo del elemento, con ese atributo `style`.
    pub fn with_request<T>(
        &self,
        inline: &DeclarationBlock,
        f: impl for<'r> FnOnce(&mut StyleRequest<'r, Handle<'r>>) -> T,
    ) -> T {
        let element = self.document.elements().nth(self.target).expect("salió de ahí");
        let trees = [Tree { rules: &self.rules, relation: Relation::Contains, host: None }];
        let mut request = StyleRequest::new(&element, &trees, &self.matcher, &times);
        request.parent = Some(&self.parent);
        request.root = Some(&self.root);
        request.inline = Some(inline);
        f(&mut request)
    }

    pub fn style(&self, inline: &DeclarationBlock) -> ComputedStyle {
        self.with_request(inline, |request| self.stylist.style(request))
    }
}
