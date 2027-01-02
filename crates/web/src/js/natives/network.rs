//! Direcciones, peticiones y navegación.

use super::*;

pub(super) fn url_parts(ctx: &mut Context, url: &Url) -> Value {
    let port = url.port().map_or(String::new(), |p| p.to_string());
    let host = url.host_str();
    let full = if port.is_empty() { host.clone() } else { format!("{host}:{port}") };
    let mark = |text: Option<&str>, mark: &str| match text {
        Some(text) if !text.is_empty() => format!("{mark}{text}"),
        _ => String::new(),
    };
    let parts = [
        url.href(),
        url.origin().to_string(),
        format!("{}:", url.scheme()),
        url.username().to_owned(),
        url.password().to_owned(),
        full,
        host,
        port,
        url.path(),
        mark(url.query(), "?"),
        mark(url.fragment(), "#"),
    ];
    let parts = parts.into_iter().map(Value::from).collect();
    ctx.new_array(parts).into()
}

pub(super) const NETWORK: &[(&str, NativeFn)] = &[
    ("url", |ctx, _, args| {
        // (texto, base o nada): las partes, o `null` si no se entiende.
        let own = text(ctx, args, 0)?;
        let parsed = if args.arg(1).is_undefined() {
            Url::parse(&own)
        } else {
            let base = text(ctx, args, 1)?;
            Url::parse(&base).and_then(|base| base.join(&own))
        };
        Ok(parsed.map_or(Value::Null, |url| url_parts(ctx, &url)))
    }),
    ("userAgent", |ctx, _, _| Ok(world(ctx).core.borrow().user_agent().into())),
    ("wantsPrivacy", |ctx, _, _| Ok(world(ctx).core.borrow().wants_privacy().into())),
    ("languages", |ctx, _, _| {
        let languages = world(ctx).place.tree.options.borrow().languages.clone();
        let list = languages.all().iter().map(|tag| tag.as_str().into()).collect();
        Ok(ctx.new_array(list).into())
    }),
    ("mayAsk", |ctx, _, args| {
        // (nombre, valor, si no pide permiso): si un guion puede poner esa cabecera en una petición.
        let (name, value) = (text(ctx, args, 0)?, text(ctx, args, 1)?);
        let is_simple = args.arg(2).to_boolean();
        Ok(match is_simple {
            true => faro_http::cors::is_simple_request_header(&name, &value),
            false => !faro_http::cors::is_forbidden_request_header(&name, &value),
        }
        .into())
    }),
    ("isTrustworthy", |ctx, _, args| {
        let url = text(ctx, args, 0)?;
        Ok(Url::parse(&url).is_ok_and(|url| faro_http::is_trustworthy(&url)).into())
    }),
    ("changeUrl", |ctx, _, args| {
        let (href, part, value) = (text(ctx, args, 0)?, text(ctx, args, 1)?, text(ctx, args, 2)?);
        let Ok(mut url) = Url::parse(&href) else { return Ok(Value::Null) };
        match part.as_str() {
            "protocol" => url.set_protocol(&value),
            "username" => url.set_username(&value),
            "password" => url.set_password(&value),
            "host" => url.set_host(&value),
            "hostname" => url.set_hostname(&value),
            "port" => url.set_port(&value),
            "pathname" => url.set_pathname(&value),
            "search" => url.set_search(&value),
            _ => url.set_hash(&value),
        }
        Ok(url_parts(ctx, &url))
    }),
    ("bareUrl", |ctx, _, args| {
        // Sin el fragmento.
        let url = text(ctx, args, 0)?;
        Ok(url.split('#').next().unwrap_or_default().into())
    }),
    ("parseQuery", |ctx, _, args| {
        let query = text(ctx, args, 0)?;
        let mut list = Vec::new();
        for (name, value) in faro_url::form::parse(&query) {
            list.push(ctx.new_array(vec![name.into(), value.into()]).into());
        }
        Ok(ctx.new_array(list).into())
    }),
    ("writeQuery", |ctx, _, args| {
        let mut pairs = Vec::new();
        for pair in items(ctx, args.arg(0))? {
            let pair = items(ctx, &pair)?;
            pairs.push((pair.arg(0).to_std_string(ctx)?, pair.arg(1).to_std_string(ctx)?));
        }
        Ok(faro_url::form::serialize(pairs).into())
    }),
    ("pageUrl", |ctx, _, _| Ok(world(ctx).core.borrow().url.href().into())),
    ("baseUrl", |ctx, _, _| Ok(world(ctx).core.borrow().base().href().into())),
    ("setPageUrl", |ctx, _, args| {
        // `history.pushState` y los cambios de `#`: la página sigue siendo la misma.
        let href = text(ctx, args, 0)?;
        if let Ok(url) = Url::parse(&href) {
            world(ctx).set_url(url);
        }
        Ok(Value::Undefined)
    }),
    ("navigate", |ctx, _, args| {
        // (dirección, lo que manda, su tipo, dónde, nombre para guardarlo, sustituye al actual): el marco que se va a mover, o null
        let url = text(ctx, args, 0)?;
        let post = if args.arg(1).is_nullish() { None } else { Some((bytes_arg(ctx, args, 1)?, text(ctx, args, 2)?)) };
        let request = Request {
            url,
            post,
            target: if args.arg(3).is_nullish() { String::new() } else { text(ctx, args, 3)? },
            frame: None,
            download: if args.arg(4).is_nullish() { None } else { Some(text(ctx, args, 4)?) },
            replaces: args.arg(5).to_boolean(),
        };
        let world = world(ctx);
        let moved = world.place.tree.go(&world, request);
        Ok(moved.map_or(Value::Null, |frame| frame.id.into()))
    }),
    ("fetch", |ctx, _, args| {
        // (dirección, método, cabeceras, cuerpo o null, función, condiciones): un número para cortarla
        let (href, method) = (text(ctx, args, 0)?, text(ctx, args, 1)?);
        let mut headers = Vec::new();
        for pair in items(ctx, args.arg(2))? {
            let pair = items(ctx, &pair)?;
            headers.push((pair.arg(0).to_std_string(ctx)?, pair.arg(1).to_std_string(ctx)?));
        }
        let body = if args.arg(3).is_nullish() { None } else { Some(bytes_arg(ctx, args, 3)?) };
        let callback = ctx.callable(args.arg(4))?;
        let world = world(ctx);
        let Ok(url) = Url::parse(&href) else { return Ok(Value::Null) };
        let mut words = [const { String::new() }; 4];
        for (word, value) in words.iter_mut().zip(items(ctx, args.arg(5))?) {
            *word = value.to_std_string(ctx)?;
        }
        let policy = fetch_policy(words.each_ref().map(String::as_str));
        let order = Order { method, headers, body, policy, ..world.core.borrow().order(url, Purpose::Fetch) };
        Ok((world.request(order, Waiting::Call(callback)) as f64).into())
    }),
    ("abort", |ctx, _, args| {
        let (id, world) = (number(ctx, args, 0)? as u64, world(ctx));
        let removed = world.waiting.borrow_mut().remove(&id);
        drop(removed);
        world.core.borrow().abort(id);
        Ok(Value::Undefined)
    }),
    ("cookies", |ctx, _, _| Ok(world(ctx).core.borrow().cookies().into())),
    ("setCookie", |ctx, _, args| {
        let cookie = text(ctx, args, 0)?;
        world(ctx).core.borrow().set_cookie(&cookie);
        Ok(Value::Undefined)
    }),
    ("encodeUtf8", |ctx, _, args| Ok(JsString::from_latin1(text(ctx, args, 0)?.as_bytes()).into())),
    ("decode", |ctx, _, args| {
        // (octetos, codificación, conserva la marca de orden)
        let body = bytes_arg(ctx, args, 0)?;
        let label = text(ctx, args, 1)?;
        let Some(encoding) = Encoding::for_label(&label) else { return Ok(Value::Null) };
        let keeps = args.arg(2).to_boolean();
        let skip =
            Encoding::for_bom(&body).filter(|(own, _)| !keeps && *own == encoding).map_or(0, |(_, length)| length);
        Ok(encoding.decode(&body[skip..]).into())
    }),
    ("isUtf8", |ctx, _, args| Ok(std::str::from_utf8(&bytes_arg(ctx, args, 0)?).is_ok().into())),
    ("encoding", |ctx, _, args| {
        let label = text(ctx, args, 0)?;
        Ok(text_or_null(Encoding::for_label(&label).map(|e| e.name().to_ascii_lowercase())))
    }),
    ("btoa", |ctx, _, args| {
        let own = args.arg(0).to_js_string(ctx)?;
        if own.view().units().any(|unit| unit > 255) {
            return Ok(Value::Null);
        }
        Ok(crate::base64::encode(&bytes(&own)).into())
    }),
    ("atob", |ctx, _, args| {
        let own = bytes_arg(ctx, args, 0)?;
        Ok(crate::base64::decode(&own).map_or(Value::Null, |out| JsString::from_latin1(&out).into()))
    }),
];
