//! Qué registros lee y escribe cada instrucción.
//!
//! Es lo que permite saber qué valores hacen falta más adelante, y por tanto cuáles hay que devolver a la memoria. Decir que se lee uno de más solo
//! cuesta tiempo; olvidar uno sería un error.

use crate::code::{Code, NO_REG, Op, Reg};

/// Algo que una instrucción escribe.
#[derive(Clone, Copy)]
pub(crate) struct Write {
    pub first: Reg,
    pub count: u16,
    /// Lo escribe siempre. Si no, puede que lo de antes siga ahí.
    pub always: bool,
}

/// Llama a `read` con cada tramo de registros que puede leer la instrucción.
pub(crate) fn reads(code: &Code, op: Op, mut read: impl FnMut(Reg, u16)) {
    match op {
        Op::Move { src, .. }
        | Op::CheckInit { src, .. }
        | Op::CheckThis { src }
        | Op::PushWith { src, .. }
        | Op::SetEnv { src, .. }
        | Op::InitEnv { src, .. }
        | Op::SetGlobal { src, .. }
        | Op::InitGlobal { src, .. }
        | Op::SetVar { src, .. }
        | Op::Inc { src, .. }
        | Op::Dec { src, .. }
        | Op::ToNumeric { src, .. }
        | Op::ToNumber { src, .. }
        | Op::Neg { src, .. }
        | Op::BitNot { src, .. }
        | Op::Not { src, .. }
        | Op::Typeof { src, .. }
        | Op::JumpIf { src, .. }
        | Op::JumpIfNot { src, .. }
        | Op::JumpNullish { src, .. }
        | Op::JumpNotNullish { src, .. }
        | Op::JumpUndefined { src, .. }
        | Op::JumpNotUndefined { src, .. }
        | Op::ToPropertyKey { src, .. }
        | Op::ToText { src, .. }
        | Op::CheckReturn { src, .. }
        | Op::Return { src }
        | Op::Throw { src }
        | Op::CheckDestructure { src, .. }
        | Op::GetIterator { src, .. }
        | Op::GetAsyncIterator { src, .. }
        | Op::CheckIterResult { src }
        | Op::ForIn { src, .. }
        | Op::Await { src, .. } => read(src, 1),
        Op::LoadInt { .. }
        | Op::LoadConst { .. }
        | Op::LoadUndefined { .. }
        | Op::LoadNull { .. }
        | Op::LoadBool { .. }
        | Op::LoadEmpty { .. }
        | Op::Clear { .. }
        | Op::LoadCallee { .. }
        | Op::LoadNewTarget { .. }
        | Op::LoadHome { .. }
        | Op::LoadGlobalThis { .. }
        | Op::PushEnv { .. }
        | Op::PopEnv { .. }
        | Op::CopyEnv
        | Op::GetEnv { .. }
        | Op::GetImport { .. }
        | Op::GetGlobal { .. }
        | Op::TypeofGlobal { .. }
        | Op::Declare { .. }
        | Op::GetName { .. }
        | Op::TypeofName { .. }
        | Op::GetNameThis { .. }
        | Op::ResolveName { .. }
        | Op::DeleteName { .. }
        | Op::Jump { .. }
        | Op::NewPrivateName { .. }
        | Op::NewObject { .. }
        | Op::TemplateObject { .. }
        | Op::Regex { .. }
        | Op::MakeFunction { .. }
        | Op::ReturnUndefined
        | Op::MakeArguments { .. }
        | Op::MakeRest { .. }
        | Op::ThrowError { .. }
        | Op::ImportMeta { .. } => {}
        Op::CoerceThis => read(0, 1),
        Op::LoadName { base, .. } => read(base, 1),
        Op::SetName { base, .. } => read(base, 2),
        Op::Add { a, b, .. }
        | Op::Sub { a, b, .. }
        | Op::Mul { a, b, .. }
        | Op::Div { a, b, .. }
        | Op::Rem { a, b, .. }
        | Op::Exp { a, b, .. }
        | Op::BitAnd { a, b, .. }
        | Op::BitOr { a, b, .. }
        | Op::BitXor { a, b, .. }
        | Op::Shl { a, b, .. }
        | Op::Shr { a, b, .. }
        | Op::UShr { a, b, .. }
        | Op::Eq { a, b, .. }
        | Op::Ne { a, b, .. }
        | Op::StrictEq { a, b, .. }
        | Op::StrictNe { a, b, .. }
        | Op::Lt { a, b, .. }
        | Op::Le { a, b, .. }
        | Op::Gt { a, b, .. }
        | Op::Ge { a, b, .. }
        | Op::In { a, b, .. }
        | Op::InstanceOf { a, b, .. }
        | Op::JumpLt { a, b, .. }
        | Op::JumpLe { a, b, .. }
        | Op::JumpGt { a, b, .. }
        | Op::JumpGe { a, b, .. }
        | Op::JumpEq { a, b, .. }
        | Op::JumpStrictEq { a, b, .. }
        | Op::JumpNotLt { a, b, .. }
        | Op::JumpNotLe { a, b, .. }
        | Op::JumpNotGt { a, b, .. }
        | Op::JumpNotGe { a, b, .. }
        | Op::JumpNotEq { a, b, .. }
        | Op::JumpNotStrictEq { a, b, .. } => {
            read(a, 1);
            read(b, 1);
        }
        Op::AddInt { a, .. }
        | Op::SubInt { a, .. }
        | Op::BitAndInt { a, .. }
        | Op::BitOrInt { a, .. }
        | Op::ShlInt { a, .. }
        | Op::ShrInt { a, .. }
        | Op::UShrInt { a, .. }
        | Op::JumpLtInt { a, .. }
        | Op::JumpNotLtInt { a, .. }
        | Op::JumpGtInt { a, .. }
        | Op::JumpNotGtInt { a, .. }
        | Op::JumpStrictEqInt { a, .. }
        | Op::JumpNotStrictEqInt { a, .. } => read(a, 1),
        Op::Bump { reg, .. } => read(reg, 1),
        Op::GetProp { object, .. } | Op::GetLength { object, .. } => read(object, 1),
        Op::SetProp { object, src, .. }
        | Op::InitProp { object, src, .. }
        | Op::SetProto { object, src }
        | Op::CopyProps { object, src } => {
            read(object, 1);
            read(src, 1);
        }
        Op::GetElem { object, key, .. } | Op::DeleteElem { object, key, .. } => {
            read(object, 1);
            read(key, 1);
        }
        Op::SetElem { object, key, src } | Op::InitElem { object, key, src } => {
            read(object, 1);
            read(key, 1);
            read(src, 1);
        }
        Op::GetSuper { base, .. } => read(base, 3),
        Op::SetSuper { base, src } => {
            read(base, 3);
            read(src, 1);
        }
        Op::CheckObject { src, key } => {
            read(src, 1);
            read(key, 1);
        }
        Op::GetPrivate { object, name, .. } | Op::HasPrivate { object, name, .. } => {
            read(object, 1);
            read(name, 1);
        }
        Op::SetPrivate { object, name, src } | Op::AddPrivate { object, name, src } => {
            read(object, 1);
            read(name, 1);
            read(src, 1);
        }
        Op::AddPrivateMethod { object, name, func, .. } => {
            read(object, 1);
            read(name, 1);
            read(func, 1);
        }
        Op::NewLiteral { first, literal, .. } => read(first, code.literals[usize::from(literal)].keys.len() as u16),
        Op::InitMethod { object, key, func, .. } => {
            read(object, 1);
            read(key, 1);
            read(func, 1);
        }
        Op::RestProps { base, count, .. } => read(base, count + 1),
        Op::NewArray { first, count, .. } | Op::Concat { first, count, .. } => read(first, count),
        Op::Append { array, first, count } => {
            read(array, 1);
            read(first, count);
        }
        Op::AppendHole { array } => read(array, 1),
        Op::AppendSpread { array, src, .. } => {
            read(array, 1);
            read(src, 1);
        }
        Op::SetHome { func, home } => {
            read(func, 1);
            read(home, 1);
        }
        Op::SetFunctionName { func, key, .. } => {
            read(func, 1);
            read(key, 1);
        }
        Op::NewClass { parent, .. } => {
            if parent != NO_REG {
                read(parent, 1);
            }
        }
        Op::SetFields { class, func } => {
            read(class, 1);
            read(func, 1);
        }
        Op::GetFields { class, .. } | Op::GetSuperConstructor { class, .. } => read(class, 1),
        Op::CallPlain { func, argc, .. } | Op::New { func, argc, .. } => {
            read(func, 1);
            read(func + 2, argc);
        }
        Op::Call { func, argc, .. } | Op::SuperCall { func, argc, .. } | Op::CallEval { func, argc, .. } => {
            read(func, argc + 2);
        }
        Op::CallSpread { func, argc, .. } => read(func, argc + 3),
        Op::CallForward { func, list, .. } => {
            read(func, 3);
            read(list, 1);
        }
        Op::SpreadLast { src, .. } => read(src, 1),
        Op::CallArray { func, .. }
        | Op::NewArrayArgs { func, .. }
        | Op::SuperCallArray { func, .. }
        | Op::SuperCallForward { func, .. }
        | Op::CallEvalArray { func, .. } => read(func, 3),
        Op::BindThis { src, this, depth } => {
            read(src, 1);
            if depth == NO_REG {
                read(this, 1);
            }
        }
        Op::IterNext { iter, .. } => read(iter, 3),
        Op::IterResult { result, .. } | Op::IterSkip { result, .. } => read(result, 1),
        Op::IterClose { iter } | Op::IterCloseSilent { iter } | Op::IterReturn { iter, .. } => read(iter, 2),
        Op::UnpackArray { first, .. } => read(first, 1),
        Op::ForInNext { iter, .. } => read(iter, 1),
        Op::ImportCall { src, .. } => read(src, 2),
        // Se detienen: al seguir puede hacer falta cualquiera, y eso ya lo dice lo que viene detrás.
        Op::StartGenerator => {}
        Op::Yield { dst, .. } => read(dst, 1),
        Op::Delegate { base, .. } | Op::DelegateDone { base, .. } | Op::DelegateYield { base } => read(base, 5),
    }
}

