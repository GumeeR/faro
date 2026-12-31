//! Pseudoelementos.

use super::PseudoClass;

/// Parte de un elemento que no está en el documento y a la que se puede dar estilo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PseudoElement {
    /// Contenido generado al principio: `::before`.
    Before,
    /// Contenido generado al final: `::after`.
    After,
    /// Número o viñeta de una lista: `::marker`.
    Marker,
    /// Primera línea de un bloque: `::first-line`.
    FirstLine,
    /// Primera letra de un bloque: `::first-letter`.
    FirstLetter,
    /// Texto de ejemplo de un campo: `::placeholder`.
    Placeholder,
    /// Texto seleccionado: `::selection`.
    Selection,
    /// Telón de un diálogo o de la pantalla completa: `::backdrop`.
    Backdrop,
    /// Botón de un campo de archivos: `::file-selector-button`.
    FileSelectorButton,
    /// Lo que se despliega en un `<details>`: `::details-content`.
    DetailsContent,
    /// Otro cualquiera, por su texto en minúsculas y sin los dos puntos: `-webkit-scrollbar`, `cue`, `highlight(x)`. Es
    /// válido, y sus reglas se guardan para quien pregunte por él con ese mismo nombre.
    Other(Box<str>),
}

impl PseudoElement {
    /// Los que tienen variante propia, con sus alias. El primero de cada uno es el que se usa al escribirlo.
    const NAMES: [(&'static str, PseudoElement); 12] = [
        ("before", PseudoElement::Before),
        ("after", PseudoElement::After),
        ("marker", PseudoElement::Marker),
        ("first-line", PseudoElement::FirstLine),
        ("first-letter", PseudoElement::FirstLetter),
        ("placeholder", PseudoElement::Placeholder),
        ("-webkit-input-placeholder", PseudoElement::Placeholder),
        ("selection", PseudoElement::Selection),
        ("backdrop", PseudoElement::Backdrop),
        ("file-selector-button", PseudoElement::FileSelectorButton),
        ("-webkit-file-upload-button", PseudoElement::FileSelectorButton),
        ("details-content", PseudoElement::DetailsContent),
    ];

    /// Otros que se reconocen aunque Faro no los dibuje: una regla que los nombre no es un error.
    const RECOGNIZED: [&'static str; 11] = [
        "checkmark",
        "column",
        "cue",
        "grammar-error",
        "picker-icon",
        "scroll-marker",
        "scroll-marker-group",
        "search-text",
        "spelling-error",
        "target-text",
        "view-transition",
    ];

    /// Los trozos de los campos de fecha y de hora, de fuera adentro. Son de Chromium, y muchas páginas los usan para cambiarles el aspecto.
    pub const DATE_PARTS: [&'static str; 14] = [
        "-webkit-datetime-container",
        "-webkit-datetime-edit",
        "-webkit-datetime-edit-fields-wrapper",
        "-webkit-datetime-edit-text",
        "-webkit-calendar-picker-indicator",
        "-webkit-datetime-edit-day-field",
        "-webkit-datetime-edit-month-field",
        "-webkit-datetime-edit-year-field",
        "-webkit-datetime-edit-week-field",
        "-webkit-datetime-edit-hour-field",
        "-webkit-datetime-edit-minute-field",
        "-webkit-datetime-edit-second-field",
        "-webkit-datetime-edit-millisecond-field",
        "-webkit-datetime-edit-ampm-field",
    ];

    /// El de ese nombre, con o sin los dos puntos: lo que recibe `getComputedStyle(elemento, "::before")`.
    pub fn from_name(name: &str) -> Option<PseudoElement> {
        let name = name.trim_start_matches(':').to_ascii_lowercase();
        if let Some((_, known)) = PseudoElement::NAMES.iter().find(|(known, _)| *known == name) {
            return Some(known.clone());
        }
        let recognized = PseudoElement::RECOGNIZED.contains(&&*name);
        (recognized || name.starts_with("-webkit-")).then(|| PseudoElement::Other(name.into()))
    }

    /// Verdadero si no es una caja, sino un trozo de texto que se pinta de otra manera: `::selection`, `::target-text`, `::search-text`,
    /// `::spelling-error`, `::grammar-error` y `::highlight()`.
    pub fn is_highlight(&self) -> bool {
        match self {
            PseudoElement::Selection => true,
            PseudoElement::Other(name) => {
                matches!(&**name, "target-text" | "search-text" | "spelling-error" | "grammar-error")
                    || name.starts_with("highlight(")
            }
            _ => false,
        }
    }

    /// Su nombre, sin los dos puntos.
    pub fn name(&self) -> &str {
        match self {
            PseudoElement::Other(name) => name,
            known => PseudoElement::NAMES.iter().find(|(_, pseudo)| pseudo == known).map_or("", |(name, _)| name),
        }
    }
}

/// Un pseudoelemento dentro de un selector.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PseudoElementSelector {
    /// Uno de los de siempre, con el nombre con el que se escribió, listo para volver a escribirlo.
    Named(PseudoElement, Box<str>),
    /// `::slotted()`: un hijo del anfitrión que se enseña en un hueco.
    Slotted(super::SelectorList),
    /// `::part()`: una pieza que un árbol de sombra ofrece hacia fuera.
    Part(Box<[Box<str>]>),
}

