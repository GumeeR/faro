//! Por dónde va cada caja con barra: lo que dice la página y, encima, lo que la ventana ha movido sin esperarla.
//!
//! Los empujones de la ventana llevan número, y la página, cada vez que cuenta por dónde va, dice hasta cuál había atendido. Lo que se ve es lo suyo más
//! los que vinieron después. Así da igual que conteste tarde, que un guion la mueva a la vez o que ya no mida lo mismo: nada se cuenta dos veces.

use std::collections::{HashMap, VecDeque};

use faro_base::{Lu, Point};
use faro_dom::NodeId;
use faro_paint::Scroller;

/// Los empujones que pueden estar esperando a la página: más de un minuto de rueda sin parar.
const MAX_PUSHES: usize = 4096;

/// Algo que ha movido la ventana.
struct Push {
    number: u64,
    node: NodeId,
    by: Point<Lu>,
}

/// Lo que ha dado de sí un empujón.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pushed {
    /// Se ha movido esto, que es menos de lo pedido si se acaba. El número es el del último empujón, también si no se ha movido nada.
    By(u64, Point<Lu>),
    /// La caja no se puede mover sin la página.
    Stiff,
    /// La caja ya no está.
    Gone,
}

#[derive(Default)]
pub(super) struct Course {
    scrollers: Vec<Scroller>,
    places: HashMap<NodeId, usize>,
    /// Píxeles de la pantalla por cada uno de la página.
    scale: f32,
    /// Lo que la página no ha atendido todavía.
    pushes: VecDeque<Push>,
    /// Por dónde va cada una, contándolo.
    now: Vec<Point<Lu>>,
    /// El número del último empujón. No vuelve atrás ni al cambiar de página.
    last: u64,
}

impl Course {
    /// La página ha escrito otro dibujo, con estas cajas. Devuelve si no van por donde iban.
    pub fn renew(&mut self, scrollers: &[Scroller], scale: f32, told: &[Point<Lu>], heard: u64) -> bool {
        // Un elemento y su `::before` pueden ser dos cajas con el mismo nodo. Vale la del elemento, que va antes porque es la de fuera.
        self.places = scrollers.iter().enumerate().rev().map(|(i, scroller)| (scroller.node, i)).collect();
        (self.scrollers, self.scale) = (scrollers.to_vec(), scale);
        self.hear(told, heard)
    }

    /// La página va por aquí, y ha atendido hasta el empujón `heard`. De las que no diga nada, siguen donde estaban al escribir el dibujo. Devuelve si
    /// cambia algo de lo que se ve.
    pub fn hear(&mut self, told: &[Point<Lu>], heard: u64) -> bool {
        while self.pushes.front().is_some_and(|push| push.number <= heard) {
            self.pushes.pop_front();
        }
        let place = |(i, scroller): (usize, &Scroller)| told.get(i).copied().unwrap_or(scroller.offset);
        let mut now: Vec<_> = self.scrollers.iter().enumerate().map(place).collect();
        for push in &self.pushes {
            if let Some(&i) = self.places.get(&push.node) {
                now[i] = moved(&self.scrollers[i], now[i], push.by);
            }
        }
        let old = std::mem::replace(&mut self.now, now);
        old.len() != self.now.len() || old.iter().zip(&self.now).any(|(old, new)| self.snap(*old) != self.snap(*new))
    }

    /// Lo que queda por atender ya no es de esta página. Lo que se ve se queda donde está.
    pub fn settle(&mut self) {
        self.pushes.clear();
    }

    /// Ya no hay dibujo.
    pub fn clear(&mut self) {
        *self = Course { last: self.last, ..Course::default() };
    }

    /// El número del último empujón.
    pub fn last(&self) -> u64 {
        self.last
    }

    /// Por dónde se dibuja cada una.
    pub fn shown(&self) -> Vec<Point<Lu>> {
        self.snapped(&self.now)
    }

    /// Unas posiciones en el píxel entero más cercano de la pantalla, que es como dibuja la página.
    pub fn snapped(&self, places: &[Point<Lu>]) -> Vec<Point<Lu>> {
        places.iter().map(|at| self.snap(*at)).collect()
    }

