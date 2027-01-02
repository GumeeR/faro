//! Las imágenes de la página: pedirlas, dárselas a quien las espera y olvidar las que ya no nombra nadie.

use std::sync::Arc;

use faro_css::properties::Change;
use faro_url::Url;

use super::Core;
use super::line::Blob;
use crate::network::Purpose;

/// La misma dirección, aunque apunten a partes distintas.
fn is_same(a: &str, b: &str) -> bool {
    let whole = |url: &str| url.find('#').unwrap_or(url.len());
    a[..whole(a)] == b[..whole(b)]
}

impl Core {
    /// Desde ahora los píxeles se leen en otro hilo.
    pub fn read_apart(&mut self) {
        self.images.read_apart(self.line.wake.clone());
    }

    /// Va a buscar las imágenes que alguien ha echado en falta. Con `is_later`, porque las acaba de nombrar un elemento.
    pub(super) fn request_images(&mut self, is_later: bool) {
        for url in self.images.take_wanted() {
            match Url::parse(&url) {
                Ok(parsed) if parsed.scheme() == "blob" => {
                    let order = self.line.order(parsed, Purpose::Image);
                    let id = self.line.ask(order, is_later);
                    self.images.started(id, url);
                }
                Ok(parsed) => {
                    let id = self.line.start(parsed, Purpose::Image);
                    self.images.started(id, url);
                }
                Err(_) => self.images.fail(&url),
            }
        }
    }

    /// Hay cosas que solo pueden dar los guiones.
    pub fn has_blobs(&self) -> bool {
        !self.line.blobs.is_empty()
    }

    /// Las que hay que dar.
    pub fn take_blobs(&mut self) -> Vec<Blob> {
        std::mem::take(&mut self.line.blobs)
    }

    /// La página va a liberar una dirección. Las que hay que dar antes: los guiones y las hojas que ya la nombran, y las imágenes de estilos ya calculados,
    /// aunque todavía no se hayan dibujado.
    pub fn take_blobs_leaving(&mut self, url: &str) -> Vec<Blob> {
        let view = self.view.as_ref().filter(|_| !self.images.is_known(url));
        if view.is_some_and(|view| view.illustrated().iter().any(|id| super::roll::shows(&view.tree[*id], url))) {
            self.images.natural(url, 1.0);
            self.request_images(false);
        }
        self.sync_sheets();
        self.line.blobs.extract_if(.., |blob| !blob.is_later && is_same(&blob.order.url.href(), url)).collect()
    }

    /// Recoge los píxeles que se hayan leído en otro hilo. Se vuelve a dibujar en cuanto hay alguno a la vista o cuando están todos: lo que aún no se ve no
    /// merece un dibujo por cada uno.
    pub(super) fn take_pixels(&mut self) {
        if !self.images.collect() {
            return;
        }
        let fresh = self.images.fresh();
        let is_seen = |(url, gap): (&Arc<str>, &crate::images::Gap)| {
            gap.nodes.iter().any(|node| self.is_seen(*node)) || gap.is_styled && self.is_image_seen(url)
        };
        if !fresh.is_empty() && (!self.images.is_reading() || fresh.iter().any(is_seen)) {
            self.stale = self.stale.max(Change::Paint);
        }
    }

    pub fn is_reading(&self) -> bool {
        self.images.is_reading()
    }

    /// Suelta los píxeles que sobran.
    pub fn trim_images(&mut self) {
        self.images.trim();
    }

    /// Suelta los píxeles que sobran y, si desde la última vez ha llegado bastante, las imágenes que ya no nombra nadie. Con los estilos al día.
    pub fn forget_images(&mut self) {
        self.images.trim();
        self.sprites.sweep();
        if !self.images.is_sweep_due() {
            return;
        }
        let contents = self.contents();
        let nodes = (0..self.document.capacity()).filter_map(|index| self.document.node_at(index));
        for url in nodes.filter_map(|node| contents.address(node)) {
            self.images.name(&url);
        }
        for style in self.styles.all() {
            style.images().for_each(|image| image.each_url(&mut |url| self.images.name(url.as_str())));
        }
        self.images.sweep();
    }
}
