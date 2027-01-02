//! Lo que una página pide a quien la enseña.

/// Un aviso que para la página hasta que se contesta.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Dialog {
    /// `alert`.
    Alert(String),
    /// `confirm`.
    Confirm(String),
    /// `prompt`: la pregunta y lo que viene ya escrito.
    Prompt(String, String),
}

/// Lo que se contesta.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DialogReply {
    /// Aceptar, con lo escrito si era una pregunta.
    Accept(String),
    /// Cancelar.
    Cancel,
}

/// Dónde guarda una página lo suyo.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StorageArea {
    /// `localStorage`: para siempre y para todas las pestañas.
    Local,
    /// `sessionStorage`: mientras viva la pestaña.
    Session,
}

/// Quien enseña una página. Sin nadie, los avisos van a la consola y no se guarda nada.
pub trait Embedder {
    /// Enseña un aviso y espera la respuesta.
    fn ask(&self, dialog: Dialog) -> DialogReply;

    /// Lo guardado por las páginas de un origen.
    fn load_storage(&self, origin: &str, area: StorageArea) -> Vec<(String, String)>;

    /// Lo que hay que guardar, entero.
    fn save_storage(&self, origin: &str, area: StorageArea, items: Vec<(String, String)>);

    /// La persona ha pedido irse de aquí o cerrar la pestaña y está esperando: se le corta el guion que esté en marcha si no termina ya.
    fn is_waiting(&self) -> bool {
        false
    }

    /// Una página quiere dejar un texto en el portapapeles, justo después de que la persona haga algo en ella.
    fn copy(&self, _text: &str) {}

    /// Si se le concede a un origen que lo suyo no se borre para hacer sitio a otros, cuando lo pide con `navigator.storage.persist()`.
    fn may_persist(&self, _origin: &str) -> bool {
        false
    }
}
