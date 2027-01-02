//! Creación de objetos, arrays, clases y lo demás que se escribe con sintaxis propia.

use std::rc::Rc;

use super::iterate;
use super::registers::take;
use crate::code::{Code, Literal, MethodKind, Reg, TaggedTemplate, Template};
use crate::describe::function_name;
use crate::env::Env;
use crate::function::{Forward, NativeCode, NativeFunction, new_closure};
use crate::key::PropertyKey;
use crate::object::{
    Dense, Flags, Kind, Object, Property, Slot, new_prototype, new_sloppy_arguments, new_strict_arguments,
};
use crate::shape::{Attrs, Integrity};
use crate::string::StringBuilder;
use crate::symbol::SymbolKind;
use crate::{Context, JsResult, JsString, Symbol, Value};

/// Objeto literal cuyas claves se conocen de antemano. Los valores se sacan de sus registros.
pub(super) fn new_literal(ctx: &mut Context, literal: &Literal, values: &mut [Value]) -> Object {
    let realm = ctx.current_realm();
    let proto = &realm.intrinsics().object_prototype;
    let mut known = literal.shape.borrow_mut();
    // La forma que se recuerda es de un solo mundo, y un guion compartido se ejecuta en varios.
    let shape = match &*known {
        Some((owner, shape)) if *owner == realm.id() => shape,
        _ => &known.insert((realm.id(), proto.root_shape().literal(ctx.heap(), &literal.keys))).1,
    };
    Object::plain(ctx.heap(), shape, proto, values.iter_mut().map(|value| Slot::Data(take(value))))
}

/// Array con lo que hay en unos registros, que se llevan de allí.
pub(super) fn new_array(ctx: &mut Context, values: &mut [Value]) -> Object {
    ctx.new_array_of(values.iter_mut().map(take))
}

/// `{...source}`
pub(super) fn copy_properties(ctx: &mut Context, target: &Value, source: &Value, excluded: &[Value]) -> JsResult<()> {
    ctx.tick()?;
    let Value::Object(target) = target else { return Ok(()) };
    if source.is_nullish() {
        return Ok(());
    }
    let source = source.to_object(ctx)?;
    let mut skip = Vec::with_capacity(excluded.len());
    for key in excluded {
        skip.push(key.to_property_key(ctx)?);
    }
    let receiver = Value::Object(source.clone());
    for key in source.own_keys(ctx)? {
        if skip.contains(&key) {
            continue;
        }
        if source.own_property(ctx, &key)?.is_some_and(|p| p.attrs().is_enumerable()) {
            let value = source.get_for(ctx, &key, &receiver)?;
            target.create_data_property_or_throw(ctx, &key, value)?;
        }
    }
    Ok(())
}

/// `{__proto__: value}`: lo que no es un objeto ni `null` se ignora.
pub(super) fn set_literal_proto(target: &Value, value: &Value) {
    let Value::Object(target) = target else { return };
    match value {
        Value::Object(proto) => target.set_raw_proto(Some(proto.clone())),
        Value::Null => target.set_raw_proto(None),
        _ => {}
    }
}

/// Une textos ya convertidos.
pub(super) fn concat(ctx: &mut Context, pieces: &[Value]) -> JsResult {
    let mut builder = StringBuilder::new();
    let mut whole: Option<JsString> = None;
    // Si algún trozo es largo, se encadenan sin copiar; si todos son cortos, copiarlos es más barato.
    let is_long = pieces.iter().any(|p| p.as_string().is_some_and(|text| text.len() > 256));
    for text in pieces.iter().filter_map(Value::as_string) {
        if is_long {
            whole = Some(match whole {
                None => text.clone(),
                Some(so_far) => so_far.concat(text).ok_or_else(|| ctx.string_too_long())?,
            });
        } else {
            builder.push_js(text);
        }
    }
    if let Some(whole) = whole {
        return Ok(Value::String(whole));
    }
    ctx.finish_string(builder).map(Value::String)
}

