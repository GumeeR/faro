//! Cookies (RFC 6265bis): quién puede ponerlas, a quién se mandan y qué ve de ellas `document.cookie`.

mod parse;
mod suffix;

use std::sync::{Mutex, MutexGuard, PoisonError};

use faro_url::{Host, Url};

pub use parse::SameSite;
pub use suffix::{public_suffix, registrable_domain};

use crate::fetch::site;
use crate::headers;

/// Las que se guardan por sitio, como en Chromium. Al pasarse se van las que menos se usan.
const MAX_PER_SITE: usize = 180;
/// Las que se guardan en total.
const MAX_TOTAL: usize = 3300;

/// Una cookie guardada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cookie {
    /// Nombre. Puede estar vacío.
    pub name: String,
    /// Valor, con sus comillas si las trajo.
    pub value: String,
    /// Dominio al que pertenece, sin punto delante.
    pub domain: String,
    /// Se manda solo a ese dominio, no a los que cuelgan de él.
    pub host_only: bool,
    /// Ruta desde la que se manda.
    pub path: String,
    /// Solo por conexiones seguras.
    pub secure: bool,
    /// Los guiones no la ven.
    pub http_only: bool,
    /// Qué pasa en las peticiones que empiezan en otro sitio.
    pub same_site: SameSite,
    /// Cuándo caduca, en segundos desde 1970. `None` si dura hasta que se cierre el navegador.
    pub expires: Option<i64>,
    created: u64,
    used: u64,
}

/// Qué relación hay entre quien pide y a quién se le pide. Decide qué cookies acompañan a la petición.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SiteContext {
    /// Otro sitio, y no es una navegación: solo las `SameSite=None`.
    CrossSite,
    /// Se llega desde otro sitio, pero es una navegación que no cambia nada: también las `Lax`.
    Lax,
    /// Todo pasa dentro del mismo sitio.
    Strict,
}

/// Todas las cookies. Se puede usar desde varios hilos.
///
/// El tiempo entra por parámetro, en segundos desde 1970.
///
/// ```
/// use faro_http::CookieJar;
/// use faro_url::Url;
///
/// let (jar, page, now) = (CookieJar::new(), Url::parse("https://ejemplo.es/a/")?, 1_700_000_000);
/// jar.set_document_cookie(&page, &page, "tema=oscuro; max-age=60", now);
/// jar.set_document_cookie(&page, &page, "invisible=1; path=/otra", now);
/// assert_eq!(jar.document_cookie(&page, &page, now), "tema=oscuro");
/// assert_eq!(jar.document_cookie(&page, &page, now + 61), "");
/// # Ok::<(), faro_url::ParseError>(())
/// ```
#[derive(Debug, Default)]
pub struct CookieJar(Mutex<Jar>);

#[derive(Debug, Default)]
struct Jar {
    cookies: Vec<Cookie>,
    /// Reloj que solo avanza: ordena por antigüedad mejor que uno de segundos.
    ticks: u64,
}

impl CookieJar {
    /// Sin ninguna.
    pub fn new() -> CookieJar {
        CookieJar::default()
    }

    fn lock(&self) -> MutexGuard<'_, Jar> {
        // Ninguna operación deja la lista a medias, así que sigue valiendo aunque un hilo haya entrado en pánico.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lo que devuelve `document.cookie` en un documento, siendo `top_level` la dirección del documento principal de su pestaña.
    pub fn document_cookie(&self, url: &Url, top_level: &Url, now: i64) -> String {
        let text = self.lock().matching(url, script_context(url, top_level), true, now);
        utf8(&text)
    }

    /// Lo que hace `document.cookie = texto`. Si no se puede guardar, no pasa nada, ni el guion se entera.
    pub fn set_document_cookie(&self, url: &Url, top_level: &Url, text: &str, now: i64) {
        // En la red son bytes: los que no son ASCII viajan en UTF-8.
        self.lock().set(&headers::from_bytes(text.as_bytes()), url, script_context(url, top_level), true, now);
    }

    /// Valor de `Cookie` para una petición, o vacío si no hay ninguna que mandar.
    pub(crate) fn for_request(&self, url: &Url, context: SiteContext, now: i64) -> String {
        self.lock().matching(url, context, false, now)
    }

    /// Guarda lo que diga una cabecera `Set-Cookie`.
    pub(crate) fn receive(&self, header: &str, url: &Url, context: SiteContext, now: i64) {
        self.lock().set(header, url, context, false, now);
    }

    /// Copia de todas las que no han caducado, para enseñarlas.
    pub fn list(&self, now: i64) -> Vec<Cookie> {
        self.lock().cookies.iter().filter(|c| !c.is_expired(now)).cloned().collect()
    }

