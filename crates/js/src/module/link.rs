//! Enlazar: decidir a qué variable de qué módulo se refiere cada nombre importado.

use super::{Module, Status};
use crate::compiler::{ExportSource, ImportedName};
use crate::env::{Env, Extra};
use crate::function::new_closure;
use crate::object::{Export, Object, fill_namespace, new_namespace};
use crate::{Context, JsResult, JsString, Value};

/// A qué lleva un nombre exportado.
enum Resolution {
    /// Una variable de un módulo.
    Binding(Module, u32),
    /// Todo un módulo: `export * as nombre from`.
    Namespace(Module),
    NotFound,
    /// Dos `export *` lo ofrecen y no es lo mismo.
    Ambiguous,
}

impl Resolution {
    fn is_same(&self, other: &Resolution) -> bool {
        match (self, other) {
            (Resolution::Binding(a, x), Resolution::Binding(b, y)) => a.ptr_eq(b) && x == y,
            (Resolution::Namespace(a), Resolution::Namespace(b)) => a.ptr_eq(b),
            _ => false,
        }
    }
}

impl Module {
    /// `ResolveExport`. `visited` evita dar vueltas entre módulos que se reexportan unos a otros.
    fn resolve_export(&self, name: &JsString, visited: &mut Vec<(Module, JsString)>) -> Resolution {
        if visited.iter().any(|(module, seen)| module.ptr_eq(self) && seen == name) {
            return Resolution::NotFound;
        }
        visited.push((self.clone(), name.clone()));
        let Some(info) = self.info() else {
            return if *name == JsString::new("default") {
                Resolution::Binding(self.clone(), 0)
            } else {
                Resolution::NotFound
            };
        };
        if let Some((_, source)) = info.exports.iter().find(|(exported, _)| exported == name) {
            return match source {
                ExportSource::Local(slot) => Resolution::Binding(self.clone(), *slot),
                ExportSource::Indirect(request, ImportedName::Namespace) => {
                    Resolution::Namespace(self.dependency(*request))
                }
                ExportSource::Indirect(request, ImportedName::Named(inner)) => {
                    self.dependency(*request).resolve_export(inner, visited)
                }
            };
        }
        // `export *` no incluye lo que se exporta por defecto.
        if *name == JsString::new("default") {
            return Resolution::NotFound;
        }
        let mut found = Resolution::NotFound;
        for &request in &info.stars {
            match self.dependency(request).resolve_export(name, visited) {
                Resolution::Ambiguous => return Resolution::Ambiguous,
                Resolution::NotFound => {}
                other if matches!(found, Resolution::NotFound) => found = other,
                other if found.is_same(&other) => {}
                _ => return Resolution::Ambiguous,
            }
        }
        found
    }