/// Primer argumento de una plantilla etiquetada. La norma pide que sea siempre el mismo objeto para el mismo sitio.
pub(super) fn template_object(ctx: &mut Context, template: &Rc<TaggedTemplate>) -> Object {
    let realm = ctx.realm();
    if let Some(object) = realm.inner().templates.borrow().get(template) {
        return object;
    }
    let raw: Vec<Value> = template.raw.iter().map(Value::from).collect();
    let cooked = template.cooked.iter().map(|text| text.clone().map_or(Value::Undefined, Value::String)).collect();
    let raw = ctx.new_array(raw);
    raw.close(Integrity::Frozen);
    let object = ctx.new_array(cooked);
    object.put_own(&ctx.names().raw, Property::data(raw, Attrs::NONE));
    object.close(Integrity::Frozen);
    realm.inner().templates.borrow_mut().insert(template, object.clone());
    object
}

/// Símbolo con el que se guardan los valores de un nombre privado.
pub(super) fn private_name(name: &Value) -> Value {
    match name {
        // Lo ha hecho el compilador: es el mismo para todos los que ejecuten esta clase.
        Value::Symbol(_) => name.clone(),
        _ => Value::Symbol(Symbol::with_kind(name.as_string().cloned(), SymbolKind::Private)),
    }
}

/// Pone nombre a una función cuya clave se ha calculado.
pub(super) fn set_function_name(ctx: &mut Context, func: &Value, key: &Value, kind: MethodKind) -> JsResult<()> {
    let Value::Object(func) = func else { return Ok(()) };
    let key = key.to_property_key(ctx)?;
    let name = key.function_name();
    let prefix = match kind {
        MethodKind::ObjectGetter | MethodKind::ClassGetter => "get ",
        MethodKind::ObjectSetter | MethodKind::ClassSetter => "set ",
        MethodKind::ObjectMethod | MethodKind::ClassMethod => "",
    };
    let name = JsString::new(prefix).concat(&name).unwrap_or(name);
    let name_key = ctx.names().name.clone();
    // Una clase puede tener ya un `static name`, que manda.
    let is_unnamed = matches!(func.own(&name_key), Some(Property::Data { value: Value::String(text), attrs })
        if text.is_empty() && attrs == Attrs::READONLY);
    if is_unnamed {
        func.put_own(&name_key, Property::data(name, Attrs::READONLY));
    }
    Ok(())
}

/// Dice en qué objeto está definido un método que se acaba de crear.
pub(super) fn set_home(func: &Object, home: &Object) {
    if let Kind::Closure(closure) = &*func.kind() {
        let is_first = closure.home.set(home.clone()).is_ok();
        debug_assert!(is_first);
    }
}

/// La función que crea los campos de las instancias de una clase, o `undefined`.
pub(super) fn field_initializer(class: &Value) -> Value {
    match class {
        Value::Object(class) => {
            let fields = class.existing_rare().and_then(|rare| rare.borrow().fields.clone());
            fields.map_or(Value::Undefined, Value::Object)
        }
        _ => Value::Undefined,
    }
}

/// Crea el constructor y el prototipo de una clase. Sin `extends`, `parent` es `None`.
pub(super) fn new_class(
    ctx: &mut Context,
    template: &Rc<Template>,
    env: Option<Env>,
    parent: Option<&Value>,
) -> JsResult<(Object, Object)> {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    let (constructor_parent, prototype_parent) = match parent {
        None => (None, Some(intrinsics.object_prototype.clone())),
        Some(Value::Null) => (None, None),
        Some(Value::Object(class)) if class.is_constructor() => {
            let key = ctx.names().prototype.clone();
            let proto = match class.get(ctx, &key)? {
                Value::Object(proto) => Some(proto),
                Value::Null => None,
                other => {
                    let what = ctx.describe(&other);
                    return Err(
                        ctx.type_error(format!("Class extends value does not have valid prototype property {what}"))
                    );
                }
            };
            (Some(class.clone()), proto)
        }
        Some(other) => {
            let what = ctx.describe(other);
            return Err(ctx.type_error(format!("Class extends value {what} is not a constructor or null")));
        }
    };
    let prototype = new_prototype(ctx.heap(), prototype_parent);
    let class = new_closure(ctx, template, env);
    // Crea ya sus propiedades: el prototipo no es el que tendría una función corriente.
    class.unset_flag(Flags::LAZY);
    {
        let mut props = class.props().borrow_mut();
        props.slots = vec![
            Slot::Data(Value::from(template.length)),
            Slot::Data(Value::String(template.name.clone())),
            Slot::Data(Value::Object(prototype.clone())),
        ]
        .into();
    }
    if let Some(parent) = constructor_parent {
        class.set_raw_proto(Some(parent));
    }
    prototype.put_own(&ctx.names().constructor, Property::data(&class, Attrs::HIDDEN));
    set_home(&class, &prototype);
    Ok((class, prototype))
}