    fn snap(&self, at: Point<Lu>) -> Point<Lu> {
        let snap = |v: Lu| Lu::from_f32_round((v.to_f32() * self.scale).round() / self.scale);
        Point::new(snap(at.x), snap(at.y))
    }

    /// La caja que mueve la rueda, de una cadena de dentro afuera: la primera que pueda hacer algo de lo que se pide, en cualquiera de los dos ejes.
    /// `None` si no hay ninguna o si no se puede mover sin la página. Las que no están en el dibujo no tienen recorrido.
    pub fn choose(&self, chain: impl IntoIterator<Item = NodeId>, by: Point<Lu>) -> Option<NodeId> {
        for node in chain {
            let Some(&i) = self.places.get(&node) else { continue };
            let scroller = &self.scrollers[i];
            if self.reach(i, by) != Point::default() {
                return scroller.is_free.then_some(node);
            }
            // La que se queda con lo que le sobra corta la cadena aunque no tenga a dónde ir.
            let [across, down] = scroller.keeps_rest;
            if across && by.x != Lu::ZERO || down && by.y != Lu::ZERO {
                return None;
            }
        }
        None
    }

    /// Lo que se movería de verdad una caja si además ya se fuera a mover `ahead`.
    pub fn try_push(&self, node: NodeId, ahead: Point<Lu>, by: Point<Lu>) -> Pushed {
        match self.places.get(&node) {
            None => Pushed::Gone,
            Some(&i) if !self.scrollers[i].is_free => Pushed::Stiff,
            Some(&i) => {
                let ahead = self.reach(i, ahead);
                Pushed::By(self.last, self.reach(i, ahead + by) - ahead)
            }
        }
    }

    /// Mueve una caja lo que se pueda. Devuelve también si se nota en la pantalla.
    pub fn push(&mut self, node: NodeId, by: Point<Lu>) -> (Pushed, bool) {
        let by = match self.try_push(node, Point::default(), by) {
            Pushed::By(_, by) => by,
            other => return (other, false),
        };
        let i = self.places[&node];
        if by == Point::default() {
            return (Pushed::By(self.last, by), false);
        }
        if self.pushes.len() >= MAX_PUSHES {
            self.squeeze();
        }
        self.last += 1;
        self.pushes.push_back(Push { number: self.last, node, by });
        let old = self.now[i];
        self.now[i] = old + by;
        (Pushed::By(self.last, by), self.snap(old) != self.snap(self.now[i]))
    }

    /// Junta dos empujones seguidos de una misma caja, los más antiguos que haya. Si son todos de cajas distintas, se quedan: perder uno se notaría.
    fn squeeze(&mut self) {
        let mut known = HashMap::new();
        let mut all = self.pushes.iter().enumerate();
        let pair = all.find_map(|(i, push)| known.insert(push.node, i).map(|first| (first, i)));
        if let Some((first, next)) = pair {
            let by = self.pushes[first].by;
            self.pushes[next].by = self.pushes[next].by + by;
            self.pushes.remove(first);
        }
    }

    /// Lo que puede hacer la persona con una caja, de un movimiento.
    fn reach(&self, i: usize, by: Point<Lu>) -> Point<Lu> {
        let (scroller, at) = (&self.scrollers[i], self.now[i]);
        let mine = |by: Lu, is_for_person: bool| if is_for_person { by } else { Lu::ZERO };
        let by = Point::new(mine(by.x, scroller.is_for_person[0]), mine(by.y, scroller.is_for_person[1]));
        moved(scroller, at, by) - at
    }
}

/// Dónde acaba una caja que está en `at`. Si ya estaba fuera de lo que mide, porque la página ha cambiado y el dibujo no, no se la trae de vuelta.
fn moved(scroller: &Scroller, at: Point<Lu>, by: Point<Lu>) -> Point<Lu> {
    let along = |at: Lu, by: Lu, min: Lu, max: Lu| match by > Lu::ZERO {
        true => (at + by).min(max.max(at)),
        false => (at + by).max(min.min(at)),
    };
    let (min, max) = (scroller.min, scroller.max);
    Point::new(along(at.x, by.x, min.x, max.x), along(at.y, by.y, min.y, max.y))
}

