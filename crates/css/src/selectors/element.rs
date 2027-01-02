//! Lo que un selector necesita saber de un elemento.

use std::fmt;
use std::ops::{BitOr, BitOrAssign};

use crate::values::Direction;

/// Estados de un elemento que no están en sus atributos: qué hace la persona con él, o qué contiene un campo de formulario.
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct ElementState(u64);

macro_rules! element_states {
    ($($(#[$doc:meta])* $NAME:ident $bit:literal $name:literal;)+) => {
        impl ElementState {
            $($(#[$doc])* pub const $NAME: ElementState = ElementState(1 << $bit);)+

            const NAMES: &'static [(&'static str, ElementState)] = &[$(($name, ElementState::$NAME)),+];
        }
    };
}

element_states! {
    /// El puntero está encima.
    HOVER 0 "hover";
    /// Se está pulsando.
    ACTIVE 1 "active";
    /// Tiene el foco.
    FOCUS 2 "focus";
    /// Tiene el foco y conviene que se note, porque se llegó con el teclado.
    FOCUS_VISIBLE 3 "focus-visible";
    /// Él o alguno de sus descendientes tiene el foco.
    FOCUS_WITHIN 4 "focus-within";
    /// Es el destino del fragmento de la URL.
    TARGET 5 "target";
    /// Enlace que aún no se ha visitado.
    LINK 6 "link";
    /// Enlace visitado.
    VISITED 7 "visited";
    /// Casilla marcada u opción elegida.
    CHECKED 8 "checked";
    /// Casilla ni marcada ni sin marcar, o barra de progreso sin valor.
    INDETERMINATE 9 "indeterminate";
    /// Campo desactivado.
    DISABLED 10 "disabled";
    /// Campo que se podría desactivar y no lo está.
    ENABLED 11 "enabled";
    /// Se puede escribir en él. Lo contrario es `:read-only`, que por eso no es otro estado.
    READ_WRITE 13 "read-write";
    /// Está enseñando su texto de ejemplo.
    PLACEHOLDER_SHOWN 14 "placeholder-shown";
    /// Botón u opción por defecto de su formulario.
    DEFAULT 15 "default";
    /// Obligatorio.
    REQUIRED 16 "required";
    /// Campo que no es obligatorio.
    OPTIONAL 17 "optional";
    /// Su contenido cumple las restricciones.
    VALID 18 "valid";
    /// Su contenido no las cumple.
    INVALID 19 "invalid";
    /// Número entre su mínimo y su máximo.
    IN_RANGE 20 "in-range";
    /// Número que se sale.
    OUT_OF_RANGE 21 "out-of-range";
    /// Válido, y la persona ya lo ha tocado.
    USER_VALID 22 "user-valid";
    /// No válido, y la persona ya lo ha tocado.
    USER_INVALID 23 "user-invalid";
    /// Lo ha rellenado el navegador.
    AUTOFILL 24 "autofill";
    /// Ocupa toda la pantalla.
    FULLSCREEN 25 "fullscreen";
    /// Diálogo que bloquea el resto de la página.
    MODAL 26 "modal";
    /// Aviso flotante abierto.
    POPOVER_OPEN 27 "popover-open";
    /// Desplegable abierto.
    OPEN 28 "open";
    /// Elemento con definición: todos menos los personalizados que aún no se han registrado.
    DEFINED 29 "defined";
    /// Audio o vídeo en marcha.
    PLAYING 30 "playing";
    /// Audio o vídeo parado.
    PAUSED 31 "paused";
    /// Audio o vídeo sin sonido.
    MUTED 32 "muted";
}

impl ElementState {
    /// El navegador lo ha quitado de la vista: no tiene caja, diga lo que diga la página. No hay pseudoclase que lo nombre, y así ella no se entera.
    pub const COLLAPSED: ElementState = ElementState(1 << 63);
    /// Ninguno.
    pub const NONE: ElementState = ElementState(0);
    /// Enlace de cualquiera de las dos clases.
    pub const ANY_LINK: ElementState = ElementState(ElementState::LINK.0 | ElementState::VISITED.0);

    /// Verdadero si tiene alguno de los otros.
    pub const fn intersects(self, other: ElementState) -> bool {
        self.0 & other.0 != 0
    }

    /// Con los otros quitados.
    #[must_use]
    pub const fn without(self, other: ElementState) -> ElementState {
        ElementState(self.0 & !other.0)
    }

    /// Verdadero si no hay ninguno.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// El estado al que se refiere una pseudoclase, por su nombre en minúsculas.
    pub fn from_name(name: &str) -> Option<ElementState> {
        ElementState::NAMES.iter().find(|(known, _)| *known == name).map(|(_, state)| *state)
    }

    /// Cada estado con el nombre de su pseudoclase.
    pub(super) fn names() -> &'static [(&'static str, ElementState)] {
        ElementState::NAMES
    }
}

impl BitOr for ElementState {
    type Output = ElementState;
    fn bitor(self, other: ElementState) -> ElementState {
        ElementState(self.0 | other.0)
    }
}

impl BitOrAssign for ElementState {
    fn bitor_assign(&mut self, other: ElementState) {
        self.0 |= other.0;
    }
}

impl fmt::Debug for ElementState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let present = ElementState::NAMES.iter().filter(|(_, state)| self.intersects(*state)).map(|(name, _)| name);
        f.debug_list().entries(present).finish()
    }
}

