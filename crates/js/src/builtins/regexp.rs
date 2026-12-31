//! `RegExp`.
//!
//! Buscar es cosa de `faro-regex`. Aquí está lo que JavaScript pone alrededor: [`matcher`] tiene los datos de cada objeto y `exec`,
//! [`symbols`] los métodos a los que llaman los de `String` (`Symbol.match` y compañía) y [`legacy`] las propiedades `RegExp.$1`.
//!
//! La norma define casi todo a base de leer propiedades que el programa puede haber cambiado: cada búsqueda lee `exec`, y `flags` lee otras
//! ocho. Cuando nadie las ha tocado ([`matcher::untouched`]), se va directamente al resultado.

mod legacy;
mod matcher;
mod symbols;

pub(crate) use matcher::{RegexEngine, RegexLiteral, RegexState};
pub(super) use symbols::{matches as match_, matches_all};
pub(crate) use symbols::{replace, search, split, step_string_iterator};

use faro_regex::Flags;
use matcher::{RegExpData, untouched};

use crate::object::Object;
use crate::string::{StrView, StringBuilder};
use crate::{Args, Context, JsResult, JsString, Value};

pub(super) fn install(ctx: &mut Context) {
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    let (constructor, prototype) = (&intrinsics.regexp, &intrinsics.regexp_prototype);
    ctx.install_constructor(constructor, prototype, "RegExp", 2, construct);
    super::install_species(ctx, constructor);
    legacy::install(ctx, constructor);
    ctx.define(constructor).method("escape", 1, escape);
    ctx.define(prototype)
        .intrinsic("exec", &intrinsics.regexp_exec, 1, |ctx, this, args| {
            let data = ctx.this_data::<RegExpData>(this, "RegExp.prototype.exec")?;
            let text = args.arg(0).to_js_string(ctx)?;
            let Value::Object(regexp) = this else { return Ok(Value::Null) };
            Ok(matcher::exec(ctx, regexp, &data, &text)?.map_or(Value::Null, Value::Object))
        })
        .getter("dotAll", |ctx, this, _| flag(ctx, this, "dotAll", |flags| flags.dot_all))
        .getter("flags", flags)
        .getter("global", |ctx, this, _| flag(ctx, this, "global", |flags| flags.global))
        .getter("hasIndices", |ctx, this, _| flag(ctx, this, "hasIndices", |flags| flags.has_indices))
        .getter("ignoreCase", |ctx, this, _| flag(ctx, this, "ignoreCase", |flags| flags.ignore_case))
        .getter("multiline", |ctx, this, _| flag(ctx, this, "multiline", |flags| flags.multiline))
        .getter("source", source)
        .getter("sticky", |ctx, this, _| flag(ctx, this, "sticky", |flags| flags.sticky))
        .getter("unicode", |ctx, this, _| flag(ctx, this, "unicode", |flags| flags.unicode))
        .getter("unicodeSets", |ctx, this, _| flag(ctx, this, "unicodeSets", |flags| flags.unicode_sets))
        .method("compile", 2, compile)
        .method("toString", 0, |ctx, this, _| to_text(ctx, this).map(Value::String))
        .method("test", 1, |ctx, this, args| {
            let regexp = receiver(ctx, this, "RegExp.prototype.test")?;
            let text = args.arg(0).to_js_string(ctx)?;
            let found = match untouched(ctx, &regexp) {
                Some(data) => matcher::find(ctx, &regexp, &data, &text)?.is_some(),
                None => matcher::run(ctx, &regexp, &text)?.is_some(),
            };
            Ok(Value::Bool(found))
        });
    symbols::install(ctx);
    let state = RegexState::new(ctx);
    // Cada mundo se llena una sola vez.
    let _ = realm.inner().regex.set(state);
}

/// `this`, que solo tiene que ser un objeto: casi todos los métodos valen para cualquiera que se parezca a una expresión regular.
fn receiver(ctx: &mut Context, this: &Value, method: &str) -> JsResult<Object> {
    match this {
        Value::Object(object) => Ok(object.clone()),
        _ => {
            let what = ctx.describe(this);
            Err(ctx.type_error(format!("Method {method} called on incompatible receiver {what}")))
        }
    }
}

/// `IsRegExp`: verdadero si lo es, o si se hace pasar por ella con `Symbol.match`.
pub(crate) fn is_regexp(ctx: &mut Context, value: &Value) -> JsResult<bool> {
    let Value::Object(object) = value else { return Ok(false) };
    let key = ctx.names().symbol_match.clone();
    match object.get(ctx, &key)? {
        Value::Undefined => Ok(object.is::<RegExpData>()),
        other => Ok(other.to_boolean()),
    }
}

/// Verdadero si es una expresión regular de la que se sabe todo lo que va a hacer, sin preguntarle nada.
pub(super) fn is_untouched(ctx: &Context, value: &Value) -> bool {
    value.as_object().is_some_and(|object| untouched(ctx, object).is_some())
}

