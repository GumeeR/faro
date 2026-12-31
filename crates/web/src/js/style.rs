//! `CSSStyleDeclaration`: `element.style`, `getComputedStyle` y las declaraciones de las reglas.

use faro_css::properties::{PropertyName, property_names};
use faro_css::{DeclarationBlock, PseudoElement, RuleId};
use faro_dom::{NodeId, names};
use faro_js::{Args, Context, IndexedAccess, JsResult, JsString, NamedAccess, NativeData, Object, Value};

use super::exception;
use super::mutation::settle;
use super::world::world;

/// De quién son unas declaraciones.
pub(super) enum Style {
    /// El atributo `style`.
    Inline(NodeId),
    /// Lo calculado, de un elemento o de uno de sus pseudoelementos.
    Computed(NodeId, Option<PseudoElement>),
    /// Lo calculado de un pseudoelemento que no existe: no tiene nada.
    Nothing,
    /// Una regla de la hoja de ese elemento.
    Rule(NodeId, Vec<RuleId>),
}
faro_js::no_trace!(Style);

impl NativeData for Style {
    fn class_name(&self) -> &'static str {
        "CSSStyleDeclaration"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        static ACCESS: IndexedAccess = IndexedAccess {
            length: |ctx, object| Ok(object.data::<Style>().map_or(0, |s| s.len(ctx)) as u32),
            get: |ctx, object, index| Ok(object.data::<Style>().and_then(|s| s.item(ctx, index as usize)).into()),
            set: None,
        };
        Some(&ACCESS)
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static ACCESS: NamedAccess = NamedAccess {
            names: |_, _| Ok(property_names().map(|name| JsString::new(&camel(name))).collect()),
            get: |ctx, object, name| {
                let (Some(style), Some(name)) = (object.data::<Style>(), css_name(&name.to_std_string())) else {
                    return Ok(None);
                };
                Ok(Some(style.value(ctx, &name).into()))
            },
            set: Some(|ctx, object, name, value| {
                let (Some(style), Some(name)) = (object.data::<Style>(), css_name(&name.to_std_string())) else {
                    return Ok(());
                };
                let text = if matches!(value, Value::Null) { String::new() } else { value.to_std_string(ctx)? };
                style.set(ctx, &name, &text, false)
            }),
            delete: None,
            handles: |name| css_name(&name.to_std_string()).is_some(),
            overrides: false,
            enumerable: true,
        };
        Some(&ACCESS)
    }
}

/// `background-color` como `backgroundColor`.
fn camel(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    // Los prefijos también se quedan sin su guion: `-webkit-mask` es `webkitMask`.
    for c in name.trim_start_matches('-').chars() {
        match c {
            '-' => upper = true,
            _ if std::mem::take(&mut upper) => out.push(c.to_ascii_uppercase()),
            _ => out.push(c),
        }
    }
    out
}

/// El nombre de CSS de una propiedad del objeto, si es la de alguna.
pub(super) fn css_name(name: &str) -> Option<String> {
    if name == "cssFloat" {
        return Some("float".to_owned());
    }
    if name.contains('-') {
        return PropertyName::from_name(name).map(|_| name.to_owned());
    }
    let mut out = String::with_capacity(name.len() + 4);
    if name.starts_with("webkit") || name.starts_with("moz") {
        out.push('-');
    }
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    PropertyName::from_name(&out).map(|_| out)
}

impl Style {
    /// Lee el bloque de declaraciones, si es de los que se escriben.
    fn with_block<T>(&self, ctx: &Context, read: impl FnOnce(&DeclarationBlock) -> T) -> Option<T> {
        let world = world(ctx);
        let core = world.core.borrow();
        match self {
            Style::Inline(node) => {
                let text = core.document.attr(*node, &names::STYLE).unwrap_or("");
                Some(read(&DeclarationBlock::parse(text, &core.style_context())))
            }
            Style::Rule(owner, path) => core.rule_declarations(*owner, path).map(read),
            Style::Computed(..) | Style::Nothing => None,
        }
    }

    fn len(&self, ctx: &Context) -> usize {
        match self {
            Style::Nothing => 0,
            _ => self.with_block(ctx, DeclarationBlock::len).unwrap_or_else(|| property_names().count()),
        }
    }

    fn item(&self, ctx: &Context, index: usize) -> Option<String> {
        match self {
            Style::Computed(..) => property_names().nth(index).map(str::to_owned),
            _ => self.with_block(ctx, |b| b.item(index).map(str::to_owned)).flatten(),
        }
    }

    fn value(&self, ctx: &Context, name: &str) -> String {
        match self {
            // Un documento que ya no está en ninguna parte no tiene estilos.
            Style::Computed(..) if !world(ctx).place.frame.is_alive.get() => String::new(),
            Style::Computed(node, pseudo) => world(ctx).core.borrow_mut().resolved(*node, pseudo.as_ref(), name),
            _ => self.with_block(ctx, |b| b.property_value(name)).unwrap_or_default(),
        }
    }

