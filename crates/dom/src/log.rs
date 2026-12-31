//! Registro de lo que cambia, para rehacer solo los estilos afectados y para avisar a `MutationObserver`.

use crate::document::Document;
use crate::name::Name;
use crate::namespace::Namespace;
use crate::node::NodeId;

/// Un cambio del árbol. Corresponde uno a uno con los `MutationRecord` de la norma, salvo [`Mutation::Shadow`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mutation {
    /// Han entrado o salido hijos de `parent`. Mover un nodo son dos cambios: sale de un sitio y entra en otro.
    Children {
        /// El nodo cuya lista de hijos ha cambiado.
        parent: NodeId,
        /// Los que han entrado, en orden. Con cada uno entra todo lo que cuelga de él.
        added: Vec<NodeId>,
        /// Los que han salido. Siguen vivos salvo que alguien los haya liberado después.
        removed: Vec<NodeId>,
        /// El hermano que quedó justo antes.
        previous: Option<NodeId>,
        /// El hermano que quedó justo después.
        next: Option<NodeId>,
    },
    /// Se ha puesto, cambiado o quitado un atributo, aunque sea con el mismo valor.
    Attribute {
        /// El elemento.
        element: NodeId,
        /// Espacio de nombres del atributo.
        namespace: Namespace,
        /// Nombre local del atributo.
        name: Name,
        /// Lo que valía. Nada si no existía.
        old: Option<String>,
    },
    /// Ha cambiado el texto de un nodo de texto, de un comentario o de una instrucción de proceso.
    Text {
        /// El nodo.
        node: NodeId,
        /// Lo que decía. Solo con [`Recording::WithOldText`].
        old: Option<String>,
    },
    /// Ha cambiado cómo se compone el árbol plano de `host`: se le ha puesto una raíz de sombra o se han repartido sus hijos entre las
    /// ranuras a mano. `MutationObserver` no lo cuenta, pero puede cambiar por completo lo que se dibuja.
    Shadow {
        /// El elemento que tiene la raíz de sombra.
        host: NodeId,
    },
}

/// Qué se anota.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Recording {
    /// Nada. Lo adecuado mientras nadie haya calculado aún nada a partir del documento.
    #[default]
    Off,
    /// Todos los cambios, sin guardar los textos anteriores: copiar un texto entero cada vez que crece saldría caro.
    Changes,
    /// Todo, también los textos anteriores. Hace falta si algún `MutationObserver` pide `characterDataOldValue`.
    WithOldText,
}

/// El registro es una sola lista. Quien la vacía ([`Document::take_mutations`]) reparte los cambios entre quienes los necesiten.
///
/// Para `MutationObserver` conviene vaciarla después de cada llamada de JavaScript que modifique el árbol: qué observadores se enteran
/// depende de los antecesores que tenga el nodo **en ese momento**.
impl Document {
    /// Empieza o deja de anotar los cambios. Lo ya anotado sigue ahí.
    pub fn set_recording(&mut self, recording: Recording) {
        self.recording = recording;
    }

    /// Qué se está anotando.
    pub fn recording(&self) -> Recording {
        self.recording
    }

    /// Los cambios anotados desde la última vez, en orden.
    pub fn take_mutations(&mut self) -> Vec<Mutation> {
        std::mem::take(&mut self.log)
    }

    /// Los cambios anotados, sin vaciar la lista.
    pub fn mutations(&self) -> &[Mutation] {
        &self.log
    }

    /// Anota un cambio. `describe` solo se llama si alguien lo va a leer.
    pub(crate) fn record(&mut self, describe: impl FnOnce() -> Mutation) {
        if self.recording != Recording::Off {
            self.log.push(describe());
        }
    }
}
