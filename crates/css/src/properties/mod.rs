//! Las propiedades: qué nombres hay, cómo se analizan y dónde se guardan calculadas.

mod computed;
mod declared;
mod logical;
mod names;
mod set;
mod shorthands;
mod table;
mod value;

pub use computed::{Change, ComputedStyle};
pub(crate) use computed::{FontGroup, INHERITED_GROUPS, TextGroup};
pub use declared::WideKeyword;
pub use logical::Axes;
pub use names::PropertyName;
pub use set::LonghandSet;
pub use shorthands::ShorthandId;
pub use value::PropertyValue;

/// Los nombres de todas las propiedades largas, en el orden de la tabla.
pub fn property_names() -> impl Iterator<Item = &'static str> {
    LonghandId::ALL.iter().map(|id| id.name())
}

pub(crate) use declared::{DeclaredValue, Unparsed};
pub(crate) use names::is_property_name;
pub(crate) use shorthands::{split_layers, system_font_word};

use computed::{LONGHANDS, LonghandInfo};
use logical::{LogicalPlace, with_logical_longhands};
use table::with_longhands;

use crate::context::ParseContext;
use crate::syntax::Parser;

macro_rules! define_ids {
    (
        { $($Logical:ident $logical_name:literal $place:ident [$($sibling:ident)+];)+ }
        $($kind:ident $Group:ident $group:ident {
            $($Variant:ident $field:ident $name:literal:
                $spec:ty $(=> $comp:ty)? = $initial:expr, $change:ident $(, $flag:ident)*;)+
        })+
    ) => {
        /// Una propiedad larga: la que tiene valor propio y no es un resumen de otras. Primero van las físicas y luego las
        /// lógicas, que al calcular el estilo se convierten en físicas.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u16)]
        pub enum LonghandId {
            $($(
                #[doc = concat!("`", $name, "`")]
                $Variant,
            )+)+
            $(
                #[doc = concat!("`", $logical_name, "`")]
                $Logical,
            )+
        }

        impl LonghandId {
            /// Todas, en el orden de la tabla.
            pub const ALL: &'static [LonghandId] = &[$($(LonghandId::$Variant,)+)+ $(LonghandId::$Logical,)+];

            /// Cuántas son físicas: las que tienen sitio en [`ComputedStyle`].
            pub(crate) const PHYSICAL_COUNT: usize = [$($(LonghandId::$Variant,)+)+].len();
        }

        /// Nombre, lugar y equivalentes de las lógicas.
        static LOGICAL: &[(&str, LogicalPlace, &[LonghandId])] =
            &[$(($logical_name, LogicalPlace::$place, &[$(LonghandId::$sibling),+]),)+];
    };
}

macro_rules! define_ids_with_logical {
    ($($rows:tt)*) => {
        with_longhands! { define_ids { $($rows)* } }
    };
}

with_logical_longhands! { define_ids_with_logical }

impl LonghandId {
    fn logical(self) -> Option<&'static (&'static str, LogicalPlace, &'static [LonghandId])> {
        LOGICAL.get((self as usize).checked_sub(LonghandId::PHYSICAL_COUNT)?)
    }

    /// Descripción de la propiedad o, si es lógica, la de cualquiera de sus equivalentes: solo difieren en el nombre y el sitio.
    fn info(self) -> &'static LonghandInfo {
        let physical = self.logical().map_or(self, |(_, _, siblings)| siblings[0]);
        &LONGHANDS[physical as usize]
    }

    /// Cómo se escribe.
    pub fn name(self) -> &'static str {
        self.logical().map_or_else(|| self.info().name, |(name, ..)| name)
    }

    /// Verdadero si depende de la dirección de la escritura.
    pub fn is_logical(self) -> bool {
        self as usize >= LonghandId::PHYSICAL_COUNT
    }

    /// La propiedad física que le corresponde con esos ejes; ella misma si ya lo es.
    #[must_use]
    pub fn to_physical(self, axes: Axes) -> LonghandId {
        self.logical().map_or(self, |(_, place, siblings)| siblings[axes.physical_index(*place)])
    }

    /// Verdadero si una de las dos es lógica, la otra física y pueden acabar siendo la misma: entonces importa cuál va detrás.
    pub(crate) fn overlaps(self, other: LonghandId) -> bool {
        let maps_to = |logical: LonghandId, physical| {
            logical.logical().is_some_and(|(_, _, siblings)| siblings.contains(&physical))
        };
        maps_to(self, other) || maps_to(other, self)
    }

    /// `all` no toca la dirección del texto ni si se puede editar, que son cosa del contenido y no del diseño.
    pub(crate) fn is_reset_by_all(self) -> bool {
        !matches!(self, LonghandId::Direction | LonghandId::UnicodeBidi | LonghandId::WebkitUserModify)
    }

    /// Verdadero si los hijos toman su valor cuando nadie dice otra cosa.
    pub fn is_inherited(self) -> bool {
        self.info().inherited
    }

    /// Lo que hay que rehacer cuando cambia.
    pub fn change(self) -> Change {
        self.info().change
    }

    /// Analiza un valor que ocupa todo lo que queda.
    pub(crate) fn parse(self, p: &mut Parser<'_>, cx: &ParseContext) -> Option<PropertyValue> {
        self.parse_component(p, cx, !self.is_logical()).filter(|_| p.is_done())
    }

    /// Analiza un valor que puede ir seguido de otras cosas. `quirky` dice si donde aparece se toleran las licencias del modo de
    /// compatibilidad: en `margin` sí y en `border`, no.
    fn parse_component(self, p: &mut Parser<'_>, cx: &ParseContext, quirky: bool) -> Option<PropertyValue> {
        let info = self.info();
        if cx.quirks && info.quirky && quirky {
            (info.parse)(p, &ParseContext { lenient: true, ..cx.clone() })
        } else {
            (info.parse)(p, cx)
        }
    }
}