/// El constructor del que hereda una clase: su prototipo.
pub(super) fn super_constructor(ctx: &mut Context, class: &Value) -> JsResult {
    let Value::Object(class) = class else { return Ok(Value::Undefined) };
    Ok(class.prototype(ctx)?.map_or(Value::Null, Value::Object))
}

/// Comprueba que se puede llamar a `super()`: lo que hay encima de la clase tiene que ser un constructor.
pub(super) fn check_super(ctx: &mut Context, parent: &Value) -> JsResult<()> {
    if matches!(parent, Value::Object(parent) if parent.is_constructor()) {
        return Ok(());
    }
    // A una clase con `extends null` no se le puede encontrar nada con nombre.
    let what = match parent {
        Value::Object(parent) if parent.is_callable() => match function_name(parent) {
            name if name.is_empty() => "null".to_owned(),
            name => name.to_std_string(),
        },
        _ => ctx.describe(parent),
    };
    let class = ctx.frames.last().and_then(|frame| frame.function.clone());
    let name = class.map(|class| function_name(&class).to_std_string()).unwrap_or_default();
    let owner = if name.is_empty() { "anonymous class" } else { &name };
    Err(ctx.type_error(format!("Super constructor {what} of {owner} is not a constructor")))
}

/// Los argumentos de una llamada con `...lista`, que el compilador ha juntado en un array que nadie más conoce.
pub(super) fn spread_arguments(array: &mut Value) -> Vec<Value> {
    match std::mem::take(array) {
        Value::Object(array) => array.take_elements(),
        _ => Vec::new(),
    }
}

/// Añade elementos a un array que se está creando.
pub(super) fn append(array: &Value, items: Vec<Value>) {
    if let Value::Object(array) = array {
        array.extend_new_array(items);
    }
}

/// El objeto en el que está definido un método, del que parte `super`.
pub(super) fn home_object(function: Option<&Object>) -> Value {
    match function.map(|function| function.kind()).as_deref() {
        Some(Kind::Closure(closure)) => Value::from(closure.home.get()),
        _ => Value::Undefined,
    }
}

/// El objeto `arguments`.
pub(super) fn new_arguments(
    ctx: &mut Context,
    code: &Code,
    args: Vec<Value>,
    callee: Value,
    env: Option<&Env>,
) -> Object {
    match &code.mapped_params {
        Some(slots) => {
            let slots = slots.iter().take(args.len()).map(|slot| slot.map(u32::from)).collect();
            new_sloppy_arguments(ctx, args, callee, env, slots)
        }
        None => new_strict_arguments(ctx, args),
    }
}

/// Junta los argumentos de la función en marcha: en el objeto `arguments`, o en el array de `...resto`.
pub(super) fn gather_arguments(ctx: &mut Context, code: &Code, env: Option<&Env>, is_rest: bool) -> Object {
    let args = loose_arguments(ctx, code, is_rest).to_vec();
    if is_rest {
        return ctx.new_array(args);
    }
    let callee = Value::from(ctx.frames.last().and_then(|frame| frame.function.as_ref()));
    new_arguments(ctx, code, args, callee, env)
}

