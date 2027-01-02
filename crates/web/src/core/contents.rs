//! Lo que la maquetación y el pintado preguntan por cada elemento: imágenes, campos y lienzos.

use faro_paint::{MediaBar, Motion};

use super::*;
use faro_dom::Namespace;
use faro_layout::{DatePart, Recall, Source};

/// Lo que la maquetación y el pintado preguntan a la página.
pub(super) struct Contents<'a> {
    pub(super) document: &'a Document,
    pub(super) device: &'a Device,
    pub(super) images: &'a Images,
    pub(super) vectors: &'a HashMap<NodeId, (Size, Vector)>,
    pub(super) effects: Option<&'a HashMap<NodeId, Arc<faro_svg::Effects>>>,
    pub(super) choices: &'a RefCell<HashMap<NodeId, Option<Choice>>>,
    pub(super) base: Url,
    pub(super) fields: &'a Fields,
    pub(super) top_layer: &'a [NodeId],
    pub(super) states: &'a HashMap<NodeId, ElementState>,
    pub(super) canvases: &'a Canvases,
    pub(super) core: &'a Core,
}

impl Contents<'_> {
    /// La imagen de un `<img>` o de un `<input type=image>`, con su dirección ya completa.
    pub(super) fn choice(&self, node: NodeId) -> Option<Choice> {
        if let Some(known) = self.choices.borrow().get(&node) {
            return known.clone();
        }
        let chosen = if self.document.is_html(node, &names::IFRAME) {
            // Lo que abre un marco no es una imagen.
            None
        } else if self.document.is_html(node, &names::VIDEO) {
            let poster = self.document.get_attribute(node, "poster").filter(|poster| !poster.trim().is_empty());
            poster.map(|poster| Choice { url: poster.trim().to_owned(), density: 1.0 })
        } else if self.document.is_html(node, &names::AUDIO) {
            None
        } else if self.document.is_html(node, &names::IMG) {
            srcset::choose(self.document, node, self.device, is_supported_image)
        } else {
            let src = self.document.attr(node, &names::SRC);
            src.map(|src| Choice { url: src.trim().to_owned(), density: 1.0 })
        };
        let chosen = chosen.and_then(|c| Some(Choice { url: self.base.join(&c.url).ok()?.href(), ..c }));
        self.choices.borrow_mut().insert(node, chosen.clone());
        chosen
    }

    /// La dirección de la imagen que nombra un elemento, esté o no en la página.
    pub(super) fn address(&self, node: NodeId) -> Option<String> {
        let element = self.document.element(node)?;
        if *element.namespace() == Namespace::Svg {
            if !matches!(element.local_name().as_str(), "image" | "feImage") {
                return None;
            }
            let attribute = |name| self.document.get_attribute(node, name);
            return Some(self.base.join(attribute("href").or_else(|| attribute("xlink:href"))?).ok()?.href());
        }
        let is_shown = match self.document.html_name(node)? {
            &names::IMG | &names::VIDEO => true,
            &names::SCRIPT | &names::IFRAME => false,
            // Cualquier otro que enseñe lo que dice su `src`, como `<input type=image>` o `<embed>`.
            _ => self.document.attr(node, &names::SRC).is_some(),
        };
        is_shown.then(|| self.choice(node))?.map(|choice| choice.url)
    }

    fn picture_of(&self, node: NodeId, url: &str) -> Option<Picture> {
        self.images.picture_of(node, url, || self.core.is_seen(node))
    }
}