#[cfg(test)]
pub(super) mod tests {
    use faro_dom::{Document, names};
    use faro_layout::ScrollOffsets;

    use super::*;

    pub fn at(x: i32, y: i32) -> Point<Lu> {
        Point::new(Lu::px(x), Lu::px(y))
    }

    /// Una caja con ese recorrido.
    pub fn scroller(node: NodeId, parent: Option<usize>, max: Point<Lu>) -> Scroller {
        Scroller {
            node,
            parent,
            offset: Point::default(),
            min: Point::default(),
            max,
            is_for_person: [true; 2],
            keeps_rest: [false; 2],
            is_free: true,
        }
    }

    pub fn nodes<const N: usize>() -> [NodeId; N] {
        let mut document = Document::new();
        std::array::from_fn(|_| document.create_element(names::DIV.clone()))
    }

    /// La ventana, con 1000 de recorrido, y dentro una caja con 300 a lo alto y 200 a lo ancho.
    fn two() -> (Course, NodeId, NodeId) {
        let [window, inner] = nodes();
        let mut course = Course::default();
        course.renew(
            &[scroller(window, None, at(0, 1000)), scroller(inner, Some(0), at(200, 300))],
            2.0,
            &[at(0, 0); 2],
            0,
        );
        (course, window, inner)
    }

    fn push(course: &mut Course, node: NodeId, by: Point<Lu>) -> Point<Lu> {
        match course.push(node, by) {
            (Pushed::By(_, by), _) => by,
            other => panic!("no se mueve: {other:?}"),
        }
    }

    #[test]
    fn lo_que_se_ve_es_lo_de_la_pagina_mas_lo_que_no_ha_atendido() {
        let (mut course, window, inner) = two();
        for by in [10, 20, 30] {
            push(&mut course, window, at(0, by));
        }
        push(&mut course, inner, at(5, 0));
        assert_eq!(course.shown(), [at(0, 60), at(5, 0)]);
        // Ha atendido los dos primeros: se ve lo mismo.
        assert!(!course.hear(&[at(0, 30), at(0, 0)], 2));
        assert_eq!(course.shown(), [at(0, 60), at(5, 0)]);
        // Un guion la ha llevado a otra parte antes de atender el tercero.
        assert!(course.hear(&[at(0, 500), at(0, 0)], 2));
        assert_eq!(course.shown(), [at(0, 530), at(5, 0)]);
        // Y ya lo ha atendido todo.
        assert!(!course.hear(&[at(0, 530), at(5, 0)], 4));
        assert_eq!(course.shown(), [at(0, 530), at(5, 0)]);
    }

    #[test]
    fn lo_atendido_que_llega_tarde_no_deshace_nada() {
        let (mut course, window, _) = two();
        (0..4).for_each(|_| assert_eq!(push(&mut course, window, at(0, 10)), at(0, 10)));
        course.hear(&[at(0, 40), at(0, 0)], 4);
        // Un aviso de antes. No puede pasar, porque van por orden, pero tampoco puede perder un empujón ni contarlo dos veces.
        course.hear(&[at(0, 40), at(0, 0)], 1);
        assert_eq!(course.shown()[0], at(0, 40));
        assert_eq!(course.last(), 4);
    }

    #[test]
    fn nadie_se_sale_de_lo_que_mide() {
        let (mut course, window, inner) = two();
        assert_eq!(push(&mut course, inner, at(-10, 250)), at(0, 250));
        assert_eq!(push(&mut course, inner, at(500, 250)), at(200, 50));
        assert_eq!(push(&mut course, inner, at(1, 1)), at(0, 0), "está al final");
        assert_eq!(course.last(), 2, "lo que no mueve nada no lleva número");
        push(&mut course, window, at(0, 900));
        // La página se ha quedado más corta mientras tanto.
        let shorter = [scroller(window, None, at(0, 400)), scroller(inner, Some(0), at(200, 300))];
        course.renew(&shorter, 2.0, &[at(0, 0); 2], 0);
        assert_eq!(course.shown(), [at(0, 400), at(200, 300)]);
        // La página dice que está más allá de lo que medía al escribirla. Empujar no la trae de vuelta.
        course.renew(&shorter, 2.0, &[at(0, 700), at(0, 0)], 3);
        assert_eq!(push(&mut course, window, at(0, 10)), at(0, 0));
        assert_eq!(push(&mut course, window, at(0, -10)), at(0, -10));
        assert_eq!(course.shown()[0], at(0, 690));
    }

