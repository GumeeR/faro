//! Lo que hay que saber además del propio valor: al analizarlo y al calcularlo.

use std::cell::{Cell, OnceCell};
use std::fmt;
use std::sync::Arc;

use faro_base::Size;

use crate::conditions::Device;
use crate::properties::ComputedStyle;
use crate::values::AbsoluteColor;
use crate::values::units::Unit;

/// Convierte una URL relativa en absoluta. Lo da quien sabe de dónde viene la hoja.
pub type UrlResolver = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// De dónde sale lo que se analiza y con qué licencias.
#[derive(Clone, Default)]
pub struct ParseContext {
    /// Modo de compatibilidad: longitudes sin unidad y colores sin `#` en unas cuantas propiedades.
    pub quirks: bool,
    /// Atributo de presentación de SVG, como `stroke-width="2"`, donde un número suelto vale por una longitud.
    pub svg_attribute: bool,
    /// La hoja es de un documento XML: sus selectores distinguen mayúsculas.
    pub xml: bool,
    /// Resuelve las URL relativas.
    pub resolver: Option<UrlResolver>,
    /// Hoja del propio navegador, que puede usar valores internos.
    pub(crate) user_agent: bool,
    /// La propiedad se escribió con el prefijo `-webkit-`, y en unas pocas eso cambia los valores que admite.
    pub(crate) prefixed: bool,
    /// La propiedad que se está leyendo admite longitudes sin unidad y colores sin `#`. Lo decide su fila en la tabla de
    /// propiedades.
    pub(crate) lenient: bool,
}

impl fmt::Debug for ParseContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParseContext")
            .field("quirks", &self.quirks)
            .field("svg_attribute", &self.svg_attribute)
            .field("xml", &self.xml)
            .field("resolver", &self.resolver.is_some())
            .finish_non_exhaustive()
    }
}

/// Medidas de una fuente a un tamaño concreto, en píxeles. Son las que necesitan las unidades relativas a la fuente.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontMetrics {
    /// Altura de la `x`: `ex`.
    pub x_height: f32,
    /// Avance del `0`: `ch`.
    pub zero_advance: f32,
    /// Altura de las mayúsculas: `cap`.
    pub cap_height: f32,
    /// Avance del ideograma `水`: `ic`.
    pub ideograph_advance: f32,
    /// Alto de línea con `line-height: normal`: `lh`.
    pub line_height: f32,
}

impl FontMetrics {
    /// Medidas aproximadas para cuando no se sabe nada de la fuente (CSS Values 4 §6.1.1).
    pub fn fallback(size: f32) -> FontMetrics {
        FontMetrics {
            x_height: size * 0.5,
            zero_advance: size * 0.5,
            cap_height: size * 0.7,
            ideograph_advance: size,
            line_height: size * 1.15,
        }
    }
}

/// Fuente contra la que se resuelven `em`, `ex`, `ch`…
pub(crate) struct FontBasis<'a> {
    /// Tamaño de letra: lo que vale `em`.
    pub size: f32,
    /// Alto de línea ya calculado; `None` si es `normal` y depende de la fuente.
    pub line_height: Option<f32>,
    /// Pide las medidas. Solo se llama si alguna unidad las necesita: abrir una fuente es caro.
    pub load: &'a dyn Fn() -> FontMetrics,
    metrics: OnceCell<FontMetrics>,
}