/// Llama a `write` con cada tramo de registros que puede escribir la instrucción `pc`.
pub(crate) fn writes(code: &Code, pc: usize, mut write: impl FnMut(Write)) {
    let mut one = |first: Reg, count: u16, always: bool| write(Write { first, count, always });
    // La función llamada usa como suyos los registros que hay desde su `this`.
    let above = |func: Reg| code.registers.saturating_sub(func + 1);
    match code.ops[pc] {
        Op::Move { dst, .. }
        | Op::LoadInt { dst, .. }
        | Op::LoadConst { dst, .. }
        | Op::LoadUndefined { dst }
        | Op::LoadNull { dst }
        | Op::LoadBool { dst, .. }
        | Op::LoadEmpty { dst }
        | Op::LoadCallee { dst }
        | Op::LoadNewTarget { dst }
        | Op::LoadHome { dst }
        | Op::LoadGlobalThis { dst }
        | Op::GetEnv { dst, .. }
        | Op::GetImport { dst, .. }
        | Op::GetGlobal { dst, .. }
        | Op::TypeofGlobal { dst, .. }
        | Op::GetName { dst, .. }
        | Op::TypeofName { dst, .. }
        | Op::ResolveName { dst, .. }
        | Op::DeleteName { dst, .. }
        | Op::Add { dst, .. }
        | Op::Sub { dst, .. }
        | Op::Mul { dst, .. }
        | Op::Div { dst, .. }
        | Op::Rem { dst, .. }
        | Op::Exp { dst, .. }
        | Op::BitAnd { dst, .. }
        | Op::BitOr { dst, .. }
        | Op::BitXor { dst, .. }
        | Op::Shl { dst, .. }
        | Op::Shr { dst, .. }
        | Op::UShr { dst, .. }
        | Op::AddInt { dst, .. }
        | Op::SubInt { dst, .. }
        | Op::BitAndInt { dst, .. }
        | Op::BitOrInt { dst, .. }
        | Op::ShlInt { dst, .. }
        | Op::ShrInt { dst, .. }
        | Op::UShrInt { dst, .. }
        | Op::Inc { dst, .. }
        | Op::Dec { dst, .. }
        | Op::ToNumeric { dst, .. }
        | Op::ToNumber { dst, .. }
        | Op::Neg { dst, .. }
        | Op::BitNot { dst, .. }
        | Op::Not { dst, .. }
        | Op::Typeof { dst, .. }
        | Op::Eq { dst, .. }
        | Op::Ne { dst, .. }
        | Op::StrictEq { dst, .. }
        | Op::StrictNe { dst, .. }
        | Op::Lt { dst, .. }
        | Op::Le { dst, .. }
        | Op::Gt { dst, .. }
        | Op::Ge { dst, .. }
        | Op::In { dst, .. }
        | Op::InstanceOf { dst, .. }
        | Op::GetProp { dst, .. }
        | Op::GetLength { dst, .. }
        | Op::GetElem { dst, .. }
        | Op::DeleteElem { dst, .. }
        | Op::GetSuper { dst, .. }
        | Op::ToPropertyKey { dst, .. }
        | Op::NewPrivateName { dst, .. }
        | Op::GetPrivate { dst, .. }
        | Op::HasPrivate { dst, .. }
        | Op::NewObject { dst }
        | Op::RestProps { dst, .. }
        | Op::Concat { dst, .. }
        | Op::ToText { dst, .. }
        | Op::TemplateObject { dst, .. }
        | Op::Regex { dst, .. }
        | Op::MakeFunction { dst, .. }
        | Op::GetFields { dst, .. }
        | Op::GetSuperConstructor { dst, .. }
        | Op::MakeArguments { dst }
        | Op::MakeRest { dst }
        | Op::SpreadLast { dst, .. }
        | Op::IterReturn { dst, .. }
        | Op::ForIn { dst, .. }
        | Op::ImportMeta { dst }
        | Op::ImportCall { dst, .. }
        | Op::Yield { dst, .. }
        | Op::Await { dst, .. } => one(dst, 1, true),
        Op::Bump { reg, .. } => one(reg, 1, true),
        Op::Clear { first, count } => one(first, count, true),
        Op::CoerceThis => one(0, 1, true),
        Op::GetNameThis { dst, .. } | Op::NewClass { dst, .. } | Op::GetAsyncIterator { dst, .. } => one(dst, 2, true),
        Op::LoadName { base, .. } => one(base + 1, 1, true),
        // Los valores se sacan de sus registros.
        Op::NewLiteral { dst, first, literal } => {
            one(first, code.literals[usize::from(literal)].keys.len() as u16, true);
            one(dst, 1, true);
        }
        Op::NewArray { dst, first, count } => {
            one(first, count, true);
            one(dst, 1, true);
        }
        Op::Append { first, count, .. } => one(first, count, true),
        Op::Call { dst, func, .. }
        | Op::CallPlain { dst, func, .. }
        | Op::CallSpread { dst, func, .. }
        | Op::CallArray { dst, func }
        | Op::New { dst, func, .. }
        | Op::NewArrayArgs { dst, func }
        | Op::SuperCall { dst, func, .. }
        | Op::SuperCallArray { dst, func }
        | Op::SuperCallForward { dst, func }
        | Op::CallEval { dst, func, .. }
        | Op::CallEvalArray { dst, func } => {
            one(func + 1, above(func), true);
            one(dst, 1, true);
        }
        Op::CallForward { dst, func, list } => {
            one(func + 1, above(func), true);
            // Si al final hace falta el objeto, se crea y se queda en su variable.
            one(list, 1, false);
            one(dst, 1, true);
        }
        Op::BindThis { this, depth, .. } => {
            if depth == NO_REG {
                one(this, 1, true);
            }
        }
        Op::GetIterator { dst, .. } => {
            one(dst, 2, true);
            one(dst + 2, 1, false);
        }
        Op::IterNext { dst, iter, .. } => {
            one(dst, 1, false);
            one(iter + 2, 1, false);
            if let Some(&Op::Call { func, .. }) = code.ops.get(pc + 1) {
                one(func, 2, false);
            }
        }
        Op::IterResult { dst, .. } | Op::ForInNext { dst, .. } => one(dst, 1, false),
        Op::UnpackArray { first, count, .. } => one(first, count, false),
        Op::Delegate { base, .. } | Op::DelegateDone { base, .. } | Op::DelegateYield { base } => {
            one(base + 2, 3, false)
        }
        Op::CheckInit { .. }
        | Op::CheckThis { .. }
        | Op::PushEnv { .. }
        | Op::PushWith { .. }
        | Op::PopEnv { .. }
        | Op::CopyEnv
        | Op::SetEnv { .. }
        | Op::InitEnv { .. }
        | Op::SetGlobal { .. }
        | Op::InitGlobal { .. }
        | Op::Declare { .. }
        | Op::SetName { .. }
        | Op::SetVar { .. }
        | Op::Jump { .. }
        | Op::JumpIf { .. }
        | Op::JumpIfNot { .. }
        | Op::JumpNullish { .. }
        | Op::JumpNotNullish { .. }
        | Op::JumpUndefined { .. }
        | Op::JumpNotUndefined { .. }
        | Op::JumpLt { .. }
        | Op::JumpLe { .. }
        | Op::JumpGt { .. }
        | Op::JumpGe { .. }
        | Op::JumpEq { .. }
        | Op::JumpStrictEq { .. }
        | Op::JumpNotLt { .. }
        | Op::JumpNotLe { .. }
        | Op::JumpNotGt { .. }
        | Op::JumpNotGe { .. }
        | Op::JumpNotEq { .. }
        | Op::JumpNotStrictEq { .. }
        | Op::JumpLtInt { .. }
        | Op::JumpNotLtInt { .. }
        | Op::JumpGtInt { .. }
        | Op::JumpNotGtInt { .. }
        | Op::JumpStrictEqInt { .. }
        | Op::JumpNotStrictEqInt { .. }
        | Op::SetProp { .. }
        | Op::SetElem { .. }
        | Op::SetSuper { .. }
        | Op::CheckObject { .. }
        | Op::SetPrivate { .. }
        | Op::AddPrivate { .. }
        | Op::AddPrivateMethod { .. }
        | Op::InitProp { .. }
        | Op::InitElem { .. }
        | Op::InitMethod { .. }
        | Op::SetProto { .. }
        | Op::CopyProps { .. }
        | Op::AppendHole { .. }
        | Op::AppendSpread { .. }
        | Op::SetHome { .. }
        | Op::SetFunctionName { .. }
        | Op::SetFields { .. }
        | Op::CheckReturn { .. }
        | Op::Return { .. }
        | Op::ReturnUndefined
        | Op::Throw { .. }
        | Op::ThrowError { .. }
        | Op::CheckDestructure { .. }
        | Op::IterSkip { .. }
        | Op::IterClose { .. }
        | Op::IterCloseSilent { .. }
        | Op::CheckIterResult { .. }
        | Op::StartGenerator => {}
    }
}