    #[test]
    fn se_mueve_la_primera_que_pueda_y_solo_ella() {
        let (mut course, window, inner) = two();
        let chain = [inner, window];
        assert_eq!(course.choose(chain, at(0, 10)), Some(inner));
        assert_eq!(course.choose(chain, at(0, -10)), None, "están las dos arriba");
        // Le basta con poder en uno de los dos ejes. Lo que no puede hacer en el otro se pierde.
        push(&mut course, inner, at(0, 300));
        assert_eq!(course.choose(chain, at(60, 60)), Some(inner));
        assert_eq!(push(&mut course, inner, at(60, 60)), at(60, 0));
        assert_eq!(course.choose(chain, at(0, 10)), Some(window));
        // Las que no están en el dibujo no tienen recorrido.
        let [.., other] = nodes::<3>();
        assert_eq!(course.choose([other, window], at(0, 10)), Some(window));
        assert_eq!(course.choose([], at(0, 10)), None);
    }

    #[test]
    fn la_que_se_queda_con_lo_que_sobra_corta_la_cadena() {
        let [window, inner] = nodes();
        let mut kept = scroller(inner, Some(0), at(0, 0));
        kept.keeps_rest = [false, true];
        let mut course = Course::default();
        course.renew(&[scroller(window, None, at(50, 50)), kept], 1.0, &[], 0);
        // Aunque en ella quepa todo. Y solo en su eje.
        assert_eq!(course.choose([inner, window], at(0, 10)), None);
        assert_eq!(course.choose([inner, window], at(10, 0)), Some(window));
        assert_eq!(course.choose([inner, window], at(10, 10)), None);
    }

    #[test]
    fn lo_que_solo_mueven_los_guiones_no_lo_mueve_la_persona() {
        let [window, inner] = nodes();
        let mut hidden = scroller(inner, Some(0), at(100, 100));
        hidden.is_for_person = [false, true];
        let mut course = Course::default();
        course.renew(&[scroller(window, None, at(50, 50)), hidden], 1.0, &[at(0, 0), at(7, 0)], 0);
        assert_eq!(course.choose([inner, window], at(10, 0)), Some(window));
        assert_eq!(push(&mut course, inner, at(10, 10)), at(0, 10));
        assert_eq!(course.shown()[1], at(7, 10));
    }

    #[test]
    fn la_que_no_se_puede_mover_sin_la_pagina_se_le_deja() {
        let [window, inner] = nodes();
        let mut stiff = scroller(inner, Some(0), at(0, 100));
        stiff.is_free = false;
        let mut course = Course::default();
        course.renew(&[scroller(window, None, at(0, 50)), stiff], 1.0, &[], 0);
        assert_eq!(course.choose([inner, window], at(0, 10)), None, "no se mueve la de fuera en su lugar");
        assert_eq!(course.push(inner, at(0, 10)), (Pushed::Stiff, false));
        course.renew(&[scroller(window, None, at(0, 50))], 1.0, &[], 0);
        assert_eq!(course.push(inner, at(0, 10)), (Pushed::Gone, false));
    }

    #[test]
    fn al_cambiar_de_pagina_se_olvidan_pero_no_se_nota() {
        let (mut course, window, _) = two();
        push(&mut course, window, at(0, 80));
        course.settle();
        assert_eq!(course.shown()[0], at(0, 80));
        // En la otra página, la ventana es un nodo con el mismo número.
        course.renew(&[scroller(window, None, at(0, 1000))], 2.0, &[at(0, 0)], 0);
        assert_eq!(course.shown(), [at(0, 0)], "la otra empieza por donde ella diga");
        assert_eq!(push(&mut course, window, at(0, 5)), at(0, 5));
        assert_eq!(course.last(), 2, "los números siguen");
    }

