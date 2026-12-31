//! Los flotantes de un contexto de formato de bloque y el sitio que dejan libre (CSS 2 §9.5).

use faro_base::{Lu, Point, Size};
use faro_css::values::HorizontalSide;

/// Flotantes ya colocados en un contexto de formato. Las coordenadas son las de la caja de borde que lo establece.
///
/// No se guardan uno a uno: cada línea y cada flotante preguntan por el sitio libre, y con decenas de miles no se pueden mirar todos cada vez.
#[derive(Clone, Debug, Default)]
pub(crate) struct Floats {
    left: Edge,
    right: Edge,
    /// Las alturas a las que termina alguno, en orden.
    bottoms: Vec<Lu>,
    /// Un flotante no puede quedar más arriba que otro anterior.
    top: Option<Lu>,
}

/// Hasta dónde se meten en el contenedor los flotantes de un lado a cada altura. Lo que crece es siempre lo que quita más sitio: los de la derecha
/// se apuntan con el signo cambiado.
#[derive(Clone, Debug, Default)]
struct Edge {
    /// Por encima de donde empieza el último: tramos `(desde, hasta, borde)` en orden. Ahí ya no puede entrar ninguno.
    past: Vec<(Lu, Lu, Lu)>,
    /// De ahí para abajo. Como todos empiezan por encima, basta con lo que va quedando según se acaban: `(hasta, borde)`, del que llega más abajo
    /// al que se acaba antes, cada uno más ancho que el anterior.
    stairs: Vec<(Lu, Lu)>,
    /// Los que no tienen altura, `(altura, borde)`: solo estorban a lo que los tenga dentro.
    flat: Vec<(Lu, Lu)>,
    /// El borde inferior más bajo.
    bottom: Option<Lu>,
}

impl Edge {
    /// Ningún flotante más va a empezar por encima de `to`; hasta ahora podían hacerlo desde `from`.
    fn advance(&mut self, mut from: Lu, to: Lu) {
        while let Some(&(bottom, edge)) = self.stairs.last().filter(|_| from < to) {
            self.past.push((from, bottom.min(to), edge));
            from = bottom;
            if bottom <= to {
                self.stairs.pop();
            }
        }
    }

    /// Apunta uno que empieza donde se ha avanzado.
    fn add(&mut self, y: Lu, height: Lu, edge: Option<Lu>) {
        let bottom = y + height;
        self.bottom = self.bottom.max(Some(bottom));
        let Some(edge) = edge else { return };
        if bottom <= y {
            match self.flat.last_mut().filter(|last| last.0 == y) {
                Some(last) => last.1 = last.1.max(edge),
                None => self.flat.push((y, edge)),
            }
            return;
        }
        let at = self.stairs.partition_point(|s| s.0 >= bottom);
        let last = self.stairs[..at].last().copied();
        if last.is_some_and(|last| last.1 >= edge) {
            return;
        }
        // Sobran los que se acaban antes, o a la vez, y no son más anchos.
        let end = at + self.stairs[at..].partition_point(|s| s.1 <= edge);
        let start = at - usize::from(last.is_some_and(|last| last.0 == bottom));
        self.stairs.splice(start..end, [(bottom, edge)]);
    }

    /// Lo más que se mete alguno entre dos alturas. `top` es desde donde vale la escalera.
    fn reach(&self, from: Lu, to: Lu, top: Lu) -> Option<Lu> {
        let first = self.past.partition_point(|s| s.1 <= from);
        let past = self.past[first..].iter().take_while(|s| s.0 < to).map(|s| s.2);
        let first = self.flat.partition_point(|s| s.0 <= from);
        let flat = self.flat[first..].iter().take_while(|s| s.0 < to).map(|s| s.1);
        let below = self.stairs.partition_point(|s| s.0 > from).checked_sub(1).filter(|_| top < to);
        past.chain(flat).chain(below.map(|i| self.stairs[i].1)).max()
    }
}

/// Parte libre de una franja horizontal.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Band {
    pub left: Lu,
    pub right: Lu,
}

impl Band {
    pub fn width(self) -> Lu {
        (self.right - self.left).non_negative()
    }
}

