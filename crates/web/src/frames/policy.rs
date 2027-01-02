//! Quién puede enmarcar a quién, y con qué permisos se queda lo enmarcado.

use faro_url::{Origin, Url};

use crate::network::Answer;

/// Lo que se le quita a un documento (HTML §7.1.5). Cada marco tiene al menos las restricciones del que lo contiene.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Sandbox(u16);

impl Sandbox {
    /// Su origen no es el de nadie, ni siquiera el de su propia dirección.
    pub const ORIGIN: Sandbox = Sandbox(1);
    pub const SCRIPTS: Sandbox = Sandbox(2);
    pub const FORMS: Sandbox = Sandbox(4);
    pub const POPUPS: Sandbox = Sandbox(8);
    /// `alert`, `confirm` y `prompt`.
    pub const MODALS: Sandbox = Sandbox(16);
    /// Llevar a otro sitio la página entera.
    pub const TOP: Sandbox = Sandbox(32);
    /// Lo mismo justo después de que la persona haya hecho algo.
    pub const TOP_BY_USER: Sandbox = Sandbox(64);
    pub const DOWNLOADS: Sandbox = Sandbox(128);
    const ALL: Sandbox = Sandbox(255);

    /// Lo que dice el atributo `sandbox`: lo prohíbe todo salvo lo que nombre.
    pub fn parse(text: &str) -> Sandbox {
        let mut out = Sandbox::ALL;
        for word in text.split_ascii_whitespace() {
            let allowed = match word.to_ascii_lowercase().as_str() {
                "allow-same-origin" => Sandbox::ORIGIN,
                "allow-scripts" => Sandbox::SCRIPTS,
                "allow-forms" => Sandbox::FORMS,
                "allow-popups" => Sandbox::POPUPS,
                "allow-modals" => Sandbox::MODALS,
                "allow-top-navigation" => Sandbox(Sandbox::TOP.0 | Sandbox::TOP_BY_USER.0),
                "allow-top-navigation-by-user-activation" => Sandbox::TOP_BY_USER,
                "allow-downloads" => Sandbox::DOWNLOADS,
                _ => continue,
            };
            out.0 &= !allowed.0;
        }
        out
    }

    pub fn with(self, other: Sandbox) -> Sandbox {
        Sandbox(self.0 | other.0)
    }

    /// Verdadero si tiene prohibido algo.
    pub fn forbids(self, what: Sandbox) -> bool {
        self.0 & what.0 != 0
    }
}

/// Todos los valores de una cabecera.
fn header<'a>(answer: &'a Answer, name: &'a str) -> impl Iterator<Item = &'a str> {
    answer.headers.iter().filter(move |(own, _)| own == name).map(|(_, value)| value.as_str())
}

/// Las directivas de cada una de las políticas de `Content-Security-Policy` que haya con ese nombre. Dentro de una política solo cuenta la primera.
fn directives<'a>(answer: &'a Answer, name: &'a str) -> impl Iterator<Item = &'a str> {
    let policies = header(answer, "content-security-policy").flat_map(|value| value.split(','));
    policies.filter_map(move |policy| {
        policy.split(';').map(str::trim).find_map(|directive| {
            let (own, value) = directive.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((directive, ""));
            own.eq_ignore_ascii_case(name).then_some(value)
        })
    })
}

/// Las restricciones que se pone a sí mismo un documento.
pub(crate) fn own_sandbox(answer: &Answer) -> Sandbox {
    directives(answer, "sandbox").fold(Sandbox::default(), |all, value| all.with(Sandbox::parse(value)))
}

/// Si un documento puede ponerse a pantalla completa, y si puede dejárselo a los que lleva dentro (Permissions Policy, con una sola de sus funciones).
#[derive(Clone, Debug)]
pub(crate) struct Filling {
    pub is_allowed: bool,
    /// A quién nombra su cabecera, si dice algo.
    list: Option<Vec<String>>,
}

/// Lo que decide de un marco el documento que lo contiene.
pub(crate) struct Embedding {
    pub outer: Filling,
    pub origin: Origin,
    /// Los atributos `allow` y `allowfullscreen`.
    pub allow: Option<String>,
    pub has_flag: bool,
    /// De quién es lo que nombra `src`.
    pub source: Option<Origin>,
}

impl Filling {
    /// La de un documento de ese origen que ha llegado así.
    pub fn of(answer: &Answer, around: Option<&Embedding>, own: &Origin) -> Filling {
        let list = named_to_fill(answer);
        let is_allowed = is_named(list.as_deref(), own, own) && around.is_none_or(|around| around.allows(own));
        Filling { is_allowed, list }
    }
}

