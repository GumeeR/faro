//! Variables que hay que buscar por su nombre: las globales, y las que un `with` o un `eval` impiden conocer de antemano.

use std::cell::{Ref, RefCell};
use std::rc::Rc;

use super::property::cached_slot;

use crate::code::{CacheKind, CacheState, Code, Declarations, NO_SHAPE, PropCache};
use crate::compiler::{BindingKind, Scope, ScopeKind};
use crate::env::{Env, Extra};
use crate::function::new_closure;
use crate::key::PropertyKey;
use crate::object::{Flags, Object, Property, PropertyDescriptor};
use crate::shape::Attrs;
use crate::{Context, JsResult, Realm, Value};

/// Dónde está una variable.
enum Place {
    /// Es una propiedad del objeto de un `with`.
    Object(Object),
    Slot(Env, u32),
    /// Importada: el ámbito del otro módulo y su hueco.
    Import(Env, u32),
    /// Creada por un `eval`: su puesto en la lista del ámbito.
    Dynamic(Env, usize),
    Global,
}

/// Entra en un ámbito.
pub(super) fn push_env(ctx: &Context, scope: &Rc<Scope>, parent: Option<Env>) -> Env {
    let slots = new_slots(scope);
    let extra = (scope.kind == ScopeKind::Function { dynamic: true }).then(|| Extra::Dynamic(RefCell::default()));
    Env::new(ctx.heap(), scope.clone(), parent, slots, extra)
}

/// Contenido inicial de los huecos de un ámbito.
pub(crate) fn new_slots(scope: &Scope) -> Vec<Value> {
    scope.vars.iter().map(|v| if v.starts_empty { Value::Empty } else { Value::Undefined }).collect()
}

/// Entra en un `with`.
pub(super) fn push_with(ctx: &mut Context, scope: &Rc<Scope>, parent: Option<Env>, object: &Value) -> JsResult<Env> {
    let object = object.to_object(ctx)?;
    Ok(Env::new(ctx.heap(), scope.clone(), parent, Vec::new(), Some(Extra::With(object))))
}

/// El error de usar una variable antes de su declaración.
#[cold]
pub(super) fn uninitialized(ctx: &mut Context, name: &str) -> Value {
    ctx.reference_error(format!("Cannot access '{name}' before initialization"))
}

#[cold]
pub(super) fn uninitialized_this(ctx: &mut Context) -> Value {
    ctx.reference_error(
        "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
    )
}

/// El error de un hueco vacío de un ámbito.
#[cold]
pub(super) fn uninitialized_slot(ctx: &mut Context, env: &Env, slot: usize) -> Value {
    match env.scope().vars.get(slot) {
        Some(var) if var.kind == BindingKind::DerivedThis => uninitialized_this(ctx),
        Some(var) => {
            let name = var.name.clone();
            uninitialized(ctx, &name)
        }
        None => ctx.reference_error("Cannot access variable before initialization"),
    }
}

#[cold]
pub(super) fn not_defined(ctx: &mut Context, key: &PropertyKey) -> Value {
    ctx.reference_error(format!("{key} is not defined"))
}

fn constant_assignment(ctx: &mut Context) -> Value {
    ctx.type_error("Assignment to constant variable.")
}

/// Lee una variable importada de otro módulo.
pub(super) fn get_import(ctx: &mut Context, env: &Env, index: usize) -> JsResult {
    let target = match env.extra() {
        Some(Extra::Imports(imports)) => imports.borrow().get(index).cloned(),
        _ => None,
    };
    let Some((module, slot)) = target else { return Err(ctx.reference_error("Import is not linked")) };
    let value = module.get(slot as usize);
    if !value.is_empty_marker() {
        return Ok(value);
    }
    // El error habla del nombre que tiene aquí, no en el otro módulo.
    let name = env.scope().imports.get(index).cloned().unwrap_or_default();
    Err(uninitialized(ctx, &name))
}

// ---------------------------------------------------------------------- variables con nombre

