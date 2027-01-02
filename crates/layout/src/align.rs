//! Alineación de cajas, común a flex y a las rejillas (CSS Box Alignment 3).

use faro_base::Lu;
use faro_css::values::{AlignKeyword, AlignSafety, Alignment, Direction};

use crate::engine::Edge;
use crate::tree::LayoutBox;

/// En qué lado cae cada palabra dentro de un eje que se recorre desde el lado de `flex-start`.
///
/// `start` depende del sentido de la escritura, `left` es siempre la izquierda y `flex-start` es donde empieza el contenedor, que puede ir al
/// revés. En un eje sin invertir los tres son `Start`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AxisSides {
    /// Lado de `start`. El de `end` es el contrario.
    pub start: Edge,
    /// Lado de `left`, o el de `start` en el eje vertical.
    pub left: Edge,
}

impl AxisSides {
    /// Eje sin invertir en texto de izquierda a derecha.
    pub const FORWARD: AxisSides = AxisSides { start: Edge::Start, left: Edge::Start };

    /// Lado que nombra una palabra. `None` si no es una posición: `stretch`, `normal`, `space-between`…
    pub fn edge(self, keyword: AlignKeyword) -> Option<Edge> {
        Some(match keyword {
            AlignKeyword::FlexStart | AlignKeyword::FlowStart => Edge::Start,
            AlignKeyword::FlexEnd | AlignKeyword::FlowEnd => Edge::End,
            // Lo que se alinea por la línea base se queda, si no tiene con quién, al principio, y con `last baseline`, al final.
            AlignKeyword::Start | AlignKeyword::SelfStart | AlignKeyword::Baseline => self.start,
            AlignKeyword::End | AlignKeyword::SelfEnd | AlignKeyword::LastBaseline => opposite(self.start),
            AlignKeyword::Left => self.left,
            AlignKeyword::Right => opposite(self.left),
            AlignKeyword::Center | AlignKeyword::AnchorCenter => Edge::Center,
            _ => return None,
        })
    }
}

pub(crate) fn opposite(edge: Edge) -> Edge {
    match edge {
        Edge::Start => Edge::End,
        Edge::End => Edge::Start,
        Edge::Center => Edge::Center,
    }
}

/// Cuánto hay que mover algo para pegarlo a un lado cuando sobran `free`.
pub(crate) fn offset(edge: Edge, free: Lu) -> Lu {
    match edge {
        Edge::Start => Lu::ZERO,
        Edge::Center => free / 2,
        Edge::End => free,
    }
}

/// Posición de una caja en su zona. Si no cabe y se pidió `safe`, se pega al principio para que no se pierda por un lado al que no se llega.
pub(crate) fn place(alignment: Alignment, sides: AxisSides, free: Lu) -> Option<Lu> {
    let edge = sides.edge(alignment.keyword)?;
    let is_fallback = matches!(alignment.keyword, AlignKeyword::Baseline | AlignKeyword::LastBaseline);
    let is_unsafe = alignment.safety != Some(AlignSafety::Safe) && !is_fallback;
    Some(offset(if free >= Lu::ZERO || is_unsafe { edge } else { sides.start }, free))
}

/// Hueco antes de lo primero y hueco que se añade entre cada dos.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Distribution {
    pub before: Lu,
    pub between: Lu,
    /// De dónde sale `between`: lo que se reparte y en cuántas partes.
    shared: (Lu, i32),
}

impl Distribution {
    /// Todo junto, separado del principio.
    fn at(before: Lu) -> Distribution {
        Distribution { before, ..Distribution::default() }
    }

    /// Cuánto se ha movido la cosa número `i`. Flex redondea cada posición en vez de cada hueco, para que la última llegue justo al borde.
    pub fn offset(&self, i: usize) -> Lu {
        let (free, parts) = (i64::from(self.shared.0.raw()), i64::from(self.shared.1));
        if parts == 0 {
            return self.before;
        }
        let i = i64::try_from(i).unwrap_or(i64::MAX);
        self.before + Lu::from_raw(((2 * free * i + parts) / (2 * parts)) as i32)
    }
}

/// Reparte lo que sobra entre `count` cosas según `justify-content` o `align-content` (§5.3). Lo que no es ni reparto ni posición se queda al
/// principio.
pub(crate) fn distribute(alignment: Alignment, sides: AxisSides, free: Lu, count: usize) -> Distribution {
    let parts = i32::try_from(count).unwrap_or(i32::MAX);
    let fits = free >= Lu::ZERO;
    let share = |before: Lu, parts: i32| Distribution { before, between: free / parts, shared: (free, parts) };
    match alignment.keyword {
        // Con una sola cosa, o si no cabe, no hay nada que repartir. `space-around` y `space-evenly` centran.
        AlignKeyword::SpaceBetween if fits && parts > 1 => share(Lu::ZERO, parts - 1),
        AlignKeyword::SpaceBetween => Distribution::default(),
        AlignKeyword::SpaceAround if fits && parts > 0 => share(free / parts / 2, parts),
        AlignKeyword::SpaceEvenly if fits && parts > 0 => share(free / (parts + 1), parts + 1),
        // Se centrarían, pero sin salirse por el principio.
        AlignKeyword::SpaceAround | AlignKeyword::SpaceEvenly => Distribution::at(offset(sides.start, free)),
        _ => Distribution::at(place(alignment, sides, free).unwrap_or(Lu::ZERO)),
    }
}