/// Evalúa `/pattern/flags`.
pub(crate) fn literal(ctx: &mut Context, literal: &RegexLiteral) -> JsResult<Object> {
    let data = literal.instantiate(ctx)?;
    let proto = ctx.current_realm().intrinsics().regexp_prototype.clone();
    Ok(matcher::new_regexp(ctx, &proto, data))
}

/// `RegExpCreate(pattern, flags)`
///
/// # Errors
///
/// Un `SyntaxError` si no son un patrón o unas marcas correctas, o lo que lance convertirlos en texto.
pub(crate) fn create(ctx: &mut Context, pattern: &Value, flags: &Value) -> JsResult<Object> {
    let proto = ctx.current_realm().intrinsics().regexp_prototype.clone();
    let data = initialize(ctx, pattern, flags)?;
    Ok(matcher::new_regexp(ctx, &proto, data))
}

/// `RegExpInitialize`
fn initialize(ctx: &mut Context, pattern: &Value, flags: &Value) -> JsResult<RegExpData> {
    let text = |ctx: &mut Context, value: &Value| match value {
        Value::Undefined => Ok(JsString::empty()),
        other => other.to_js_string(ctx),
    };
    let (pattern, flags) = (text(ctx, pattern)?, text(ctx, flags)?);
    let Some(parsed) = flags.view().as_ascii().and_then(|flags| Flags::parse(&flags)) else {
        return Err(ctx.syntax_error(format!("Invalid flags supplied to RegExp constructor '{flags}'")));
    };
    RegExpData::new(ctx, &pattern, parsed)
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let (pattern, flags) = (args.arg(0), args.arg(1));
    let is_regexp = is_regexp(ctx, pattern)?;
    if ctx.new_target().is_none()
        && is_regexp
        && flags.is_undefined()
        && let Value::Object(object) = pattern
    {
        let key = ctx.names().constructor.clone();
        let constructor = object.get(ctx, &key)?;
        if matches!(&constructor, Value::Object(c) if *c == ctx.current_realm().intrinsics().regexp) {
            return Ok(pattern.clone());
        }
    }
    let (pattern, flags) = pattern_and_flags(ctx, pattern, flags, is_regexp)?;
    let proto = ctx.prototype_of_new(|i| &i.regexp_prototype)?;
    let data = initialize(ctx, &pattern, &flags)?;
    Ok(Value::Object(matcher::new_regexp(ctx, &proto, data)))
}

/// El patrón y las marcas que pide el programa. Si da una expresión regular, salen de ella las que falten.
fn pattern_and_flags(ctx: &mut Context, pattern: &Value, flags: &Value, is_regexp: bool) -> JsResult<(Value, Value)> {
    let Value::Object(object) = pattern else { return Ok((pattern.clone(), flags.clone())) };
    if let Some(data) = object.data::<RegExpData>() {
        let flags = if flags.is_undefined() { Value::from(data.flags().to_string()) } else { flags.clone() };
        return Ok((Value::String(data.pattern()), flags));
    }
    if !is_regexp {
        return Ok((pattern.clone(), flags.clone()));
    }
    let source = object.get(ctx, "source")?;
    let flags = if flags.is_undefined() { object.get(ctx, "flags")? } else { flags.clone() };
    Ok((source, flags))
}

/// `RegExp.prototype.compile`, del anexo B: cambia el patrón de una expresión que ya existe.
fn compile(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let data = ctx.this_data::<RegExpData>(this, "RegExp.prototype.compile")?;
    let (pattern, flags) = (args.arg(0), args.arg(1));
    let new = match pattern.as_object().and_then(Object::data::<RegExpData>) {
        Some(_) if !flags.is_undefined() => {
            return Err(ctx.type_error("Cannot supply flags when constructing one RegExp from another"));
        }
        Some(other) => (*other).clone(),
        None => initialize(ctx, pattern, flags)?,
    };
    data.replace_with(new);
    if let Value::Object(regexp) = this {
        matcher::set_last_index(ctx, regexp, 0)?;
    }
    Ok(this.clone())
}

/// El valor de una marca. En `RegExp.prototype`, que no es una expresión regular, es `undefined`.
fn flag(ctx: &mut Context, this: &Value, name: &str, read: fn(Flags) -> bool) -> JsResult {
    match this.as_object() {
        Some(object) if let Some(data) = object.data::<RegExpData>() => Ok(Value::Bool(read(data.flags()))),
        Some(object) if *object == ctx.current_realm().intrinsics().regexp_prototype => Ok(Value::Undefined),
        _ => Err(ctx.type_error(format!("RegExp.prototype.{name} getter called on non-RegExp object"))),
    }
}