/// Busca una variable desde un ámbito hacia fuera. Con `skip_objects` no mira los objetos de los `with`.
fn resolve(ctx: &mut Context, env: Option<&Env>, key: &PropertyKey, skip_objects: bool) -> JsResult<Place> {
    let name = key.as_string().map(|text| text.to_std_string()).unwrap_or_default();
    let mut current = env.cloned();
    while let Some(env) = current {
        match env.extra() {
            Some(Extra::With(object)) if !skip_objects && object_has(ctx, object, key)? => {
                return Ok(Place::Object(object.clone()));
            }
            Some(Extra::Dynamic(vars)) => {
                if let Some(at) = vars.borrow().iter().position(|(k, _)| k == key) {
                    return Ok(Place::Dynamic(env.clone(), at));
                }
            }
            Some(Extra::Imports(imports)) => {
                let at = env.scope().imports.iter().position(|n| **n == name);
                if let Some((target, slot)) = at.and_then(|at| imports.borrow().get(at).cloned()) {
                    return Ok(Place::Import(target, slot));
                }
            }
            _ => {}
        }
        if let Some(slot) = env.scope().find(&name) {
            return Ok(Place::Slot(env.clone(), slot as u32));
        }
        current = env.parent().cloned();
    }
    Ok(Place::Global)
}

