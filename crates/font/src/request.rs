//! Lo que CSS pide para un texto.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::{Feature, Tag};

/// Todo lo que decide con qué fuentes y de qué manera se compone un texto.
///
/// Es la clave de las cachés de [`FontContext`](crate::FontContext), así que clonarla no copia ninguna lista.
#[derive(Debug, Clone)]
pub struct FontRequest {
    /// Familias por orden de preferencia, como en `font-family`.
    pub families: Arc<[Family]>,
    /// Píxeles por em. Se cuentan hasta la centésima; lo que pase de ahí se pierde, como en Chromium.
    pub size: f32,
    /// Peso, de 1 a 1000.
    pub weight: f32,
    /// Anchura en tanto por ciento. La normal es 100.
    pub stretch: f32,
    /// Inclinación.
    pub slope: Slope,
    /// Características de OpenType: `font-feature-settings` y lo que resulta de `font-variant-*`. Si una se repite,
    /// vale la última.
    pub features: Arc<[Feature]>,
    /// Ejes de las fuentes variables que se fijan a mano, como en `font-variation-settings`. Un NaN deja el eje como lo
    /// trae la fuente. `("opsz", NaN)` es lo que pide `font-optical-sizing: none`: no quita el tamaño óptico que se fije
    /// en otro lado, ni aquí ni en la regla `@font-face`.
    pub variations: Arc<[(Tag, f32)]>,
    /// Versalitas.
    pub caps: Caps,
    /// Idioma, como en el atributo `lang`. Cambia la forma de algunas letras y qué fuentes se usan para los caracteres
    /// chinos.
    pub language: Option<Arc<str>>,
    /// Qué se puede fingir si la familia no lo tiene.
    pub synthesis: Synthesis,
}

impl FontRequest {
    /// Una familia a un tamaño, y todo lo demás, normal.
    pub fn new(family: Family, size: f32) -> FontRequest {
        FontRequest { families: [family].into(), size, ..FontRequest::default() }
    }

    /// El tamaño con el que se mide de verdad.
    pub(crate) fn effective_size(&self) -> f32 {
        // La milésima de más hace que truncar dos veces dé lo mismo que truncar una: 16,23 no cabe exacto en un `f32`.
        let size = (f64::from(self.size) * 100.0 + 0.001).floor() / 100.0;
        // Blink tampoco pasa de diez mil píxeles.
        if size.is_nan() { 0.0 } else { size.clamp(0.0, 10_000.0) as f32 }
    }

    /// Los números, por sus bits: así dos peticiones con un NaN también son iguales y se encuentran en las cachés.
    fn numbers(&self) -> [u32; 4] {
        [self.size, self.weight, self.stretch, self.slope.degrees()].map(f32::to_bits)
    }
}

impl Default for FontRequest {
    /// La fuente normal del navegador a 16 píxeles.
    fn default() -> FontRequest {
        FontRequest {
            families: Arc::default(),
            size: 16.0,
            weight: 400.0,
            stretch: 100.0,
            slope: Slope::Normal,
            features: Arc::default(),
            variations: Arc::default(),
            caps: Caps::Normal,
            language: None,
            synthesis: Synthesis::default(),
        }
    }
}

impl PartialEq for FontRequest {
    fn eq(&self, other: &FontRequest) -> bool {
        let variations =
            |r: &FontRequest| r.variations.iter().map(|(tag, value)| (*tag, value.to_bits())).collect::<Vec<_>>();
        self.numbers() == other.numbers()
            && std::mem::discriminant(&self.slope) == std::mem::discriminant(&other.slope)
            && (self.caps, self.synthesis) == (other.caps, other.synthesis)
            && self.families == other.families
            && self.features == other.features
            && self.language == other.language
            && (Arc::ptr_eq(&self.variations, &other.variations) || variations(self) == variations(other))
    }
}

impl Eq for FontRequest {}

impl Hash for FontRequest {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.families.hash(state);
        self.numbers().hash(state);
        self.features.hash(state);
        self.variations.iter().for_each(|(tag, value)| (tag, value.to_bits()).hash(state));
        self.caps.hash(state);
        self.language.hash(state);
        self.synthesis.hash(state);
    }
}