impl Embedding {
    /// Le deja a un documento de ese origen. Si no dice nada, solo a los del suyo.
    fn allows(&self, own: &Origin) -> bool {
        if !self.outer.is_allowed || !is_named(self.outer.list.as_deref(), own, &self.origin) {
            return false;
        }
        let mut orders = self.allow.as_deref().unwrap_or_default().split(';').map(str::split_ascii_whitespace);
        let Some(named) = orders.find_map(|mut words| (words.next() == Some("fullscreen")).then_some(words)) else {
            return self.has_flag || *own == self.origin;
        };
        // Uno aislado no es de nadie, pero sigue siendo lo que se pidió.
        let is_source = || matches!(own, Origin::Opaque(_)) || self.source.as_ref() == Some(own);
        let mut named = named.peekable();
        if named.peek().is_none() {
            return is_source();
        }
        named.any(|word| match word {
            "'src'" => is_source(),
            word => matches(word, own, &self.origin),
        })
    }
}

/// Si una lista nombra a un origen. Sin lista, a todos. `own` es de quién es la lista.
fn is_named(list: Option<&[String]>, origin: &Origin, own: &Origin) -> bool {
    list.is_none_or(|list| list.iter().any(|word| (word == "self" && origin == own) || matches(word, origin, own)))
}

/// A quién nombra la cabecera `Permissions-Policy` para la pantalla completa: `fullscreen=(self "https://a.es")`, `fullscreen=*`.
fn named_to_fill(answer: &Answer) -> Option<Vec<String>> {
    // Dentro de cada lista no hay comas.
    let members = header(answer, "permissions-policy").flat_map(|value| value.split(','));
    let value = members.filter_map(|member| member.trim().strip_prefix("fullscreen=")).last()?;
    let value = value.split(';').next().unwrap_or_default().trim();
    let inside = value.strip_prefix('(').and_then(|value| value.strip_suffix(')')).unwrap_or(value);
    Some(inside.split_ascii_whitespace().map(|word| word.trim_matches('"').to_owned()).collect())
}

/// Si lo que ha llegado se deja poner dentro de esos documentos, del más cercano al de fuera. `Err` dice qué lo impide.
///
/// `frame-ancestors` manda sobre `X-Frame-Options` cuando están las dos (CSP 3 §7.7.1).
pub(crate) fn may_embed(answer: &Answer, ancestors: &[Origin]) -> Result<(), String> {
    let own = answer.url.origin();
    let mut has_policy = false;
    for value in directives(answer, "frame-ancestors") {
        has_policy = true;
        let is_allowed = |origin: &Origin| value.split_ascii_whitespace().any(|source| matches(source, origin, &own));
        if !ancestors.iter().all(is_allowed) {
            return Err(format!("su política es «frame-ancestors {}»", value.trim()));
        }
    }
    if has_policy {
        return Ok(());
    }
    let mut values: Vec<String> = Vec::new();
    for value in header(answer, "x-frame-options").flat_map(|value| value.split(',')) {
        let value = value.trim().to_ascii_lowercase();
        if !value.is_empty() && !values.contains(&value) {
            values.push(value);
        }
    }
    let is_known = |value: &String| matches!(value.as_str(), "deny" | "sameorigin" | "allowall");
    let is_forbidden = match &values[..] {
        [] => false,
        [one] if one == "deny" => true,
        [one] if one == "sameorigin" => ancestors.iter().any(|origin| *origin != own),
        [_] => false,
        // Si dice cosas distintas y alguna se entiende, no se sabe qué quería: mejor no.
        many => many.iter().any(is_known),
    };
    if is_forbidden { Err(format!("ha dicho «X-Frame-Options: {}»", values.join(", "))) } else { Ok(()) }
}