    #[test]
    fn con_la_pagina_parada_mucho_rato_no_se_guardan_empujones_sin_fin() {
        let [window, inner] = nodes();
        let mut course = Course::default();
        course.renew(&[scroller(window, None, at(0, 100_000)), scroller(inner, None, at(0, 100_000))], 1.0, &[], 0);
        for i in 0..MAX_PUSHES as i32 * 3 {
            push(&mut course, if i % 3 == 0 { inner } else { window }, at(0, 1));
        }
        assert_eq!(course.pushes.len(), MAX_PUSHES);
        let before = course.shown();
        assert_eq!(before, [at(0, MAX_PUSHES as i32 * 2), at(0, MAX_PUSHES as i32)]);
        assert!(!course.hear(&[], 0), "se sigue viendo igual");
        assert_eq!(course.shown(), before);
    }

    #[test]
    fn de_dos_cajas_del_mismo_nodo_se_mueve_la_de_fuera() {
        let [window, node] = nodes();
        let mut course = Course::default();
        let before = Scroller { is_free: false, ..scroller(node, Some(1), at(0, 50)) };
        course.renew(&[scroller(window, None, at(0, 1000)), scroller(node, Some(0), at(0, 300)), before], 1.0, &[], 0);
        assert_eq!(course.choose([node, window], at(0, 10)), Some(node));
        assert_eq!(push(&mut course, node, at(0, 70)), at(0, 70));
        assert_eq!(course.shown(), [at(0, 0), at(0, 70), at(0, 0)]);
        // Y al volver a contarlo la página, igual.
        assert!(!course.hear(&[], 0));
    }

    #[test]
    fn un_empujon_suelto_no_se_pierde_por_muchos_que_vengan_detras() {
        let [window, inner] = nodes();
        let mut course = Course::default();
        let boxes = [scroller(window, None, at(0, 100_000)), scroller(inner, None, at(0, 100_000))];
        course.renew(&boxes, 1.0, &[], 0);
        push(&mut course, inner, at(0, 40));
        (0..MAX_PUSHES + 10).for_each(|_| assert_eq!(push(&mut course, window, at(0, 1)), at(0, 1)));
        // La página cuenta por dónde va sin haber atendido ninguno.
        assert!(!course.hear(&[], 0), "ha dado un salto");
        assert_eq!(course.shown(), [at(0, MAX_PUSHES as i32 + 10), at(0, 40)]);
        // Y con más cajas que sitio, un empujón para cada una, tampoco falta ninguno.
        let many: Vec<NodeId> = nodes::<{ MAX_PUSHES + 5 }>().to_vec();
        let boxes: Vec<Scroller> = many.iter().map(|node| scroller(*node, None, at(0, 100))).collect();
        course.settle();
        course.renew(&boxes, 1.0, &[], 0);
        many.iter().for_each(|node| assert_eq!(push(&mut course, *node, at(0, 3)), at(0, 3)));
        assert!(!course.hear(&[], 0));
        assert!(course.shown().iter().all(|place| *place == at(0, 3)));
    }

    #[test]
    fn se_dibuja_en_los_mismos_pixeles_que_la_pagina() {
        let [window] = nodes();
        for scale in [1.0, 1.1, 1.25, 1.5, 2.0, 2.2, 0.67] {
            let mut course = Course::default();
            course.renew(&[scroller(window, None, at(0, 1000))], scale, &[], 0);
            for raw in [0, 1, 17, 31, 32, 33, 63, 64, 65, 1000, 4321, 63_999] {
                let place = Point::new(Lu::ZERO, Lu::from_raw(raw));
                course.hear(&[place], 0);
                let mut offsets = ScrollOffsets::default();
                offsets.set(window, place);
                assert_eq!(course.shown()[0], offsets.on_pixels(scale).get(window), "{raw} a {scale}");
            }
        }
    }

    #[test]
    fn menos_de_un_pixel_no_se_nota_pero_se_suma() {
        let (mut course, window, _) = two();
        let little = Point::new(Lu::ZERO, Lu::from_raw(10));
        // Con dos píxeles por punto, medio píxel son 16 sesentaicuatroavos.
        let seen: Vec<bool> = (0..4).map(|_| course.push(window, little).1).collect();
        assert_eq!(seen, [false, true, false, false]);
        assert_eq!(course.shown()[0].y, Lu::from_raw(32));
    }
}