/// Los argumentos de la función en marcha: todos, o los que le tocan a `...resto`.
pub(super) fn loose_arguments<'a>(ctx: &'a Context, code: &Code, is_rest: bool) -> &'a [Value] {
    let args = ctx.frames.last().and_then(|frame| frame.args.as_deref()).unwrap_or_default();
    args.get(if is_rest { usize::from(code.params) } else { 0 }..).unwrap_or_default()
}

/// Los argumentos de un [`Op::CallSpread`](crate::code::Op::CallSpread), y dónde está la función. De `f.call(x, ...list)` da los de `f`, que empieza un
/// registro más allá.
pub(super) fn spread_call(
    ctx: &mut Context,
    code: &Code,
    regs: &mut [Value],
    func: Reg,
    argc: u16,
) -> JsResult<(Reg, Vec<Value>)> {
    let at = usize::from(func);
    let is_call = argc > 0 && forwards_as(ctx, &regs[at], Forward::Call) && regs[at + 1].as_callable().is_some();
    let skipped = u16::from(is_call);
    let registers = &mut regs[at + 2 + usize::from(skipped)..=at + 2 + usize::from(argc)];
    let Some((list, fixed)) = registers.split_last_mut() else { return Ok((func, Vec::new())) };
    let mut list = std::mem::take(list);
    if let Value::Bool(is_rest) = list
        && !code.source.is_shared.get()
        && !ctx.arrays_iterate_plainly()
    {
        // Alguien ha cambiado cómo se recorren los arrays, y hay que recorrer uno de verdad.
        let gathered = Value::Object(gather_arguments(ctx, code, None, is_rest));
        list = iterate::spread_last(ctx, code, &gathered)?;
    }
    let mut join = |items: &[Value]| {
        let mut args = Vec::with_capacity(fixed.len() + items.len());
        args.extend(fixed.iter_mut().map(take));
        args.extend_from_slice(items);
        args
    };
    let args = match &list {
        Value::Bool(is_rest) => join(loose_arguments(ctx, code, *is_rest)),
        Value::Object(array) => join(array.kind().dense().map_or(&[], Dense::as_slice)),
        _ => join(&[]),
    };
    Ok((func + skipped, args))
}

/// Prepara un [`Op::CallForward`](crate::code::Op::CallForward). Da los argumentos si se pueden pasar sin juntarlos: entonces la función es la que sigue a
/// `func`. Si no, deja los registros como los quiere una llamada corriente con dos argumentos.
pub(super) fn forwarded_arguments(
    ctx: &mut Context,
    code: &Code,
    regs: &mut [Value],
    env: Option<&Env>,
    func: Reg,
    list: Reg,
) -> Option<Vec<Value>> {
    let (func, at) = (usize::from(func), usize::from(list));
    if regs[at].is_empty_marker() {
        let is_rest = list == code.rest;
        if forwards_as(ctx, &regs[func], Forward::Apply) && regs[func + 1].as_callable().is_some() {
            return Some(loose_arguments(ctx, code, is_rest).to_vec());
        }
        regs[at] = Value::Object(gather_arguments(ctx, code, env, is_rest));
    }
    regs[func + 3] = regs[at].clone();
    None
}

/// Verdadero si es la función de este mundo que llama así a otra.
pub(super) fn forwards_as(ctx: &Context, value: &Value, wanted: Forward) -> bool {
    value.as_object().is_some_and(|function| match &*function.kind() {
        Kind::Native(NativeFunction { code: NativeCode::Forward { how, .. }, realm }) => {
            *how == wanted && realm.ptr_eq(ctx.current_realm())
        }
        _ => false,
    })
}

/// Clave de una propiedad como valor: `ToPropertyKey` sin perder que un índice es un índice.
pub(super) fn to_property_key(ctx: &mut Context, value: &Value) -> JsResult {
    Ok(match value.to_property_key(ctx)? {
        PropertyKey::Index(index) if i32::try_from(index).is_ok() => Value::Int(index as i32),
        key => key.to_value(),
    })
}