    /// Las que duran más que el navegador, para guardarlas: una por línea, con los campos separados por tabuladores.
    pub fn export(&self, now: i64) -> String {
        let mut out = String::new();
        for c in self.list(now) {
            let Some(expires) = c.expires else { continue };
            let flags = [(c.host_only, 'h'), (c.secure, 's'), (c.http_only, 'o')];
            let flags: String = flags.iter().filter(|(on, _)| *on).map(|(_, letter)| letter).collect();
            let fields = [&c.domain, &c.path, &c.name, &c.value].map(String::as_str).join("\t");
            out += &format!("{expires}\t-{flags}\t{:?}\t{fields}\n", c.same_site);
        }
        out
    }

    /// Recupera lo que escribió [`export`](Self::export). Las líneas que no se entienden y las cookies caducadas se saltan.
    pub fn import(&self, text: &str, now: i64) {
        let mut jar = self.lock();
        for line in text.lines() {
            let fields: Vec<&str> = line.splitn(7, '\t').collect();
            let [expires, flags, same_site, domain, path, name, value] = fields[..] else { continue };
            let Some(expires) = expires.parse().ok().filter(|at| *at > now) else { continue };
            let every = [SameSite::Strict, SameSite::Lax, SameSite::None];
            let same_site = every.into_iter().find(|s| format!("{s:?}") == same_site).unwrap_or(SameSite::Lax);
            jar.ticks += 1;
            let ticks = jar.ticks;
            jar.cookies.push(Cookie {
                name: name.to_owned(),
                value: value.to_owned(),
                domain: domain.to_owned(),
                host_only: flags.contains('h'),
                path: path.to_owned(),
                secure: flags.contains('s'),
                http_only: flags.contains('o'),
                same_site,
                expires: Some(expires),
                created: ticks,
                used: ticks,
            });
        }
    }

    /// Se queda solo con las que cumplan una condición.
    pub fn retain(&self, keep: impl FnMut(&Cookie) -> bool) {
        self.lock().cookies.retain(keep);
    }
}

fn script_context(url: &Url, top_level: &Url) -> SiteContext {
    if site::is_same_site(url, top_level) { SiteContext::Strict } else { SiteContext::CrossSite }
}

fn utf8(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    headers::push_bytes(&mut bytes, text);
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Cookie {
    fn is_expired(&self, now: i64) -> bool {
        self.expires.is_some_and(|time| time <= now)
    }

    fn matches(&self, url: &Url, host: &str) -> bool {
        let domain = if self.host_only { host == self.domain } else { domain_matches(host, &self.domain) };
        domain && path_matches(&url.path(), &self.path) && (!self.secure || site::is_trustworthy(url))
    }
}

/// Si un servidor es un dominio o cuelga de él.
fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|before| before.ends_with('.') && !before.starts_with('['))
}

/// Si una ruta es otra o está dentro de ella. `/ab` no está dentro de `/a`.
fn path_matches(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || prefix.ends_with('/'))
}

/// La carpeta de una dirección: la ruta de las cookies que no dicen otra.
fn default_path(url: &Url) -> String {
    let path = url.path();
    match path.rfind('/') {
        Some(slash) if slash > 0 => path[..slash].to_owned(),
        _ => "/".to_owned(),
    }
}

/// Los nombres con estos prefijos prometen cómo se puso la cookie, y el navegador lo hace cumplir. El servidor solo recibe el nombre y el
/// valor: es la única forma que tiene de saberlo.
fn keeps_its_promises(cookie: &Cookie, text: &parse::Parsed, from_script: bool) -> bool {
    let has =
        |text: &str, prefix: &str| text.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix));
    // Sin nombre, un valor `__Host-a=1` se confundiría con la cookie de ese nombre.
    if cookie.name.is_empty() {
        return !["__Secure-", "__Host-", "__Http-", "__Host-Http-"].iter().any(|prefix| has(&cookie.value, prefix));
    }
    let is_from_http = cookie.http_only && !from_script;
    let is_bound = cookie.host_only && text.path.as_deref() == Some("/");
    let is_host = has(&cookie.name, "__Host-");
    let is_http = has(&cookie.name, "__Http-") || has(&cookie.name, "__Host-Http-");
    let is_secure = is_host || is_http || has(&cookie.name, "__Secure-");
    (!is_secure || cookie.secure) && (!is_host || is_bound) && (!is_http || is_from_http)
}

impl Jar {
    fn tick(&mut self) -> u64 {
        self.ticks += 1;
        self.ticks
    }

    /// Las cookies que corresponden a una dirección, unidas como en la cabecera `Cookie`.
    fn matching(&mut self, url: &Url, context: SiteContext, from_script: bool, now: i64) -> String {
        let tick = self.tick();
        let host = url.host_str();
        if host.is_empty() {
            return String::new();
        }
        self.cookies.retain(|cookie| !cookie.is_expired(now));
        let is_allowed = |cookie: &Cookie| match cookie.same_site {
            SameSite::None => true,
            SameSite::Lax => context >= SiteContext::Lax,
            SameSite::Strict => context == SiteContext::Strict,
        };
        let found = self
            .cookies
            .iter_mut()
            .filter(|cookie| cookie.matches(url, &host) && is_allowed(cookie) && !(from_script && cookie.http_only));
        let mut found: Vec<&mut Cookie> = found.collect();
        // Primero las de ruta más larga y, entre iguales, las más antiguas: hay servidores que solo miran la primera de cada nombre.
        found.sort_by_key(|cookie| (std::cmp::Reverse(cookie.path.len()), cookie.created));
        let mut text = String::new();
        for cookie in found {
            cookie.used = tick;
            if !text.is_empty() {
                text.push_str("; ");
            }
            if !cookie.name.is_empty() {
                text.push_str(&cookie.name);
                text.push('=');
            }
            text.push_str(&cookie.value);
        }
        text
    }

