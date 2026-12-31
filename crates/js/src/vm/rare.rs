//! Las instrucciones que no hace falta tener a mano.
//!
//! El bucle principal ([`execute`](mod@super::execute)) se queda con lo que se repite millones de veces y con lo que decide por dónde
//! sigue el programa. El resto (clases, `with`, `super`, literales…) está aquí. Cada instrucción lee y escribe registros, y si
//! falla devuelve lo que hay que lanzar. Tenerlas aparte no es solo por orden: con menos código en el bucle, el compilador de
//! Rust reparte mejor los registros del procesador.

use std::rc::Rc;

use super::arith::{self, Arith};
use super::{constant_text, create, for_in, iterate, property, scope};
use crate::builtins::regexp;
use crate::code::{Code, ErrorKind, NO_REG, Op};
use crate::env::Env;
use crate::{Context, JsResult, Value};

/// Ejecuta una instrucción que no salta, no llama a funciones de JavaScript y no cambia de ámbito.
#[inline(never)]
pub(super) fn execute(
    ctx: &mut Context,
    code: &Rc<Code>,
    regs: &mut [Value],
    env: Option<&Env>,
    op: Op,
) -> JsResult<()> {
    macro_rules! reg {
        ($r:expr) => {
            regs[usize::from($r)]
        };
    }
    // Los registros se escriben al final: calcular el valor puede necesitar los otros.
    macro_rules! put {
        ($dst:expr, $value:expr) => {{
            let value = $value;
            regs[usize::from($dst)] = value;
        }};
    }
    let key = |ctx: &Context, name: u32| ctx.heap().key(constant_text(code, name));
    let is_strict = |ctx: &Context| ctx.frames.last().is_some_and(|frame| code.is_strict_at(frame.pc as usize));
    match op {
        Op::LoadHome { dst } => {
            put!(dst, create::home_object(ctx.frames.last().and_then(|frame| frame.function.as_ref())));
        }

        // ------------------------------------------------------------------ variables
        Op::TypeofGlobal { dst, cache } => {
            let value = scope::get_global(ctx, &code.caches[cache as usize])?.unwrap_or_default();
            put!(dst, ctx.type_name(&value));
        }
        Op::InitGlobal { src, cache } => {
            scope::init_global(ctx, &code.caches[cache as usize], reg!(src).clone());
        }
        Op::Declare { index } => scope::declare(ctx, code, &code.declarations[index as usize], env)?,
        Op::GetName { dst, name } => {
            put!(dst, scope::get_name(ctx, env, &key(ctx, name), false)?);
        }
        Op::TypeofName { dst, name } => {
            let value = scope::get_name(ctx, env, &key(ctx, name), true)?;
            put!(dst, ctx.type_name(&value));
        }
        Op::GetNameThis { dst, name } => {
            let (function, this) = scope::get_name_this(ctx, env, &key(ctx, name))?;
            put!(dst, function);
            put!(dst + 1, this);
        }
        Op::ResolveName { dst, name } => {
            put!(dst, scope::resolve_name(ctx, env, &key(ctx, name))?);
        }
        Op::LoadName { base, name } => {
            let value = scope::load_name(ctx, env, &reg!(base), &key(ctx, name), is_strict(ctx))?;
            put!(base + 1, value);
        }
        Op::SetName { base, name } => {
            let value = reg!(base + 1).clone();
            scope::set_name(ctx, env, &reg!(base), &key(ctx, name), value, is_strict(ctx))?;
        }
        Op::DeleteName { dst, name } => {
            put!(dst, Value::Bool(scope::delete_name(ctx, env, &key(ctx, name))?));
        }
        Op::SetVar { src, name } => {
            scope::set_var(ctx, env, &key(ctx, name), reg!(src).clone())?;
        }

        // ------------------------------------------------------------------ operadores
        Op::Exp { dst, a, b } => put!(dst, arith::arith(ctx, Arith::Exp, &reg!(a), &reg!(b))?),
        Op::In { dst, a, b } => {
            put!(dst, Value::Bool(arith::has_property(ctx, &reg!(a), &reg!(b))?));
        }
        Op::InstanceOf { dst, a, b } => {
            put!(dst, Value::Bool(arith::instance_of(ctx, &reg!(a), &reg!(b))?));
        }

        // ------------------------------------------------------------------ propiedades
        Op::DeleteElem { dst, object, key } => {
            put!(dst, Value::Bool(property::delete(ctx, &reg!(object), &reg!(key), is_strict(ctx))?));
        }
        Op::GetSuper { dst, base } => {
            put!(dst, property::get_super(ctx, &reg!(base), &reg!(base + 1), &reg!(base + 2))?);
        }
        Op::SetSuper { base, src } => {
            let value = reg!(src).clone();
            property::set_super(ctx, &reg!(base), &reg!(base + 1), &reg!(base + 2), value, is_strict(ctx))?;
        }
        Op::NewPrivateName { dst, name } => put!(dst, create::private_name(&code.constants[name as usize])),
        Op::HasPrivate { dst, object, name } => {
            put!(dst, Value::Bool(property::has_private(ctx, &reg!(object), &reg!(name))?));
        }
        Op::AddPrivate { object, name, src } => {
            let value = reg!(src).clone();
            property::add_private(ctx, &reg!(object), &reg!(name), value)?;
        }
        Op::AddPrivateMethod { kind, object, name, func } => {
            property::add_private_method(ctx, &reg!(object), &reg!(name), kind, &reg!(func))?;
        }

        // ------------------------------------------------------------------ literales
        Op::InitElem { object, key, src } => {
            let value = reg!(src).clone();
            property::init_element(ctx, &reg!(object), &reg!(key), value)?;
        }
        Op::InitMethod { kind, object, key, func } => {
            property::define_method(ctx, &reg!(object), &reg!(key), kind, &reg!(func))?;
        }
        Op::SetProto { object, src } => create::set_literal_proto(&reg!(object), &reg!(src)),
        Op::CopyProps { object, src } => create::copy_properties(ctx, &reg!(object), &reg!(src), &[])?,
        Op::RestProps { dst, base, count } => {
            let target = Value::Object(ctx.new_object());
            let first = usize::from(base) + 1;
            let excluded = &regs[first..first + usize::from(count)];
            create::copy_properties(ctx, &target, &reg!(base), excluded)?;
            put!(dst, target);
        }
        Op::Append { array, first, count } => {
            let first = usize::from(first);
            let items = regs[first..first + usize::from(count)].iter_mut().map(std::mem::take).collect();
            create::append(&reg!(array), items);
        }
        Op::AppendHole { array } => create::append(&reg!(array), vec![Value::Empty]),
        Op::AppendSpread { array, src, is_last_argument } => {
            let items = iterate::spread(ctx, &reg!(src), is_last_argument)?;
            create::append(&reg!(array), items);
        }
        Op::Concat { dst, first, count } => {
            let first = usize::from(first);
            put!(dst, create::concat(ctx, &regs[first..first + usize::from(count)])?);
        }
        Op::ToText { dst, src } => put!(dst, Value::String(reg!(src).to_js_string(ctx)?)),
        Op::TemplateObject { dst, index } => {
            put!(dst, Value::Object(create::template_object(ctx, &code.templates[index as usize])));
        }
        Op::Regex { dst, index } => {
            put!(dst, Value::Object(regexp::literal(ctx, &code.regexes[index as usize])?));
        }

        // ------------------------------------------------------------------ funciones y clases
        Op::SetHome { func, home } => {
            let home = reg!(home).as_object().cloned();
            create::with_extra(&reg!(func), |extra| extra.home = home);
        }
        Op::SetFunctionName { kind, func, key } => {
            create::set_function_name(ctx, &reg!(func), &reg!(key), kind)?;
        }
        Op::NewClass { dst, parent, index } => {
            let parent = if parent == NO_REG { None } else { Some(&reg!(parent)) };
            let template = &code.functions[usize::from(index)];
            let (class, prototype) = create::new_class(ctx, template, env.cloned(), parent)?;
            put!(dst, Value::Object(class));
            put!(dst + 1, Value::Object(prototype));
        }
        Op::SetFields { class, func } => {
            let fields = reg!(func).as_object().cloned();
            create::with_extra(&reg!(class), |extra| extra.fields = fields);
        }
        Op::GetFields { dst, class } => put!(dst, create::field_initializer(&reg!(class))),
        Op::GetSuperConstructor { dst, class } => put!(dst, create::super_constructor(ctx, &reg!(class))?),
        Op::BindThis { src, this, depth } => {
            let value = reg!(src).clone();
            let env = if depth == NO_REG { None } else { env.map(|env| env.up(depth)) };
            let old = env.map_or_else(|| reg!(this).clone(), |env| env.get(usize::from(this)));
            if !old.is_empty_marker() {
                return Err(ctx.reference_error("Super constructor may only be called once"));
            }
            match env {
                Some(env) => env.set(usize::from(this), value),
                None => reg!(this) = value,
            }
        }
        Op::MakeArguments { dst } => {
            let (args, callee) = match ctx.frames.last() {
                Some(frame) => {
                    (frame.args.as_deref().unwrap_or_default().to_vec(), Value::from(frame.function.as_ref()))
                }
                None => return Ok(()),
            };
            put!(dst, Value::Object(create::new_arguments(ctx, code, args, callee, env)));
        }
        Op::MakeRest { dst } => {
            let args = ctx.frames.last().and_then(|frame| frame.args.as_deref()).unwrap_or_default();
            let rest = args.get(usize::from(code.params)..).unwrap_or_default().to_vec();
            put!(dst, Value::Object(ctx.new_array(rest)));
        }

        // ------------------------------------------------------------------ errores
        Op::Throw { src } => {
            ctx.note_throw();
            return Err(reg!(src).clone());
        }
        Op::ThrowError { index } => {
            let (kind, message) = &code.errors[index as usize];
            return Err(match kind {
                ErrorKind::Type => ctx.type_error(message.as_str()),
                ErrorKind::Reference => ctx.reference_error(message.as_str()),
            });
        }

        // ------------------------------------------------------------------ iteración
        Op::GetIterator { dst, src, is_loop, .. } => {
            iterate::get_iterator(ctx, regs, usize::from(dst), usize::from(src), is_loop)?;
        }
        Op::GetAsyncIterator { dst, src } => {
            iterate::get_async_iterator(ctx, regs, usize::from(dst), usize::from(src))?;
        }
        Op::IterClose { iter } => {
            if let Some(result) = iterate::close(ctx, &reg!(iter), &reg!(iter + 1))? {
                iterate::check_result(ctx, &result)?;
            }
        }
        Op::IterCloseSilent { iter } => {
            // Si cerrar también falla, el error que cuenta es el primero.
            if let Err(error) = iterate::close(ctx, &reg!(iter), &reg!(iter + 1))
                && ctx.is_stopping
            {
                return Err(error);
            }
        }
        Op::IterReturn { dst, iter, silent } => {
            let result = match iterate::close(ctx, &reg!(iter), &reg!(iter + 1)) {
                Ok(result) => result.unwrap_or_default(),
                Err(_) if silent && !ctx.is_stopping => Value::Undefined,
                Err(error) => return Err(error),
            };
            put!(dst, result);
        }
        Op::CheckIterResult { src } => {
            iterate::check_result(ctx, &reg!(src))?;
        }
        Op::ForIn { dst, src } => put!(dst, for_in::start(ctx, &reg!(src))?),

        // ------------------------------------------------------------------ módulos
        Op::ImportMeta { dst } => put!(dst, Value::Object(ctx.import_meta(&code.source))),
        Op::ImportCall { dst, src } => {
            let promise = ctx.dynamic_import(&code.source, &reg!(src), &reg!(src + 1));
            put!(dst, Value::Object(promise));
        }
        _ => unreachable!("{op:?} la ejecuta el bucle principal"),
    }
    Ok(())
}