impl<'a> FontBasis<'a> {
    pub fn new(size: f32, line_height: Option<f32>, load: &'a dyn Fn() -> FontMetrics) -> FontBasis<'a> {
        FontBasis { size, line_height, load, metrics: OnceCell::new() }
    }

    fn metrics(&self) -> &FontMetrics {
        self.metrics.get_or_init(self.load)
    }

    /// Las medidas de la fuente, anotando que el estilo depende de ellas.
    pub fn load_metrics(&self, cx: &ComputeContext<'_>) -> &FontMetrics {
        cx.depend(Dependencies::FONT_METRICS);
        self.metrics()
    }
}

/// De qué depende un estilo además de las reglas que casan. Dice qué hay que recalcular cuando cambia el entorno.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Dependencies(u16);

impl Dependencies {
    /// Unidades de ventana, como `vw`.
    pub const VIEWPORT: Dependencies = Dependencies(1);
    /// Unidades relativas al elemento raíz, como `rem`.
    pub const ROOT_FONT: Dependencies = Dependencies(2);
    /// Medidas de la fuente, como `ch`: cambian al llegar una fuente descargada.
    pub const FONT_METRICS: Dependencies = Dependencies(4);
    /// Unidades de contenedor, como `cqw`, y reglas de `@container`.
    pub const CONTAINER: Dependencies = Dependencies(8);
    /// `sibling-index()` y `sibling-count()`.
    pub const SIBLINGS: Dependencies = Dependencies(16);
    /// `attr()`.
    pub const ATTRIBUTES: Dependencies = Dependencies(32);
    /// Un `inherit` en una propiedad que no se hereda: hay que recalcularlo cuando cambia cualquier cosa del padre.
    pub const PARENT: Dependencies = Dependencies(64);
    /// Tamaño de la letra o alto de línea del propio elemento, como `em` y `lh`.
    pub const FONT: Dependencies = Dependencies(128);
    /// `anchor()` y `anchor-size()`, que no se saben hasta que se coloca la caja.
    pub const ANCHORS: Dependencies = Dependencies(256);

    /// Verdadero si incluye alguna de las otras.
    pub const fn intersects(self, other: Dependencies) -> bool {
        self.0 & other.0 != 0
    }

    /// Unión de ambas.
    #[must_use]
    pub const fn union(self, other: Dependencies) -> Dependencies {
        Dependencies(self.0 | other.0)
    }

    /// Las que también están en las otras.
    #[must_use]
    pub(crate) const fn only(self, other: Dependencies) -> Dependencies {
        Dependencies(self.0 & other.0)
    }

    /// Estas sin las otras.
    #[must_use]
    pub(crate) const fn without(self, other: Dependencies) -> Dependencies {
        Dependencies(self.0 & !other.0)
    }
}

/// Todo lo que hace falta para pasar de un valor escrito a uno calculado.
pub(crate) struct ComputeContext<'a> {
    /// Estilo del que se hereda.
    pub parent: &'a ComputedStyle,
    /// El elemento es la raíz del documento y no hereda de nadie: `parent` son los valores iniciales.
    pub is_root: bool,
    /// Color de la letra en `<body>`.
    pub body_color: AbsoluteColor,
    /// La familia de letra del elemento es `monospace` a secas, que cambia lo que miden los tamaños con nombre.
    pub monospace: bool,
    /// Modo de compatibilidad, que también los cambia.
    pub quirks: bool,
    pub font: FontBasis<'a>,
    pub root_font: &'a FontBasis<'a>,
    /// Medidas de la ventana en píxeles CSS.
    pub viewport: Size,
    /// Medidas del contenedor de consultas más cercano en cada eje, o las de la ventana si no hay.
    pub container: Size,
    /// El eje en línea es el vertical.
    pub vertical: bool,
    /// Píxeles del dispositivo por píxel CSS, contando lo que agrande `zoom`.
    pub device_pixel_ratio: f32,
    /// Esquema oscuro.
    pub dark: bool,
    /// Posición entre los hermanos, empezando en 1, y cuántos son.
    pub siblings: &'a dyn Fn() -> (u32, u32),
    /// Se va anotando según se usa.
    pub dependencies: &'a Cell<Dependencies>,
}

