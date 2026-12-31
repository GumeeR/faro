//! Qué fuente de una familia se parece más a lo pedido (CSS Fonts 4 §5.2).
//!
//! La norma lo cuenta como una criba: primero la anchura, entre las que quedan la inclinación y entre esas el peso. Es
//! lo mismo que ordenarlas por esas tres distancias y quedarse con la primera.

use crate::FontRequest;

/// A partir de este peso una letra es negrita, y si la familia no la tiene se finge.
pub(crate) const BOLD: f32 = 600.0;
/// Desde estos grados una letra inclinada cuenta como cursiva.
pub(crate) const ITALIC_DEGREES: f32 = 14.0;

/// Lo que cubre una fuente: tramos en las de `@font-face` que son variables, y un solo valor en las demás.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Coverage {
    /// De 1 a 1000.
    pub weight: (f32, f32),
    /// En tanto por ciento.
    pub stretch: (f32, f32),
    /// En grados. Una cursiva son catorce.
    pub slope: (f32, f32),
}

/// Lo lejos que queda una fuente en cada propiedad: en qué tanda se prueba y, dentro de ella, a qué distancia está.
type Distance = (u8, f32);

impl Coverage {
    fn distance(&self, request: &FontRequest) -> [Distance; 3] {
        [
            stretch_distance(request.stretch, self.stretch),
            slope_distance(request.slope.degrees(), self.slope),
            weight_distance(request.weight, self.weight),
        ]
    }
}

/// La mejor de una lista. Si empatan varias, la primera.
pub(crate) fn best<T>(request: &FontRequest, candidates: impl Iterator<Item = (T, Coverage)>) -> Option<T> {
    let mut best: Option<(T, [Distance; 3])> = None;
    for (item, coverage) in candidates {
        let distance = coverage.distance(request);
        // Con números que no son números no hay orden: se queda la que estaba.
        if best.as_ref().is_none_or(|(_, shortest)| distance.partial_cmp(shortest) == Some(std::cmp::Ordering::Less)) {
            best = Some((item, distance));
        }
    }
    best.map(|(item, _)| item)
}

/// Distancia de un valor a un tramo. Si no lo contiene, las que quedan del lado preferido van todas antes que las del
/// otro.
fn distance(wanted: f32, (low, high): (f32, f32), prefers_lower: bool) -> Distance {
    if low <= wanted && wanted <= high {
        (0, 0.0)
    } else if high < wanted {
        (if prefers_lower { 1 } else { 2 }, wanted - high)
    } else {
        (if prefers_lower { 2 } else { 1 }, low - wanted)
    }
}

fn stretch_distance(wanted: f32, range: (f32, f32)) -> Distance {
    distance(wanted, range, wanted <= 100.0)
}

fn slope_distance(wanted: f32, (low, high): (f32, f32)) -> Distance {
    // Inclinarse hacia el otro lado es siempre lo último.
    if wanted < 0.0 {
        return slope_distance(-wanted, (-high, -low));
    }
    if high < 0.0 {
        return (3, -high);
    }
    distance(wanted, (low, high), wanted < ITALIC_DEGREES)
}

fn weight_distance(wanted: f32, (low, high): (f32, f32)) -> Distance {
    // El 400 y el 500 se sustituyen el uno al otro antes que nadie.
    const REGULAR: f32 = 400.0;
    const MEDIUM: f32 = 500.0;
    if (REGULAR..=MEDIUM).contains(&wanted) {
        return match distance(wanted, (low, high), true) {
            (2, above) if low <= MEDIUM => (0, above),
            other => other,
        };
    }
    distance(wanted, (low, high), wanted < REGULAR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Slope;

    fn choose(request: &FontRequest, weights: &[f32]) -> f32 {
        let list =
            weights.iter().map(|w| (*w, Coverage { weight: (*w, *w), stretch: (100.0, 100.0), slope: (0.0, 0.0) }));
        best(request, list).unwrap()
    }

    #[test]
    fn pesos() {
        let with = |weight| FontRequest { weight, ..FontRequest::default() };
        // Los pesos de Avenir Next y lo que elige Chromium.
        let avenir = [100.0, 400.0, 500.0, 600.0, 700.0, 800.0];
        let chosen = [100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 900.0].map(|w| choose(&with(w), &avenir));
        assert_eq!(chosen, [100.0, 100.0, 100.0, 400.0, 500.0, 600.0, 700.0, 800.0, 800.0]);
        assert_eq!(choose(&with(400.0), &[300.0, 500.0]), 500.0, "el 500 va antes que el 300");
        assert_eq!(choose(&with(450.0), &[400.0, 500.0]), 500.0);
        assert_eq!(choose(&with(500.0), &[400.0, 600.0]), 400.0, "por encima de 500 ya es lo último");
        assert_eq!(choose(&with(550.0), &[500.0, 900.0]), 900.0);
        assert_eq!(choose(&with(350.0), &[200.0, 400.0]), 200.0);
    }

    #[test]
    fn la_anchura_manda_sobre_el_peso() {
        let of = |stretch: f32, weight: f32| Coverage {
            weight: (weight, weight),
            stretch: (stretch, stretch),
            slope: (0.0, 0.0),
        };
        let list = [of(75.0, 700.0), of(100.0, 400.0), of(125.0, 700.0)];
        let choose = |stretch| {
            let request = FontRequest { stretch, weight: 700.0, ..FontRequest::default() };
            best(&request, list.iter().map(|c| (c.stretch.0, *c)))
        };
        assert_eq!([50.0, 87.5, 100.0, 110.0, 200.0].map(choose), [75.0, 75.0, 100.0, 125.0, 125.0].map(Some));
    }

    #[test]
    fn inclinaciones() {
        let choose = |slope, list: &[(f32, f32)]| {
            let coverage = |slope| Coverage { weight: (400.0, 400.0), stretch: (100.0, 100.0), slope };
            best(&FontRequest { slope, ..FontRequest::default() }, list.iter().map(|s| (*s, coverage(*s)))).unwrap()
        };
        let (normal, italic, back) = ((0.0, 0.0), (14.0, 14.0), (-10.0, -10.0));
        assert_eq!(choose(Slope::Normal, &[italic, normal]), normal);
        assert_eq!(choose(Slope::Normal, &[back, italic]), italic);
        assert_eq!(choose(Slope::Italic, &[normal, italic]), italic);
        assert_eq!(choose(Slope::Oblique(20.0), &[normal, italic, (25.0, 30.0)]), (25.0, 30.0));
        assert_eq!(
            choose(Slope::Oblique(5.0), &[normal, italic]),
            normal,
            "por debajo de catorce, antes la menos inclinada"
        );
        assert_eq!(choose(Slope::Oblique(-8.0), &[normal, back]), normal);
        assert_eq!(choose(Slope::Oblique(12.0), &[(0.0, 20.0), italic]), (0.0, 20.0), "un tramo que lo contiene");
    }
}
