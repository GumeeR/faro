//! Una fuente con los ejes fijados: lo que comparten todos sus tamaños.

use faro_base::hash::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::shape::plan::Plan;
use crate::shape::{Direction, Feature};
use crate::{Face, Script};

/// Planes que se guardan de una fuente. Una página que no para de cambiar de `font-feature-settings` no puede llenar la
/// memoria.
const MAX_PLANS: usize = 64;

pub(crate) struct Instance {
    pub face: Arc<Face>,
    /// Nombre PostScript.
    pub name: Box<str>,
    /// Coordenadas normalizadas de los ejes. Vacías si la fuente no es variable o está en su diseño por defecto.
    pub coords: Vec<f32>,
    pub hvar_scalars: Vec<f32>,
    pub gdef_scalars: Vec<f32>,
    /// Hacer un plan cuesta más que componer una palabra, y casi todo el texto de una página usa los mismos.
    plans: Mutex<HashMap<PlanKey, Arc<Plan>>>,
}

/// De qué depende un plan además de la fuente.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PlanKey {
    pub script: Script,
    pub language: Option<Box<str>>,
    pub direction: Direction,
    pub features: Vec<Feature>,
}

impl Instance {
    pub fn new(face: Arc<Face>, name: &str, mut coords: Vec<f32>) -> Instance {
        if coords.iter().all(|c| *c == 0.0) {
            coords.clear();
        }
        let (hvar_scalars, gdef_scalars) = (face.hvar_scalars(&coords), face.gdef_scalars(&coords));
        Instance { face, name: name.into(), coords, hvar_scalars, gdef_scalars, plans: Mutex::default() }
    }

    pub fn plan(&self, key: &PlanKey) -> Arc<Plan> {
        // Si otro hilo ha fallado con el cerrojo cogido, lo que hay dentro sigue valiendo: son planes completos.
        let mut plans = self.plans.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(plan) = plans.get(key) {
            return plan.clone();
        }
        if plans.len() >= MAX_PLANS {
            plans.clear();
        }
        let plan = Arc::new(Plan::new(&self.face, &self.coords, key));
        plans.insert(key.clone(), plan.clone());
        plan
    }
}
