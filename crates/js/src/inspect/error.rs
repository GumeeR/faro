//! Los errores: su traza, con el nombre de la clase corregido.

use super::Inspector;
use super::object::prefix;
use crate::builtins::error::header;
use crate::error::ErrorData;
use crate::object::Object;
use crate::{JsResult, PropertyKey, Value};

impl Inspector<'_> {
    /// Verdadero si es un error o un objeto que hereda de `Error.prototype`, como los que crean las funciones de antes de que
    /// hubiera clases.
    pub(super) fn is_error(&self, object: &Object) -> bool {
        let realm = self.ctx.current_realm();
        let prototype = &realm.intrinsics().error_prototype;
        object.is::<ErrorData>()
            || std::iter::successors(object.raw_proto(), |object| object.raw_proto()).any(|proto| proto == *prototype)
    }

    /// La traza de un error. Quita de `keys` lo que ya se ve en ella y añade la causa.
    pub(super) fn error_base(
        &mut self,
        error: &Object,
        constructor: Option<&str>,
        tag: &str,
        keys: &mut Vec<PropertyKey>,
    ) -> JsResult<String> {
        let names = self.ctx.names();
        let Ok(mut stack) = self.stack_of(error) else {
            // Ni siquiera se puede leer cómo se llama.
            return Ok(if error.is::<ErrorData>() { "[object Error]" } else { "[object Object]" }.to_owned());
        };
        let message = error.get(self.ctx, &names.message).ok();
        let name = error.get(self.ctx, &names.name).ok();
        if !self.options.show_hidden {
            keys.retain(|key| {
                let shown = if *key == names.message {
                    &message
                } else if *key == names.name {
                    &name
                } else {
                    return *key != names.stack;
                };
                // Un texto que no sale en la traza sí se enseña.
                shown.is_none() || matches!(shown, Some(Value::String(text)) if !stack.contains(&text.to_std_string()))
            });
        }
        for key in [names.cause.clone(), names.errors.clone()] {
            let is_wanted = match error.own(&key) {
                None => false,
                Some(_) if key == names.errors => {
                    error.get(self.ctx, &key).is_ok_and(|errors| errors.as_object().is_some_and(Object::is_array))
                }
                Some(_) => true,
            };
            if is_wanted && !keys.contains(&key) {
                keys.push(key);
            }
        }
        let name = match name {
            None | Some(Value::Undefined | Value::Null) => "Error".to_owned(),
            Some(Value::String(name)) => name.to_std_string(),
            Some(other) => {
                // Un nombre que no es un texto no dice de qué clase es.
                let name = self.ctx.describe(&other);
                let class = prefix(constructor, tag, "Error", "");
                stack = stack.replacen(&name, &format!("{name} [{}]", class.trim_end()), 1);
                name
            }
        };
        stack = improve(stack, constructor, &name, tag);

        let message = match message {
            Some(Value::String(message)) => message.to_std_string(),
            _ => String::new(),
        };
        let after = if message.is_empty() { 0 } else { stack.find(&message).map_or(0, |at| at + message.len()) };
        match stack[after..].find("\n    at").map(|at| at + after) {
            None => stack = format!("[{stack}]"),
            Some(start) => {
                let frames = self.frames_of(error, &stack[start + 1..]);
                stack = format!("{}\n{}", &stack[..start], frames.join("\n"));
            }
        }
        if self.indentation > 0 {
            stack = stack.replace('\n', &format!("\n{}", " ".repeat(self.indentation)));
        }
        Ok(stack)
    }

    fn stack_of(&mut self, error: &Object) -> JsResult<String> {
        let key = self.ctx.names().stack.clone();
        match error.get(self.ctx, &key) {
            Ok(Value::String(stack)) if !stack.is_empty() => Ok(stack.to_std_string()),
            Ok(stack) if stack.to_boolean() && !matches!(stack, Value::String(_)) => {
                self.seen.enter(error, ());
                let text = self.indented(4, |own| own.value(&stack, 0));
                self.seen.leave();
                Ok(format!("{}\n    {}", header(self.ctx, error)?, text.unwrap_or_default()))
            }
            _ => header(self.ctx, error).map(|text| text.to_std_string()),
        }
    }

    /// Las líneas de la traza, sin las que se repiten en la de la causa.
    fn frames_of(&mut self, error: &Object, frames: &str) -> Vec<String> {
        let mut frames: Vec<String> = frames.split('\n').map(str::to_owned).collect();
        let key = self.ctx.names().cause.clone();
        if let Ok(Value::Object(cause)) = error.get(self.ctx, &key)
            && self.is_error(&cause)
        {
            let stack = self.stack_of(&cause).unwrap_or_default();
            if let Some(start) = stack.find("\n    at") {
                let cause_frames: Vec<&str> = stack[start + 1..].split('\n').collect();
                if let Some((count, offset)) = shared_lines(&frames, &cause_frames) {
                    let skipped = count - 2;
                    let note = format!("    ... {skipped} lines matching cause stack trace ...");
                    frames.splice(offset + 1..offset + 1 + skipped, [note]);
                }
            }
        }
        frames
    }
}

/// Más de tres líneas seguidas que están en las dos listas: cuántas y desde dónde.
fn shared_lines(a: &[String], b: &[&str]) -> Option<(usize, usize)> {
    for start in 0..a.len().saturating_sub(3) {
        let Some(at) = b.iter().position(|line| *line == a[start]) else { continue };
        let count = a[start..].iter().zip(&b[at..]).take_while(|(a, b)| a == *b).count();
        if count > 3 {
            return Some((count, start));
        }
    }
    None
}

/// Pone el nombre de la clase en la primera línea, si no estaba.
fn improve(stack: String, constructor: Option<&str>, name: &str, tag: &str) -> String {
    let follows = |rest: &str| rest.is_empty() || rest.starts_with([':', '\n']);
    let is_regular = name.ends_with("Error") && stack.strip_prefix(name).is_some_and(follows);
    if constructor.is_some() && !is_regular {
        return stack;
    }
    let mut fallback = "Error".to_owned();
    let mut skip = name.len();
    if constructor.is_none() {
        let found = class_at_start(&stack).unwrap_or_default();
        skip = found.len();
        if !found.is_empty() {
            fallback = found.to_owned();
        }
    }
    let whole = prefix(constructor, tag, &fallback, "");
    let whole = whole.trim_end();
    if name == whole {
        return stack;
    }
    match (whole.contains(name), skip) {
        (true, 0) => format!("{whole}: {stack}"),
        (true, _) => format!("{whole}{}", stack.get(skip..).unwrap_or_default()),
        (false, _) => format!("{whole} [{name}]{}", stack.get(skip..).unwrap_or_default()),
    }
}

/// El nombre de clase con el que empieza una traza, si lo parece.
fn class_at_start(stack: &str) -> Option<&str> {
    let is_part = |c: char| c.is_ascii_alphanumeric() || "_ []()-".contains(c);
    let end = stack.find(|c| !is_part(c)).unwrap_or(stack.len());
    let rest = &stack[end..];
    if end > 1
        && stack.starts_with(|c: char| c.is_ascii_uppercase())
        && (rest.starts_with(':') || rest.starts_with("\n    at"))
    {
        return Some(&stack[..end]);
    }
    let first_line = &stack[..end];
    (rest.is_empty() && first_line.ends_with("Error") && !first_line.contains([' ', '[', '(', ')', ']']))
        .then_some(first_line)
}