/// Verdadero si el objeto de un `with` tiene la variable y no la oculta con `Symbol.unscopables`.
fn object_has(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<bool> {
    if !object.has_property(ctx, key)? {
        return Ok(false);
    }
    let unscopables = ctx.names().symbol_unscopables.clone();
    match object.get(ctx, &unscopables)? {
        Value::Object(list) => Ok(!list.get(ctx, key)?.to_boolean()),
        _ => Ok(true),
    }
}

fn read(ctx: &mut Context, place: &Place, key: &PropertyKey) -> JsResult<Option<Value>> {
    let value = match place {
        Place::Object(object) => {
            // Entre encontrarla y leerla, un `Proxy` puede haberla hecho desaparecer.
            if !object.has_property(ctx, key)? {
                return Ok(None);
            }
            return object.get(ctx, key).map(Some);
        }
        Place::Slot(env, slot) | Place::Import(env, slot) => {
            let value = env.get(*slot as usize);
            if value.is_empty_marker() {
                return Err(uninitialized_slot(ctx, env, *slot as usize));
            }
            value
        }
        Place::Dynamic(env, at) => match env.extra() {
            Some(Extra::Dynamic(vars)) => vars.borrow().get(*at).map(|(_, value)| value.clone()).unwrap_or_default(),
            _ => Value::Undefined,
        },
        Place::Global => return global_value(ctx, key),
    };
    Ok(Some(value))
}

/// Lee una variable. Si no existe, da `undefined` a `typeof` y falla con los demás.
pub(super) fn get_name(ctx: &mut Context, env: Option<&Env>, key: &PropertyKey, is_typeof: bool) -> JsResult {
    let place = resolve(ctx, env, key, false)?;
    match read(ctx, &place, key)? {
        Some(value) => Ok(value),
        None if is_typeof => Ok(Value::Undefined),
        None => Err(not_defined(ctx, key)),
    }
}

/// Lee una función para llamarla. Si es una propiedad del objeto de un `with`, ese objeto es el `this`.
pub(super) fn get_name_this(ctx: &mut Context, env: Option<&Env>, key: &PropertyKey) -> JsResult<(Value, Value)> {
    let place = resolve(ctx, env, key, false)?;
    let this = match &place {
        Place::Object(object) => Value::Object(object.clone()),
        _ => Value::Undefined,
    };
    match read(ctx, &place, key)? {
        Some(value) => Ok((value, this)),
        None => Err(not_defined(ctx, key)),
    }
}

/// El objeto del `with` que tiene la variable, o `undefined` si está en otro sitio.
pub(super) fn resolve_name(ctx: &mut Context, env: Option<&Env>, key: &PropertyKey) -> JsResult {
    Ok(match resolve(ctx, env, key, false)? {
        Place::Object(object) => Value::Object(object),
        _ => Value::Undefined,
    })
}

/// Lee una variable que ya se ha resuelto.
pub(super) fn load_name(
    ctx: &mut Context,
    env: Option<&Env>,
    base: &Value,
    key: &PropertyKey,
    strict: bool,
) -> JsResult {
    let place = match base {
        Value::Object(object) => Place::Object(object.clone()),
        _ => resolve(ctx, env, key, true)?,
    };
    match read(ctx, &place, key)? {
        Some(value) => Ok(value),
        None if !strict && matches!(place, Place::Object(_)) => Ok(Value::Undefined),
        None => Err(not_defined(ctx, key)),
    }
}

/// Escribe en una variable que ya se ha resuelto.
pub(super) fn set_name(
    ctx: &mut Context,
    env: Option<&Env>,
    base: &Value,
    key: &PropertyKey,
    value: Value,
    strict: bool,
) -> JsResult<()> {
    if let Value::Object(object) = base {
        if !object.has_property(ctx, key)? && strict {
            return Err(not_defined(ctx, key));
        }
        return if object.try_set(ctx, key, value)? || !strict { Ok(()) } else { Err(object.readonly_error(ctx, key)) };
    }
    match resolve(ctx, env, key, true)? {
        Place::Slot(env, slot) => set_slot(ctx, &env, slot as usize, value, strict),
        Place::Dynamic(env, at) => {
            if let Some(Extra::Dynamic(vars)) = env.extra() {
                let old = vars.borrow_mut().get_mut(at).map(|(_, place)| std::mem::replace(place, value));
                drop(old);
            }
            Ok(())
        }
        Place::Import(..) => Err(constant_assignment(ctx)),
        Place::Object(_) | Place::Global => set_global_value(ctx, key, value, strict),
    }
}

fn set_slot(ctx: &mut Context, env: &Env, slot: usize, value: Value, strict: bool) -> JsResult<()> {
    if env.get(slot).is_empty_marker() {
        return Err(uninitialized_slot(ctx, env, slot));
    }
    match env.scope().vars.get(slot).map(|v| v.kind) {
        Some(BindingKind::Const) => Err(constant_assignment(ctx)),
        Some(BindingKind::FunctionName) if strict => Err(constant_assignment(ctx)),
        Some(BindingKind::FunctionName) => Ok(()),
        _ => {
            env.set(slot, value);
            Ok(())
        }
    }
}

/// `delete nombre`
pub(super) fn delete_name(ctx: &mut Context, env: Option<&Env>, key: &PropertyKey) -> JsResult<bool> {
    match resolve(ctx, env, key, false)? {
        Place::Object(object) => object.delete_property(ctx, key),
        Place::Slot(..) | Place::Import(..) => Ok(false),
        Place::Dynamic(env, at) => {
            if let Some(Extra::Dynamic(vars)) = env.extra() {
                let old = vars.borrow_mut().remove(at);
                drop(old);
            }
            Ok(true)
        }
        Place::Global => {
            let realm = ctx.realm();
            if realm.lexicals().borrow().slot(key).is_some() {
                return Ok(false);
            }
            realm.global().delete_property(ctx, key)
        }
    }
}

/// Escribe en la variable `var` de la función que contiene al `eval`, o en la global (anexo B).
pub(super) fn set_var(ctx: &mut Context, env: Option<&Env>, key: &PropertyKey, value: Value) -> JsResult<()> {
    if let Some(env) = var_env(env) {
        let name = key.as_string().map(|text| text.to_std_string()).unwrap_or_default();
        if let Some(slot) = env.scope().find_var(&name) {
            env.set(slot, value);
        } else if let Some(Extra::Dynamic(vars)) = env.extra() {
            put_dynamic(vars, key, Some(value));
        }
        return Ok(());
    }
    let realm = ctx.realm();
    if realm.lexicals().borrow().slot(key).is_some() || !can_declare(ctx, realm.global(), key)? {
        return Ok(());
    }
    realm.global().try_set(ctx, key, value).map(|_| ())
}

/// El ámbito donde van las variables `var` creadas desde aquí, si no es el global.
fn var_env(env: Option<&Env>) -> Option<Env> {
    let mut current = env.cloned();
    while let Some(env) = current {
        if matches!(env.scope().kind, ScopeKind::Function { .. } | ScopeKind::Module) {
            return Some(env);
        }
        current = env.parent().cloned();
    }
    None
}

/// Crea una variable dinámica o le cambia el valor. Sin valor, si ya existe no la toca.
fn put_dynamic(vars: &RefCell<Vec<(PropertyKey, Value)>>, key: &PropertyKey, value: Option<Value>) {
    let mut vars = vars.borrow_mut();
    let old = match (vars.iter_mut().find(|(k, _)| k == key), value) {
        (Some((_, place)), Some(value)) => Some(std::mem::replace(place, value)),
        (Some(_), None) => None,
        (None, value) => {
            vars.push((key.clone(), value.unwrap_or_default()));
            None
        }
    };
    drop(vars);
    drop(old);
}

// ---------------------------------------------------------------------- variables globales

/// Lee una variable global con su caché.
#[inline(always)]
pub(super) fn cached_global<'a>(ctx: &'a Context, cache: &PropCache) -> Option<Ref<'a, Value>> {
    let state = cache.state.get();
    let realm = ctx.current_realm();
    if state.kind == CacheKind::Lexical && state.epoch == u64::from(realm.id()) {
        let initialized = |(value, _): &'_ (Value, bool)| !value.is_empty_marker();
        return Ref::filter_map(realm.lexicals().borrow(), |all| {
            Some(&all.get(state.slot).filter(|v| initialized(v))?.0)
        })
        .ok();
    }
    cached_slot(realm.global(), cache)
}

