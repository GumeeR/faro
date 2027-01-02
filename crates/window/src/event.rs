//! Lo que la ventana cuenta y lo que se le puede pedir. Nada de aquí depende de macOS.

use std::fmt;
use std::time::Instant;

use crate::Window;

/// El programa que vive en la ventana.
pub trait App {
    /// Ha pasado algo.
    fn event(&mut self, window: &Window, event: Event);

    /// No quedan sucesos: es el momento de dibujar si hace falta. Devuelve cuándo hay que volver a llamar aunque no pase
    /// nada, o `None` si se puede esperar indefinidamente.
    fn idle(&mut self, window: &Window) -> Option<Instant>;
}

/// Cómo es la ventana al abrirse.
#[derive(Debug, Clone)]
pub struct WindowOptions {
    /// Título, que también da nombre al programa en la barra de menús.
    pub title: String,
    /// Ancho del contenido, en puntos.
    pub width: f64,
    /// Alto del contenido, en puntos.
    pub height: f64,
    /// Medidas mínimas del contenido.
    pub min_size: (f64, f64),
    /// El contenido llega hasta arriba, por debajo de los botones de la ventana, para poner ahí las pestañas.
    pub content_under_titlebar: bool,
    /// Menús, además del de la aplicación, que se añade solo.
    pub menus: Vec<Menu>,
}

impl Default for WindowOptions {
    fn default() -> Self {
        WindowOptions {
            title: "Faro".into(),
            width: 1200.0,
            height: 800.0,
            min_size: (400.0, 300.0),
            content_under_titlebar: false,
            menus: Vec::new(),
        }
    }
}

/// Menú de la barra.
#[derive(Debug, Clone)]
pub struct Menu {
    /// Título.
    pub title: String,
    /// Órdenes. `None` es una línea de separación.
    pub items: Vec<Option<MenuItem>>,
}

/// Orden de un menú. Al elegirla llega [`Event::Menu`] con su `id`.
#[derive(Debug, Clone)]
pub struct MenuItem {
    /// Texto.
    pub title: String,
    /// Número con el que se identifica.
    pub id: u32,
    /// Tecla que la activa junto con ⌘, y si hacen falta además ⇧ y ⌥.
    pub shortcut: Option<(char, Modifiers)>,
}

/// Algo que ha pasado en la ventana. Las posiciones van en puntos desde la esquina superior izquierda del contenido.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Se ha pulsado el botón de cerrar. La ventana sigue abierta hasta que alguien llame a [`Window::close`].
    CloseRequested,
    /// Ha cambiado el tamaño o la densidad de la pantalla.
    Resized,
    /// Ha terminado de ponerse a pantalla completa (`true`) o de dejar de estarlo, lo haya pedido el programa o la persona. Si el sistema no ha podido, llega
    /// igual, y dice cómo se ha quedado.
    FullScreen(bool),
    /// Ha ganado (`true`) o perdido el foco del teclado.
    Focused(bool),
    /// Ha dejado de verse del todo (`true`) o ha vuelto a verse: porque la tapan otras, está minimizada o en otro escritorio, o la pantalla está bloqueada
    /// o apagada. Al abrirla se supone que se ve.
    Covered(bool),
    /// El ratón se ha movido, con o sin botones pulsados.
    MouseMoved {
        /// Horizontal.
        x: f64,
        /// Vertical.
        y: f64,
        /// Teclas pulsadas a la vez.
        modifiers: Modifiers,
    },
    /// El ratón ha salido del contenido.
    MouseLeft,
    /// Se ha pulsado un botón.
    MouseDown {
        /// Cuál.
        button: MouseButton,
        /// Horizontal.
        x: f64,
        /// Vertical.
        y: f64,
        /// 1 en un clic normal, 2 en uno doble, 3 en uno triple.
        clicks: u32,
        /// Teclas pulsadas a la vez.
        modifiers: Modifiers,
    },
    /// Se ha soltado un botón.
    MouseUp {
        /// Cuál.
        button: MouseButton,
        /// Horizontal.
        x: f64,
        /// Vertical.
        y: f64,
        /// Teclas pulsadas a la vez.
        modifiers: Modifiers,
    },
    /// Se ha desplazado la rueda o el panel táctil.
    Scroll {
        /// Horizontal del ratón.
        x: f64,
        /// Vertical del ratón.
        y: f64,
        /// Cuánto avanza el contenido hacia la derecha, en puntos.
        dx: f64,
        /// Cuánto avanza el contenido hacia abajo, en puntos.
        dy: f64,
        /// Las muescas que son, hacia la derecha y hacia abajo. De lo que no va a muescas, una cada 40 puntos.
        notches: (f64, f64),
        /// Viene de una rueda que va a saltos.
        is_coarse: bool,
        /// Teclas pulsadas a la vez.
        modifiers: Modifiers,
        /// En qué momento del gesto. Al empezar y al acabar puede no avanzar nada.
        swipe: Swipe,
    },
    /// Pellizco en el panel táctil: 0,1 es ampliar un 10 %.
    Magnify {
        /// Horizontal del ratón.
        x: f64,
        /// Vertical del ratón.
        y: f64,
        /// Ampliación.
        amount: f64,
    },
    /// Se ha pulsado una tecla, o se repite por mantenerla.
    KeyDown(KeyEvent),
    /// Se ha soltado una tecla.
    KeyUp(KeyEvent),
    /// Texto escrito, ya compuesto: con un teclado español, `´` y después `a` dan un solo suceso con `á`. Si se estaba componiendo, sustituye a lo que
    /// hubiera a medias, que con esto se da por terminado.
    Text(String),
    /// Texto a medio componer (acentos, japonés…). Sustituye al anterior; vacío significa que ya no hay.
    Composing(String),
    /// Se ha elegido una orden de un menú.
    Menu(u32),
    /// Otro hilo ha llamado a [`Waker::wake`](crate::Waker::wake).
    Woken,
}

