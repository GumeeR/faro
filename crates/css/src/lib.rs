//! CSS de principio a fin: del texto de una hoja a los valores calculados de un elemento, sin saber nada del DOM.
//!
//! ```
//! use faro_css::{ComputedStyle, DeclarationBlock, ParseContext, SelectorList, Stylesheet};
//!
//! let cx = ParseContext::default();
//! let mut sheet = Stylesheet::parse("@rara x { } .nota { margin: 0 AUTO; color: roja; & > b { opacity: 200% } }", &cx);
//!
//! // Lo que no se entiende se pasa por alto, y lo demás se puede leer y cambiar como desde JavaScript.
//! let rule = sheet.rules()[0];
//! let declarations = sheet.declarations_mut(rule).unwrap();
//! assert_eq!(declarations.css_text(), "margin: 0px auto;");
//! assert!(declarations.set_property("margin-top", "calc(1em + 2px)", false, &cx));
//! assert_eq!(declarations.property_value("margin"), "calc(1em + 2px) auto 0px");
//! assert_eq!(sheet.css_text(rule), ".nota {\n  margin: calc(1em + 2px) auto 0px;\n  & > b { opacity: 2; }\n}");
//!
//! let selectors = SelectorList::parse("ul li:NOT(.a, #b), a")?;
//! assert_eq!(selectors.to_string(), "ul li:not(.a, #b), a");
//!
//! let style = ComputedStyle::initial().with(&DeclarationBlock::parse("font-size: 20px; margin: 1em 5%", &cx));
//! assert_eq!(style.margin_top().to_css_string(), "20px");
//! assert_eq!(style.resolved_value("margin", None), "20px 5%");
//! # use faro_css::values::ToCss;
//! # Ok::<(), faro_css::InvalidSelector>(())
//! ```
//!
//! # De la hoja al estilo
//!
//! 1. [`Stylesheet::parse`] entiende el texto y lo guarda como un árbol de [`Rule`], que es lo que enseña `document.styleSheets`. Las hojas
//!    de los `@import` las trae quien sabe de red y se cuelgan con [`Stylesheet::set_imported`].
//! 2. [`RuleSet::new`] reúne las hojas de un documento, se queda con las reglas que valen en un [`Device`] y las ordena para encontrar deprisa
//!    las que le pueden tocar a un elemento. Hay que rehacerlo si cambia una hoja o si deja de estar al día ([`RuleSet::is_current`]).
//! 3. [`Stylist::style`] da el [`ComputedStyle`] de un elemento a partir de una [`StyleRequest`]: el estilo de su padre, sus reglas, su atributo
//!    `style`, sus animaciones. El elemento puede ser cualquier cosa que implemente [`Element`]. Se va de la raíz a las hojas del árbol, y
//!    `faro-style` es quien lo hace. Lo que cuelga de un elemento sin serlo se pide después: `::before` y compañía, con
//!    [`Stylist::pseudo_style`], y el texto seleccionado y los demás resaltados, con [`Stylist::highlight`].
//! 4. Cada propiedad es un método de [`ComputedStyle`] con su tipo, que está en [`values`]. Los porcentajes y las sumas que los mezclan
//!    siguen ahí hasta que se maquete; `em`, `vw` y las variables, ya no. [`ComputedStyle::resolved_value`] es `getComputedStyle`.
//!
//! Las longitudes de un estilo llevan puesto el `zoom` del elemento y el de todos los que lo contienen. Quien maqueta solo tiene que contar
//! con él, que es [`ComputedStyle::effective_zoom`], en lo que no sale del estilo, como el tamaño natural de una imagen.
//!
//! La tabla de `properties/table.rs` es el único sitio donde se dice qué propiedades hay, de qué tipo son, cuánto valen al principio, si se
//! heredan y qué hay que rehacer cuando cambian; el análisis, la herencia y la escritura salen de ella.
//!
//! # Qué hay que rehacer
//!
//! Tres preguntas distintas, para no volver a calcularlo todo cada vez que se mueve el ratón:
//!
//! - Si cambia una clase, un atributo o un estado, [`Stylist::effect_of`] dice a qué elementos les pueden tocar otras reglas.
//! - Si cambia la ventana, la fuente de la raíz o el padre, [`ComputedStyle::dependencies`] dice si a este estilo le afecta.
//! - Con el estilo viejo y el nuevo, [`ComputedStyle::change_to`] dice si hay que maquetar, solo pintar o nada, y
//!   [`ComputedStyle::inherits_the_same`] si los hijos se quedan como estaban.
//!
//! # Lo que se mueve
//!
//! Aquí no hay reloj: el tiempo lo dice quien llama. [`AnimationTiming`] traduce un instante al avance de una animación, y [`Timeline`], el
//! avance a valores. [`Transitions`] lleva las de un elemento. Los dos llenan unos [`AnimatedValues`] que van en la siguiente petición.
//!
//! # Entrada hostil
//!
//! Ninguna hoja puede agotar la pila ni tener a nadie esperando. Todo lo que se anida tiene un máximo (128 bloques, paréntesis o reglas), y
//! también lo tienen el tamaño de un selector y lo que se copia al sustituir variables: 4 MB **por elemento**. Lo demás que guarda un
//! estilo es, como mucho, tan largo como las reglas que le tocan. Una página con miles de elementos puede multiplicar las dos cosas, así
//! que el límite de todo el documento lo tiene que poner quien la carga.
//!
//! # Lo que no hace
//!
//! Se sigue la norma y, donde los navegadores hacen otra cosa, a Chromium, que es con quien se compara todo en `tests/`. Lo que falta no
//! se finge: [`supports_declaration`] y [`supports_condition`] dicen que no, y la página usa lo que tuviera previsto.
//!
//! - **Colocación:** anclas (`anchor()`, `@position-try`), `offset-*`, filas de columnas (`column-wrap`, `column-height`),
//!   `flex-wrap: balance`, `reading-flow`.
//! - **Movimiento:** animaciones que avanzan con el desplazamiento y transiciones entre vistas.
//! - **Dibujo:** esquinas que no son elipses (`corner-shape`), `object-view-box`, `-webkit-box-reflect`, `-webkit-mask-box-image`, los
//!   degradados `-webkit-gradient()` de 2008 y las rayas entre las pistas de una rejilla o las líneas de flex (`row-rule`, y las listas en
//!   `column-rule`).
//! - **Texto:** `initial-letter`, `text-decoration-inset`, las propiedades de MathML, `@font-palette-values`, `palette-mix()` y
//!   `@font-feature-values`, de modo que en `font-variant-alternates` solo hacen algo las formas históricas.
//! - **Valores:** `random()` y las funciones de autor (`@function`).
//! - **Consultas:** `scroll-state()`, y `style()` con intervalos o con propiedades que no sean variables.
//! - **Impresión:** de `@page` solo se guardan las propiedades corrientes; ni sus márgenes ni `size`.
//! - **Controles:** `appearance: base-select`, con el que una lista de opciones se viste también por dentro.

