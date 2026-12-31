//! Lo que una pestaña tiene que ver con los `Worker`: los que han creado sus documentos y, si ella misma es uno, cómo empieza.

use std::rc::Rc;
use std::sync::Arc;

use faro_url::{Origin, Url};

use super::{Fresh, How, Place, Sandbox, Tree, Visit};
use crate::js;
use crate::mailbox::Mailbox;
use crate::network::{Answer, Network};
use crate::page::Options;
use crate::workers::{Inside, Launch, Mail};

/// Cuántas cosas del buzón se reparten seguidas antes de atender lo demás.
const MAX_MAIL: usize = 1000;

/// Lo que cambia cuando lo que se abre no es una pestaña, sino un `Worker`.
pub(crate) struct WorkerSetup {
    pub inside: Inside,
    pub hub: js::Hub,
    pub inbox: Arc<Mailbox<Mail>>,
    pub stack: usize,
    pub memory: usize,
}

impl Place {
    /// Es un «contexto seguro»: nadie ha podido leer ni cambiar por el camino ni su documento, que está en `url`, ni ninguno de los que lo rodean.
    pub fn is_secure(&self, url: &Url) -> bool {
        if let Some(inside) = &self.tree.inside {
            return inside.is_secure;
        }
        // El propio documento puede estar todavía abriéndose, y no tener aún su sitio en el marco.
        let mut parent = self.frame.parent.and_then(|id| self.tree.frame(id));
        let mut is_secure = is_safe(url, &self.origin);
        while let Some(frame) = parent {
            if let Some(living) = &*frame.living.borrow() {
                is_secure &= is_safe(&living.world.core.borrow().url, &living.world.place.origin);
            }
            parent = frame.parent.and_then(|id| self.tree.frame(id));
        }
        is_secure
    }
}

/// Un documento por sí solo. Los que no vienen de la red son tan seguros como quien los hizo.
fn is_safe(url: &Url, origin: &Origin) -> bool {
    match (url.scheme(), origin) {
        ("data", _) => false,
        ("about" | "blob", Origin::Tuple(..)) => {
            Url::parse(&origin.to_string()).is_ok_and(|url| faro_http::is_trustworthy(&url))
        }
        _ => faro_http::is_trustworthy(url),
    }
}

impl Tree {
    pub fn for_worker(network: Rc<dyn Network>, options: Options, setup: WorkerSetup) -> Rc<Tree> {
        Tree::build(network, options, Some(setup))
    }

    /// Prepara el documento vacío en el que se ejecuta un `Worker`.
    pub fn start_worker(self: &Rc<Tree>, launch: Launch) {
        self.top().name.replace(launch.name);
        self.start(Fresh {
            answer: Answer::local(launch.url, Some("text/html"), Vec::new()),
            origin: launch.origin,
            sandbox: Sandbox::default(),
            base: None,
            is_srcdoc: false,
            how: How::Replace,
            visit: Visit::Blank,
        });
        let living = self.top().living.borrow().clone();
        if let Some(living) = living {
            let mut core = living.world.core.borrow_mut();
            // Con la dirección de un `blob:` o de un `data:` no se puede pedir nada en nombre de nadie.
            let own = core.url.clone();
            let has_own = matches!(own.scheme(), "http" | "https" | "file");
            core.speak_for(if has_own { own } else { launch.page }, launch.top, launch.is_opaque);
        }
    }

    /// Ejecuta el guion del `Worker` o, si es un módulo, lo pide.
    pub fn run_worker_script(self: &Rc<Tree>, url: &str, script: Option<String>, is_module: bool) {
        let Some(living) = self.top().living.borrow().clone() else { return };
        self.enter(&living, |ctx, world| js::run_worker_script(ctx, world, url, script));
        if !is_module {
            js::get_worker_ready(self);
        }
    }

    /// Reparte lo que haya llegado de otros hilos.
    pub(super) fn receive_mail(self: &Rc<Tree>) {
        for _ in 0..MAX_MAIL {
            let Some(mail) = self.inbox.take() else { return };
            js::deliver(self, mail);
        }
    }

    /// Para los `Worker` de un documento que se va.
    pub fn stop_workers(&self, frame: u32) {
        let mut workers = self.workers.borrow_mut();
        let own: Vec<u32> = workers.iter().filter(|(_, worker)| worker.frame == frame).map(|(id, _)| *id).collect();
        let stopped: Vec<_> = own.iter().filter_map(|id| workers.remove(id)).collect();
        drop(workers);
        drop(stopped);
    }
}