/// En qué momento de un gesto llega un desplazamiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Swipe {
    /// No es un gesto, sino la rueda de un ratón: cada paso va por su cuenta.
    #[default]
    Notch,
    /// Los dedos empiezan a deslizarse por el panel.
    Begin,
    /// Siguen deslizándose.
    Move,
    /// Se han levantado. Puede venir después la inercia.
    End,
    /// La inercia que da el sistema al soltar.
    Coast,
    /// Se ha acabado la inercia.
    Rest,
}

/// Una pulsación.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyEvent {
    /// Qué significa la tecla.
    pub key: Key,
    /// Qué tecla física es, con los nombres de `KeyboardEvent.code` (`KeyA`, `Enter`…). Vacío si no se conoce.
    pub code: &'static str,
    /// Teclas pulsadas a la vez.
    pub modifiers: Modifiers,
    /// Se repite por mantenerla pulsada.
    pub repeat: bool,
}

/// Significado de una tecla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// Una que escribe, con ⇧ y la distribución del teclado ya aplicadas, pero no ⌘ ni ⌃.
    Char(char),
    /// Una tecla muerta, como `´`.
    Dead,
    /// Una con nombre, el de `KeyboardEvent.key`: `Enter`, `ArrowLeft`, `F5`, `Shift`…
    Named(&'static str),
}

/// Teclas modificadoras.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    /// ⇧
    pub shift: bool,
    /// ⌃
    pub control: bool,
    /// ⌥
    pub option: bool,
    /// ⌘
    pub command: bool,
}

/// Botón del ratón.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// El principal.
    Left,
    /// El secundario.
    Right,
    /// La rueda.
    Middle,
}

/// Forma del puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Cursor {
    /// Flecha.
    #[default]
    Arrow,
    /// Mano que señala, sobre los enlaces.
    Pointer,
    /// Barra para seleccionar texto.
    Text,
    /// Cruz.
    Crosshair,
    /// Mano abierta.
    Grab,
    /// Mano cerrada.
    Grabbing,
    /// Prohibido.
    NotAllowed,
    /// Cambiar el ancho.
    ResizeHorizontal,
    /// Cambiar el alto.
    ResizeVertical,
    /// Ninguno.
    Hidden,
}

/// Por qué no se puede abrir la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// AppKit solo funciona en el hilo principal.
    NotMainThread,
    /// Ya hay una ventana abierta en este proceso.
    AlreadyRunning,
    /// Este sistema no es macOS.
    Unsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::NotMainThread => "la ventana solo se puede abrir desde el hilo principal",
            Error::AlreadyRunning => "ya hay una ventana abierta",
            Error::Unsupported => "la ventana nativa solo existe en macOS; en otros sistemas usa `faro captura`",
        })
    }
}

impl std::error::Error for Error {}