mod animate;
mod cascade;
mod conditions;
mod context;
mod declarations;
pub mod properties;
mod resolved;
mod selectors;
mod stylesheet;
mod syntax;
pub mod values;
pub mod variables;

pub use animate::{
    AnimatedValues, AnimationMoment, AnimationPhase, AnimationTiming, Stirring, Timeline, Transition, Transitions,
    interpolate,
};
pub use cascade::{
    Highlight, Keyframe, Keyframes, Kin, Lineage, Relation, RuleSet, Sharing, SheetSource, StyleRequest, Stylist, Tree,
};
pub use conditions::{Container, ContainerAxes, Device, MediaList, MediaType, supports_condition};
pub use context::{Dependencies, FontMetrics, ParseContext, UrlResolver};
pub use declarations::{DeclarationBlock, supports_declaration};
pub use properties::ComputedStyle;
pub use resolved::UsedValues;
pub use selectors::{
    AncestorFilter, Change as DocumentChange, Effect, Element, ElementState, InvalidSelector, Matcher, Names,
    Namespaces, Place, PseudoElement, SelectorList, Specificity,
};
pub use stylesheet::{
    ContainerRule, CounterStyleRule, CounterSystem, FontDisplay, FontFace, FontFaceRule, FontFaceStyle, FontSource,
    ImportRule, KeyframeRule, KeyframesRule, LayerName, NamespaceRule, PageRule, PropertyRule, Rule, RuleError, RuleId,
    ScopeRule, StyleRule, Stylesheet, SupportsRule, charset_label,
};
pub use values::{parse_absolute_color, parse_legacy_color, serialize_identifier, serialize_string};
