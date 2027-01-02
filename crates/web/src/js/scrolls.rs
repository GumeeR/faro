//! Lo que se desplaza, para contárselo a la página: `scroll` en cada fotograma en que algo se ha movido, y `scrollend` cuando se ha acabado.
//!
//! Lo que mueve un guion de una vez se acaba en ese mismo fotograma, y lo que mueve poco a poco, al llegar. Lo que mueve la persona se acaba cuando lo deja:
//! al levantar los dedos y pararse la inercia, al soltar la tecla o, con una rueda de muescas, que no avisa, cuando pasa un rato desde la última.

use std::time::Duration;

use faro_dom::NodeId;

/// Con qué mueve las cosas la persona.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Hand {
    #[default]
    Wheel,
    Key,
}

#[derive(Debug, Default)]
pub struct Scrolls {
    /// Lo que se ha movido desde el último fotograma.
    moved: Vec<NodeId>,
    /// Lo que se ha acabado de mover.
    settled: Vec<NodeId>,
    /// Lo que ha movido la persona y aún no ha dejado, y con qué.
    held: Vec<NodeId>,
    hand: Hand,
    /// A qué hora se da por dejado si no pasa nada más. Ninguna si lo va a decir.
    until: Option<Duration>,
}

fn add(list: &mut Vec<NodeId>, node: NodeId) {
    if !list.contains(&node) {
        list.push(node);
    }
}

impl Scrolls {
    /// Algo se ha movido, y todavía se va a mover más.
    pub fn pass(&mut self, node: NodeId) {
        add(&mut self.moved, node);
    }

    /// Algo ha llegado a donde iba.
    pub fn settle(&mut self, node: NodeId) {
        add(&mut self.settled, node);
    }

    /// La persona mueve algo.
    pub fn carry(&mut self, node: NodeId) {
        add(&mut self.moved, node);
        add(&mut self.held, node);
    }

    /// La persona sigue moviendo, sea lo que sea. Con `until` no se espera más allá a que diga que lo deja.
    pub fn grip(&mut self, hand: Hand, until: Option<Duration>) {
        if self.hand != hand {
            // Lo de la otra mano se acaba aquí.
            for node in std::mem::take(&mut self.held) {
                self.settle(node);
            }
        }
        (self.hand, self.until) = (hand, until);
    }

    /// La persona deja de mover con esa mano, salvo que antes de esa hora siga.
    pub fn lift(&mut self, hand: Hand, until: Duration) {
        if self.hand == hand {
            self.until = Some(until);
        }
    }

    /// Lo que se ha movido y aún no se ha terminado de contar.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.moved.iter().chain(&self.settled).chain(&self.held).copied()
    }

    /// Hay algo que contar en el próximo fotograma.
    pub fn is_due(&self) -> bool {
        !self.moved.is_empty() || !self.settled.is_empty()
    }

    /// A qué hora hará falta un fotograma para decir que algo se ha acabado.
    pub fn deadline(&self) -> Option<Duration> {
        self.until.filter(|_| !self.held.is_empty())
    }

    /// Lo que hay que contar en el fotograma de esa hora, en orden. `is_moving` dice si algo va todavía de camino.
    pub fn take(&mut self, now: Duration, is_moving: impl Fn(NodeId) -> bool) -> Vec<(NodeId, &'static str)> {
        if self.until.is_some_and(|until| until <= now) {
            let (held, over) = std::mem::take(&mut self.held).into_iter().partition(|node| is_moving(*node));
            self.held = held;
            over.into_iter().for_each(|node: NodeId| self.settle(node));
        }
        let (moved, mut settled) = (std::mem::take(&mut self.moved), std::mem::take(&mut self.settled));
        let mut news = Vec::new();
        for node in moved {
            news.push((node, "scroll"));
            news.extend(settled.extract_if(.., |other| *other == node).map(|node| (node, "scrollend")));
        }
        news.extend(settled.into_iter().map(|node| (node, "scrollend")));
        news
    }
}

#[cfg(test)]
mod tests {
    use faro_dom::{Document, QualName};

    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    fn nodes() -> [NodeId; 2] {
        let mut document = Document::new();
        [(); 2].map(|()| document.create_element(QualName::html("div")))
    }

    #[test]
    fn cada_cosa_se_cuenta_una_vez_y_con_su_final_detras() {
        let ([a, b], mut scrolls) = (nodes(), Scrolls::default());
        for node in [a, b, a] {
            scrolls.pass(node);
            scrolls.settle(node);
        }
        assert!(scrolls.is_due() && scrolls.deadline().is_none());
        let news = [(a, "scroll"), (a, "scrollend"), (b, "scroll"), (b, "scrollend")];
        assert_eq!(scrolls.take(MS(0), |_| false), news);
        assert!(!scrolls.is_due() && scrolls.take(MS(0), |_| false).is_empty());
    }

    #[test]
    fn lo_de_la_persona_acaba_cuando_lo_deja() {
        let ([a, _], mut scrolls) = (nodes(), Scrolls::default());
        scrolls.grip(Hand::Wheel, None);
        scrolls.carry(a);
        assert_eq!(scrolls.take(MS(0), |_| false), [(a, "scroll")]);
        assert!(scrolls.deadline().is_none() && scrolls.take(MS(9000), |_| false).is_empty(), "los dedos siguen ahí");
        // Los levanta, pero sigue la inercia.
        scrolls.lift(Hand::Wheel, MS(9100));
        scrolls.grip(Hand::Wheel, None);
        scrolls.carry(a);
        assert_eq!(scrolls.take(MS(9200), |_| false), [(a, "scroll")]);
        scrolls.lift(Hand::Key, MS(0));
        assert!(scrolls.deadline().is_none(), "no es una tecla");
        scrolls.lift(Hand::Wheel, MS(9300));
        assert_eq!((scrolls.deadline(), scrolls.take(MS(9299), |_| false).len()), (Some(MS(9300)), 0));
        // Si aún va de camino, cuando llegue.
        assert!(scrolls.take(MS(9300), |_| true).is_empty());
        assert_eq!(scrolls.take(MS(9400), |_| false), [(a, "scrollend")]);
        assert!(scrolls.deadline().is_none());
    }

    #[test]
    fn al_cambiar_de_mano_se_acaba_lo_de_antes() {
        let ([a, b], mut scrolls) = (nodes(), Scrolls::default());
        scrolls.grip(Hand::Wheel, None);
        scrolls.carry(a);
        scrolls.grip(Hand::Key, None);
        scrolls.carry(b);
        assert_eq!(scrolls.take(MS(0), |_| false), [(a, "scroll"), (a, "scrollend"), (b, "scroll")]);
    }
}