/// Lee una variable global. `None` si no existe.
#[inline(never)]
pub(super) fn get_global(ctx: &mut Context, cache: &PropCache) -> JsResult<Option<Value>> {
    let realm = ctx.realm();
    let slot = realm.lexicals().borrow().slot(&cache.key);
    if let Some(slot) = slot {
        remember_lexical(cache, slot, &realm);
        return global_value(ctx, &cache.key);
    }
    let global = realm.global();
    if !global.has_any_flag(Flags::UNCACHEABLE)
        && let Some((at, attrs)) = global.find_own(&cache.key)
        && !attrs.is_accessor()
    {
        let shape = global.cacheable_shape_id();
        cache.state.set(CacheState { shape, slot: at as u32, hops: 0, epoch: 0, kind: CacheKind::Own });
    }
    global_value(ctx, &cache.key)
}

/// El puesto es de este mundo: un guion compartido puede ejecutarse en otro, y allí ser el de otra variable.
fn remember_lexical(cache: &PropCache, slot: u32, realm: &Realm) {
    cache.state.set(CacheState {
        shape: NO_SHAPE,
        slot,
        hops: 0,
        epoch: u64::from(realm.id()),
        kind: CacheKind::Lexical,
    });
}

fn global_value(ctx: &mut Context, key: &PropertyKey) -> JsResult<Option<Value>> {
    let realm = ctx.realm();
    let lexical = {
        let lexicals = realm.lexicals().borrow();
        lexicals.slot(key).and_then(|slot| lexicals.get(slot)).map(|(value, _)| value.clone())
    };
    match lexical {
        Some(Value::Empty) => Err(uninitialized(ctx, &key.to_string())),
        Some(value) => Ok(Some(value)),
        None => {
            let global = realm.global();
            if global.has_property(ctx, key)? { global.get(ctx, key).map(Some) } else { Ok(None) }
        }
    }
}

