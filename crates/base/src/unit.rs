//! Unidad de maquetación: píxeles CSS en coma fija.

use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

/// Longitud de maquetación en 1/64 de píxel CSS, como la `LayoutUnit` de Blink.
///
/// Con coma flotante, el orden de las sumas cambia el resultado, y una fila de cajas que ocupa justo el ancho
/// disponible salta de línea o no según el redondeo. Con coma fija la suma es asociativa, hay orden total y dos
/// maquetaciones del mismo documento dan bits idénticos. Las operaciones **saturan**: una longitud absurda en una
/// hoja de estilos no puede desbordar.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Lu(i32);

impl Lu {
    /// Cero píxeles.
    pub const ZERO: Lu = Lu(0);
    /// La longitud positiva más pequeña: 1/64 de píxel.
    pub const EPSILON: Lu = Lu(1);
    /// La mayor longitud representable, unos 33 millones de píxeles. Hace de «infinito».
    pub const MAX: Lu = Lu(i32::MAX);
    /// La menor longitud representable.
    pub const MIN: Lu = Lu(i32::MIN);
    /// Unidades por píxel.
    pub const SCALE: i32 = 64;

    /// Píxeles enteros.
    pub const fn px(px: i32) -> Lu {
        Lu(px.saturating_mul(Self::SCALE))
    }

    /// A partir del valor interno, en 1/64 de píxel.
    pub const fn from_raw(raw: i32) -> Lu {
        Lu(raw)
    }

    /// Valor interno, en 1/64 de píxel.
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Convierte **truncando hacia cero**, igual que Blink. `NaN` da cero y lo que no cabe satura.
    pub fn from_f32(px: f32) -> Lu {
        Lu((f64::from(px) * 64.0) as i32)
    }

    /// Como [`from_f32`](Self::from_f32), redondeando a la unidad más cercana.
    pub fn from_f32_round(px: f32) -> Lu {
        Lu((f64::from(px) * 64.0).round() as i32)
    }

    /// Como [`from_f32`](Self::from_f32), redondeando hacia arriba: el ancho de un texto nunca se queda corto.
    pub fn from_f32_ceil(px: f32) -> Lu {
        Lu((f64::from(px) * 64.0).ceil() as i32)
    }

    /// En píxeles.
    pub fn to_f32(self) -> f32 {
        self.0 as f32 / Self::SCALE as f32
    }

    /// Mayor número entero de píxeles que no lo supera.
    pub const fn floor(self) -> i32 {
        self.0.div_euclid(Self::SCALE)
    }

    /// Menor número entero de píxeles que no se queda por debajo.
    pub const fn ceil(self) -> i32 {
        self.0.saturating_add(Self::SCALE - 1).div_euclid(Self::SCALE)
    }

    /// Entero de píxeles más cercano; los medios suben.
    pub const fn round(self) -> i32 {
        self.0.saturating_add(Self::SCALE / 2).div_euclid(Self::SCALE)
    }

    /// Valor absoluto.
    pub const fn abs(self) -> Lu {
        Lu(self.0.saturating_abs())
    }

    /// Cero si es negativa.
    pub fn non_negative(self) -> Lu {
        self.max(Lu::ZERO)
    }

    /// `percent` por ciento de la longitud, truncando: varios porcentajes que suman 100 nunca se pasan del total.
    pub fn percent(self, percent: f32) -> Lu {
        Lu((f64::from(self.0) * f64::from(percent) / 100.0) as i32)
    }

    /// Multiplica por un factor, truncando.
    pub fn scale(self, factor: f32) -> Lu {
        Lu((f64::from(self.0) * f64::from(factor)) as i32)
    }

    /// `self · numerator / denominator` sin perder precisión por el camino; cero si el denominador es cero.
    pub fn mul_div(self, numerator: Lu, denominator: Lu) -> Lu {
        if denominator.0 == 0 {
            return Lu::ZERO;
        }
        let value = i64::from(self.0) * i64::from(numerator.0) / i64::from(denominator.0);
        Lu(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
    }
}

impl fmt::Debug for Lu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}px")
    }
}

impl fmt::Display for Lu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&(f64::from(self.0) / f64::from(Self::SCALE)), f)
    }
}

impl Add for Lu {
    type Output = Lu;
    fn add(self, other: Lu) -> Lu {
        Lu(self.0.saturating_add(other.0))
    }
}

impl Sub for Lu {
    type Output = Lu;
    fn sub(self, other: Lu) -> Lu {
        Lu(self.0.saturating_sub(other.0))
    }
}

impl Neg for Lu {
    type Output = Lu;
    fn neg(self) -> Lu {
        Lu(self.0.saturating_neg())
    }
}

impl AddAssign for Lu {
    fn add_assign(&mut self, other: Lu) {
        *self = *self + other;
    }
}

impl SubAssign for Lu {
    fn sub_assign(&mut self, other: Lu) {
        *self = *self - other;
    }
}

impl Mul<i32> for Lu {
    type Output = Lu;
    fn mul(self, factor: i32) -> Lu {
        Lu(self.0.saturating_mul(factor))
    }
}

impl Div<i32> for Lu {
    type Output = Lu;
    /// Divide truncando. Entre cero da cero: repartir entre nadie no reparte nada.
    fn div(self, divisor: i32) -> Lu {
        Lu(self.0.checked_div(divisor).unwrap_or(0))
    }
}

impl Sum for Lu {
    fn sum<I: Iterator<Item = Lu>>(iter: I) -> Lu {
        iter.fold(Lu::ZERO, Add::add)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redondeos_con_negativos() {
        let v = Lu::from_f32(-1.5);
        assert_eq!((v.floor(), v.ceil(), v.round()), (-2, -1, -1));
        let v = Lu::from_f32(1.5);
        assert_eq!((v.floor(), v.ceil(), v.round()), (1, 2, 2));
        assert_eq!(Lu::from_f32(-0.001), Lu::ZERO, "trunca hacia cero");
    }

    #[test]
    fn satura_en_lugar_de_desbordar() {
        assert_eq!(Lu::MAX + Lu::px(1), Lu::MAX);
        assert_eq!(Lu::MIN - Lu::px(1), Lu::MIN);
        assert_eq!(-Lu::MIN, Lu::MAX);
        assert_eq!(Lu::px(i32::MAX), Lu::MAX);
        assert_eq!(Lu::from_f32(f32::INFINITY), Lu::MAX);
        assert_eq!(Lu::from_f32(f32::NAN), Lu::ZERO);
        assert_eq!(Lu::MAX * 2, Lu::MAX);
        assert_eq!(Lu::px(3) / 0, Lu::ZERO);
        assert_eq!(Lu::MAX.ceil(), i32::MAX.div_euclid(64));
    }

    #[test]
    fn los_porcentajes_no_se_pasan_del_total() {
        for total in [1, 7, 100, 799, 1024] {
            for parts in 1..=13 {
                let share = Lu::px(total).percent(100.0 / parts as f32);
                assert!(share * parts <= Lu::px(total), "{parts} partes de {total}");
            }
        }
    }

    #[test]
    fn mul_div_no_desborda_por_el_camino() {
        assert_eq!(Lu::px(1_000_000).mul_div(Lu::px(900_000), Lu::px(1_000_000)), Lu::px(900_000));
        assert_eq!(Lu::px(10).mul_div(Lu::px(1), Lu::ZERO), Lu::ZERO);
    }
}
