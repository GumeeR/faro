//! Fuentes que trae la propia página, con `@font-face`.

use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::matching::{self, Coverage};
use crate::{Face, Feature, FontRequest, MetricsOverride, Tag};

/// Lo que dice una regla `@font-face` de su fuente, además de dónde está.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceRule {
    /// Nombre con el que se pide en `font-family`. Las mayúsculas no importan.
    pub family: Arc<str>,
    /// Pesos que cubre. Los dos números son iguales salvo en las fuentes variables.
    pub weight: (f32, f32),
    /// Anchuras que cubre, en tanto por ciento.
    pub stretch: (f32, f32),
    /// Inclinación.
    pub slope: FaceSlope,
    /// `unicode-range`: caracteres para los que se usa. Si no hay ninguno, vale para todos.
    pub unicode_range: Vec<RangeInclusive<u32>>,
    /// `ascent-override` y compañía.
    pub metrics: MetricsOverride,
    /// `size-adjust`: por cuánto se multiplica el tamaño. Lo normal es 1.
    pub size_adjust: f32,
    /// `font-feature-settings`. Mandan menos que las del texto.
    pub features: Vec<Feature>,
    /// `font-variation-settings`. También mandan menos que las del texto.
    pub variations: Vec<(Tag, f32)>,
}

/// La inclinación que declara una regla `@font-face`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FaceSlope {
    /// Letra recta.
    Normal,
    /// Cursiva.
    Italic,
    /// Inclinada; en las fuentes variables, entre dos ángulos en grados.
    Oblique(f32, f32),
}

impl FaceRule {
    /// Una regla que solo dice el nombre de la familia.
    pub fn new(family: impl Into<Arc<str>>) -> FaceRule {
        FaceRule {
            family: family.into(),
            weight: (400.0, 400.0),
            stretch: (100.0, 100.0),
            slope: FaceSlope::Normal,
            unicode_range: Vec::new(),
            metrics: MetricsOverride::default(),
            size_adjust: 1.0,
            features: Vec::new(),
            variations: Vec::new(),
        }
    }

    pub(crate) fn coverage(&self) -> Coverage {
        let ordered = |(a, b): (f32, f32)| (a.min(b), a.max(b));
        let slope = match self.slope {
            FaceSlope::Normal => (0.0, 0.0),
            FaceSlope::Italic => (matching::ITALIC_DEGREES, matching::ITALIC_DEGREES),
            FaceSlope::Oblique(from, to) => ordered((from, to)),
        };
        Coverage { weight: ordered(self.weight), stretch: ordered(self.stretch), slope }
    }
}

/// Una fuente añadida a un [`FontContext`](crate::FontContext). Sirve para quitarla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub(crate) u32);

/// Una regla `@font-face` con su fuente ya cargada.
pub(crate) struct WebFace {
    pub id: FaceId,
    pub rule: Arc<FaceRule>,
    pub face: Arc<Face>,
    /// Ejes fijados por `local()`, si apunta a una variante con nombre de una fuente variable.
    pub axes: Vec<(Tag, f32)>,
}

/// Las posiciones de las fuentes de una familia que mejor cumplen lo pedido. Son varias si se reparten los caracteres
/// con `unicode-range`; las últimas reglas de la página van delante.
pub(crate) fn select(faces: &[WebFace], family: &str, request: &FontRequest) -> Vec<usize> {
    let rules: Vec<&FaceRule> = faces.iter().map(|face| &*face.rule).collect();
    best_rules(&rules, family, request)
}

/// Las posiciones de las reglas de una familia con las que se cumpliría una petición. Sirve para saber cuáles hay que descargar. Son varias si se reparten
/// los caracteres con `unicode-range`; las últimas van delante.
pub fn best_rules(rules: &[&FaceRule], family: &str, request: &FontRequest) -> Vec<usize> {
    let family = family.to_lowercase();
    let members = || rules.iter().enumerate().filter(|(_, rule)| rule.family.to_lowercase() == family);
    let best = matching::best(request, members().map(|(_, rule)| (rule.coverage(), rule.coverage())));
    members().rev().filter(|(_, rule)| Some(rule.coverage()) == best).map(|(i, _)| i).collect()
}