    fn change(
        &self,
        ctx: &mut Context,
        change: impl FnOnce(&mut DeclarationBlock, &faro_css::ParseContext) -> bool,
    ) -> JsResult<()> {
        let world = world(ctx);
        match self {
            Style::Computed(..) | Style::Nothing => {
                let message = "Failed to modify the style: These styles are computed, and therefore the properties are read-only.";
                return Err(exception(ctx, "NoModificationAllowedError", message));
            }
            Style::Rule(owner, path) => world.core.borrow_mut().change_rule(*owner, path, change),
            Style::Inline(node) => {
                let text = {
                    let core = world.core.borrow();
                    let cx = core.style_context();
                    let before = core.document.attr(*node, &names::STYLE).unwrap_or("");
                    let mut block = DeclarationBlock::parse(before, &cx);
                    change(&mut block, &cx).then(|| block.css_text())
                };
                if let Some(text) = text {
                    world.write(|d| d.set_attr(*node, names::STYLE, text));
                    settle(ctx);
                }
            }
        }
        Ok(())
    }

    fn set(&self, ctx: &mut Context, name: &str, value: &str, important: bool) -> JsResult<()> {
        self.change(ctx, |block, cx| {
            if value.trim().is_empty() {
                let is_known = !block.property_value(name).is_empty();
                block.remove_property(name);
                return is_known;
            }
            block.set_property(name, value, important, cx)
        })
    }
}

pub(super) fn style_object(ctx: &mut Context, style: Style) -> Object {
    ctx.new_instance(style)
}

/// Un nombre de propiedad como argumento: las variables distinguen mayúsculas y las demás no.
fn name_arg(ctx: &mut Context, value: &Value) -> JsResult<String> {
    let name = value.to_std_string(ctx)?;
    Ok(if name.starts_with("--") { name } else { name.to_ascii_lowercase() })
}

pub(super) fn define(ctx: &mut Context) {
    let class = ctx
        .abstract_class::<Style>("CSSStyleDeclaration")
        .getter("length", |ctx, this, _| Ok(ctx.receiver::<Style>(this)?.len(ctx).into()))
        .getter("parentRule", |_, _, _| Ok(Value::Null))
        .accessor(
            "cssText",
            |ctx, this, _| {
                let style = ctx.receiver::<Style>(this)?;
                Ok(style.with_block(ctx, DeclarationBlock::css_text).unwrap_or_default().into())
            },
            |ctx, this, args| {
                let style = ctx.receiver::<Style>(this)?;
                let text = args.arg(0).to_std_string(ctx)?;
                style.change(ctx, |block, cx| {
                    *block = DeclarationBlock::parse(&text, cx);
                    true
                })?;
                Ok(Value::Undefined)
            },
        )
        .method("item", 1, |ctx, this, args| {
            let index = args.arg(0).to_uint32(ctx)?;
            Ok(ctx.receiver::<Style>(this)?.item(ctx, index as usize).unwrap_or_default().into())
        })
        .method("getPropertyValue", 1, |ctx, this, args| {
            let name = name_arg(ctx, args.arg(0))?;
            Ok(ctx.receiver::<Style>(this)?.value(ctx, &name).into())
        })
        .method("getPropertyPriority", 1, |ctx, this, args| {
            let name = name_arg(ctx, args.arg(0))?;
            let style = ctx.receiver::<Style>(this)?;
            let is_important = style.with_block(ctx, |b| b.is_important(&name)).unwrap_or(false);
            Ok(Value::from(if is_important { "important" } else { "" }))
        })
        .method("setProperty", 2, |ctx, this, args| {
            let style = ctx.receiver::<Style>(this)?;
            let name = name_arg(ctx, args.arg(0))?;
            let value =
                if matches!(args.arg(1), Value::Null) { String::new() } else { args.arg(1).to_std_string(ctx)? };
            let priority = if args.arg(2).is_nullish() { String::new() } else { args.arg(2).to_std_string(ctx)? };
            if priority.is_empty() || priority.eq_ignore_ascii_case("important") {
                style.set(ctx, &name, &value, !priority.is_empty())?;
            }
            Ok(Value::Undefined)
        })
        .method("removeProperty", 1, |ctx, this, args| {
            let style = ctx.receiver::<Style>(this)?;
            let name = name_arg(ctx, args.arg(0))?;
            let old = style.value(ctx, &name);
            style.change(ctx, |block, _| {
                block.remove_property(&name);
                !old.is_empty()
            })?;
            Ok(old.into())
        })
        .finish();
    let global = ctx.global();
    drop(ctx.define(&global).value("CSSStyleDeclaration", class));
}
