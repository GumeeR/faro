//! Ejecutar un grafo de módulos: primero las dependencias, y los que esperan por un `await` sin detener a los demás.

use super::{Body, Module, Status};
use crate::builtins::promise;
use crate::object::Object;
use crate::vm::Frame;
use crate::{Context, JsResult, Value};

impl Module {
    /// Enlaza el módulo, si no lo estaba, y lo ejecuta junto con todo de lo que depende. Un módulo solo se ejecuta una vez,
    /// aunque se pida varias. Devuelve una promesa que se cumple al terminar, o se rechaza con el error que haya habido.
    pub fn evaluate(&self, ctx: &mut Context) -> Object {
        if let Err(error) = self.link(ctx) {
            let failed = promise::new_pending(ctx);
            promise::reject(ctx, &failed, error);
            return failed;
        }
        let root = match self.0.status.get() {
            Status::EvaluatingAsync | Status::Evaluated => self.root(),
            _ => self.clone(),
        };
        if let Some(promise) = &*root.0.promise.borrow() {
            return promise.clone();
        }
        let promise = promise::new_pending(ctx);
        *root.0.promise.borrow_mut() = Some(promise.clone());
        let mut stack = Vec::new();
        match root.evaluate_inner(ctx, &mut stack, &mut 0) {
            Err(error) => {
                for module in stack {
                    module.0.status.set(Status::Evaluated);
                    module.fail(&error);
                    *module.0.cycle_root.borrow_mut() = Some(module.clone());
                }
                promise::reject(ctx, &promise, error);
            }
            // Ha terminado ya, sea ahora o porque otro módulo lo había ejecutado antes.
            Ok(()) if root.0.status.get() == Status::Evaluated => promise::fulfill(ctx, &promise, Value::Undefined),
            Ok(()) => {}
        }
        promise
    }

    fn root(&self) -> Module {
        self.0.cycle_root.borrow().clone().unwrap_or_else(|| self.clone())
    }

    fn failure(&self) -> Option<Value> {
        self.0.error.borrow().clone()
    }

    fn fail(&self, error: &Value) {
        let old = self.0.error.replace(Some(error.clone()));
        drop(old);
    }

    fn has_await(&self) -> bool {
        self.info().is_some_and(|info| info.code.is_async)
    }

    fn evaluate_inner(&self, ctx: &mut Context, stack: &mut Vec<Module>, index: &mut u32) -> JsResult<()> {
        match self.0.status.get() {
            Status::EvaluatingAsync | Status::Evaluated => return self.failure().map_or(Ok(()), Err),
            Status::Evaluating => return Ok(()),
            _ => {}
        }
        ctx.check_native_stack()?;
        self.0.status.set(Status::Evaluating);
        self.0.dfs.set((*index, *index));
        *index += 1;
        stack.push(self.clone());
        for dependency in self.dependencies() {
            dependency.evaluate_inner(ctx, stack, index)?;
            let dependency = if dependency.0.status.get() == Status::Evaluating {
                self.reach(&dependency);
                dependency
            } else {
                let root = dependency.root();
                if let Some(error) = root.failure() {
                    return Err(error);
                }
                root
            };
            if dependency.0.async_order.get() > 0 && dependency.0.status.get() != Status::Evaluated {
                self.0.pending.set(self.0.pending.get() + 1);
                dependency.0.waiting_parents.borrow_mut().push(self.clone());
            }
        }
        if self.0.pending.get() > 0 || self.has_await() {
            let realm = ctx.realm();
            let order = {
                let mut modules = realm.inner().modules.borrow_mut();
                modules.async_count += 1;
                modules.async_count
            };
            self.0.async_order.set(order);
            if self.0.pending.get() == 0 {
                self.start(ctx);
            }
        } else {
            self.execute(ctx)?;
        }
        let (own, lowest) = self.0.dfs.get();
        if own == lowest {
            while let Some(module) = stack.pop() {
                let is_waiting = module.0.async_order.get() > 0;
                module.0.status.set(if is_waiting { Status::EvaluatingAsync } else { Status::Evaluated });
                *module.0.cycle_root.borrow_mut() = Some(self.clone());
                if module.ptr_eq(self) {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Ejecuta su código. Si tiene `await`, lo que devuelve es la promesa de que termine.
    fn execute(&self, ctx: &mut Context) -> JsResult {
        match &self.0.body {
            Body::Script(info, _) => {
                let frame = Frame::module(ctx, info.code.clone(), self.0.env.clone());
                ctx.run_frame(frame)
            }
            Body::Json => Ok(Value::Undefined),
        }
    }

    /// `ExecuteAsyncModule`
    fn start(&self, ctx: &mut Context) {
        let (module, realm) = (self.clone(), ctx.realm());
        match self.execute(ctx) {
            Ok(Value::Object(promise)) => promise::on_settled(ctx, &promise, move |ctx, result| {
                ctx.in_realm(&realm, |ctx| match result {
                    Ok(_) => module.finished(ctx),
                    Err(error) => module.rejected(ctx, &error),
                });
                Ok(())
            }),
            Ok(_) => module.finished(ctx),
            Err(error) => module.rejected(ctx, &error),
        }
    }

    /// `AsyncModuleExecutionFulfilled`: pone en marcha a los que solo esperaban por él.
    fn finished(&self, ctx: &mut Context) {
        if self.0.status.get() == Status::Evaluated {
            return;
        }
        self.settle(ctx, Ok(()));
        let mut ready = Vec::new();
        self.gather_ready(&mut ready);
        ready.sort_by_key(|module| module.0.async_order.get());
        for module in ready {
            if module.0.status.get() == Status::Evaluated {
                continue;
            }
            if module.has_await() {
                module.start(ctx);
                continue;
            }
            match module.execute(ctx) {
                Ok(_) => module.settle(ctx, Ok(())),
                Err(error) => module.rejected(ctx, &error),
            }
        }
    }

    /// `AsyncModuleExecutionRejected`: el error llega a todos los que dependen de él.
    fn rejected(&self, ctx: &mut Context, error: &Value) {
        let mut pending = vec![self.clone()];
        while let Some(module) = pending.pop() {
            if module.0.status.get() == Status::Evaluated {
                continue;
            }
            module.fail(error);
            module.settle(ctx, Err(error.clone()));
            pending.extend(module.0.waiting_parents.borrow().iter().cloned());
        }
    }

    fn settle(&self, ctx: &mut Context, result: JsResult<()>) {
        self.0.status.set(Status::Evaluated);
        let promise = self.0.promise.borrow().clone();
        if let Some(promise) = promise {
            match result {
                Ok(()) => promise::fulfill(ctx, &promise, Value::Undefined),
                Err(error) => promise::reject(ctx, &promise, error),
            }
        }
    }

    /// `GatherAvailableAncestors`
    fn gather_ready(&self, ready: &mut Vec<Module>) {
        let mut pending = vec![self.clone()];
        while let Some(module) = pending.pop() {
            for parent in &*module.0.waiting_parents.borrow() {
                if ready.iter().any(|other| other.ptr_eq(parent)) || parent.root().failure().is_some() {
                    continue;
                }
                parent.0.pending.set(parent.0.pending.get().saturating_sub(1));
                if parent.0.pending.get() == 0 {
                    ready.push(parent.clone());
                    if !parent.has_await() {
                        pending.push(parent.clone());
                    }
                }
            }
        }
    }
}