impl Floats {
    pub fn is_empty(&self) -> bool {
        self.bottoms.is_empty()
    }

    /// Donde empieza el último: los que vengan no pueden quedar más arriba.
    pub fn top(&self) -> Option<Lu> {
        self.top
    }

    /// Lo que queda libre de `within` entre las alturas `y` e `y + height`. Con altura cero se mira la raya que hay en `y`.
    pub fn band(&self, y: Lu, height: Lu, within: Band) -> Band {
        let bottom = y + height.max(Lu::EPSILON);
        let top = self.top.unwrap_or_default();
        let left = self.left.reach(y, bottom, top).map_or(within.left, |edge| within.left.max(edge));
        let right = self.right.reach(y, bottom, top).map_or(within.right, |edge| within.right.min(-edge));
        Band { left, right }
    }

    /// La primera altura por debajo de `y` en la que termina algún flotante y puede haber más sitio.
    pub fn next_edge(&self, y: Lu) -> Option<Lu> {
        self.bottoms.get(self.bottoms.partition_point(|b| *b <= y)).copied()
    }

    /// Coloca un flotante, dada su caja de margen, lo más arriba que se pueda sin subir de `y`, y devuelve su esquina.
    pub fn place(&mut self, side: HorizontalSide, size: Size<Lu>, y: Lu, within: Band) -> Point<Lu> {
        let mut y = self.top.map_or(y, |top| y.max(top));
        // Los anteriores empiezan todos por encima, así que al bajar solo puede sobrar más sitio: basta con mirar la raya de arriba.
        let band = loop {
            let band = self.band(y, Lu::ZERO, within);
            // Si los anteriores no le quitan nada al contenedor, no habrá más sitio en ninguna parte.
            let is_whole = band.width() == within.width() && band.left == within.left;
            if size.width <= band.width() || is_whole {
                break band;
            }
            match self.next_edge(y) {
                Some(next) => y = next,
                None => break band,
            }
        };
        let x = if side == HorizontalSide::Left { band.left } else { band.right.max(band.left) - size.width };
        if let Some(top) = self.top.filter(|top| *top < y) {
            self.left.advance(top, y);
            self.right.advance(top, y);
        }
        self.top = Some(y);
        // Los que no tienen ancho también se despejan y también cuentan para la altura.
        let (width, height) = (size.width.non_negative(), size.height.non_negative());
        let edge = if side == HorizontalSide::Left { x + width } else { -x };
        let own = if side == HorizontalSide::Left { &mut self.left } else { &mut self.right };
        own.add(y, height, (width > Lu::ZERO).then_some(edge));
        if let Err(at) = self.bottoms.binary_search(&(y + height)) {
            self.bottoms.insert(at, y + height);
        }
        Point::new(x, y)
    }

    /// Hasta dónde hay que bajar para pasar los flotantes de los lados que se pidan. `None` si no hay ninguno.
    pub fn clear(&self, left: bool, right: bool) -> Option<Lu> {
        let own = |edge: &Edge, is_wanted: bool| edge.bottom.filter(|_| is_wanted);
        own(&self.left, left).max(own(&self.right, right))
    }

