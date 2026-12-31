//! Lectura de `Set-Cookie` (RFC 6265bis §5.6). Todo lo que no se entiende se ignora: así funcionan los servidores desde 1994.

use crate::{date, syntax};

/// Lo más que pueden medir el nombre y el valor juntos.
const MAX_PAIR: usize = 4096;
/// Lo más que puede medir el valor de un atributo; uno mayor es como si no estuviera.
const MAX_ATTRIBUTE: usize = 1024;
/// Ninguna cookie dura más de cuatrocientos días.
const MAX_AGE: i64 = 400 * 86_400;

/// Cuándo se manda una cookie en peticiones que empiezan en otro sitio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SameSite {
    /// Siempre. Exige `Secure`.
    None,
    /// Solo al navegar con un método que no cambia nada. Es lo que se hace si la cookie no dice otra cosa.
    #[default]
    Lax,
    /// Nunca.
    Strict,
}

/// Lo que dice una cabecera `Set-Cookie`, sin comprobar todavía si quien la manda tiene derecho a ponerla.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Parsed {
    pub name: String,
    pub value: String,
    /// Sin el punto inicial y en minúsculas.
    pub domain: Option<String>,
    pub path: Option<String>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    /// `None` si dura lo que la sesión.
    pub expires: Option<i64>,
}

pub(super) fn parse(text: &str, now: i64) -> Option<Parsed> {
    // Un control delataría un intento de partir la cabecera en dos.
    if text.chars().any(|c| c != '\t' && c.is_ascii_control()) {
        return None;
    }
    let has_inner_tab = |piece: &str| syntax::trim(piece).contains('\t');
    if text.split(';').any(|part| part.splitn(2, '=').any(has_inner_tab)) {
        return None;
    }
    let mut parts = text.split(';');
    let pair = parts.next()?;
    // Sin `=`, todo es valor y el nombre queda vacío.
    let (name, value) = pair.split_once('=').unwrap_or(("", pair));
    let mut cookie = Parsed { name: syntax::trim(name).into(), value: syntax::trim(value).into(), ..Parsed::default() };
    let size = cookie.name.chars().count() + cookie.value.chars().count();
    // Una cookie sin nombre viaja sin `=` delante: si lo llevara el valor, el servidor leería ahí un nombre que nadie ha puesto.
    let is_ambiguous = cookie.name.is_empty() && cookie.value.contains('=');
    if size == 0 || size > MAX_PAIR || is_ambiguous {
        return None;
    }
    let (mut expires, mut max_age) = (None, None);
    for part in parts {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let (name, value) = (syntax::trim(name).to_ascii_lowercase(), syntax::trim(value));
        if value.chars().count() > MAX_ATTRIBUTE {
            continue;
        }
        // Si un atributo se repite manda el último, aunque no se entienda.
        match name.as_str() {
            "expires" => expires = date::parse(value),
            "max-age" => max_age = parse_max_age(value),
            "domain" => {
                let domain = value.strip_prefix('.').unwrap_or(value).to_ascii_lowercase();
                cookie.domain = (!value.is_empty()).then_some(domain);
            }
            "path" => cookie.path = Some(value.to_owned()).filter(|path| path.starts_with('/')),
            "secure" => cookie.secure = true,
            "httponly" => cookie.http_only = true,
            "samesite" => {
                cookie.same_site = match value.to_ascii_lowercase().as_str() {
                    "none" => SameSite::None,
                    "strict" => SameSite::Strict,
                    _ => SameSite::Lax,
                }
            }
            _ => {}
        }
    }
    let relative = max_age.map(|seconds| if seconds <= 0 { i64::MIN } else { now.saturating_add(seconds) });
    cookie.expires = relative.or(expires).map(|time: i64| time.min(now.saturating_add(MAX_AGE)));
    Some(cookie)
}

/// Segundos de vida. Uno que no cabe es «para siempre» o «ya», según el signo. Se admite un `+`, como en Chromium.
fn parse_max_age(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let is_number = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    is_number.then(|| text.parse().unwrap_or(if text.starts_with('-') { i64::MIN } else { i64::MAX }))
}
