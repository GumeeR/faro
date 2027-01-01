//! Lo que se mueve solo: una rueda que gira, un punto que late, un panel que entra.
//!
//! Quien escribe la página dice de cada cosa de esas cómo está a cada hora ([`Motion`]), y lo que lleva dentro va en coordenadas propias. Moverla es
//! cambiar una matriz y un número, como desplazar una caja con barra, y no hace falta la página.

use std::sync::Arc;

use faro_base::{Affine, Rect, Sides, Size};
use faro_css::values::Matrix4;
use faro_layout::BoxId;

use crate::list::{ClipId, EVERYTHING, SpaceId};
use crate::painter::{View, seen_flat};

/// Lo que hace una animación con una caja. Las horas van en milisegundos, en el reloj de su documento.
pub trait Motion: Send + Sync {
    /// Cómo está a una hora.
    fn pose(&self, at: f64) -> Pose;

    /// Cuándo cambia, de esa hora en adelante: ella misma si no para. `None` si ya no cambia más.
    fn next(&self, at: f64) -> Option<f64>;

    /// La transforma. Si no, su [`matrix`](Pose::matrix) no dice nada.
    fn turns(&self) -> bool;

    /// Cambia lo opaca que es. Si no, su [`opacity`](Pose::opacity) no dice nada.
    fn fades(&self) -> bool;

    /// Por dónde pasa.
    fn sweep(&self) -> &Sweep;
}

/// Cómo está algo que se mueve.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    /// Su transformación, en las coordenadas de su caja de borde y con el origen ya aplicado.
    pub matrix: Matrix4,
    /// Lo opaco que es.
    pub opacity: f32,
}

/// El recorrido de algo que se mueve.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sweep {
    /// Sus transformaciones, en orden y bastante juntas.
    pub matrices: Vec<Matrix4>,
    /// Entre ellas no hay nada que se les parezca poco. Si es falso, puede pasar por cualquier sitio.
    pub is_whole: bool,
}

/// Algo que se mueve solo en un rollo.
pub(crate) struct Moving {
    pub motion: Arc<dyn Motion>,
    /// De qué caja es.
    pub id: BoxId,
    /// Dónde está su esquina en las coordenadas de fuera, y lo que mide.
    pub corner: [f64; 2],
    pub size: Size,
    /// Lo que pasa sus coordenadas a las de fuera en cada punto de su recorrido. Nada si puede pasar por cualquier sitio.
    pub path: Vec<Affine>,
    /// Lo que la recorta desde fuera.
    pub clip: ClipId,
    /// Está donde estaba al escribir el rollo: hay algo por medio que solo sabe poner la página.
    pub is_held: bool,
    /// Hasta dónde llega lo que lleva dentro en todo su recorrido, en coordenadas que no se mueven solas.
    pub reach: Vec<(SpaceId, Rect)>,
}

impl std::fmt::Debug for Moving {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Moving({:?}, {:?}, {:?})", self.id, self.corner, self.reach)
    }
}

/// En cuántas coordenadas distintas se apunta hasta dónde llega algo. Con más, se da por hecho que a todas partes.
const MAX_REACH: usize = 8;

impl Moving {
    /// `None` si en algún momento se ve inclinada: eso no es cosa de una matriz.
    pub fn new(motion: Arc<dyn Motion>, id: BoxId, corner: [f64; 2], size: Size, clip: ClipId) -> Option<Moving> {
        let mut path = Vec::new();
        if motion.turns() {
            let sweep = motion.sweep();
            for matrix in &sweep.matrices {
                match seen_flat(&placed(corner, matrix), size) {
                    View::Flat(flat) => path.push(flat),
                    View::Tilted(_) | View::Nothing => return None,
                }
            }
            if !sweep.is_whole {
                path.clear();
            }
        } else {
            path.push(Affine::IDENTITY);
        }
        Some(Moving { motion, id, corner, size, path, clip, is_held: false, reach: Vec::new() })
    }

    /// Lo que pasa sus coordenadas a las de fuera a una hora. `None` si no se ve.
    pub fn flat(&self, at: f64) -> Option<Affine> {
        match seen_flat(&placed(self.corner, &self.motion.pose(at).matrix), self.size) {
            View::Flat(flat) => Some(flat),
            View::Tilted(_) | View::Nothing => None,
        }
    }

    /// Por dónde pasa un rectángulo suyo, en las coordenadas de fuera.
    pub fn sweep(&self, rect: &Rect) -> Rect {
        union(self.path.iter().map(|flat| flat.apply_rect(rect)))
    }

    /// Dónde tiene que estar algo suyo para pasar en algún momento por una zona de la ventana, con todo como si no se hubiera movido. `to_page` es lo que
    /// pasa las coordenadas de fuera a las de la ventana.
    pub fn sources(&self, to_page: &Affine, area: &Rect) -> Rect {
        if !self.motion.turns() {
            return *area;
        }
        let rest = to_page.then_inner(&self.rest());
        let back =
            |flat: &Affine| to_page.then_inner(flat).invert().map(|back| rest.apply_rect(&back.apply_rect(area)));
        // Aplastada del todo cabe cualquier cosa.
        let all: Option<Vec<Rect>> = self.path.iter().map(back).collect();
        all.map_or(EVERYTHING, |all| union(all.into_iter()))
    }

    /// Lo que pasaría sus coordenadas a las de fuera si no se transformara.
    pub fn rest(&self) -> Affine {
        if self.motion.turns() { placed(self.corner, &Matrix4::IDENTITY).to_affine() } else { Affine::IDENTITY }
    }

    /// Apunta hasta dónde llega algo de lo que lleva.
    pub fn note_reach(&mut self, space: SpaceId, rect: Rect) {
        match self.reach.iter().position(|(own, _)| *own == space) {
            Some(at) => self.reach[at].1 = self.reach[at].1.union(&rect),
            None if self.reach.len() < MAX_REACH => self.reach.push((space, rect)),
            None => self.reach = vec![(SpaceId::default(), EVERYTHING)],
        }
    }
}

/// Una transformación de algo que tiene ahí la esquina.
fn placed([x, y]: [f64; 2], matrix: &Matrix4) -> Matrix4 {
    Matrix4::translate(x, y, 0.0).then_inner(matrix)
}

/// Todo por lo que pasa algo que va de un rectángulo al siguiente. Entre dos seguidos se puede salir un poco de ellos, menos cuanto más juntos estén.
/// Sin ninguno, puede estar en cualquier parte.
fn union(rects: impl Iterator<Item = Rect>) -> Rect {
    let mut out: Option<(Rect, Rect, f32)> = None;
    for rect in rects {
        out = Some(match out {
            None => (rect, rect, 0.0),
            Some((all, last, step)) => {
                let edges = |r: &Rect| [r.x, r.y, r.right(), r.bottom()];
                let gaps = edges(&rect).into_iter().zip(edges(&last)).map(|(a, b)| (a - b).abs());
                (all.union(&rect), rect, gaps.fold(step, f32::max))
            }
        });
    }
    let all = out.map_or(EVERYTHING, |(all, _, step)| all.outset(Sides::all(step / 2.0 + 1.0)));
    let is_sane = [all.x, all.y, all.width, all.height].iter().all(|v| v.is_finite());
    if is_sane { all.intersect(&EVERYTHING).unwrap_or(EVERYTHING) } else { EVERYTHING }
}
