//! El estilo calculado y la descripción de cada propiedad.

use std::sync::{Arc, LazyLock};

use faro_base::Sides;

use super::table::with_longhands;
use super::{Axes, LonghandId, PropertyValue};
use crate::animate::Stirring;
use crate::cascade::Magnified;
use crate::context::{ComputeContext, Dependencies, ParseContext};
use crate::syntax::Parser;
use crate::values::numeric::{Integer, Length, LengthPercentage, Number, Time};
use crate::values::*;
use crate::variables::CustomProperties;

/// Lo que hay que rehacer cuando un estilo sustituye a otro. Cada nivel incluye a los anteriores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Change {
    /// Nada que se vea.
    #[default]
    None,
    /// Volver a pintar. Puede cambiar también qué va encima de qué: `z-index` y `opacity` son de estas.
    Paint,
    /// Volver a colocar las cajas.
    Layout,
    /// Volver a decidir qué cajas hay.
    Rebuild,
}

/// Todo lo que se puede hacer con una propiedad física sin saber de qué tipo es.
pub(super) struct LonghandInfo {
    pub name: &'static str,
    pub inherited: bool,
    pub change: Change,
    pub quirky: bool,
    pub parse: fn(&mut Parser<'_>, &ParseContext) -> Option<PropertyValue>,
    /// Calcula un valor escrito y lo guarda.
    store: fn(&mut ComputedStyle, &PropertyValue, &ComputeContext<'_>),
    /// Copia el valor calculado de otro estilo.
    copy: fn(&mut ComputedStyle, &ComputedStyle),
    same: fn(&ComputedStyle, &ComputedStyle) -> bool,
    write: fn(&ComputedStyle, &mut CssWriter),
    /// Saca el valor calculado.
    extract: fn(&ComputedStyle) -> PropertyValue,
    /// Mete un valor calculado.
    restore: fn(&mut ComputedStyle, &PropertyValue, &ComputeContext<'_>),
    animate: fn(&PropertyValue, &PropertyValue, Blend) -> Option<PropertyValue>,
}

/// El tipo calculado de una fila, que se omite cuando es igual al escrito.
macro_rules! computed_type {
    ($specified:ty) => {
        $specified
    };
    ($specified:ty => $computed:ty) => {
        $computed
    };
}

/// Método de lectura de un campo, salvo que la fila lleve la marca `own`.
macro_rules! getter {
    ([own $($rest:ident)*] $name:literal $group:ident $field:ident $ty:ty) => {};
    ([$other:ident $($rest:ident)*] $name:literal $group:ident $field:ident $ty:ty) => {
        getter! { [$($rest)*] $name $group $field $ty }
    };
    ([] $name:literal $group:ident $field:ident $ty:ty) => {
        #[doc = concat!("Valor calculado de `", $name, "`.")]
        pub fn $field(&self) -> &$ty {
            &self.$group.$field
        }
    };
}

macro_rules! is_inherited {
    (inherited) => {
        true
    };
    (reset) => {
        false
    };
}

/// Grupo de un estilo recién creado: el del padre si se hereda y el inicial si no.
macro_rules! starting_group {
    (inherited $parent:ident $initial:ident $group:ident) => {
        $parent.$group.clone()
    };
    (reset $parent:ident $initial:ident $group:ident) => {
        $initial.$group.clone()
    };
}

macro_rules! define_computed {
    ($($kind:ident $Group:ident $group:ident {
        $($Variant:ident $field:ident $name:literal:
            $spec:ty $(=> $comp:ty)? = $initial:expr, $change:ident $(, $flag:ident)*;)+
    })+) => {
        $(
            #[derive(Debug, Clone, PartialEq)]
            pub(crate) struct $Group { $(pub $field: computed_type!($spec $(=> $comp)?)),+ }

            impl $Group {
                fn initial() -> $Group {
                    $Group { $($field: $initial),+ }
                }

                fn magnify(&mut self, factor: f32) {
                    $(self.$field.magnify(factor);)+
                }

                /// La mayor consecuencia de pasar de un grupo al otro.
                fn change(&self, to: &$Group) -> Change {
                    let mut change = Change::None;
                    $(if Change::$change > change && self.$field != to.$field {
                        change = Change::$change;
                    })+
                    change
                }
            }
        )+

        /// Estilo calculado de un elemento: un valor con tipo por cada propiedad.
        ///
        /// Los porcentajes y las expresiones que los mezclan siguen ahí, porque se resuelven al maquetar, pero ya no quedan
        /// `em`, `vw` ni variables. Los valores se guardan por grupos compartidos: un hijo que no cambia nada de la fuente
        /// apunta al mismo grupo que su padre, así que heredar es barato y comparar dos estilos, casi siempre, también.
        ///
        /// Cada propiedad tiene un método con su nombre; los que empiezan por un guion de fabricante lo pierden
        /// (`-webkit-line-clamp` es [`line_clamp`](Self::line_clamp)).
        #[derive(Debug, Clone)]
        pub struct ComputedStyle {
            $(pub(crate) $group: Arc<$Group>,)+
            /// La caja que genera, que no siempre es la que dice `display`.
            pub(crate) display: Display,
            /// La que era antes de que el sitio donde está la convirtiera en un bloque.
            pub(crate) original_display: Display,
            /// Es un control y la página le ha puesto su propio borde o su propio fondo.
            pub(crate) restyled: bool,
            /// Los márgenes de arriba y de abajo que ha puesto la página y no el navegador. Solo se apunta en modo de compatibilidad.
            pub(crate) authored_margins: Sides<bool>,
            /// Es un trozo de línea de un ruby, y tampoco lo de dentro la puede partir.
            pub(crate) in_ruby: bool,
            /// Es la caja antigua que enseña solo unas líneas de su texto, aunque ya se haya convertido en un bloque.
            pub(crate) clamps: bool,
            /// Lo que le hacen las animaciones por estar en marcha, aparte de los valores que le ponen.
            pub(crate) stirring: Stirring,
            /// `None` si está a su tamaño natural.
            pub(crate) magnified: Option<Arc<Magnified>>,
            pub(crate) variables: CustomProperties,
            pub(crate) dependencies: Dependencies,
        }

        impl ComputedStyle {
            fn build_initial() -> ComputedStyle {
                ComputedStyle {
                    $($group: Arc::new($Group::initial()),)+
                    display: Display::INLINE,
                    original_display: Display::INLINE,
                    restyled: false,
                    authored_margins: Sides::default(),
                    in_ruby: false,
                    clamps: false,
                    stirring: Stirring::NONE,
                    magnified: None,
                    variables: CustomProperties::default(),
                    dependencies: Dependencies::default(),
                }
            }

            /// Estilo de un hijo sin ninguna regla: hereda lo que se hereda y lo demás tiene su valor inicial.
            pub fn inheriting(parent: &ComputedStyle) -> ComputedStyle {
                let initial = ComputedStyle::initial();
                ComputedStyle {
                    $($group: starting_group!($kind parent initial $group),)+
                    display: initial.display,
                    original_display: initial.original_display,
                    restyled: false,
                    authored_margins: Sides::default(),
                    in_ruby: false,
                    clamps: false,
                    stirring: Stirring::NONE,
                    magnified: parent.inherited_magnification(),
                    variables: CustomProperties::inheriting(&parent.variables),
                    dependencies: Dependencies::default(),
                }
            }

            /// La mayor consecuencia de cambiar las propiedades por las de otro estilo, según lo que dice la tabla de cada una.
            fn change_of_properties(&self, to: &ComputedStyle) -> Change {
                let mut change = Change::None;
                $(if change < Change::Rebuild && !Arc::ptr_eq(&self.$group, &to.$group) {
                    change = change.max(self.$group.change(&to.$group));
                })+
                change
            }

            /// Multiplica todas las longitudes. Los grupos que no tienen ninguna se siguen compartiendo, y también los que ya comparte con
            /// `relative` a su tamaño natural, si a los dos les toca el mismo aumento.
            pub(crate) fn magnify(&mut self, factor: f32, relative: &ComputedStyle) {
                let small = relative.natural();
                let is_as_large = relative.effective_zoom() == factor;
                $(
                    if is_as_large && Arc::ptr_eq(&self.$group, &small.$group) {
                        self.$group = relative.$group.clone();
                    } else {
                        let mut group = (*self.$group).clone();
                        group.magnify(factor);
                        if group != *self.$group {
                            self.$group = Arc::new(group);
                        }
                    }
                )+
            }

            /// Verdadero si los dos estilos dicen lo mismo en todo, se vea o no.
            pub fn is_identical(&self, other: &ComputedStyle) -> bool {
                $((Arc::ptr_eq(&self.$group, &other.$group) || self.$group == other.$group) &&)+
                self.display == other.display
                    && self.original_display == other.original_display
                    && self.restyled == other.restyled
                    && self.authored_margins == other.authored_margins
                    && self.in_ruby == other.in_ruby
                    && self.clamps == other.clamps
                    && self.stirring == other.stirring
                    && self.effective_zoom() == other.effective_zoom()
                    && self.dependencies == other.dependencies
                    && self.variables.are_clearly(&other.variables)
            }

            /// Dónde está cada grupo de los que se heredan. Mientras vivan los dos estilos, si coinciden es que heredar de uno o de otro da igual,
            /// y no hay que mirar ningún valor.
            pub(crate) fn inherited_groups(&self) -> [usize; INHERITED_GROUPS] {
                let mut out = [0; INHERITED_GROUPS];
                let all = [$((is_inherited!($kind), Arc::as_ptr(&self.$group).addr())),+];
                let inherited = all.into_iter().filter(|(is_inherited, _)| *is_inherited);
                out.iter_mut().zip(inherited).for_each(|(slot, (_, address))| *slot = address);
                out
            }

            /// Verdadero si todo lo que se hereda es lo mismo.
            pub(crate) fn passes_down_the_same(&self, other: &ComputedStyle) -> bool {
                self.effective_zoom() == other.effective_zoom() && $((!is_inherited!($kind) || Arc::ptr_eq(&self.$group, &other.$group)
                    || self.$group.change(&other.$group) == Change::None) &&)+
                self.variables.are_clearly(&other.variables)
            }

            $($(getter! { [$($flag)*] $name $group $field computed_type!($spec $(=> $comp)?) })+)+
        }

        pub(crate) const INHERITED_GROUPS: usize = 0 $(+ is_inherited!($kind) as usize)+;

        /// Las propiedades físicas, en el orden de [`LonghandId`].
        pub(super) static LONGHANDS: &[LonghandInfo] = &[$($(LonghandInfo {
            name: $name,
            inherited: is_inherited!($kind),
            change: Change::$change,
            quirky: false $(|| matches!(stringify!($flag).as_bytes(), b"quirky"))*,
            parse: |p, cx| <$spec as Parse>::parse(p, cx).map(PropertyValue::new),
            store: |style, value, cx| {
                debug_assert!(value.get::<$spec>().is_some(), "{}: valor de otro tipo: {value:?}", $name);
                if let Some(value) = value.get::<$spec>() {
                    let computed = value.to_computed(cx);
                    // Si no cambia nada, el grupo se sigue compartiendo.
                    if style.$group.$field != computed {
                        Arc::make_mut(&mut style.$group).$field = computed;
                    }
                }
            },
            copy: |style, from| {
                if !Arc::ptr_eq(&style.$group, &from.$group) && style.$group.$field != from.$group.$field {
                    Arc::make_mut(&mut style.$group).$field = from.$group.$field.clone();
                }
            },
            same: |a, b| Arc::ptr_eq(&a.$group, &b.$group) || a.$group.$field == b.$group.$field,
            write: |style, w| style.$group.$field.to_css(w),
            extract: |style| PropertyValue::new(style.$group.$field.clone()),
            restore: |style, value, cx| {
                debug_assert!(value.get::<computed_type!($spec $(=> $comp)?)>().is_some(), "{}: {value:?}", $name);
                if let Some(value) = value.get::<computed_type!($spec $(=> $comp)?)>() {
                    let value = <$spec as ToComputed>::limit(value.clone(), cx);
                    if style.$group.$field != value {
                        Arc::make_mut(&mut style.$group).$field = value;
                    }
                }
            },
            animate: |from, to, blend| {
                let from = from.get::<computed_type!($spec $(=> $comp)?)>()?;
                from.animate(to.get()?, blend).map(PropertyValue::new)
            },
        },)+)+];
    };
}

with_longhands! { define_computed }

impl LonghandId {
    /// Mezcla dos valores calculados. `None` si no se puede.
    pub(crate) fn animate(self, from: &PropertyValue, to: &PropertyValue, blend: Blend) -> Option<PropertyValue> {
        (self.info().animate)(from, to, blend)
    }
}

impl ComputedStyle {
    /// Estilo con todas las propiedades en su valor inicial: el que hereda el elemento raíz.
    pub fn initial() -> &'static ComputedStyle {
        static INITIAL: LazyLock<ComputedStyle> = LazyLock::new(ComputedStyle::build_initial);
        &INITIAL
    }

    /// Variables: propiedades cuyo nombre empieza por dos guiones.
    pub fn variables(&self) -> &CustomProperties {
        &self.variables
    }

    /// Se queda con las variables que tenía el mismo elemento si dicen lo mismo que las nuevas. Así sus hijos ven de un vistazo que no han cambiado, en vez de
    /// comparar las mil y pico que ponen algunas páginas en la raíz.
    pub fn reuse_variables(&mut self, old: &ComputedStyle) {
        if self.variables.are_clearly(&old.variables) {
            self.variables = old.variables.clone();
        }
    }

    /// De qué depende este estilo además de las reglas y del padre.
    pub fn dependencies(&self) -> Dependencies {
        self.dependencies
    }

    /// Qué caja genera. Es el valor calculado de `display`, que es el que enseña `getComputedStyle` y está en
    /// [`computed_display`](Self::computed_display), salvo en `<button>`, `<fieldset>`, `<input>`, `<select>` y `<textarea>`: sus cajas son
    /// siempre enteras, así que donde la página dice `inline` aquí dice `inline-block`, y donde dice `block`, `flow-root`.
    pub fn display(&self) -> &Display {
        &self.display
    }

    /// El [`display`](Self::display) que tenía antes de convertirse en un bloque por flotar, por salirse del flujo o por estar en un
    /// contenedor flex o grid. Lo que sale del flujo sin que nadie diga dónde se queda donde habría estado, y eso depende de si era parte
    /// de una línea.
    pub fn original_display(&self) -> &Display {
        &self.original_display
    }

    /// Cuántas líneas enseña de su texto. `-webkit-line-clamp` solo cuenta en una caja que la página haya puesto en vertical con `display: -webkit-box`: en las demás no hace
    /// nada, aunque `getComputedStyle` siga diciendo lo que pone.
    pub fn clamped_lines(&self) -> Option<i32> {
        if let NoneOr::Value(lines) = self.line_clamp() { self.clamps.then_some(*lines) } else { None }
    }

    /// Verdadero si es un control de formulario (`appearance` no es `none`) y la página le ha puesto su propio borde o su propio fondo,
    /// aunque sean iguales que los que tenía. A un botón, un campo de texto, una lista, una barra de progreso o un medidor le quita el
    /// aspecto que le daría el navegador, como `appearance: none`; una lista desplegable conserva la flecha. A las casillas, a los
    /// botones de opción y a los deslizadores no les afecta.
    pub fn is_restyled(&self) -> bool {
        self.restyled
    }

    /// Los márgenes de arriba y de abajo que ha puesto la página. Solo se sabe en modo de compatibilidad, donde los que pone el navegador a los
    /// párrafos y a los títulos no cuentan en los bordes de una celda (Quirks Mode §3); en los demás no se ha apuntado ninguno.
    pub fn authored_margins(&self) -> Sides<bool> {
        self.authored_margins
    }

    /// Lo que hay que rehacer si este estilo se cambia por otro. Las variables no cuentan: por sí solas no hacen nada, y si alguien las usa
    /// será su valor el que cambie.
    pub fn change_to(&self, to: &ComputedStyle) -> Change {
        if self.display != to.display {
            return Change::Rebuild;
        }
        let change = self.change_of_properties(to);
        let folds = |style: &ComputedStyle| *style.visibility() == Visibility::Collapse;
        let shows = |style: &ComputedStyle| {
            style.has_decorations() || style.makes_group() || style.stirring.has(Stirring::CONTEXT)
        };
        let is_inline = *self.display() == Display::INLINE;
        let moves_something = || {
            // Dónde queda lo que se sale del flujo, y cuánto mide y cómo se dibuja un control.
            self.original_display != to.original_display
                || self.restyled != to.restyled
                || self.clamps != to.clamps
                || self.authored_margins != to.authored_margins
                || self.effective_zoom() != to.effective_zoom()
                // Transformar, filtrar y esconder es cosa del dibujo, salvo la primera vez: los descendientes fijos dejan de medirse con la
                // ventana. Y una fila plegada no solo se esconde.
                || self.contains_fixed() != to.contains_fixed()
                || folds(self) != folds(to)
                // Una caja en línea que pinta algo suyo cuenta de otra manera para la altura de su línea.
                || is_inline && shows(self) != shows(to)
        };
        if change < Change::Layout && moves_something() {
            Change::Layout
        } else if self.stirring != to.stirring {
            // Puede ir encima de otras cosas, o dejar de ir.
            change.max(Change::Paint)
        } else {
            change
        }
    }

    /// Las imágenes de todas las propiedades que pueden llevar alguna.
    pub fn images(&self) -> impl Iterator<Item = &Image> {
        let layers = self.background_image().iter().chain(self.mask_image().iter());
        let layers = layers.chain([self.border_image_source(), self.list_style_image()]);
        let layers = layers.filter_map(|image| if let NoneOr::Value(image) = image { Some(image) } else { None });
        let content = if let Content::Items { items, .. } = self.content() { &items[..] } else { &[] };
        let content = content.iter().filter_map(|i| if let ContentItem::Image(image) = i { Some(image) } else { None });
        let shape = if let ShapeOutside::Image(image) = self.shape_outside() { Some(image) } else { None };
        layers.chain(content).chain(shape).chain(self.cursor().images.iter().map(|cursor| &cursor.image))
    }

    /// Pinta algo suyo además de lo que lleva dentro y de su borde: un fondo, una sombra o un contorno.
    pub fn has_decorations(&self) -> bool {
        *self.background_color() != Color::TRANSPARENT
            || self.background_image().iter().any(|image| !matches!(image, NoneOr::None))
            || !self.box_shadow().is_empty()
            || *self.outline_style() != OutlineStyle::None
    }

    /// Se pinta de una vez con todo lo que lleva dentro, y el efecto se le aplica al resultado. Vale también para las cajas en línea.
    pub fn makes_group(&self) -> bool {
        const ANNOUNCED: [&str; 10] = [
            "opacity",
            "filter",
            "backdrop-filter",
            "clip-path",
            "mask",
            "mask-image",
            "mix-blend-mode",
            "isolation",
            "position",
            "z-index",
        ];
        *self.opacity() < 1.0
            || *self.mix_blend_mode() != BlendMode::Normal
            || *self.isolation() == Isolation::Isolate
            || !self.filter().is_empty()
            || !self.backdrop_filter().is_empty()
            || !matches!(self.clip_path(), ClipPath::None)
            || self.mask_image().iter().any(|image| !matches!(image, NoneOr::None))
            || ANNOUNCED.iter().any(|property| self.will_change().contains(property))
    }

    /// Verdadero si pide ser el bloque contenedor de todos sus descendientes posicionados, también de los fijos (CSS Transforms 1 §3,
    /// Filter Effects 1 §5). Que lo sea depende además de qué caja es: las de línea y las columnas de una tabla no se transforman.
    pub fn contains_fixed(&self) -> bool {
        const ANNOUNCED: [&str; 7] =
            ["transform", "translate", "rotate", "scale", "perspective", "filter", "backdrop-filter"];
        !self.transform().is_empty()
            || !self.translate().is_keyword()
            || !self.rotate().is_keyword()
            || !self.scale().is_keyword()
            || !self.perspective().is_keyword()
            || *self.transform_style() == TransformStyle::Preserve3d
            || !self.filter().is_empty()
            || !self.backdrop_filter().is_empty()
            || self.contain().contains(Contain::LAYOUT)
            || self.contain().contains(Contain::PAINT)
            || self.stirring.has(Stirring::CONTAINER)
            || ANNOUNCED.iter().any(|property| self.will_change().contains(property))
    }

    /// Lo que le hacen las animaciones que tiene en marcha o a punto de empezar, aparte de los valores que le ponen.
    pub fn stirring(&self) -> Stirring {
        self.stirring
    }

    /// Hacia dónde van las líneas y los bloques.
    pub fn axes(&self) -> Axes {
        Axes::new(self.text.writing_mode, self.text.direction, self.text.text_orientation)
    }

    /// Calcula un valor escrito y lo guarda. La propiedad tiene que ser física.
    pub(crate) fn store(&mut self, id: LonghandId, value: &PropertyValue, cx: &ComputeContext<'_>) {
        (LONGHANDS[id as usize].store)(self, value, cx);
    }

    /// Copia el valor calculado de otro estilo.
    pub(crate) fn copy_from(&mut self, id: LonghandId, from: &ComputedStyle) {
        (LONGHANDS[id as usize].copy)(self, from);
    }

    /// El valor calculado de una propiedad, para interpolarlo. Si es lógica, el de la física que le corresponde. No cuenta lo que agranda
    /// `zoom`: se le aplicará al ponerlo en un estilo.
    pub fn value(&self, id: LonghandId) -> PropertyValue {
        (LONGHANDS[id.to_physical(self.axes()) as usize].extract)(self.natural())
    }

    /// Mete un valor ya calculado en una propiedad física.
    pub(crate) fn restore(&mut self, id: LonghandId, value: &PropertyValue, cx: &ComputeContext<'_>) {
        (LONGHANDS[id as usize].restore)(self, value, cx);
    }

    /// Verdadero si los dos estilos tienen el mismo valor en esa propiedad física.
    pub fn same(&self, other: &ComputedStyle, id: LonghandId) -> bool {
        (LONGHANDS[id as usize].same)(self.natural(), other.natural())
    }

    /// El valor calculado de una propiedad como texto, sin los ajustes de `getComputedStyle`.
    pub fn computed_text(&self, id: LonghandId) -> String {
        let mut w = CssWriter::resolving(self.ink.color);
        (LONGHANDS[id.to_physical(self.axes()) as usize].write)(self.natural(), &mut w);
        w.finish()
    }
}
