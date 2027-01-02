//! Hojas de estilos y estilos calculados.

use super::*;

pub(super) const STYLES: &[(&str, NativeFn)] = &[
    ("inlineStyle", |ctx, _, args| {
        let style = Style::Inline(held(ctx, args, 0));
        Ok(style_object(ctx, style).into())
    }),
    ("computedStyle", |ctx, _, args| {
        let element = held(ctx, args, 0);
        let pseudo = if args.arg(1).is_nullish() { String::new() } else { text(ctx, args, 1)? };
        let which = PseudoElement::from_name(pseudo.trim_start_matches(':'));
        // Sin los dos puntos no es un pseudoelemento, sino como no decir nada.
        let is_unknown = which.is_none() && pseudo.starts_with(':');
        Ok(style_object(ctx, if is_unknown { Style::Nothing } else { Style::Computed(element, which) }).into())
    }),
    ("ruleStyle", |ctx, _, args| {
        let path = path_arg(ctx, args.arg(1))?;
        let owner = held(ctx, args, 0);
        let style = if args.arg(2).to_boolean() { Style::Placement(owner, path) } else { Style::Rule(owner, path) };
        Ok(style_object(ctx, style).into())
    }),
    ("matchMedia", |ctx, _, args| {
        let query = text(ctx, args, 0)?;
        let list = MediaList::parse(&query);
        let does_match = list.matches(world(ctx).core.borrow().styles.device());
        let list = vec![does_match.into(), list.to_string().into()];
        Ok(ctx.new_array(list).into())
    }),
    ("supports", |ctx, _, args| {
        let first = text(ctx, args, 0)?;
        if args.arg(1).is_undefined() {
            return Ok(supports_condition(&first).into());
        }
        let value = text(ctx, args, 1)?;
        Ok(supports_declaration(&first, &value).into())
    }),
    ("sheetOwners", |ctx, _, args| {
        // Los elementos que dan hojas al documento o a una raíz de sombra.
        let root = node(ctx, args, 0);
        let world = world(ctx);
        let owners = world.core.borrow_mut().sheet_owners(root);
        Ok(nodes(ctx, &owners))
    }),
    ("hasSheet", |ctx, _, args| {
        // El número de la hoja que da un elemento, o 0
        let node = node(ctx, args, 0);
        let serial = world(ctx).core.borrow_mut().sheet_serial(node);
        Ok(serial.into())
    }),
    ("constructSheet", |ctx, _, args| {
        let (node, css) = (node(ctx, args, 0), text(ctx, args, 1)?);
        world(ctx).core.borrow_mut().construct_sheet(node, &css);
        Ok(Value::Undefined)
    }),
    ("adoptSheets", |ctx, _, args| {
        // (documento o raíz de sombra, los elementos que nombran a las hojas)
        let root = node(ctx, args, 0);
        let owners = items(ctx, args.arg(1))?.iter().filter_map(|v| as_node(ctx, v)).collect();
        world(ctx).core.borrow_mut().sheets.adopt(root, owners);
        Ok(Value::Undefined)
    }),
    ("sheetDisabled", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        world.core.borrow_mut().sheet_serial(node);
        if !args.arg(1).is_undefined() {
            world.core.borrow_mut().sheets.set_disabled(node, args.arg(1).to_boolean());
        }
        let is_disabled = world.core.borrow().sheets.is_disabled(node);
        Ok(is_disabled.into())
    }),
    ("rules", |ctx, _, args| {
        // (dueño, camino de la hoja, regla que las contiene o nada, puesto): los números de todas, o el de una.
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let parent = if args.arg(2).is_undefined() { None } else { Some(args.arg(2).to_uint32(ctx)?) };
        let world = world(ctx);
        let only = if args.arg(3).is_undefined() { None } else { Some(args.arg(3).to_uint32(ctx)? as usize) };
        let list: Vec<Value> = {
            let core = world.core.borrow();
            core.sheets.sheet(owner, &path).map_or(Vec::new(), |sheet| {
                let rules = parent.map_or(sheet.rules(), |p| sheet.children(RuleId::from_number(p)));
                let wanted = only.map_or(rules, |at| rules.get(at..=at).unwrap_or_default());
                wanted.iter().map(|id| id.number().into()).collect()
            })
        };
        if only.is_some() {
            return Ok(list.first().cloned().unwrap_or_default());
        }
        Ok(ctx.new_array(list).into())
    }),
    ("rule", |ctx, _, args| {
        // [tipo, texto completo, selector o condición, si ha llegado la hoja que importa]
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let id = RuleId::from_number(args.arg(2).to_uint32(ctx)?);
        let world = world(ctx);
        let found = {
            let core = world.core.borrow();
            core.sheets.sheet(owner, &path).map(|sheet| {
                let (kind, head) = match sheet.rule(id) {
                    Rule::Style(rule) => ("CSSStyleRule", rule.selectors.to_string()),
                    Rule::Media(media) => ("CSSMediaRule", media.to_string()),
                    Rule::Supports(_) => ("CSSSupportsRule", String::new()),
                    Rule::Container(rule) => ("CSSContainerRule", rule.condition_text()),
                    Rule::Layer(name) => {
                        ("CSSLayerBlockRule", name.as_ref().map_or_else(String::new, ToString::to_string))
                    }
                    Rule::LayerStatement(_) => ("CSSLayerStatementRule", String::new()),
                    Rule::Import(rule) => ("CSSImportRule", rule.url.as_str().to_owned()),
                    Rule::FontFace(_) => ("CSSFontFaceRule", String::new()),
                    Rule::Keyframes(rule) => ("CSSKeyframesRule", rule.name.to_string()),
                    Rule::Keyframe(_) => ("CSSKeyframeRule", String::new()),
                    Rule::Property(_) => ("CSSPropertyRule", String::new()),
                    Rule::PositionTry(rule) => ("CSSPositionTryRule", rule.name.0.to_string()),
                    Rule::Page(_) => ("CSSPageRule", String::new()),
                    Rule::Namespace(_) => ("CSSNamespaceRule", String::new()),
                    _ => ("CSSRule", String::new()),
                };
                (kind, sheet.css_text(id), head)
            })
        };
        let Some((kind, css, head)) = found else { return Ok(Value::Null) };
        Ok(ctx.new_array(vec![kind.into(), css.into(), head.into()]).into())
    }),
    ("setSelector", |ctx, _, args| {
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let id = RuleId::from_number(args.arg(2).to_uint32(ctx)?);
        let selector = text(ctx, args, 3)?;
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        Ok(core.sheets.sheet_mut(owner, &path).is_some_and(|s| s.set_selector_text(id, &selector)).into())
    }),
    ("fontFaceStyle", |ctx, _, args| {
        let path = path_arg(ctx, args.arg(1))?;
        let style = Style::FontFace(held(ctx, args, 0), path);
        Ok(style_object(ctx, style).into())
    }),
    ("appendKeyframe", |ctx, _, args| {
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let id = RuleId::from_number(args.arg(2).to_uint32(ctx)?);
        let text = text(ctx, args, 3)?;
        let world = world(ctx);
        if let Some(sheet) = world.core.borrow_mut().sheets.sheet_mut(owner, &path) {
            sheet.append_keyframe(id, &text);
        }
        Ok(Value::Undefined)
    }),
    ("ruleMedia", |ctx, _, args| {
        // Las consultas de un `@import`.
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let id = RuleId::from_number(args.arg(2).to_uint32(ctx)?);
        let world = world(ctx);
        let found = world.core.borrow().sheets.sheet(owner, &path).map(|sheet| match sheet.rule(id) {
            Rule::Import(rule) => rule.media.to_string(),
            _ => String::new(),
        });
        Ok(found.unwrap_or_default().into())
    }),
    ("setRuleMedia", |ctx, _, args| {
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let id = RuleId::from_number(args.arg(2).to_uint32(ctx)?);
        let query = text(ctx, args, 3)?;
        let world = world(ctx);
        if let Some(media) = world.core.borrow_mut().sheets.sheet_mut(owner, &path).and_then(|s| s.media_mut(id)) {
            *media = MediaList::parse(&query);
        }
        Ok(Value::Undefined)
    }),
    ("editMedia", |ctx, _, args| {
        // (lista, consulta, si se quita). Devuelve cómo queda, o `null` si no estaba lo que se quería quitar.
        let (list, query) = (text(ctx, args, 0)?, text(ctx, args, 1)?);
        let mut list = MediaList::parse(&list);
        if !args.arg(2).to_boolean() {
            // Como Chromium, una que ya está se queda donde estaba.
            if !list.clone().delete(&query) {
                list.append(&query);
            }
        } else if !list.delete(&query) {
            return Ok(Value::Null);
        }
        let items: Vec<Value> = (0..list.len()).filter_map(|i| list.item(i)).map(Value::from).collect();
        Ok(ctx.new_array(items).into())
    }),
    ("insertRule", |ctx, _, args| {
        // (dueño, camino, regla que la contiene o nada, texto, sitio). Devuelve un texto si no se puede.
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let parent =
            if args.arg(2).is_undefined() { None } else { Some(RuleId::from_number(args.arg(2).to_uint32(ctx)?)) };
        let (rule, index) = (text(ctx, args, 3)?, args.arg(4).to_uint32(ctx)? as usize);
        let world = world(ctx);
        let result =
            world.core.borrow_mut().sheets.sheet_mut(owner, &path).map(|s| s.insert_rule(parent, &rule, index));
        Ok(match result {
            Some(Err(error)) => format!("{error:?}").into(),
            _ => Value::Undefined,
        })
    }),
    ("deleteRule", |ctx, _, args| {
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let parent =
            if args.arg(2).is_undefined() { None } else { Some(RuleId::from_number(args.arg(2).to_uint32(ctx)?)) };
        let index = args.arg(3).to_uint32(ctx)? as usize;
        let world = world(ctx);
        let result = world.core.borrow_mut().sheets.sheet_mut(owner, &path).map(|s| s.delete_rule(parent, index));
        Ok(match result {
            Some(Err(error)) => format!("{error:?}").into(),
            _ => Value::Undefined,
        })
    }),
];