/// Un elemento de `font-family`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Family {
    /// Por su nombre. Las mayúsculas no importan.
    Named(Arc<str>),
    /// Una de las que elige el navegador.
    Generic(GenericFamily),
}

/// Familias genéricas de CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GenericFamily {
    /// `serif`: con remates.
    Serif,
    /// `sans-serif`: sin remates.
    SansSerif,
    /// `monospace`: todas las letras igual de anchas.
    Monospace,
    /// `cursive`: manuscrita.
    Cursive,
    /// `fantasy`: decorativa.
    Fantasy,
    /// `system-ui`: la de los menús del sistema.
    SystemUi,
    /// `math`: para fórmulas.
    Math,
}

/// Inclinación de la letra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Slope {
    /// Recta.
    Normal,
    /// Cursiva: con dibujo propio si la familia lo tiene.
    Italic,
    /// Inclinada estos grados.
    Oblique(f32),
}

impl Slope {
    /// Lo mismo en grados. Una cursiva vale lo que una inclinada normal.
    pub(crate) fn degrees(self) -> f32 {
        match self {
            Slope::Normal => 0.0,
            Slope::Italic => 14.0,
            Slope::Oblique(degrees) => degrees,
        }
    }
}

/// `font-variant-caps`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Caps {
    /// Tal como está escrito.
    #[default]
    Normal,
    /// `small-caps`: las minúsculas, como mayúsculas pequeñas.
    Small,
    /// `all-small-caps`: todas, como mayúsculas pequeñas.
    AllSmall,
    /// `petite-caps`: más pequeñas aún, de la altura de la x.
    Petite,
    /// `all-petite-caps`.
    AllPetite,
    /// `unicase`: mayúsculas pequeñas mezcladas con minúsculas corrientes.
    Unicase,
    /// `titling-caps`: mayúsculas más finas, para títulos.
    Titling,
}

/// `font-synthesis`: qué se puede fingir cuando la familia no trae la variante pedida.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Synthesis {
    /// Engordar las letras para que parezcan negrita.
    pub weight: bool,
    /// Inclinarlas para que parezcan cursiva.
    pub style: bool,
    /// Encoger mayúsculas para que parezcan versalitas.
    pub small_caps: bool,
}

impl Default for Synthesis {
    /// Se puede fingir todo.
    fn default() -> Synthesis {
        Synthesis { weight: true, style: true, small_caps: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_tamano_se_trunca_una_sola_vez() {
        let size = |size| FontRequest { size, ..FontRequest::default() }.effective_size();
        assert_eq!([16.0, 13.333_333, 16.999, 0.004].map(size), [16.0, 13.33, 16.99, 0.0]);
        for hundredths in 0..20_000 {
            let exact = (f64::from(hundredths) / 100.0) as f32;
            assert_eq!(size(exact), exact, "truncar lo ya truncado no quita otra centésima");
        }
        assert_eq!([f32::NAN, f32::INFINITY, -3.0, 1e9].map(size), [0.0, 10_000.0, 0.0, 10_000.0]);
    }

    #[test]
    fn las_peticiones_iguales_comparten_clave() {
        let hash = |r: &FontRequest| {
            let mut state = std::hash::DefaultHasher::new();
            r.hash(&mut state);
            state.finish()
        };
        let request = |name: &str| FontRequest::new(Family::Named(name.into()), 16.0);
        assert_eq!((request("Arial"), hash(&request("Arial"))), (request("Arial"), hash(&request("Arial"))));
        assert_ne!(hash(&request("Arial")), hash(&request("Times")));
        let slanted = |slope| FontRequest { slope, ..request("Arial") };
        assert_ne!(slanted(Slope::Italic), slanted(Slope::Oblique(14.0)));
        let broken = || FontRequest { weight: f32::NAN, ..request("Arial") };
        assert_eq!((broken(), hash(&broken())), (broken(), hash(&broken())));
    }
}
