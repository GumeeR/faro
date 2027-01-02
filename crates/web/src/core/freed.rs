//! Los nodos que se han liberado: olvidar lo que se guardaba de ellos.

use faro_base::Point;
use faro_dom::NodeId;

use super::Core;

impl Core {
    /// Los nodos a los que hay que contarles algo que ya ha pasado.
    pub fn noticed(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.sheets.noticed().chain(self.animations.noticed())
    }

    /// Después de liberar nodos. Un número de nodo no se repite, así que lo que se quedara no haría daño, pero no dejaría de crecer.
    pub fn forget_freed(&mut self) {
        let is_alive = |node: &NodeId| self.document.is_alive(*node);
        // Un reproductor es un hilo: el de un nodo que ya no existe se para aquí.
        self.players.retain(|node, _| is_alive(node));
        self.media_bars.retain(|node, _| is_alive(node));
        self.captions.retain(|node, _| is_alive(node));
        self.embeds.retain(|node, _| is_alive(node));
        self.states.retain(|node, _| is_alive(node));
        self.containers.retain(|node, _| is_alive(node));
        self.vectors.retain(|node, _| is_alive(node));
        self.selected.retain(|node, _| is_alive(node));
        self.choices.get_mut().retain(|node, _| is_alive(node));
        self.unrevealed.retain(|(select, option)| is_alive(select) && is_alive(option));
        self.top_layer.retain(is_alive);
        self.wheel_attributes.retain(is_alive);
        self.glides.retain(|glide| is_alive(&glide.node));
        self.rides.retain(|ride| is_alive(&ride.node));
        self.caret_at.take_if(|(node, _)| !is_alive(node));
        self.composing.take_if(|(node, _)| !is_alive(node));
        self.focused.take_if(|node| !is_alive(node));
        self.anchors.forget_freed(is_alive);
        self.moorings.forget_freed(is_alive);
        self.animations.forget_freed(is_alive);
        self.sheets.forget_freed(is_alive);
        self.fields.forget(&self.document);
        let scrolled: Vec<NodeId> = self.scroll.nodes().filter(|node| !is_alive(node)).collect();
        scrolled.into_iter().for_each(|node| self.scroll.set(node, Point::default()));
    }
}
