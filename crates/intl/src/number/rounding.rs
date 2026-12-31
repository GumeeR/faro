//! Aplicar a un número las opciones de redondeo, como `Precision` de ICU.

use super::decimal::Decimal;
use super::options::{ResolvedDigits, RoundingPriority, TrailingZeroDisplay};

impl ResolvedDigits {
    /// Redondea el número y devuelve cuántos decimales hay que escribir como mínimo.
    pub(crate) fn apply(&self, value: &mut Decimal) -> i32 {
        if value.is_nan() || value.is_infinite() {
            return 0;
        }
        let minimum = match (self.fraction, self.significant) {
            (Some((min, max)), None) => {
                value.round(-(max as i32), self.increment, self.mode);
                min as i32
            }
            (None, Some((min, max))) => {
                value.round(value.magnitude() - max as i32 + 1, 1, self.mode);
                min as i32 - 1 - value.magnitude()
            }
            (Some(fraction), Some(significant)) => self.apply_both(value, fraction, significant),
            (None, None) => 0,
        };
        if self.trailing_zeros == TrailingZeroDisplay::StripIfInteger && value.lowest_magnitude() >= 0 {
            return 0;
        }
        minimum.max(0)
    }

    /// Con las dos restricciones, manda la que da más precisión o la que da menos.
    fn apply_both(&self, value: &mut Decimal, fraction: (u32, u32), significant: (u32, u32)) -> i32 {
        let more = self.priority == RoundingPriority::MorePrecision;
        let by_fraction = -(fraction.1 as i32);
        let mut by_significant = value.magnitude() - significant.1 as i32 + 1;
        let place = if more { by_fraction.min(by_significant) } else { by_fraction.max(by_significant) };
        if !value.is_zero() {
            let before = value.magnitude();
            value.round(place, 1, self.mode);
            // 9,99 pasa a 10,0: la última cifra significativa se ha movido un lugar.
            if !value.is_zero() && value.magnitude() != before && by_fraction == by_significant {
                by_significant += 1;
            }
        }
        let significant_wins = (by_significant <= by_fraction) == more;
        if significant_wins { significant.0 as i32 - 1 - value.magnitude() } else { fraction.0 as i32 }
    }
}