fn flags(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let Value::Object(object) = this else {
        let what = ctx.describe(this);
        return Err(ctx.type_error(format!("RegExp.prototype.flags getter called on non-object {what}")));
    };
    if let Some(data) = untouched(ctx, object) {
        return Ok(Value::from(data.flags().to_string()));
    }
    let mut read = |name: &str| object.get(ctx, name).map(|value| value.to_boolean());
    // V8 lee `sticky` antes que `unicodeSets`, aunque al escribirlas van en orden alfabético.
    let flags = Flags {
        has_indices: read("hasIndices")?,
        global: read("global")?,
        ignore_case: read("ignoreCase")?,
        multiline: read("multiline")?,
        dot_all: read("dotAll")?,
        unicode: read("unicode")?,
        sticky: read("sticky")?,
        unicode_sets: read("unicodeSets")?,
    };
    Ok(Value::from(flags.to_string()))
}

fn source(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    match this.as_object() {
        Some(object) if let Some(data) = object.data::<RegExpData>() => Ok(Value::String(data.source(ctx)?)),
        Some(object) if *object == ctx.current_realm().intrinsics().regexp_prototype => Ok(Value::from("(?:)")),
        _ => Err(ctx.type_error("RegExp.prototype.source getter called on non-RegExp object")),
    }
}

/// `RegExp.prototype.toString`
fn to_text(ctx: &mut Context, this: &Value) -> JsResult<JsString> {
    let regexp = receiver(ctx, this, "RegExp.prototype.toString")?;
    let mut out = StringBuilder::new();
    out.push_str("/");
    let source = regexp.get(ctx, "source")?.to_js_string(ctx)?;
    out.push_js(&source);
    out.push_str("/");
    let flags = regexp.get(ctx, "flags")?.to_js_string(ctx)?;
    out.push_js(&flags);
    ctx.finish_string(out)
}

/// `EscapeRegExpPattern`: el patrón, escrito de forma que entre dos barras vuelva a ser el mismo.
fn escaped_source(pattern: StrView<'_>) -> StringBuilder {
    let mut out = StringBuilder::with_capacity(pattern.len());
    if pattern.is_empty() {
        out.push_str("(?:)");
        return out;
    }
    let (mut in_class, mut after_backslash) = (false, false);
    for unit in pattern.units() {
        let line_end = match unit {
            0x0a => Some("n"),
            0x0d => Some("r"),
            0x2028 => Some("u2028"),
            0x2029 => Some("u2029"),
            _ => None,
        };
        let c = u8::try_from(unit).unwrap_or(0);
        if !after_backslash {
            match c {
                b'[' => in_class = true,
                b']' => in_class = false,
                _ => {}
            }
            if line_end.is_some() || (c == b'/' && !in_class) {
                out.push_str("\\");
            }
        }
        match line_end {
            Some(name) => out.push_str(name),
            None => out.push_unit(unit),
        }
        after_backslash = c == b'\\' && !after_backslash;
    }
    out
}

/// `RegExp.escape`: un patrón que encuentra ese texto, se ponga donde se ponga.
fn escape(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    let Value::String(text) = args.arg(0) else {
        return Err(ctx.type_error("input argument must be a string"));
    };
    let mut out = StringBuilder::with_capacity(text.len());
    for (at, point) in text.view().code_points().enumerate() {
        let ascii = u8::try_from(point).ok().filter(u8::is_ascii).map(char::from);
        match ascii {
            // Al principio podrían completar lo que haya delante, como `\0` o `\c`.
            Some(c) if at == 0 && c.is_ascii_alphanumeric() => out.push_str(&format!("\\x{point:02x}")),
            Some(c) if "^$\\.*+?()[]{}|/".contains(c) => {
                out.push_str("\\");
                out.push_code_point(point);
            }
            Some('\t') => out.push_str("\\t"),
            Some('\n') => out.push_str("\\n"),
            Some('\u{b}') => out.push_str("\\v"),
            Some('\u{c}') => out.push_str("\\f"),
            Some('\r') => out.push_str("\\r"),
            Some(c) if ",-=<>#&!%:;@~'`\" ".contains(c) => out.push_str(&format!("\\x{point:02x}")),
            _ => {
                let is_blank = u16::try_from(point).is_ok_and(crate::string::is_whitespace);
                match point {
                    _ if is_blank && point <= 0xff => out.push_str(&format!("\\x{point:02x}")),
                    _ if is_blank || (0xd800..0xe000).contains(&point) => out.push_str(&format!("\\u{point:04x}")),
                    _ => out.push_code_point(point),
                }
            }
        }
    }
    ctx.finish_string(out).map(Value::String)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_patron_se_puede_volver_a_escribir_entre_barras() {
        let escaped = |text: &str| escaped_source(JsString::new(text).view()).finish().unwrap().to_std_string();
        assert_eq!(escaped(""), "(?:)");
        assert_eq!(escaped("a/b"), r"a\/b");
        assert_eq!(escaped(r"a\/b"), r"a\/b");
        assert_eq!(escaped("[/]/"), r"[/]\/");
        assert_eq!(escaped(r"\[/"), r"\[\/");
        assert_eq!(escaped("\n\\\n\u{2028}"), r"\n\n\u2028");
        assert_eq!(escaped(r"\\/"), r"\\\/");
    }
}