/// Escribe en una variable global.
#[inline(never)]
pub(super) fn set_global(ctx: &mut Context, cache: &PropCache, value: Value, strict: bool) -> JsResult<()> {
    let state = cache.state.get();
    let realm = ctx.current_realm();
    if state.kind == CacheKind::Lexical && state.epoch == u64::from(realm.id()) {
        let mut lexicals = realm.lexicals().borrow_mut();
        if let Some((old, false)) = lexicals.get(state.slot)
            && !old.is_empty_marker()
        {
            let old = lexicals.set(state.slot, value);
            drop(lexicals);
            drop(old);
            return Ok(());
        }
        drop(lexicals);
        return set_global_value(ctx, &cache.key, value, strict);
    }
    let slot = realm.lexicals().borrow().slot(&cache.key);
    if let Some(slot) = slot {
        remember_lexical(cache, slot, realm);
        return set_global_value(ctx, &cache.key, value, strict);
    }
    let global = realm.global().clone();
    if !global.has_any_flag(Flags::UNCACHEABLE)
        && let Some((at, attrs)) = global.find_own(&cache.key)
        && attrs.is_writable()
        && !attrs.is_accessor()
    {
        global.write_slot(at, value);
        return Ok(());
    }
    set_global_value(ctx, &cache.key, value, strict)
}

fn set_global_value(ctx: &mut Context, key: &PropertyKey, value: Value, strict: bool) -> JsResult<()> {
    let realm = ctx.realm();
    let slot = realm.lexicals().borrow().slot(key);
    if let Some(slot) = slot {
        let current = realm.lexicals().borrow().get(slot).map(|(value, is_const)| (value.is_empty_marker(), *is_const));
        return match current {
            Some((true, _)) => Err(uninitialized(ctx, &key.to_string())),
            Some((false, true)) => Err(constant_assignment(ctx)),
            _ => {
                let old = realm.lexicals().borrow_mut().set(slot, value);
                drop(old);
                Ok(())
            }
        };
    }
    let global = realm.global();
    if strict && !global.has_property(ctx, key)? {
        return Err(not_defined(ctx, key));
    }
    if global.try_set(ctx, key, value)? || !strict { Ok(()) } else { Err(global.readonly_error(ctx, key)) }
}

/// Da su primer valor a un `let`, `const` o `class` global.
pub(super) fn init_global(ctx: &mut Context, cache: &PropCache, value: Value) {
    let realm = ctx.current_realm();
    let mut lexicals = realm.lexicals().borrow_mut();
    let old = lexicals.slot(&cache.key).and_then(|slot| lexicals.set(slot, value));
    drop(lexicals);
    drop(old);
}

// ---------------------------------------------------------------------- declaraciones

/// Crea las variables de un guion o de un `eval`, después de comprobar que todas se pueden crear.
pub(super) fn declare(ctx: &mut Context, code: &Code, declarations: &Declarations, env: Option<&Env>) -> JsResult<()> {
    let target = if declarations.from_eval { var_env(env) } else { None };
    if let Some(target) = target {
        return declare_in_function(ctx, code, declarations, env, &target);
    }
    if declarations.from_eval {
        check_blocks(ctx, declarations, env, None)?;
    }
    declare_global(ctx, code, declarations, env)
}

fn already_declared(ctx: &mut Context, key: &PropertyKey) -> Value {
    ctx.syntax_error(format!("Identifier '{key}' has already been declared"))
}

/// Un `var` de un `eval` no puede atravesar un bloque que tenga un `let` con el mismo nombre.
fn check_blocks(ctx: &mut Context, declarations: &Declarations, env: Option<&Env>, stop: Option<&Env>) -> JsResult<()> {
    let mut current = env.cloned();
    while let Some(env) = current.filter(|env| !stop.is_some_and(|stop| stop.ptr_eq(env))) {
        for key in declarations.functions.iter().map(|(key, _)| key).chain(&declarations.vars) {
            let name = key.as_string().map(|text| text.to_std_string()).unwrap_or_default();
            let var = env.scope().find(&name).and_then(|slot| env.scope().vars.get(slot));
            if var.is_some_and(|v| v.kind != BindingKind::CatchParam) {
                return Err(already_declared(ctx, key));
            }
        }
        current = env.parent().cloned();
    }
    Ok(())
}

