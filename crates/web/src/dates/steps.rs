//! Los límites y los pasos de los campos con `min`, `max` y `step` (HTML §4.10.5.3.7 y §4.10.5.3.8), en fechas y en números.

use faro_dom::{Document, Name, NodeId, names};

use super::value::{self, Kind};

/// Lee un número como los de HTML: sin espacios, sin `+` y sin nada colgando.
pub(crate) fn number(text: &str) -> Option<f64> {
    let first = text.bytes().next()?;
    let is_known = |b: u8| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E');
    if first == b'+' || text.ends_with('.') || !text.bytes().all(is_known) {
        return None;
    }
    text.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Un número como lo escribe JavaScript.
pub(crate) fn number_text(n: f64) -> String {
    if n == 0.0 {
        return "0".to_owned();
    }
    if (1e-6..1e21).contains(&n.abs()) {
        return n.to_string();
    }
    let text = format!("{n:e}");
    if text.contains("e-") { text } else { text.replace('e', "e+") }
}

/// Lo mismo, para lo que resulta de dar pasos: con más de dieciocho cifras se escribe con exponente.
pub(crate) fn step_text(n: f64) -> String {
    if n.abs() >= 1e18 && n.abs() < 1e21 { format!("{n:e}").replace('e', "e+") } else { number_text(n) }
}

/// Cuántas cifras lleva un número detrás de la coma.
fn decimals(text: &str) -> usize {
    let (digits, power) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let after = digits.split_once('.').map_or(0, |(_, after)| after.len()) as i64;
    let power = power.parse::<i64>().unwrap_or(0).clamp(-100, 100);
    (after.min(100) - power).clamp(0, 20) as usize
}

/// Entre qué valores se puede elegir, y de cuánto en cuánto.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Steps {
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Desde dónde se cuentan los pasos.
    pub base: f64,
    /// `None` con `step="any"`.
    pub step: Option<f64>,
    /// El paso que se da si no hay ninguno.
    pub default_step: f64,
    kind: Option<Kind>,
    /// Con cuántos decimales están escritos el paso y su origen: ningún resultado tiene más.
    decimals: usize,
}

impl Steps {
    /// Los de un `<input>`. `None` si es de un tipo que no los tiene.
    pub fn of(document: &Document, node: NodeId, input_type: &str) -> Option<Steps> {
        let kind = Kind::of(input_type);
        if kind.is_none() && !matches!(input_type, "number" | "range") {
            return None;
        }
        let attr = |name: Name| document.attr(node, &name);
        let read = |text: &str| kind.map_or_else(|| number(text), |kind| value::parse(kind, text));
        let limit = |name: Name| attr(name).and_then(read);
        let (own_min, own_max) = (limit(names::MIN), limit(names::MAX));
        let base_name = if own_min.is_some() { names::MIN } else { names::VALUE };
        let base = own_min.or_else(|| limit(names::VALUE));
        let default_step = kind.map_or(1.0, Kind::default_step);
        let written = attr(names::STEP);
        let step = match written {
            Some(text) if text.eq_ignore_ascii_case("any") => None,
            Some(text) => Some(number(text).filter(|n| *n > 0.0).map_or(default_step, |n| match kind {
                None => n,
                // Los días, los meses y las milésimas no se parten.
                Some(kind) if kind.has_time() => (n * kind.scale()).round().max(1.0),
                Some(kind) => n.round().max(1.0) * kind.scale(),
            })),
            None => Some(default_step),
        };
        let is_range = input_type == "range";
        let min = own_min.or(is_range.then_some(0.0));
        let max = own_max.or(is_range.then_some(100.0));
        let digits = |text: Option<&str>| if kind.is_none() { text.map_or(0, decimals) } else { 0 };
        Some(Steps {
            min,
            // En un deslizador el máximo nunca queda por debajo del mínimo.
            max: if is_range { max.zip(min).map(|(max, min)| max.max(min)) } else { max },
            base: base.unwrap_or(kind.map_or(0.0, Kind::default_base)),
            step,
            default_step,
            kind,
            decimals: digits(written).max(digits(attr(base_name).filter(|_| base.is_some()))),
        })
    }

    /// Los límites van al revés: en una hora quiere decir que pasa por la medianoche, y en lo demás, que no vale nada.
    pub fn is_reversed(&self) -> bool {
        self.min.zip(self.max).is_some_and(|(min, max)| min > max)
    }

    /// Si un valor está por debajo del mínimo y si está por encima del máximo.
    pub fn is_outside(&self, value: f64) -> (bool, bool) {
        if self.kind == Some(Kind::Time) && self.is_reversed() {
            let is_out = self.min.is_some_and(|min| value < min) && self.max.is_some_and(|max| value > max);
            return (is_out, is_out);
        }
        (self.min.is_some_and(|min| value < min), self.max.is_some_and(|max| value > max))
    }

    /// Un valor queda entre dos pasos.
    pub fn is_off_step(&self, value: f64) -> bool {
        let Some(step) = self.step else { return false };
        let far = (value - self.base).abs();
        // A partir de aquí un `f64` ya no distingue un paso del siguiente.
        if !far.is_finite() || far / 9_007_199_254_740_992.0 > step {
            return false;
        }
        let rest = (far - step * (far / step).round()).abs();
        let error = step / 16_777_216.0;
        error < rest && rest < step - error
    }