impl ContentSource for Contents<'_> {
    fn natural_size(&self, node: NodeId) -> NaturalSize {
        if let Some((width, height)) = self.core.video_size(node) {
            return NaturalSize::new(Size::new(width as f32, height as f32));
        }
        self.choice(node).map_or(NaturalSize::default(), |c| self.images.natural(&c.url, c.density))
    }

    fn image_size(&self, image: &CssImage) -> NaturalSize {
        match image.select(self.device.device_pixel_ratio, is_supported_image) {
            Some((CssImage::Url(url), density)) => self.images.natural_in_styles(url.as_str(), density),
            _ => NaturalSize::default(),
        }
    }

    fn date_parts(&self, node: NodeId) -> Vec<DatePart> {
        self.fields.date_parts(self.document, node)
    }

    fn is_typing(&self, node: NodeId) -> bool {
        self.core.focused == Some(node)
    }

    fn control_text(&self, node: NodeId) -> Option<Arc<str>> {
        self.fields.shown_text(self.document, node)
    }

    fn selected_option(&self, node: NodeId) -> Option<NodeId> {
        self.fields.selected(self.document, node)
    }

    fn top_layer(&self) -> &[NodeId] {
        self.top_layer
    }

    fn scroll(&self) -> Option<&ScrollOffsets> {
        Some(&self.core.scroll)
    }

    fn recall(&self, source: Source) -> Option<&Recall> {
        self.core.moorings.recall(source)
    }

    fn implied_anchor(&self, node: NodeId) -> Option<NodeId> {
        self.core.moorings.opener(node)
    }

    fn placement(&self, source: Source, base: &ComputedStyle, name: &str) -> Option<ComputedStyle> {
        let (node, pseudo) = source.styled()?;
        let host = self.core.style_host();
        self.core.styles.placement(self.document, &host, node, pseudo.as_ref(), base, name)
    }

    fn insisting(&self, source: Source, base: &ComputedStyle, option: ComputedStyle) -> ComputedStyle {
        let Some((node, pseudo)) = source.styled() else { return option };
        let host = self.core.style_host();
        self.core.styles.insisting(self.document, &host, node, pseudo.as_ref(), base, option)
    }

    fn is_broken(&self, node: NodeId) -> bool {
        match self.choice(node) {
            Some(choice) => self.images.is_broken(&choice.url),
            // Sin dirección no hay nada que esperar.
            None => self.document.is_html(node, &names::IMG),
        }
    }
}

impl PaintSource for Contents<'_> {
    fn effects(&self, node: NodeId) -> Option<Arc<faro_svg::Effects>> {
        self.effects?.get(&node).cloned()
    }

    fn control(&self, node: NodeId) -> Option<Control> {
        let mut control = self.fields.control(self.document, node);
        let state = self.states.get(&node).copied().unwrap_or(ElementState::NONE);
        control.is_hovered = state.intersects(ElementState::HOVER);
        control.is_active = state.intersects(ElementState::ACTIVE);
        control.is_focused = self.core.focused == Some(node);
        Some(control)
    }

    fn image(&self, url: &CssUrl) -> Option<Picture> {
        self.images.picture(url.as_str(), || self.core.is_image_seen(url.as_str()))
    }

    fn content(&self, node: NodeId, _: Size) -> Option<Picture> {
        if let Some((_, vector)) = self.vectors.get(&node) {
            return Some(Picture::Drawing(Arc::new(vector.clone())));
        }
        if let Some(sheet) = self.canvases.get(node) {
            return Some(Picture::Bitmap(sheet.borrow().surface().clone()));
        }
        if let Some(page) = self.core.embeds.get(&node) {
            return Some(page.clone());
        }
        if let Some(media) = self.core.players.get(&node)
            && self.document.is_html(node, &names::VIDEO)
            && let Some(shown) = media.player.picture()
        {
            // Mientras no se haya puesto en marcha se ve el póster, si lo tiene y ha llegado.
            let is_fresh = !media.player.shared().lock().has_played;
            let poster = self.choice(node).filter(|_| is_fresh);
            let poster = poster.and_then(|poster| self.picture_of(node, &poster.url));
            return Some(poster.unwrap_or_else(|| Picture::Film(shown)));
        }
        self.picture_of(node, &self.choice(node)?.url)
    }

    fn caption(&self, node: NodeId) -> Option<&str> {
        self.core.captions.get(&node).map(String::as_str)
    }

    fn media(&self, node: NodeId) -> Option<MediaBar> {
        self.core.media_bar(node)
    }

    fn selected(&self, node: NodeId) -> Option<std::ops::Range<u32>> {
        self.core.selected_in(node)
    }

    fn composing(&self, node: NodeId) -> Option<std::ops::Range<u32>> {
        self.core.composing.as_ref().filter(|(own, _)| *own == node).map(|(_, range)| range.clone())
    }

    fn motion(&self, id: BoxId) -> Option<Arc<dyn Motion>> {
        self.core.motion_of(id)
    }

    fn hour(&self) -> f64 {
        self.core.animations.now
    }

    fn prefers_dark(&self) -> bool {
        self.device.dark
    }
}