/// Si un origen es de los que nombra una expresión de CSP.
fn matches(source: &str, origin: &Origin, own: &Origin) -> bool {
    if source.eq_ignore_ascii_case("'self'") {
        return origin == own;
    }
    let Origin::Tuple(scheme, host, port) = origin else { return false };
    let own_scheme = if let Origin::Tuple(scheme, ..) = own { scheme.as_str() } else { "" };
    // Lo que vale sin cifrar vale también cifrado.
    let fits = |wanted: &str| {
        wanted.eq_ignore_ascii_case(scheme) || (wanted.eq_ignore_ascii_case("http") && scheme == "https")
    };
    if source == "*" {
        return matches!(scheme.as_str(), "http" | "https") || scheme == own_scheme;
    }
    if let Some(wanted) = source.strip_suffix(':') {
        return fits(wanted);
    }
    let (is_scheme, rest) = match source.split_once("://") {
        Some((wanted, rest)) => (fits(wanted), rest),
        None => (fits(own_scheme), source),
    };
    if !is_scheme {
        return false;
    }
    let place = rest.split('/').next().unwrap_or_default();
    let (name, wanted_port) = match place.rsplit_once(':') {
        Some((name, port)) if port == "*" || port.bytes().all(|b| b.is_ascii_digit()) => (name, Some(port)),
        _ => (place, None),
    };
    let host = host.to_string().to_ascii_lowercase();
    let name = name.to_ascii_lowercase();
    let is_host = match name.strip_prefix('*') {
        Some("") => true,
        Some(suffix) => suffix.starts_with('.') && host.len() > suffix.len() && host.ends_with(suffix),
        None => host == name,
    };
    let default = if scheme == "https" { 443 } else { 80 };
    is_host
        && match wanted_port {
            None => *port == default,
            Some("*") => true,
            Some(wanted) => wanted.parse() == Ok(*port) || (wanted == "80" && *port == 443),
        }
}