    fn round(&self, value: f64, decimals: usize) -> f64 {
        if self.kind.is_some() {
            return value.round();
        }
        // Escribirlo y volver a leerlo es la manera exacta de quedarse con esas cifras.
        if value.abs() < 1e15 { format!("{value:.decimals$}").parse().unwrap_or(value) } else { value }
    }

    /// El valor de la rejilla más cercano, entre los límites.
    pub fn nearest(&self, value: f64) -> f64 {
        let (min, max) = (self.min.unwrap_or(f64::MIN), self.max.unwrap_or(f64::MAX));
        let inside = value.min(max).max(min);
        let Some(step) = self.step else { return inside };
        let near = self.base + ((inside - self.base) / step).round() * step;
        let near = if near > max {
            near - step
        } else if near < min {
            near + step
        } else {
            near
        };
        if near.is_finite() && (min..=max).contains(&near) { self.round(near, self.decimals) } else { inside }
    }

    /// Qué parte del camino entre el mínimo y el máximo lleva recorrida un valor, de 0 a 1.
    pub fn fraction(&self, value: f64) -> f32 {
        let (min, max) = (self.min.unwrap_or(0.0), self.max.unwrap_or(100.0));
        if max > min { ((value - min) / (max - min)).clamp(0.0, 1.0) as f32 } else { 0.0 }
    }

    /// Lo que resulta de dar `count` pasos: `stepUp`, `stepDown` y las flechas. `None` si no hay que cambiar nada. `text` es el valor de ahora.
    pub fn walk(&self, now: f64, text: &str, count: f64) -> Option<f64> {
        let step = self.step.unwrap_or(self.default_step);
        if self.is_reversed() {
            return None;
        }
        let bounds = self.kind.map(Kind::bounds);
        let (min, max) = (self.min.or(bounds.map(|b| b.0)), self.max.or(bounds.map(|b| b.1)));
        let snap = |v: f64, up: bool| {
            let steps = (v - self.base) / step;
            self.base + if up { steps.ceil() } else { steps.floor() } * step
        };
        let decimals = self.decimals.max(if self.kind.is_none() { decimals(text) } else { 0 });
        let top = max.map(|max| self.round(snap(max, false), self.decimals));
        if top.zip(min).is_some_and(|(top, min)| top < min) {
            return None;
        }
        let (mut to, mut left) = (now, count);
        if self.step.is_some() && count != 0.0 && self.is_off_step(now) {
            // Lo primero es llegar al paso más cercano en ese sentido.
            to = snap(now, count > 0.0);
            left -= count.signum();
        }
        to = self.round(to + left * step, decimals);
        if let Some(min) = min.filter(|min| to < *min) {
            to = self.round(snap(min, true), self.decimals);
        }
        if let Some(top) = top.filter(|_| max.is_some_and(|max| to > max)) {
            to = top;
        }
        let is_backwards = if count < 0.0 { to > now } else { to < now };
        (to.is_finite() && !is_backwards).then_some(to)
    }
}

/// Lo que vale un deslizador con ese texto: sin valor, la mitad.
pub(crate) fn range_value(steps: &Steps, text: &str) -> f64 {
    let (min, max) = (steps.min.unwrap_or(0.0), steps.max.unwrap_or(100.0));
    steps.nearest(number(text).unwrap_or(min + (max - min) / 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_numeros_se_escriben_como_en_javascript() {
        let texts = [1.0, -0.5, 1e20, 1e21, 1.5e-7, 1e-6, 0.0].map(number_text);
        assert_eq!(texts, ["1", "-0.5", "100000000000000000000", "1e+21", "1.5e-7", "0.000001", "0"]);
    }

    #[test]
    fn un_numero_mal_escrito_no_vale() {
        for text in ["", " 1", "1 ", "+1", "1.", "inf", "NaN", "1e999", "0x10", "1,5", "--1", "e"] {
            assert_eq!(number(text), None, "{text:?}");
        }
        assert_eq!((number("-.5"), number("1e3")), (Some(-0.5), Some(1000.0)));
    }

    #[test]
    fn con_limites_disparatados_no_hay_ni_panicos_ni_bucles() {
        let odd = [f64::MIN, -1e300, -1.0, 0.0, 5e-324, 1e-300, 0.1, 1.0, 1e300, f64::MAX];
        for min in odd {
            for max in odd {
                for step in odd.into_iter().filter(|s| *s > 0.0) {
                    let steps = Steps {
                        min: Some(min),
                        max: Some(max),
                        base: min,
                        step: Some(step),
                        default_step: 1.0,
                        kind: None,
                        decimals: 20,
                    };
                    for value in odd {
                        let near = steps.nearest(value);
                        assert!(!near.is_nan(), "{min} {max} {step} {value}");
                        for count in [-2147483648.0, -1.0, 0.0, 1.0, 2147483647.0] {
                            let _ = (steps.walk(value, "1e-99999", count), steps.is_off_step(value));
                        }
                    }
                }
            }
        }
    }
}