/// Qué pseudoclases se admiten detrás de un pseudoelemento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Followers {
    /// Ninguna, ni siquiera un `:is()` que no pide nada.
    Nothing,
    /// Ninguna, aunque `:is()` y `:where()` valen porque ignoran lo que no entienden.
    None,
    /// Las de lo que hace la persona: `:hover`, `:focus`…
    UserAction,
    /// Las mismas y si el botón se puede pulsar.
    Button,
    /// Las mismas y `:target-current`: el marcador de un carrusel.
    ScrollMarker,
    /// Solo `:hover` y `:focus-within`: el grupo de esos marcadores.
    ScrollMarkerGroup,
    /// Las de las barras de desplazamiento de WebKit.
    Scrollbar,
    /// Solo `:window-inactive`.
    Window,
    /// Solo `:current`.
    Current,
    /// Solo `:only-child`.
    OnlyChild,
    /// Detrás hay un elemento de verdad: valen las que no dependen de su sitio en el árbol.
    Element,
}

impl Followers {
    pub fn of(pseudo: &PseudoElementSelector) -> Followers {
        let (pseudo, written) = match pseudo {
            PseudoElementSelector::Part(_) => return Followers::Element,
            PseudoElementSelector::Slotted(_) => return Followers::None,
            PseudoElementSelector::Named(pseudo, written) => (pseudo, &**written),
        };
        match pseudo {
            PseudoElement::DetailsContent => return Followers::Element,
            PseudoElement::FileSelectorButton => return Followers::UserAction,
            PseudoElement::Selection => return Followers::Window,
            _ => {}
        }
        match written.split('(').next().unwrap_or(written) {
            _ if written == "cue" => Followers::UserAction,
            "column" => Followers::Nothing,
            "picker" => Followers::Element,
            "scroll-button" => Followers::Button,
            "scroll-marker" => Followers::ScrollMarker,
            "scroll-marker-group" => Followers::ScrollMarkerGroup,
            "search-text" => Followers::Current,
            name if name.starts_with("view-transition-") => Followers::OnlyChild,
            name if name.starts_with("-webkit-scrollbar") || name == "-webkit-resizer" => Followers::Scrollbar,
            name if name.starts_with("-webkit-") => Followers::UserAction,
            _ => Followers::None,
        }
    }

    pub fn accept(self, name: &str, class: PseudoClass) -> bool {
        let is_action = matches!(name, "hover" | "active" | "focus" | "focus-visible" | "focus-within");
        let is_enabling = matches!(name, "enabled" | "disabled");
        match self {
            Followers::Nothing | Followers::None => false,
            Followers::UserAction => is_action,
            Followers::Button => is_action || is_enabling,
            Followers::ScrollMarker => is_action || name == "target-current",
            Followers::ScrollMarkerGroup => matches!(name, "hover" | "focus-within"),
            Followers::Scrollbar => {
                matches!(name, "hover" | "active") || is_enabling || SCROLLBAR_CLASSES.contains(&name)
            }
            Followers::Window => name == "window-inactive",
            Followers::Current => name == "current",
            Followers::OnlyChild => name == "only-child",
            Followers::Element => {
                let is_state = matches!(class, PseudoClass::State(_) | PseudoClass::ReadOnly | PseudoClass::Never);
                let is_misplaced =
                    name == "current" || (SCROLLBAR_CLASSES.contains(&name) && name != "window-inactive");
                is_state && !is_misplaced
            }
        }
    }
}

/// Pseudoclases que solo tienen sentido en las barras de desplazamiento.
pub(super) const SCROLLBAR_CLASSES: [&str; 11] = [
    "corner-present",
    "decrement",
    "double-button",
    "end",
    "horizontal",
    "increment",
    "no-button",
    "single-button",
    "start",
    "vertical",
    "window-inactive",
];