fn declare_in_function(
    ctx: &mut Context,
    code: &Code,
    declarations: &Declarations,
    env: Option<&Env>,
    target: &Env,
) -> JsResult<()> {
    check_blocks(ctx, declarations, env, Some(target))?;
    // Los `let` del cuerpo de la función están con sus `var`, pero para la norma son de un ámbito que va por dentro.
    for key in declarations.functions.iter().map(|(key, _)| key).chain(&declarations.vars) {
        let name = key.as_string().map(|text| text.to_std_string()).unwrap_or_default();
        if target.scope().find(&name).is_some_and(|slot| target.scope().vars[slot].kind.is_lexical()) {
            return Err(already_declared(ctx, key));
        }
    }
    let put = |key: &PropertyKey, value: Option<Value>| {
        let name = key.as_string().map(|text| text.to_std_string()).unwrap_or_default();
        match (target.scope().find_var(&name), target.extra()) {
            (Some(slot), _) => value.into_iter().for_each(|value| target.set(slot, value)),
            (None, Some(Extra::Dynamic(vars))) => put_dynamic(vars, key, value),
            // Un módulo es estricto, y el `eval` estricto no crea variables fuera.
            (None, _) => {}
        }
    };
    for (key, index) in &declarations.functions {
        let function = new_closure(ctx, &code.functions[*index as usize], env.cloned());
        put(key, Some(Value::Object(function)));
    }
    declarations.vars.iter().chain(&declarations.annex_b).for_each(|key| put(key, None));
    Ok(())
}

fn declare_global(ctx: &mut Context, code: &Code, declarations: &Declarations, env: Option<&Env>) -> JsResult<()> {
    let realm = ctx.realm();
    let global = realm.global();
    let is_lexical = |key: &PropertyKey| realm.lexicals().borrow().slot(key).is_some();
    for (key, _) in &declarations.lexicals {
        let own = global.own_property(ctx, key)?;
        if is_lexical(key) || own.is_some_and(|p| !p.attrs().is_configurable()) {
            return Err(already_declared(ctx, key));
        }
    }
    let functions = declarations.functions.iter().map(|(key, _)| key);
    if let Some(key) = functions.clone().chain(&declarations.vars).find(|key| is_lexical(key)) {
        return Err(already_declared(ctx, key));
    }
    for key in functions {
        let allowed = match global.own_property(ctx, key)? {
            None => global.is_extensible(ctx)?,
            Some(property) => {
                let attrs = property.attrs();
                let is_plain = matches!(property, Property::Data { .. });
                attrs.is_configurable() || (is_plain && attrs.is_writable() && attrs.is_enumerable())
            }
        };
        if !allowed {
            return Err(ctx.type_error(format!("Cannot redefine property: {key}")));
        }
    }
    for key in &declarations.vars {
        if !can_declare(ctx, global, key)? {
            return Err(ctx.type_error(format!("Cannot define global variable '{key}', object is not extensible")));
        }
    }
    for (key, is_const) in &declarations.lexicals {
        realm.lexicals().borrow_mut().declare(key.clone(), *is_const);
    }
    let attrs = Attrs::WRITABLE.with(Attrs::ENUMERABLE).with(Attrs::CONFIGURABLE.when(declarations.from_eval));
    for (key, index) in &declarations.functions {
        let function = Value::Object(new_closure(ctx, &code.functions[*index as usize], env.cloned()));
        let desc = match global.own_property(ctx, key)? {
            Some(property) if !property.attrs().is_configurable() => PropertyDescriptor::value(function),
            _ => PropertyDescriptor::data(function, attrs),
        };
        global.define_property_or_throw(ctx, key, desc)?;
    }
    let hoisted: Vec<PropertyKey> = declarations.annex_b.iter().filter(|key| !is_lexical(key)).cloned().collect();
    for key in declarations.vars.iter().chain(&hoisted) {
        if !global.has_own_property(ctx, key)? && global.is_extensible(ctx)? {
            global.define_property_or_throw(ctx, key, PropertyDescriptor::data(Value::Undefined, attrs))?;
        }
    }
    Ok(())
}

/// `CanDeclareGlobalVar`
fn can_declare(ctx: &mut Context, global: &Object, key: &PropertyKey) -> JsResult<bool> {
    Ok(global.has_own_property(ctx, key)? || global.is_extensible(ctx)?)
}
