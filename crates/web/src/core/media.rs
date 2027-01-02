//! Los vídeos de un documento: lo que miden, sus controles y cuándo hay que volver a pintar.

use faro_base::{Point, Rect, Size};
use faro_dom::{NodeId, names};
use faro_layout::{BoxKind, ReplacedKind};
use faro_media::SECOND;
use faro_paint::{MediaBar, MediaPart, media_along, media_part_at};
use faro_url::Url;

use super::Core;
use crate::js::Media;
use crate::player::{News, Player};

impl Core {
    /// Pone un reproductor a un elemento. El que tuviera se para.
    pub fn open_player(&mut self, node: NodeId, player: Player, url: Url) {
        player.shared().lock().is_followed = self.media_bars.contains_key(&node);
        self.players.insert(node, Media { player, url, expected: None });
        self.media_changed(node);
    }

    pub fn close_player(&mut self, node: NodeId) {
        if self.players.remove(&node).is_some() {
            self.media_changed(node);
        }
    }

    /// La pestaña ha dejado de verse o ha vuelto a verse.
    pub fn set_hidden(&mut self, is_hidden: bool) {
        for media in self.players.values() {
            media.player.shared().change(|state| state.is_hidden = is_hidden);
        }
        self.images.set_unseen(is_hidden);
    }

    /// Hay algo que se está oyendo.
    pub fn is_sounding(&self) -> bool {
        self.players.values().any(|media| media.player.shared().lock().is_sounding())
    }

    pub fn has_media_news(&self) -> bool {
        self.players.values().any(|media| media.player.has_news())
    }

    /// Lo siguiente que haya pasado en alguno. Las imágenes nuevas quedan listas para pintarse.
    pub fn next_media_news(&mut self) -> Option<(NodeId, News)> {
        let (node, news, old) = self.players.iter_mut().find_map(|(node, media)| {
            let old = (media.size(), media.player.size.is_some());
            Some((*node, media.player.next()?, old))
        })?;
        match news {
            News::Frame if old.0 != self.video_size(node) => {
                self.media_changed(node);
                // Al cambiar de calidad cambian las medidas.
                if old.1 {
                    return Some((node, News::Resized));
                }
            }
            News::Frame => self.media_moved(node),
            News::Metadata => self.learn_media_size(node),
            _ => {}
        }
        Some((node, news))
    }

    /// El reproductor ya sabe lo que mide su vídeo, y la página se entera ahora.
    pub fn learn_media_size(&mut self, node: NodeId) {
        let old = self.video_size(node);
        if let Some(media) = self.players.get_mut(&node) {
            media.expected = media.player.shared().lock().size();
        }
        if self.video_size(node) != old {
            self.media_changed(node);
        }
    }

    /// Las medidas de lo que se ve en un `<video>`, si ya se saben.
    pub(super) fn video_size(&self, node: NodeId) -> Option<(u32, u32)> {
        if !self.document.is_html(node, &names::VIDEO) {
            return None;
        }
        self.players.get(&node)?.size()
    }

    /// Solo cambia lo que se ve dentro.
    fn media_moved(&mut self, node: NodeId) {
        self.canvas_changed(node);
    }

    /// Puede medir otra cosa.
    fn media_changed(&mut self, node: NodeId) {
        if self.document.is_connected(node) {
            self.relayout_element(node);
        }
    }

    /// Enseña o quita los controles de uno. Por dónde va se mira al dibujarlos.
    pub fn set_media_bar(&mut self, node: NodeId, bar: Option<MediaBar>) {
        let is_shown = bar.is_some();
        let was_shown = match bar {
            Some(bar) => self.media_bars.insert(node, bar),
            None => self.media_bars.remove(&node),
        }
        .is_some();
        if let Some(media) = self.players.get(&node) {
            media.player.shared().lock().is_followed = is_shown;
        }
        if is_shown || was_shown {
            self.media_moved(node);
        }
    }

    /// Pone los subtítulos de este momento. Sin texto, los quita.
    pub fn set_caption(&mut self, node: NodeId, text: String) {
        if self.captions.get(&node).map_or("", String::as_str) == text {
            return;
        }
        if text.is_empty() {
            self.captions.remove(&node);
        } else {
            self.captions.insert(node, text);
        }
        self.media_moved(node);
    }

    pub(super) fn media_bar(&self, node: NodeId) -> Option<MediaBar> {
        let mut bar = self.media_bars.get(&node)?.clone();
        bar.is_sound = self.document.is_html(node, &names::AUDIO);
        if let Some(media) = self.players.get(&node) {
            let state = media.player.shared().lock();
            let seconds = |time: i64| time as f64 / SECOND as f64;
            let now = state.now();
            bar.duration = state.duration.map_or(0.0, seconds);
            bar.position = seconds(now).min(if bar.duration > 0.0 { bar.duration } else { f64::MAX });
            bar.buffered =
                state.buffered().iter().find(|span| span.contains(&now)).map_or(0.0, |span| seconds(span.end));
        }
        Some(bar)
    }

    /// Dónde está en la ventana lo que se ve de un vídeo.
    fn media_area(&mut self, node: NodeId) -> Option<Rect> {
        let outer = self.bounding_rect(node);
        let view = self.view.as_ref()?;
        let b = &view.tree[view.tree.box_of(node)?];
        let is_media = matches!(&b.kind, BoxKind::Replaced(replaced) if replaced.kind == ReplacedKind::Video);
        let (whole, inner) = (b.border_box().to_f32(), b.content_box().to_f32());
        let area = Rect::new(outer.x + inner.x - whole.x, outer.y + inner.y - whole.y, inner.width, inner.height);
        is_media.then_some(area)
    }

    /// Qué parte de los controles hay en un punto de la ventana, y por dónde de ella.
    pub fn hit_media_bar(&mut self, node: NodeId, at: Point) -> Option<(MediaPart, f32)> {
        let area = self.media_area(node)?;
        let has_screen = self.media_bars.get(&node)?.screen.is_some();
        media_part_at(Size::new(area.width, area.height), has_screen, Point::new(at.x - area.x, at.y - area.y))
    }

    pub fn along_media_bar(&mut self, node: NodeId, part: MediaPart, x: f32) -> Option<f32> {
        let area = self.media_area(node)?;
        let has_screen = self.media_bars.get(&node).is_some_and(|bar| bar.screen.is_some());
        media_along(Size::new(area.width, area.height), has_screen, part, x - area.x)
    }
}