/// Dónde va, según `align-content`, lo que lleva dentro una caja que no es flexible ni una rejilla, y si va ahí aunque no quepa (§5.1.1).
pub(crate) fn content_edge(alignment: Alignment) -> (Edge, bool) {
    let edge = match alignment.keyword {
        // Con una sola cosa, repartir es centrar.
        AlignKeyword::SpaceAround | AlignKeyword::SpaceEvenly => Edge::Center,
        keyword => AxisSides::FORWARD.edge(keyword).unwrap_or_default(),
    };
    (edge, alignment.safety == Some(AlignSafety::Unsafe))
}

/// Los márgenes `auto` se quedan con lo que sobre.
pub(crate) fn share_auto(free: Lu, start: (bool, &mut Lu), end: (bool, &mut Lu)) {
    let free = free.non_negative();
    match (start.0, end.0) {
        (true, true) => (*start.1, *end.1) = (free / 2, free - free / 2),
        (true, false) => *start.1 = free,
        (false, true) => *end.1 = free,
        (false, false) => {}
    }
}

/// `align-self` de un hijo: el suyo o, si es `auto`, el `align-items` del contenedor. Vale igual para `justify-self` y `justify-items`.
pub(crate) fn self_or_items(own: Alignment, items: Alignment) -> Alignment {
    if own.keyword == AlignKeyword::Auto { items } else { own }
}

/// Dónde se pega un bloque dentro del ancho de su contenedor si lo pide con `justify-self`, o su contenedor con `justify-items`. Entonces, además,
/// se ajusta a su contenido (CSS Box Alignment 3 §5.1). `None` si llena el ancho, como siempre. Lo segundo es si se pidió `safe`.
pub(crate) fn block_position(parent: &LayoutBox, b: &LayoutBox) -> Option<(Edge, bool)> {
    let side = |b: &LayoutBox| if *b.style.direction() == Direction::Rtl { Edge::End } else { Edge::Start };
    let alignment = self_or_items(*b.style.justify_self(), *parent.style.justify_items());
    let edge = match alignment.keyword {
        AlignKeyword::Auto | AlignKeyword::Normal | AlignKeyword::Stretch => return None,
        AlignKeyword::Center | AlignKeyword::AnchorCenter => Edge::Center,
        AlignKeyword::Left => Edge::Start,
        AlignKeyword::Right => Edge::End,
        AlignKeyword::SelfStart => side(b),
        AlignKeyword::SelfEnd => opposite(side(b)),
        AlignKeyword::End | AlignKeyword::FlowEnd | AlignKeyword::FlexEnd => opposite(side(parent)),
        _ => side(parent),
    };
    Some((edge, alignment.safety == Some(AlignSafety::Safe)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(keyword: AlignKeyword, free: i32, count: usize) -> (i32, i32) {
        let d = distribute(Alignment::new(keyword), AxisSides::FORWARD, Lu::px(free), count);
        (d.before.floor(), d.between.floor())
    }

    #[test]
    fn repartos() {
        assert_eq!(run(AlignKeyword::SpaceBetween, 90, 4), (0, 30));
        assert_eq!(run(AlignKeyword::SpaceAround, 80, 4), (10, 20));
        assert_eq!(run(AlignKeyword::SpaceEvenly, 100, 4), (20, 20));
        assert_eq!(run(AlignKeyword::Center, 100, 4), (50, 0));
        assert_eq!(run(AlignKeyword::FlexEnd, 100, 4), (100, 0));
        assert_eq!(run(AlignKeyword::Normal, 100, 4), (0, 0));
    }

    #[test]
    fn si_no_cabe_los_repartos_se_pegan_al_principio_y_las_posiciones_se_salen() {
        assert_eq!(run(AlignKeyword::SpaceBetween, -30, 4), (0, 0));
        assert_eq!(run(AlignKeyword::SpaceAround, -30, 4), (0, 0));
        assert_eq!(run(AlignKeyword::SpaceBetween, 90, 1), (0, 0));
        assert_eq!(run(AlignKeyword::Center, -30, 4), (-15, 0));
        assert_eq!(run(AlignKeyword::FlexEnd, -30, 4), (-30, 0));
        let safe = Alignment { safety: Some(AlignSafety::Safe), ..Alignment::new(AlignKeyword::Center) };
        assert_eq!(place(safe, AxisSides::FORWARD, Lu::px(-30)), Some(Lu::ZERO));
        assert_eq!(place(safe, AxisSides::FORWARD, Lu::px(30)), Some(Lu::px(15)));
    }

    #[test]
    fn en_un_eje_invertido_start_es_el_lado_contrario_de_flex_start() {
        let reversed = AxisSides { start: Edge::End, left: Edge::End };
        assert_eq!(reversed.edge(AlignKeyword::FlexStart), Some(Edge::Start));
        assert_eq!(reversed.edge(AlignKeyword::Start), Some(Edge::End));
        assert_eq!(reversed.edge(AlignKeyword::Left), Some(Edge::End));
        assert_eq!(reversed.edge(AlignKeyword::Right), Some(Edge::Start));
        assert_eq!(reversed.edge(AlignKeyword::Stretch), None);
    }
}