    /// El borde inferior más bajo. Un contexto de formato con altura automática los contiene a todos.
    pub fn bottom(&self) -> Option<Lu> {
        self.clear(true, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use HorizontalSide::{Left, Right};

    const WITHIN: Band = Band { left: Lu::ZERO, right: Lu::px(100) };

    fn place(f: &mut Floats, side: HorizontalSide, w: i32, h: i32, y: i32) -> (i32, i32) {
        let p = f.place(side, Size::new(Lu::px(w), Lu::px(h)), Lu::px(y), WITHIN);
        (p.x.floor(), p.y.floor())
    }

    #[test]
    fn se_ponen_uno_al_lado_de_otro_y_bajan_cuando_no_caben() {
        let mut f = Floats::default();
        assert_eq!(place(&mut f, Left, 40, 30, 0), (0, 0));
        assert_eq!(place(&mut f, Left, 40, 10, 0), (40, 0));
        // Al bajar 10 quedan 60: cabe junto al primero.
        assert_eq!(place(&mut f, Left, 30, 10, 0), (40, 10));
        assert_eq!(place(&mut f, Right, 50, 10, 0), (50, 20), "no cabe hasta que acaba el tercero, y toca al primero");
        assert_eq!(f.bottom(), Some(Lu::px(30)));
    }

    #[test]
    fn ninguno_queda_por_encima_de_uno_anterior() {
        let mut f = Floats::default();
        place(&mut f, Left, 70, 20, 0);
        assert_eq!(place(&mut f, Right, 50, 10, 0), (50, 20));
        // Arriba a la derecha hay sitio para este, pero no puede adelantar al segundo.
        assert_eq!(place(&mut f, Right, 10, 10, 0), (40, 20));
    }

    #[test]
    fn uno_mas_ancho_que_el_contenedor_se_sale_pero_se_coloca() {
        let mut f = Floats::default();
        assert_eq!(place(&mut f, Left, 150, 10, 0), (0, 0));
        assert_eq!(place(&mut f, Left, 150, 10, 0), (0, 10));
        assert_eq!(place(&mut f, Right, 120, 10, 0), (-20, 20));
    }

    #[test]
    fn la_franja_libre_depende_de_la_altura_de_lo_que_se_coloca() {
        let mut f = Floats::default();
        place(&mut f, Left, 20, 10, 0);
        place(&mut f, Right, 30, 40, 10);
        let band = |y, h| {
            let b = f.band(Lu::px(y), Lu::px(h), WITHIN);
            (b.left.floor(), b.right.floor())
        };
        assert_eq!(band(0, 5), (20, 100));
        assert_eq!(band(0, 11), (20, 70));
        assert_eq!(band(10, 0), (0, 70), "el borde inferior ya no cuenta");
        assert_eq!(band(50, 10), (0, 100));
    }

    #[test]
    fn limpiar_mira_solo_los_lados_que_se_piden() {
        let mut f = Floats::default();
        assert_eq!(f.clear(true, true), None);
        place(&mut f, Left, 20, 10, 0);
        place(&mut f, Right, 20, 30, 0);
        assert_eq!(f.clear(true, false), Some(Lu::px(10)));
        assert_eq!(f.clear(false, true), Some(Lu::px(30)));
        assert_eq!(f.clear(true, true), Some(Lu::px(30)));
        assert_eq!(f.clear(false, false), None);
    }

    /// Lo mismo que hace [`Floats`], mirándolos todos.
    #[test]
    fn el_resumen_dice_lo_mismo_que_mirar_todos_los_flotantes() {
        use faro_base::Rect;
        let mut seed = 7u32;
        let mut random = |limit: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((seed >> 16) % limit) as i32
        };
        for _ in 0..200 {
            let mut f = Floats::default();
            let mut all: Vec<(HorizontalSide, Rect<Lu>)> = Vec::new();
            for _ in 0..random(40) {
                let side = if random(2) == 0 { Left } else { Right };
                let size = Size::new(Lu::px(random(60)), Lu::px(random(5) * random(9)));
                let from = random(80);
                let at = f.place(side, size, Lu::px(from), WITHIN);
                all.push((side, Rect::new(at.x, at.y, size.width, size.height)));
                for _ in 0..8 {
                    let (y, height) = (Lu::px(random(120) - 5), Lu::px(random(30)));
                    let bottom = y + height.max(Lu::EPSILON);
                    let touching = all.iter().filter(|(_, r)| r.y < bottom && r.bottom() > y && r.width > Lu::ZERO);
                    let mut band = WITHIN;
                    for (side, r) in touching {
                        match side {
                            Left => band.left = band.left.max(r.right()),
                            Right => band.right = band.right.min(r.x),
                        }
                    }
                    assert_eq!(f.band(y, height, WITHIN), band, "entre {y:?} y {bottom:?} de {all:?}");
                    let next = all.iter().map(|(_, r)| r.bottom()).filter(|b| *b > y).min();
                    assert_eq!(f.next_edge(y), next, "por debajo de {y:?} de {all:?}");
                }
            }
            let lowest = |side| all.iter().filter(|(s, _)| *s == side).map(|(_, r)| r.bottom()).max();
            assert_eq!((f.clear(true, false), f.clear(false, true)), (lowest(Left), lowest(Right)));
        }
    }
}
