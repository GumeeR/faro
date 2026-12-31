//! Macros que definen los tipos de valor. Evitan escribir a mano lo que se deduce de la forma del tipo.

/// Enumerado de palabras clave: `Variante = "texto"`. Con `| "otro"` se admite otra forma de escribirla.
macro_rules! keywords {
    ($(#[$meta:meta])* $vis:vis enum $Name:ident {
        $($(#[$vmeta:meta])* $Variant:ident = $text:literal $(| $alias:literal)*),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        $vis enum $Name { $($(#[$vmeta])* #[doc = concat!("`", $text, "`")] $Variant),+ }

        impl $Name {
            /// La palabra clave.
            pub const fn as_str(self) -> &'static str {
                match self { $($Name::$Variant => $text),+ }
            }

            /// El valor que se escribe así, sin distinguir mayúsculas.
            pub fn from_keyword(word: &str) -> Option<Self> {
                $(if word.eq_ignore_ascii_case($text) $(|| word.eq_ignore_ascii_case($alias))* {
                    return Some($Name::$Variant);
                })+
                None
            }
        }

        impl $crate::values::Parse for $Name {
            fn parse(p: &mut $crate::syntax::Parser<'_>, _: &$crate::context::ParseContext) -> Option<Self> {
                p.attempt(|p| Self::from_keyword(p.ident()?))
            }
        }

        impl $crate::values::ToCss for $Name {
            fn to_css(&self, w: &mut $crate::values::CssWriter) {
                w.raw(self.as_str());
            }
        }

        $crate::values::macros::plain! { $Name }
    };
}

/// Tipos sin medidas que se calculan a sí mismos y solo se animan de golpe.
macro_rules! plain {
    ($($Type:ty),+ $(,)?) => {
        $(
            impl $crate::values::ToComputed for $Type {
                type Computed = Self;
                fn to_computed(&self, _: &$crate::context::ComputeContext<'_>) -> Self {
                    self.clone()
                }
            }

            $crate::values::macros::plain_animation! { $Type }
        )+
    };
}

/// Tipos calculados sin medidas y sin término medio entre ellos.
macro_rules! plain_animation {
    ($($Type:ty),+ $(,)?) => {
        $(
            impl $crate::values::Animate for $Type {
                fn animate(&self, to: &Self, _: $crate::values::Blend) -> Option<Self> {
                    (self == to).then(|| self.clone())
                }
            }

            impl $crate::values::Magnify for $Type {}
        )+
    };
}

/// Estructuras y enumerados con dos etapas: lo escrito y lo calculado. Genera el cálculo, la animación y el crecimiento campo a campo.
///
/// El parámetro `S` es la [`Stage`](crate::values::Stage), y los campos usan `S::Length`, `S::Color`… Si el tipo empieza por
/// `animated by hand;` o por `magnified by hand;`, eso lo escribe cada cual.
macro_rules! staged {
    (animated by hand; $($item:tt)*) => {
        $crate::values::macros::staged!(@type $($item)*);
        $crate::values::macros::staged!(@magnify $($item)*);
    };
    (magnified by hand; $($item:tt)*) => {
        $crate::values::macros::staged!(@type $($item)*);
        $crate::values::macros::staged!(@animation $($item)*);
    };
    (@type $(#[$meta:meta])* $vis:vis struct $Name:ident<S> {
        $($(#[$fmeta:meta])* $fvis:vis $field:ident: $ty:ty),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq)]
        $vis struct $Name<S: $crate::values::Stage = $crate::values::Computed> { $($(#[$fmeta])* $fvis $field: $ty),+ }

        impl $crate::values::ToComputed for $Name<$crate::values::Specified> {
            type Computed = $Name;
            fn to_computed(&self, cx: &$crate::context::ComputeContext<'_>) -> $Name {
                $Name { $($field: $crate::values::ToComputed::to_computed(&self.$field, cx)),+ }
            }
        }
    };
    (@animation $(#[$meta:meta])* $vis:vis struct $Name:ident<S> {
        $($(#[$fmeta:meta])* $fvis:vis $field:ident: $ty:ty),+ $(,)?
    }) => {
        impl $crate::values::Animate for $Name {
            fn animate(&self, to: &Self, blend: $crate::values::Blend) -> Option<Self> {
                Some($Name { $($field: $crate::values::Animate::animate(&self.$field, &to.$field, blend)?),+ })
            }
        }
    };
    (@magnify $(#[$meta:meta])* $vis:vis struct $Name:ident<S> {
        $($(#[$fmeta:meta])* $fvis:vis $field:ident: $ty:ty),+ $(,)?
    }) => {
        impl $crate::values::Magnify for $Name {
            fn magnify(&mut self, factor: f32) {
                $($crate::values::Magnify::magnify(&mut self.$field, factor);)+
            }
        }
    };
    (@magnify $(#[$meta:meta])* $vis:vis enum $Name:ident<S> {
        $($(#[$vmeta:meta])* $Variant:ident $(($($field:ident: $ty:ty),+))?),+ $(,)?
    }) => {
        impl $crate::values::Magnify for $Name {
            fn magnify(&mut self, factor: f32) {
                match self {
                    $($Name::$Variant $(($($field),+))? => {
                        $($($crate::values::Magnify::magnify($field, factor);)+)?
                    })+
                }
            }
        }
    };
    (@type $(#[$meta:meta])* $vis:vis enum $Name:ident<S> {
        $($(#[$vmeta:meta])* $Variant:ident $(($($field:ident: $ty:ty),+))?),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq)]
        $vis enum $Name<S: $crate::values::Stage = $crate::values::Computed> { $($(#[$vmeta])* $Variant $(($($ty),+))?),+ }

        impl $crate::values::ToComputed for $Name<$crate::values::Specified> {
            type Computed = $Name;
            fn to_computed(&self, cx: &$crate::context::ComputeContext<'_>) -> $Name {
                match self {
                    $($Name::$Variant $(($($field),+))? => {
                        $Name::$Variant $(($($crate::values::ToComputed::to_computed($field, cx)),+))?
                    })+
                }
            }
        }
    };
    (@animation $(#[$meta:meta])* $vis:vis enum $Name:ident<S> {
        $($(#[$vmeta:meta])* $Variant:ident $(($($field:ident: $ty:ty),+))?),+ $(,)?
    }) => {
        impl $crate::values::Animate for $Name {
            #[allow(unused_variables, reason = "las variantes sin datos no tienen nada que mezclar")]
            fn animate(&self, to: &Self, blend: $crate::values::Blend) -> Option<Self> {
                $(if let $Name::$Variant $(($($field),+))? = self {
                    $crate::values::macros::staged!(@animate self, to, blend, $Name, $Variant $(($($field),+))?);
                })+
                None
            }
        }
    };
    (@animate $self:ident, $to:ident, $blend:ident, $Name:ident, $Variant:ident) => {
        return matches!($to, $Name::$Variant).then(|| $self.clone());
    };
    (@animate $self:ident, $to:ident, $blend:ident, $Name:ident, $Variant:ident($($field:ident),+)) => {
        let from = ($($field,)+);
        let $Name::$Variant($($field),+) = $to else { return None };
        let end = ($($field,)+);
        let ($($field,)+) = from;
        return $crate::values::macros::staged!(@pairs $Name, $Variant, $blend, end, $($field),+);
    };
    (@pairs $Name:ident, $Variant:ident, $blend:ident, $end:ident, $a:ident) => {
        Some($Name::$Variant($crate::values::Animate::animate($a, $end.0, $blend)?))
    };
    (@pairs $Name:ident, $Variant:ident, $blend:ident, $end:ident, $a:ident, $b:ident) => {
        Some($Name::$Variant(
            $crate::values::Animate::animate($a, $end.0, $blend)?,
            $crate::values::Animate::animate($b, $end.1, $blend)?,
        ))
    };
    (@pairs $Name:ident, $Variant:ident, $blend:ident, $end:ident, $a:ident, $b:ident, $c:ident) => {
        Some($Name::$Variant(
            $crate::values::Animate::animate($a, $end.0, $blend)?,
            $crate::values::Animate::animate($b, $end.1, $blend)?,
            $crate::values::Animate::animate($c, $end.2, $blend)?,
        ))
    };
    (@pairs $Name:ident, $Variant:ident, $blend:ident, $end:ident, $a:ident, $b:ident, $c:ident, $d:ident) => {
        Some($Name::$Variant(
            $crate::values::Animate::animate($a, $end.0, $blend)?,
            $crate::values::Animate::animate($b, $end.1, $blend)?,
            $crate::values::Animate::animate($c, $end.2, $blend)?,
            $crate::values::Animate::animate($d, $end.3, $blend)?,
        ))
    };
    ($($item:tt)*) => {
        $crate::values::macros::staged!(@type $($item)*);
        $crate::values::macros::staged!(@animation $($item)*);
        $crate::values::macros::staged!(@magnify $($item)*);
    };
}

pub(crate) use {keywords, plain, plain_animation, staged};
