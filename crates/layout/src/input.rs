//! Lo que la maquetación pregunta a quien la llama: estilos y contenido que ella no conoce.

use std::sync::Arc;

use faro_base::Size;
use faro_css::values::Image;
use faro_css::{ComputedStyle, PseudoElement};
use faro_dom::NodeId;
use faro_style::StyleTree;

use crate::anchored::Recall;
use crate::scroll::ScrollOffsets;
use crate::tree::{DatePiece, Pseudo, Source};

/// De dónde salen los estilos.
pub trait StyleSource {
    /// Estilo de un elemento. `None` si no tiene: está fuera del árbol o dentro de un `display: none`.
    fn style(&self, node: NodeId) -> Option<&Arc<ComputedStyle>>;

    /// Estilo de un pseudoelemento de un elemento, si alguna regla lo crea.
    fn pseudo(&self, node: NodeId, which: Pseudo) -> Option<&Arc<ComputedStyle>>;
}

impl StyleSource for StyleTree {
    fn style(&self, node: NodeId) -> Option<&Arc<ComputedStyle>> {
        StyleTree::style(self, node)
    }

    fn pseudo(&self, node: NodeId, which: Pseudo) -> Option<&Arc<ComputedStyle>> {
        StyleTree::pseudo(self, node, &which.into())
    }
}

impl From<Pseudo> for PseudoElement {
    fn from(which: Pseudo) -> PseudoElement {
        match which {
            Pseudo::Before => PseudoElement::Before,
            Pseudo::After => PseudoElement::After,
            Pseudo::Marker => PseudoElement::Marker,
            Pseudo::FirstLine => PseudoElement::FirstLine,
            Pseudo::FirstLetter => PseudoElement::FirstLetter,
            Pseudo::Placeholder => PseudoElement::Placeholder,
            Pseudo::Backdrop => PseudoElement::Backdrop,
            Pseudo::FileButton => PseudoElement::FileSelectorButton,
            Pseudo::Date(piece) => PseudoElement::Other(piece.name().into()),
        }
    }
}

/// Contenido que no está en el DOM: imágenes ya descargadas, lo que alguien ha escrito en un campo…
///
/// Todos los métodos tienen una respuesta por omisión, la de «todavía no se sabe», para que quien no tenga nada que decir (una prueba,
/// una página sin imágenes) no escriba nada.
pub trait ContentSource {
    /// Medida natural de un elemento reemplazado, en píxeles de CSS. Cada lado puede faltar: un SVG puede tener solo proporción.
    fn natural_size(&self, node: NodeId) -> NaturalSize {
        let _ = node;
        NaturalSize::default()
    }

    /// Lo mismo, de una imagen de la hoja de estilos (`content`, `list-style-image`). Los degradados no tienen medidas.
    fn image_size(&self, image: &Image) -> NaturalSize {
        let _ = image;
        NaturalSize::default()
    }

    /// Un `<img>` que no se ha podido cargar: en su lugar se ve el texto alternativo.
    fn is_broken(&self, node: NodeId) -> bool {
        let _ = node;
        false
    }

    /// Texto que muestra un control de formulario ahora mismo. `None` si vale el del documento (el atributo `value`, o el contenido).
    fn control_text(&self, node: NodeId) -> Option<Arc<str>> {
        let _ = node;
        None
    }

    /// Se está escribiendo en ese campo: tiene el teclado.
    fn is_typing(&self, node: NodeId) -> bool {
        let _ = node;
        false
    }

    /// Lo que se ve en un campo de fecha o de hora, trozo a trozo. Vacío en los demás, y si no hay quien sepa partirlo: entonces se ve su texto.
    fn date_parts(&self, node: NodeId) -> Vec<DatePart> {
        let _ = node;
        Vec::new()
    }

    /// Opción elegida de un `<select>`, si no es la que dice el documento.
    fn selected_option(&self, node: NodeId) -> Option<NodeId> {
        let _ = node;
        None
    }

    /// Elementos que están en la capa superior (`<dialog>` modal, `popover`, pantalla completa), del más antiguo al más nuevo.
    fn top_layer(&self) -> &[NodeId] {
        &[]
    }

    /// Cuánto se ha desplazado cada cosa. Solo importa donde hay cajas ancladas: siguen a su ancla.
    fn scroll(&self) -> Option<&ScrollOffsets> {
        None
    }

    /// Lo que se recuerda de una caja anclada desde el último fotograma.
    fn recall(&self, source: Source) -> Option<&Recall> {
        let _ = source;
        None
    }

    /// El ancla de un elemento que no dice cuál es la suya: la de un `popover` es el botón que lo ha abierto.
    fn implied_anchor(&self, node: NodeId) -> Option<NodeId> {
        let _ = node;
        None
    }

    /// El estilo de una caja con lo que diga el `@position-try` de ese nombre, si lo hay.
    fn placement(&self, source: Source, base: &ComputedStyle, name: &str) -> Option<ComputedStyle> {
        let _ = (source, base, name);
        None
    }

    /// Una alternativa de una caja, con lo que sus reglas digan con `!important`, que no cambia al buscarle sitio.
    fn insisting(&self, source: Source, base: &ComputedStyle, option: ComputedStyle) -> ComputedStyle {
        let _ = (source, base);
        option
    }
}

/// Un trozo de un campo de fecha: una de sus partes, o lo que va entre dos.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DatePart {
    /// Cuál.
    pub piece: DatePiece,
    /// Lo que se ve.
    pub text: Arc<str>,
    /// Todo lo ancho que puede llegar a ser: el campo deja sitio para lo más largo, y así no cambia de tamaño al escribir.
    pub widest: Vec<Arc<str>>,
}

/// Contenido vacío: ni imágenes ni nada escrito.
impl ContentSource for () {}

/// Medidas naturales de un contenido reemplazado (CSS Images 3 §5.1). Cada una puede faltar.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct NaturalSize {
    /// Ancho, en píxeles de CSS.
    pub width: Option<f32>,
    /// Alto.
    pub height: Option<f32>,
    /// Un ancho y un alto que guardan la proporción. Suelen ser los otros dos, pero un SVG puede tener `viewBox` y no tener medidas.
    pub ratio: Option<Size>,
}

impl NaturalSize {
    /// Ancho entre alto.
    pub fn aspect(&self) -> Option<f32> {
        self.ratio.map(|ratio| ratio.width / ratio.height)
    }

    /// Las mismas medidas con `zoom`. La proporción no cambia.
    pub fn scaled(self, by: f32) -> NaturalSize {
        NaturalSize { width: self.width.map(|w| w * by), height: self.height.map(|h| h * by), ratio: self.ratio }
    }

    /// Las de una imagen corriente, que lo tiene todo.
    pub fn new(size: Size) -> NaturalSize {
        let ratio = (size.width > 0.0 && size.height > 0.0).then_some(size);
        NaturalSize { width: Some(size.width), height: Some(size.height), ratio }
    }
}