    /// `GetExportedNames`
    fn exported_names(&self, visited: &mut Vec<Module>, names: &mut Vec<JsString>) {
        if visited.iter().any(|module| module.ptr_eq(self)) {
            return;
        }
        visited.push(self.clone());
        let Some(info) = self.info() else { return names.push(JsString::new("default")) };
        let is_root = visited.len() == 1;
        let own =
            info.exports.iter().map(|(name, _)| name).filter(|name| is_root || **name != JsString::new("default"));
        for name in own {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        for &request in &info.stars {
            self.dependency(request).exported_names(visited, names);
        }
    }

    /// El objeto con todo lo que exporta.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si los módulos anidan demasiado.
    pub fn namespace(&self, ctx: &mut Context) -> JsResult<Object> {
        if let Some(object) = &*self.0.namespace.borrow() {
            return Ok(object.clone());
        }
        ctx.check_native_stack()?;
        let mut names = Vec::new();
        self.exported_names(&mut Vec::new(), &mut names);
        let object = new_namespace(ctx);
        *self.0.namespace.borrow_mut() = Some(object.clone());
        let mut exports = Vec::with_capacity(names.len());
        for name in names {
            let export = match self.resolve_export(&name, &mut Vec::new()) {
                Resolution::Binding(module, slot) => Export::Binding(module.0.env.clone(), slot),
                Resolution::Namespace(module) => Export::Namespace(module.namespace(ctx)?),
                Resolution::NotFound | Resolution::Ambiguous => continue,
            };
            exports.push((ctx.heap().key(&name), export));
        }
        fill_namespace(&object, exports);
        Ok(object)
    }

    /// `Link`: enlaza el módulo y todo de lo que depende.
    pub(super) fn link(&self, ctx: &mut Context) -> JsResult<()> {
        let mut stack = Vec::new();
        let result = self.link_inner(ctx, &mut stack, &mut 0);
        if result.is_err() {
            stack.iter().for_each(|module: &Module| module.0.status.set(Status::Unlinked));
        }
        result
    }

    fn link_inner(&self, ctx: &mut Context, stack: &mut Vec<Module>, index: &mut u32) -> JsResult<()> {
        if self.0.status.get() != Status::Unlinked {
            return Ok(());
        }
        ctx.check_native_stack()?;
        self.0.status.set(Status::Linking);
        self.0.dfs.set((*index, *index));
        *index += 1;
        stack.push(self.clone());
        for dependency in self.dependencies() {
            dependency.link_inner(ctx, stack, index)?;
            if dependency.0.status.get() == Status::Linking {
                self.reach(&dependency);
            }
        }
        self.bind(ctx)?;
        let (own, lowest) = self.0.dfs.get();
        if own == lowest {
            while let Some(module) = stack.pop() {
                module.0.status.set(Status::Linked);
                if module.ptr_eq(self) {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Apunta que desde aquí se llega a un módulo que aún está en la pila: los dos forman un ciclo.
    pub(super) fn reach(&self, other: &Module) {
        let (own, lowest) = self.0.dfs.get();
        self.0.dfs.set((own, lowest.min(other.0.dfs.get().1)));
    }

    /// `InitializeEnvironment`: enlaza sus importaciones y crea sus funciones.
    fn bind(&self, ctx: &mut Context) -> JsResult<()> {
        let Some(info) = self.info() else { return Ok(()) };
        for (name, source) in &info.exports {
            if let ExportSource::Indirect(request, ImportedName::Named(imported)) = source {
                let resolution = self.resolve_export(name, &mut Vec::new());
                self.check(ctx, &resolution, *request, imported)?;
            }
        }
        let mut imports: Vec<(Env, u32)> = Vec::with_capacity(info.imports.len());
        for (request, name) in &info.imports {
            let module = self.dependency(*request);
            let resolution = match name {
                ImportedName::Namespace => Resolution::Namespace(module),
                ImportedName::Named(name) => {
                    let resolution = module.resolve_export(name, &mut Vec::new());
                    self.check(ctx, &resolution, *request, name)?;
                    resolution
                }
            };
            match resolution {
                Resolution::Binding(module, slot) => imports.push((module.0.env.clone(), slot)),
                Resolution::Namespace(module) => {
                    let namespace = module.namespace(ctx)?;
                    imports.push((ctx.single_env(Value::Object(namespace)), 0));
                }
                Resolution::NotFound | Resolution::Ambiguous => unreachable!("se acaba de comprobar"),
            }
        }
        if let Some(Extra::Imports(slots)) = self.0.env.extra() {
            let old = slots.replace(imports);
            drop(old);
        }
        for &(slot, function) in &info.functions {
            let template = &info.code.functions[function as usize];
            let function = new_closure(ctx, template, Some(self.0.env.clone()));
            self.0.env.set(slot as usize, Value::Object(function));
        }
        Ok(())
    }

    /// El error de importar algo que el otro módulo no ofrece.
    fn check(&self, ctx: &mut Context, resolution: &Resolution, request: usize, name: &JsString) -> JsResult<()> {
        let specifier = &self.requests()[request].specifier;
        match resolution {
            Resolution::Binding(..) | Resolution::Namespace(_) => Ok(()),
            Resolution::NotFound => Err(ctx
                .syntax_error(format!("The requested module '{specifier}' does not provide an export named '{name}'"))),
            Resolution::Ambiguous => Err(ctx.syntax_error(format!(
                "The requested module '{specifier}' contains conflicting star exports for name '{name}'"
            ))),
        }
    }
}