/// Espacio de nombres de HTML.
pub(crate) const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// Un elemento de cualquier árbol. Es lo único que esta crate sabe de un documento.
///
/// Se clona a menudo: lo normal es que sea una referencia al documento y un número de nodo. Los hermanos, el padre y los hijos
/// son siempre **elementos**: textos y comentarios se saltan.
pub trait Element: Clone {
    /// Identidad: dos valores que señalan al mismo elemento dan el mismo número, y dos elementos distintos, números distintos.
    fn key(&self) -> usize;

    /// Padre, si es un elemento.
    fn parent(&self) -> Option<Self>;
    /// Hermano anterior.
    fn previous_sibling(&self) -> Option<Self>;
    /// Hermano siguiente.
    fn next_sibling(&self) -> Option<Self>;
    /// Primer hijo.
    fn first_child(&self) -> Option<Self>;

    /// Verdadero si no tiene hijos, ni elementos ni texto: `:empty`.
    fn is_empty(&self) -> bool;
    /// Verdadero si es el elemento raíz del documento.
    fn is_root(&self) -> bool;

    /// Nombre local.
    fn local_name(&self) -> &str;
    /// Espacio de nombres.
    fn namespace(&self) -> &str;
    /// Verdadero si su documento es HTML y no XML. Entonces los nombres de etiquetas y atributos se comparan sin distinguir
    /// mayúsculas: `lineargradient` encuentra un `<linearGradient>`.
    fn in_html_document(&self) -> bool {
        true
    }

    /// Valor de `id`.
    fn id(&self) -> Option<&str>;
    /// Verdadero si está en su lista de clases.
    fn has_class(&self, class: &str, ignore_case: bool) -> bool;
    /// Llama a `f` con cada clase.
    fn each_class(&self, f: &mut dyn FnMut(&str));
    /// Valor de un atributo sin espacio de nombres. En un documento HTML, `name` puede llegar en minúsculas y no distinguirlas es
    /// cosa de quien lo implementa: `viewbox` pregunta por el `viewBox` de un `<svg>`.
    fn attribute(&self, name: &str) -> Option<&str>;
    /// Valor de un atributo que está en un espacio de nombres, o en cualquiera (también en ninguno) si es `None`.
    fn attribute_in(&self, namespace: Option<&str>, name: &str) -> Option<&str> {
        if namespace.is_none_or(str::is_empty) { self.attribute(name) } else { None }
    }

    /// Llama a `f` con el nombre local de cada atributo, tenga o no espacio de nombres.
    fn each_attribute(&self, f: &mut dyn FnMut(&str));

    /// Verdadero si está en alguno de esos estados por sí mismo. Que se pueda escribir en él ([`READ_WRITE`](ElementState::READ_WRITE)) lo puede decir
    /// también uno de los que lo contienen: ver [`own_editing`](Self::own_editing).
    fn has_state(&self, state: ElementState) -> bool;
    /// Todos los estados en los que está por sí mismo.
    fn states(&self) -> ElementState {
        let mut out = ElementState::NONE;
        for (_, state) in ElementState::names().iter().filter(|(_, state)| self.has_state(*state)) {
            out |= *state;
        }
        out
    }

    /// Dirección de escritura según el marcado: `:dir()`. Por defecto solo mira `dir="ltr"` y `dir="rtl"`; con `auto` hay que
    /// leer el texto, y eso es cosa de quien conoce el documento.
    fn direction(&self) -> Direction {
        let mut at = Some(self.clone());
        while let Some(element) = at {
            match element.attribute("dir") {
                Some(dir) if dir.eq_ignore_ascii_case("rtl") => return Direction::Rtl,
                Some(dir) if dir.eq_ignore_ascii_case("ltr") => return Direction::Ltr,
                _ => at = element.parent(),
            }
        }
        Direction::Ltr
    }

    /// Si se puede escribir en él, según su `contenteditable`. Ninguno si no lo dice, y entonces es como el que lo contiene.
    fn own_editing(&self) -> Option<bool> {
        self.attribute("contenteditable").and_then(editing)
    }

    /// El idioma que dice él mismo, con `xml:lang` o con `lang`. Si no lo dice es el del que lo contiene: `:lang()`.
    fn own_language(&self) -> Option<&str> {
        let xml = "http://www.w3.org/XML/1998/namespace";
        self.attribute_in(Some(xml), "lang").or_else(|| self.attribute("lang"))
    }

    /// Anfitrión del árbol de sombra en el que está, si está en uno.
    fn containing_host(&self) -> Option<Self> {
        None
    }

    /// Primer hijo de su árbol de sombra, si es el anfitrión de uno. Solo hace falta para `:host:has(…)`.
    fn first_shadow_child(&self) -> Option<Self> {
        None
    }

    /// Hueco (`<slot>`) en el que se enseña, si es hijo de un anfitrión.
    fn assigned_slot(&self) -> Option<Self> {
        None
    }

    /// Verdadero si su atributo `part` tiene ese nombre: `::part()`. Con qué nombre se la conoce más afuera lo dice el `exportparts`
    /// de cada anfitrión, que se pide con [`attribute`](Element::attribute).
    fn has_part(&self, _name: &str) -> bool {
        false
    }
}

/// Lo que dice un atributo `contenteditable` con ese valor. Con uno que no existe es como si no estuviera.
pub fn editing(value: &str) -> Option<bool> {
    let is = |word: &str| value.eq_ignore_ascii_case(word);
    if value.is_empty() || is("true") || is("plaintext-only") { Some(true) } else { is("false").then_some(false) }
}
