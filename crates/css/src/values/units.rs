//! Unidades y magnitudes.

/// Magnitud física de una unidad. El orden es el de los exponentes de [`CalcType`](super::calc::CalcType).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quantity {
    Length,
    Angle,
    Time,
    Frequency,
    Resolution,
    Flex,
    Percent,
}

macro_rules! units {
    ($($Variant:ident $text:literal $quantity:expr, $factor:expr;)+) => {
        /// Todas las unidades de CSS, con el número pelado como una más.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Unit { $($Variant),+ }

        impl Unit {
            /// La unidad que se escribe así, sin distinguir mayúsculas.
            pub fn from_name(name: &str) -> Option<Unit> {
                // `%` no es un nombre: tiene su propio token.
                $(if !matches!($text, "" | "%") && name.eq_ignore_ascii_case($text) { return Some(Unit::$Variant); })+
                None
            }

            /// Cómo se escribe.
            pub const fn name(self) -> &'static str {
                match self { $(Unit::$Variant => $text),+ }
            }

            /// Qué mide; `None` para los números.
            pub const fn quantity(self) -> Option<Quantity> {
                match self { $(Unit::$Variant => $quantity),+ }
            }

            /// Cuántas unidades canónicas (`px`, `deg`, `s`, `hz`, `dppx`) vale una, si no depende de nada.
            pub const fn absolute_factor(self) -> Option<f64> {
                match self { $(Unit::$Variant => $factor),+ }
            }
        }
    };
}

use Quantity::{Angle, Flex, Frequency, Length, Percent, Resolution, Time};

units! {
    Number "" None, Some(1.0);
    Percent "%" Some(Percent), None;
    Px "px" Some(Length), Some(1.0);
    Em "em" Some(Length), None;
    Rem "rem" Some(Length), None;
    Vw "vw" Some(Length), None;
    Vh "vh" Some(Length), None;
    Pt "pt" Some(Length), Some(96.0 / 72.0);
    Cm "cm" Some(Length), Some(96.0 / 2.54);
    Mm "mm" Some(Length), Some(96.0 / 25.4);
    Q "q" Some(Length), Some(96.0 / 101.6);
    In "in" Some(Length), Some(96.0);
    Pc "pc" Some(Length), Some(16.0);
    Ex "ex" Some(Length), None;
    Rex "rex" Some(Length), None;
    Ch "ch" Some(Length), None;
    Rch "rch" Some(Length), None;
    Cap "cap" Some(Length), None;
    Rcap "rcap" Some(Length), None;
    Ic "ic" Some(Length), None;
    Ric "ric" Some(Length), None;
    Lh "lh" Some(Length), None;
    Rlh "rlh" Some(Length), None;
    Vi "vi" Some(Length), None;
    Vb "vb" Some(Length), None;
    Vmin "vmin" Some(Length), None;
    Vmax "vmax" Some(Length), None;
    Svw "svw" Some(Length), None;
    Svh "svh" Some(Length), None;
    Svi "svi" Some(Length), None;
    Svb "svb" Some(Length), None;
    Svmin "svmin" Some(Length), None;
    Svmax "svmax" Some(Length), None;
    Lvw "lvw" Some(Length), None;
    Lvh "lvh" Some(Length), None;
    Lvi "lvi" Some(Length), None;
    Lvb "lvb" Some(Length), None;
    Lvmin "lvmin" Some(Length), None;
    Lvmax "lvmax" Some(Length), None;
    Dvw "dvw" Some(Length), None;
    Dvh "dvh" Some(Length), None;
    Dvi "dvi" Some(Length), None;
    Dvb "dvb" Some(Length), None;
    Dvmin "dvmin" Some(Length), None;
    Dvmax "dvmax" Some(Length), None;
    Cqw "cqw" Some(Length), None;
    Cqh "cqh" Some(Length), None;
    Cqi "cqi" Some(Length), None;
    Cqb "cqb" Some(Length), None;
    Cqmin "cqmin" Some(Length), None;
    Cqmax "cqmax" Some(Length), None;
    Deg "deg" Some(Angle), Some(1.0);
    Grad "grad" Some(Angle), Some(0.9);
    Rad "rad" Some(Angle), Some(180.0 / std::f64::consts::PI);
    Turn "turn" Some(Angle), Some(360.0);
    S "s" Some(Time), Some(1.0);
    Ms "ms" Some(Time), Some(0.001);
    Hz "hz" Some(Frequency), Some(1.0);
    Khz "khz" Some(Frequency), Some(1000.0);
    Dppx "dppx" Some(Resolution), Some(1.0);
    X "x" Some(Resolution), Some(1.0);
    Dpi "dpi" Some(Resolution), Some(1.0 / 96.0);
    Dpcm "dpcm" Some(Resolution), Some(2.54 / 96.0);
    Fr "fr" Some(Flex), None;
}

impl Unit {
    /// La unidad a la que se convierten las demás de su magnitud.
    pub const fn canonical(self) -> Unit {
        match self.quantity() {
            None => Unit::Number,
            Some(Length) => Unit::Px,
            Some(Angle) => Unit::Deg,
            Some(Time) => Unit::S,
            Some(Frequency) => Unit::Hz,
            Some(Resolution) => Unit::Dppx,
            Some(Flex) => Unit::Fr,
            Some(Percent) => Unit::Percent,
        }
    }

    /// Verdadero si es una medida de una letra, de la del elemento o de la de la raíz. `rem`, que es la que se usa como si fuera un
    /// tamaño fijo, no cuenta.
    pub const fn is_measured_in_fonts(self) -> bool {
        use Unit as U;
        matches!(self, U::Em | U::Ex | U::Ch | U::Cap | U::Ic | U::Lh | U::Rex | U::Rch | U::Rcap | U::Ric | U::Rlh)
    }

    /// Un valor en esta unidad pasado a la canónica, si se puede sin contexto.
    pub fn to_canonical(self, value: f64) -> Option<f64> {
        // Dividir por la inversa daría 200ms = 0.2s con error en la última cifra.
        self.absolute_factor().map(|factor| if self == Unit::Ms { value / 1000.0 } else { value * factor })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_y_conversiones() {
        assert_eq!(Unit::from_name("PX"), Some(Unit::Px));
        assert_eq!(Unit::from_name("%"), None);
        assert_eq!(Unit::from_name(""), None);
        assert_eq!(Unit::from_name("foo"), None);
        assert_eq!(Unit::In.to_canonical(1.0), Some(96.0));
        assert_eq!(Unit::Ms.to_canonical(200.0), Some(0.2));
        assert_eq!(Unit::Turn.to_canonical(0.25), Some(90.0));
        assert_eq!(Unit::Em.to_canonical(1.0), None);
    }
}