/// A dónde puede saltar la instrucción `pc`, y si además puede seguir por la siguiente.
pub(super) fn targets(op: Op, pc: usize) -> (Option<usize>, bool) {
    let near = |to: crate::code::Near| Some((pc + 1).wrapping_add_signed(to.get() as isize));
    match op {
        Op::Jump { to } => (Some(to as usize), false),
        Op::JumpIf { to, .. }
        | Op::JumpIfNot { to, .. }
        | Op::JumpNullish { to, .. }
        | Op::JumpNotNullish { to, .. }
        | Op::JumpUndefined { to, .. }
        | Op::JumpNotUndefined { to, .. } => (Some(to as usize), true),
        Op::JumpLt { to, .. }
        | Op::JumpLe { to, .. }
        | Op::JumpGt { to, .. }
        | Op::JumpGe { to, .. }
        | Op::JumpEq { to, .. }
        | Op::JumpStrictEq { to, .. }
        | Op::JumpNotLt { to, .. }
        | Op::JumpNotLe { to, .. }
        | Op::JumpNotGt { to, .. }
        | Op::JumpNotGe { to, .. }
        | Op::JumpNotEq { to, .. }
        | Op::JumpNotStrictEq { to, .. }
        | Op::JumpLtInt { to, .. }
        | Op::JumpNotLtInt { to, .. }
        | Op::JumpGtInt { to, .. }
        | Op::JumpNotGtInt { to, .. }
        | Op::JumpStrictEqInt { to, .. }
        | Op::JumpNotStrictEqInt { to, .. }
        | Op::CheckReturn { to, .. }
        | Op::IterResult { to, .. }
        | Op::IterSkip { to, .. }
        | Op::UnpackArray { to, .. }
        | Op::ForInNext { to, .. }
        | Op::Delegate { to, .. }
        | Op::DelegateDone { to, .. }
        | Op::Yield { to, .. } => (near(to), true),
        // Además puede saltarse las dos siguientes: eso lo añade quien reparte los bloques.
        Op::IterNext { to, .. } => (near(to), true),
        Op::Return { .. } | Op::ReturnUndefined | Op::Throw { .. } | Op::ThrowError { .. } => (None, false),
        _ => (None, true),
    }
}