/// Las direcciones que una página puede pedir para un marco o para la ventana entera. Los archivos de este equipo solo los abre la persona u otro
/// archivo, y las páginas del propio navegador, nadie más que él.
pub(crate) fn may_open(from: &Url, to: &Url) -> bool {
    match to.scheme() {
        // En el historial y en los marcadores también hay archivos.
        "file" => matches!(from.scheme(), "file" | "faro"),
        "faro" => from.scheme() == "faro",
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("es una dirección")
    }

    fn check(name: &str, value: &str, ancestors: &[&str]) -> bool {
        let mut answer = Answer::local(url("https://b.es/x"), Some("text/html"), Vec::new());
        answer.headers = value.split('|').map(|value| (name.to_owned(), value.to_owned())).collect();
        let ancestors: Vec<Origin> = ancestors.iter().map(|a| url(a).origin()).collect();
        may_embed(&answer, &ancestors).is_ok()
    }

    #[test]
    fn quien_deja_ponerse_a_pantalla_completa() {
        let origin = |text: &str| url(text).origin();
        let answer = |policy: Option<&str>| {
            let mut answer = Answer::local(url("https://a.es/"), Some("text/html"), Vec::new());
            answer.headers.extend(policy.map(|policy| ("permissions-policy".to_owned(), policy.to_owned())));
            answer
        };
        // El de fuera es siempre `a.es`, y el marco pide algo de `b.es`. Las respuestas a los atributos son las de Chromium.
        let (a, b, c) = (origin("https://a.es/"), origin("https://b.es/"), origin("https://c.es/"));
        let allows = |policy: Option<&str>, allow: Option<&str>, has_flag: bool, own: &Origin| {
            let (outer, allow) = (Filling::of(&answer(policy), None, &a), allow.map(str::to_owned));
            let around = Embedding { outer, origin: a.clone(), allow, has_flag, source: Some(b.clone()) };
            Filling::of(&answer(None), Some(&around), own).is_allowed
        };
        assert!(allows(None, None, false, &a) && !allows(None, None, false, &b));
        assert!(allows(None, None, true, &b) && allows(None, Some("camera; fullscreen *"), false, &b));
        assert!(allows(None, Some("fullscreen"), false, &b) && allows(None, Some("fullscreen;"), false, &b));
        assert!(allows(None, Some("fullscreen 'src'"), false, &b) && !allows(None, Some("fullscreen"), false, &c));
        assert!(
            !allows(None, Some("fullscreen 'self'"), false, &b) && allows(None, Some("fullscreen 'self'"), false, &a)
        );
        assert!(
            !allows(None, Some("fullscreen 'none'"), true, &b) && !allows(None, Some("fullscreen 'none'"), true, &a)
        );
        assert!(!allows(None, Some("fullscreen https://c.es"), true, &b));
        assert!(allows(None, Some("fullscreen https://c.es"), false, &c));
        assert!(!allows(None, Some("fullscreen, camera"), false, &b) && !allows(None, Some("FULLSCREEN"), false, &b));
        assert!(!allows(None, Some("fullscreen 'none'; fullscreen *"), false, &b), "cuenta la primera");
        let isolated = Origin::opaque();
        assert!(!allows(None, None, false, &isolated) && allows(None, Some("fullscreen"), false, &isolated));
        // La cabecera del de fuera manda sobre sus marcos.
        assert!(!allows(Some("camera=(), fullscreen=()"), None, true, &b));
        assert!(
            !allows(Some("fullscreen=(self)"), None, true, &b) && allows(Some("fullscreen=(self)"), None, false, &a)
        );
        assert!(allows(Some("fullscreen=(self \"https://b.es\")"), None, true, &b));
        assert!(allows(Some("fullscreen=*"), None, true, &b) && allows(Some("camera=()"), None, true, &b));
        let own = |policy: &str| Filling::of(&answer(Some(policy)), None, &a).is_allowed;
        assert!(
            !own("fullscreen=()")
                && own("fullscreen=self")
                && own("fullscreen=*")
                && !own("fullscreen=(\"https://b.es\")")
        );
    }

    #[test]
    fn x_frame_options() {
        let xfo = |value: &str, ancestors: &[&str]| check("x-frame-options", value, ancestors);
        assert!(!xfo("DENY", &["https://b.es/"]) && !xfo(" deny ", &["https://a.es/"]));
        assert!(xfo("SAMEORIGIN", &["https://b.es/"]) && !xfo("sameorigin", &["https://a.es/"]));
        // Cuentan todos los de fuera, no solo el primero.
        assert!(!xfo("SAMEORIGIN", &["https://b.es/", "https://a.es/"]));
        assert!(xfo("ALLOW-FROM https://a.es/", &["https://a.es/"]) && xfo("nada", &["https://a.es/"]));
        assert!(!xfo("SAMEORIGIN, DENY", &["https://b.es/"]) && !xfo("SAMEORIGIN|nada", &["https://b.es/"]));
        assert!(xfo("SAMEORIGIN, sameorigin", &["https://b.es/"]));
    }

    #[test]
    fn frame_ancestors() {
        let csp = |value: &str, ancestors: &[&str]| check("content-security-policy", value, ancestors);
        assert!(!csp("frame-ancestors 'none'", &["https://b.es/"]) && !csp("frame-ancestors", &["https://b.es/"]));
        assert!(csp("default-src x; Frame-Ancestors 'self'", &["https://b.es/"]));
        assert!(!csp("frame-ancestors 'self'", &["https://b.es/", "https://a.es/"]));
        assert!(csp("frame-ancestors https://a.es https://c.es", &["https://a.es/", "https://c.es/"]));
        assert!(csp("frame-ancestors a.es", &["https://a.es/"]) && !csp("frame-ancestors a.es", &["http://a.es/"]));
        assert!(csp("frame-ancestors http://a.es:80", &["https://a.es/"]));
        assert!(
            csp("frame-ancestors *.a.es", &["https://x.a.es/"]) && !csp("frame-ancestors *.a.es", &["https://a.es/"])
        );
        assert!(
            !csp("frame-ancestors *.a.es", &["https://xa.es/"]) && csp("frame-ancestors https:", &["https://z.es/"])
        );
        assert!(
            !csp("frame-ancestors a.es", &["https://a.es:8080/"])
                && csp("frame-ancestors a.es:*", &["https://a.es:8080/"])
        );
        // Todas las políticas se tienen que cumplir. Un documento sin origen no cumple ninguna.
        assert!(!csp("frame-ancestors *|frame-ancestors 'none'", &["https://a.es/"]));
        assert!(!csp("frame-ancestors *", &["data:,x"]) && csp("default-src 'none'", &["https://a.es/"]));
    }

    #[test]
    fn restricciones() {
        let all = Sandbox::parse("");
        assert!(all.forbids(Sandbox::SCRIPTS) && all.forbids(Sandbox::ORIGIN) && all.forbids(Sandbox::TOP_BY_USER));
        let some = Sandbox::parse("ALLOW-scripts allow-top-navigation otra");
        assert!(!some.forbids(Sandbox::SCRIPTS) && !some.forbids(Sandbox::TOP) && some.forbids(Sandbox::FORMS));
        assert!(some.with(all).forbids(Sandbox::SCRIPTS), "se suman");
        assert!(
            !may_open(&url("https://a.es/"), &url("file:///etc/hosts"))
                && !may_open(&url("data:,x"), &url("faro:ajustes"))
        );
        assert!(
            may_open(&url("file:///a.html"), &url("file:///b.html"))
                && may_open(&url("file:///a"), &url("https://a.es/"))
        );
    }
}