/// Contexto en el que no hay ningún elemento, como el de las consultas de medios: `em` es el tamaño de letra inicial.
pub(crate) fn with_initial_context<T>(device: &Device, f: impl FnOnce(&ComputeContext<'_>) -> T) -> T {
    let parent = ComputedStyle::initial();
    let size = parent.font_size().px;
    let load = || FontMetrics::fallback(size);
    let root_font = FontBasis::new(size, None, &load);
    f(&ComputeContext {
        parent,
        is_root: false,
        body_color: *parent.color(),
        monospace: false,
        quirks: false,
        font: FontBasis::new(size, None, &load),
        root_font: &root_font,
        viewport: device.viewport,
        container: device.viewport,
        vertical: false,
        device_pixel_ratio: device.device_pixel_ratio,
        dark: device.dark,
        siblings: &|| (1, 1),
        dependencies: &Cell::default(),
    })
}

/// Contexto para valores que no dependen de nada, como `50%` o `10deg`.
pub(crate) fn with_absolute_context<T>(f: impl FnOnce(&ComputeContext<'_>) -> T) -> T {
    with_initial_context(&Device::new(Size { width: 0.0, height: 0.0 }), f)
}

impl ComputeContext<'_> {
    pub fn depend(&self, on: Dependencies) {
        self.dependencies.set(self.dependencies.get().union(on));
    }

    pub fn sibling_index(&self) -> u32 {
        self.depend(Dependencies::SIBLINGS);
        (self.siblings)().0
    }

    pub fn sibling_count(&self) -> u32 {
        self.depend(Dependencies::SIBLINGS);
        (self.siblings)().1
    }

    /// Píxeles que mide una unidad de longitud.
    pub fn px_per(&self, unit: Unit) -> f64 {
        if let Some(factor) = unit.absolute_factor() {
            return factor;
        }
        let metric = |basis: &FontBasis<'_>, f: fn(&FontMetrics) -> f32| {
            self.depend(Dependencies::FONT_METRICS);
            f(basis.metrics())
        };
        let line = |basis: &FontBasis<'_>| basis.line_height.unwrap_or_else(|| metric(basis, |m| m.line_height));
        let font = || {
            self.depend(Dependencies::FONT);
            &self.font
        };
        // Las unidades de raíz son las de la fuente con otra base.
        let root = || {
            self.depend(Dependencies::ROOT_FONT);
            self.root_font
        };
        let view =
            |size: Size, percent: fn(f32, f32, bool) -> f32| percent(size.width, size.height, self.vertical) / 100.0;
        let viewport = |percent| {
            self.depend(Dependencies::VIEWPORT);
            view(self.viewport, percent)
        };
        let container = |percent| {
            // Si no hay ninguno, la ventana hace de contenedor.
            self.depend(Dependencies::CONTAINER.union(Dependencies::VIEWPORT));
            view(self.container, percent)
        };
        let value = match unit {
            Unit::Em => font().size,
            Unit::Rem => root().size,
            Unit::Ex => metric(&self.font, |m| m.x_height),
            Unit::Rex => metric(root(), |m| m.x_height),
            Unit::Ch => metric(&self.font, |m| m.zero_advance),
            Unit::Rch => metric(root(), |m| m.zero_advance),
            Unit::Cap => metric(&self.font, |m| m.cap_height),
            Unit::Rcap => metric(root(), |m| m.cap_height),
            Unit::Ic => metric(&self.font, |m| m.ideograph_advance),
            Unit::Ric => metric(root(), |m| m.ideograph_advance),
            Unit::Lh => line(font()),
            Unit::Rlh => line(root()),
            // En un ordenador no hay barras que aparezcan y desaparezcan: las tres ventanas miden lo mismo.
            Unit::Vw | Unit::Svw | Unit::Lvw | Unit::Dvw => viewport(|w, _, _| w),
            Unit::Vh | Unit::Svh | Unit::Lvh | Unit::Dvh => viewport(|_, h, _| h),
            Unit::Vi | Unit::Svi | Unit::Lvi | Unit::Dvi => viewport(|w, h, vertical| if vertical { h } else { w }),
            Unit::Vb | Unit::Svb | Unit::Lvb | Unit::Dvb => viewport(|w, h, vertical| if vertical { w } else { h }),
            Unit::Vmin | Unit::Svmin | Unit::Lvmin | Unit::Dvmin => viewport(|w, h, _| w.min(h)),
            Unit::Vmax | Unit::Svmax | Unit::Lvmax | Unit::Dvmax => viewport(|w, h, _| w.max(h)),
            Unit::Cqw => container(|w, _, _| w),
            Unit::Cqh => container(|_, h, _| h),
            Unit::Cqi => container(|w, h, vertical| if vertical { h } else { w }),
            Unit::Cqb => container(|w, h, vertical| if vertical { w } else { h }),
            Unit::Cqmin => container(|w, h, _| w.min(h)),
            Unit::Cqmax => container(|w, h, _| w.max(h)),
            _ => 1.0,
        };
        f64::from(value)
    }
}
