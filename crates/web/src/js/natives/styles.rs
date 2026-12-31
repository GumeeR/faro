//! Hojas de estilos y estilos calculados.

use super::*;

pub(super) const STYLES: &[(&str, NativeFn)] = &[
    ("inlineStyle", |ctx, _, args| Ok(style_object(ctx, Style::Inline(node(ctx, args, 0))).into())),
    ("computedStyle", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let pseudo = if args.arg(1).is_nullish() { String::new() } else { text(ctx, args, 1)? };
        let which = PseudoElement::from_name(pseudo.trim_start_matches(':'));
        // Sin los dos puntos no es un pseudoelemento, sino como no decir nada.
        let is_unknown = which.is_none() && pseudo.starts_with(':');
        Ok(style_object(ctx, if is_unknown { Style::Nothing } else { Style::Computed(node, which) }).into())
    }),
    ("ruleStyle", |ctx, _, args| {
        let path = path_arg(ctx, args.arg(1))?;
        Ok(style_object(ctx, Style::Rule(node(ctx, args, 0), path)).into())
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
        world.core.borrow_mut().refresh_sheets();
        let owners: Vec<NodeId> = world.core.borrow().sheets.owners(root).collect();
        Ok(nodes(ctx, &owners))
    }),
    ("hasSheet", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        world.core.borrow_mut().refresh_sheets();
        let is_ready = world.core.borrow().sheets.is_ready(node);
        Ok(is_ready.into())
    }),
    ("constructSheet", |ctx, _, args| {
        let (node, css) = (node(ctx, args, 0), text(ctx, args, 1)?);
        world(ctx).core.borrow_mut().construct_sheet(node, &css);
        Ok(Value::Undefined)
    }),
    ("adoptSheets", |ctx, _, args| {
        // (documento o raíz de sombra, los elementos que nombran a las hojas)
        let root = node(ctx, args, 0);
        let owners = ctx.list_from_iterable(args.arg(1))?.iter().filter_map(|v| as_node(ctx, v)).collect();
        world(ctx).core.borrow_mut().sheets.adopt(root, owners);
        Ok(Value::Undefined)
    }),
    ("sheetDisabled", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        if !args.arg(1).is_undefined() {
            world.core.borrow_mut().sheets.set_disabled(node, args.arg(1).to_boolean());
        }
        let is_disabled = world.core.borrow().sheets.is_disabled(node);
        Ok(is_disabled.into())
    }),
    ("rules", |ctx, _, args| {
        // (dueño, camino de la hoja, regla que las contiene o nada)
        let (owner, path) = (node(ctx, args, 0), path_arg(ctx, args.arg(1))?);
        let parent = if args.arg(2).is_undefined() { None } else { Some(args.arg(2).to_uint32(ctx)?) };
        let world = world(ctx);
        let list: Vec<Value> = {
            let core = world.core.borrow();
            core.sheets.sheet(owner, &path).map_or(Vec::new(), |sheet| {
                let rules = parent.map_or(sheet.rules(), |p| sheet.children(RuleId::from_number(p)));
                rules.iter().map(|id| id.number().into()).collect()
            })
        };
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
                    Rule::Layer(_) => ("CSSLayerBlockRule", String::new()),
                    Rule::LayerStatement(_) => ("CSSLayerStatementRule", String::new()),
                    Rule::Import(rule) => ("CSSImportRule", rule.url.as_str().to_owned()),
                    Rule::FontFace(_) => ("CSSFontFaceRule", String::new()),
                    Rule::Keyframes(rule) => ("CSSKeyframesRule", rule.name.to_string()),
                    Rule::Keyframe(_) => ("CSSKeyframeRule", String::new()),
                    Rule::Property(_) => ("CSSPropertyRule", String::new()),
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
