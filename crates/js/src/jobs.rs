//! La cola de microtareas y lo que la norma manda hacer cuando se vacía.
//!
//! El motor nunca la atiende por su cuenta: decide el anfitrión, con [`Context::run_jobs`]. Un navegador lo hace después de cada
//! guion y de cada suceso.

use faro_base::hash::HashMap;
use std::collections::VecDeque;

use crate::builtins::{promise, weak};
use crate::memory::Reservation;
use crate::object::Object;
use crate::realm::Realm;
use crate::{Context, JsResult, Value};

/// Lo que se hace en una microtarea.
pub(crate) enum Job {
    /// Se ha cumplido o rechazado una promesa que alguien esperaba.
    Reaction(promise::Reaction, Result<Value, Value>),
    /// Se ha cumplido una promesa con un objeto que tiene `then`: hay que llamarlo.
    Thenable { promise: Object, thenable: Object, then: Object },
    /// `queueMicrotask`
    Callback(Object),
    /// Del anfitrión.
    Native(Box<dyn FnOnce(&mut Context) -> JsResult<()>>),
}

/// Trabajo pendiente de un contexto.
#[derive(Default)]
pub(crate) struct Jobs {
    /// Cada una con el mundo en el que se pidió, que es en el que se hace.
    queue: VecDeque<(Job, Realm, Reservation)>,
    is_running: bool,
    /// La promesa que se resolverá con lo que devuelva la función de `then` en marcha. Es para las trazas.
    pub(crate) settling: Option<Object>,
    /// Lo que se ha leído de un `WeakRef`: no puede desaparecer hasta que termine la tarea en marcha.
    kept: HashMap<usize, Value>,
    /// Promesas rechazadas de las que nadie se ha hecho cargo todavía.
    rejected: Vec<(Object, Realm)>,
    /// Promesas de las que ya se había avisado y que ahora sí atiende alguien.
    handled_late: Vec<Object>,
}

impl Jobs {
    pub(crate) fn push(&mut self, job: Job, realm: Realm) {
        self.queue.push_back((job, realm, Reservation::new(size_of::<Job>())));
    }

    /// Mantiene vivo un valor hasta que acabe la tarea.
    pub(crate) fn keep(&mut self, value: &Value) {
        let address = match value {
            Value::Object(object) => object.address(),
            Value::Symbol(symbol) => symbol.address(),
            _ => return,
        };
        self.kept.entry(address).or_insert_with(|| value.clone());
    }

    /// Verdadero si queda algo por hacer en ese mundo.
    pub(crate) fn mentions(&self, realm: &Realm) -> bool {
        let mut realms = self.queue.iter().map(|(_, own, _)| own).chain(self.rejected.iter().map(|(_, own)| own));
        realms.any(|own| own.ptr_eq(realm))
    }

    pub(crate) fn note_rejection(&mut self, promise: &Object, realm: Realm) {
        self.rejected.push((promise.clone(), realm));
    }

    /// Alguien empieza a atender una promesa que ya estaba rechazada. `was_reported` dice si ya se había avisado.
    pub(crate) fn note_handled(&mut self, promise: &Object, was_reported: bool) {
        if was_reported {
            self.handled_late.push(promise.clone());
        } else {
            self.rejected.retain(|(other, _)| other != promise);
        }
    }
}

impl Context {
    /// Ejecuta las microtareas pendientes, y las que vayan surgiendo, hasta que no quede ninguna. Después avisa al anfitrión
    /// de las promesas rechazadas que nadie atiende.
    ///
    /// Si ya se están ejecutando (porque una de ellas ha llamado al anfitrión), no hace nada.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// ctx.eval("let log = []; Promise.resolve(1).then(v => log.push(v)); log.push(0)").unwrap();
    /// ctx.run_jobs();
    /// assert_eq!(ctx.eval("log.join()").unwrap().to_std_string(&mut ctx).unwrap(), "0,1");
    /// ```
    pub fn run_jobs(&mut self) {
        if self.jobs.is_running || !self.frames.is_empty() {
            return;
        }
        self.jobs.is_running = true;
        self.is_stopping = false;
        loop {
            while let Some((job, realm, _)) = self.jobs.queue.pop_front() {
                let result = self.in_realm(&realm, |ctx| ctx.run_job(job));
                // Una microtarea puede guardarse el error de que la hayan parado, así que hay que preguntarlo.
                if self.is_stopping {
                    self.jobs.is_running = false;
                    return;
                }
                if let Err(error) = result {
                    self.in_realm(&realm, |ctx| ctx.host().uncaught_error(ctx, &error));
                }
            }
            self.jobs.kept.clear();
            weak::queue_finalizers(self);
            self.report_rejections();
            if self.jobs.queue.is_empty() {
                break;
            }
        }
        self.jobs.is_running = false;
        self.collect_if_due();
    }

    fn run_job(&mut self, job: Job) -> JsResult<()> {
        match job {
            Job::Reaction(reaction, result) => promise::react(self, reaction, result),
            Job::Thenable { promise, thenable, then } => promise::follow(self, &promise, &thenable, &then),
            Job::Callback(callback) => callback.call(self, &Value::Undefined, &[]).map(drop),
            Job::Native(job) => job(self),
        }
    }

    fn report_rejections(&mut self) {
        for (promise, realm) in std::mem::take(&mut self.jobs.rejected) {
            let Some(reason) = promise::take_unhandled(&promise) else { continue };
            self.in_realm(&realm, |ctx| ctx.host().unhandled_rejection(ctx, &promise, &reason));
        }
        for promise in std::mem::take(&mut self.jobs.handled_late) {
            self.host().rejection_handled(self, &promise);
        }
    }

    /// Verdadero si queda alguna microtarea.
    pub fn has_jobs(&self) -> bool {
        !self.jobs.queue.is_empty()
    }

    /// Añade una microtarea escrita en Rust. Si devuelve un error, se trata como uno que nadie ha capturado.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// ctx.queue_job(|ctx| ctx.eval("globalThis.done = true").map(drop));
    /// ctx.run_jobs();
    /// assert!(ctx.eval("done").unwrap().to_boolean());
    /// ```
    pub fn queue_job(&mut self, job: impl FnOnce(&mut Context) -> JsResult<()> + 'static) {
        let realm = self.realm();
        self.jobs.push(Job::Native(Box::new(job)), realm);
    }
}