    /// Guarda una cookie si quien la pone tiene derecho (RFC 6265bis §5.7).
    fn set(&mut self, text: &str, url: &Url, context: SiteContext, from_script: bool, now: i64) {
        let Some(mut parsed) = parse::parse(text, now) else { return };
        let host = url.host_str();
        let Some((domain, host_only)) = own_domain(parsed.domain.as_deref(), url, &host) else { return };
        let tick = self.tick();
        let cookie = Cookie {
            name: std::mem::take(&mut parsed.name),
            value: std::mem::take(&mut parsed.value),
            domain,
            host_only,
            path: parsed.path.clone().unwrap_or_else(|| default_path(url)),
            secure: parsed.secure,
            http_only: parsed.http_only,
            same_site: parsed.same_site,
            expires: parsed.expires,
            created: tick,
            used: tick,
        };
        let is_refused = cookie.secure && !site::is_trustworthy(url)
            || cookie.http_only && from_script
            || cookie.same_site == SameSite::None && !cookie.secure
            // Un marco o una imagen de otro sitio no puede poner cookies que él mismo no recibiría.
            || cookie.same_site != SameSite::None && context == SiteContext::CrossSite
            || !keeps_its_promises(&cookie, &parsed, from_script);
        if is_refused || !site::is_trustworthy(url) && self.shadows_a_secure_one(&cookie) {
            return;
        }
        self.insert(cookie, from_script, now);
    }

    /// Quien controla la red podría contestar por HTTP y pisar una cookie que se puso por HTTPS: no se deja.
    fn shadows_a_secure_one(&self, cookie: &Cookie) -> bool {
        self.cookies.iter().any(|old| {
            let related = domain_matches(&old.domain, &cookie.domain) || domain_matches(&cookie.domain, &old.domain);
            old.secure && old.name == cookie.name && related && path_matches(&cookie.path, &old.path)
        })
    }

    fn insert(&mut self, mut cookie: Cookie, from_script: bool, now: i64) {
        let is_same = |old: &Cookie| {
            old.name == cookie.name
                && old.domain == cookie.domain
                && old.host_only == cookie.host_only
                && old.path == cookie.path
        };
        if let Some(at) = self.cookies.iter().position(is_same) {
            if from_script && self.cookies[at].http_only {
                return;
            }
            // Cambiarla no la hace más nueva: conserva su puesto en la cabecera.
            cookie.created = self.cookies.swap_remove(at).created;
        }
        if cookie.is_expired(now) {
            return;
        }
        let site = registrable_domain(&cookie.domain).unwrap_or(&cookie.domain).to_owned();
        self.cookies.push(cookie);
        self.evict(MAX_PER_SITE, now, |cookie| domain_matches(&cookie.domain, &site));
        self.evict(MAX_TOTAL, now, |_| true);
    }

    /// Si hay más de `limit` de un grupo, quita las caducadas y después las que hace más que no se usan, empezando por las no seguras.
    fn evict(&mut self, limit: usize, now: i64, is_in_group: impl Fn(&Cookie) -> bool) {
        if self.cookies.iter().filter(|c| is_in_group(c)).count() <= limit {
            return;
        }
        self.cookies.retain(|cookie| !cookie.is_expired(now));
        let mut group: Vec<(bool, u64)> =
            self.cookies.iter().filter(|c| is_in_group(c)).map(|c| (c.secure, c.used)).collect();
        if group.len() > limit {
            group.sort_unstable();
            let last_out = group[group.len() - limit - 1];
            self.cookies.retain(|cookie| !is_in_group(cookie) || (cookie.secure, cookie.used) > last_out);
        }
    }
}

/// Dominio de una cookie y si vale solo para él. `None` si quien la pone no puede ponerla ahí.
fn own_domain(attribute: Option<&str>, url: &Url, host: &str) -> Option<(String, bool)> {
    if host.is_empty() {
        return None;
    }
    let Some(domain) = attribute else { return Some((host.to_owned(), true)) };
    let is_name = matches!(url.host(), Some(Host::Domain(_)));
    if !is_name || public_suffix(domain) == domain {
        // Un sufijo público solo puede ponerse cookies a sí mismo (`github.io` es una página), y una IP no tiene subdominios.
        return (domain == host).then(|| (host.to_owned(), true));
    }
    domain_matches(host, domain).then(|| (domain.to_owned(), false))
}

#[cfg(test)]
mod tests;
