//! La máquina de estados de la norma (§4.4), con sus mismos nombres.
//!
//! La usan también los *setters* de `URL`: entran en un estado intermedio (`stop_after`) y salen en cuanto terminan la parte
//! que les toca. Por eso modifica la dirección sobre la marcha: `url.host = "a:99999"` cambia el servidor aunque el puerto
//! sea imposible.

use std::fmt;

use crate::host::Host;
use crate::{Path, Url, default_port, is_special, percent};

/// Por qué un texto no es una dirección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// Es relativa y no hay (o no sirve) una base.
    RelativeWithoutBase,
    /// Falta el servidor.
    EmptyHost,
    /// El servidor contiene caracteres imposibles o su forma internacional es incorrecta.
    InvalidHost,
    /// Dirección IPv4 imposible.
    InvalidIpv4,
    /// Dirección IPv6 imposible.
    InvalidIpv6,
    /// El puerto no es un número o pasa de 65535.
    InvalidPort,
    /// Un *setter* ha recibido algo que no puede asignar.
    InvalidChange,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ParseError::RelativeWithoutBase => "la dirección es relativa y no hay otra en la que apoyarse",
            ParseError::EmptyHost => "falta el servidor",
            ParseError::InvalidHost => "el nombre del servidor no es válido",
            ParseError::InvalidIpv4 => "la dirección IPv4 no es válida",
            ParseError::InvalidIpv6 => "la dirección IPv6 no es válida",
            ParseError::InvalidPort => "el puerto no es válido",
            ParseError::InvalidChange => "el valor no se puede asignar a esta parte de la dirección",
        })
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    SchemeStart,
    Scheme,
    NoScheme,
    SpecialRelativeOrAuthority,
    PathOrAuthority,
    Relative,
    RelativeSlash,
    SpecialAuthoritySlashes,
    SpecialAuthorityIgnoreSlashes,
    Authority,
    Host,
    Hostname,
    Port,
    File,
    FileSlash,
    FileHost,
    PathStart,
    Path,
    OpaquePath,
    Query,
    Fragment,
}

pub(crate) fn parse(input: &str, base: Option<&Url>) -> Result<Url, ParseError> {
    let mut url = Url {
        scheme: String::new(),
        username: String::new(),
        password: String::new(),
        host: None,
        port: None,
        path: Path::Segments(Vec::new()),
        query: None,
        fragment: None,
    };
    run(input.trim_matches(|c| c <= ' '), base, &mut url, None)?;
    Ok(url)
}

// Los *setters* ignoran los errores: así lo hace `URL` en JavaScript.

pub(crate) fn set_scheme(url: &mut Url, value: &str) {
    let _ = run(&format!("{value}:"), None, url, Some(State::SchemeStart));
}

pub(crate) fn set_host(url: &mut Url, value: &str, with_port: bool) {
    if !url.has_opaque_path() {
        let _ = run(value, None, url, Some(if with_port { State::Host } else { State::Hostname }));
    }
}

pub(crate) fn set_port(url: &mut Url, value: &str) {
    if url.cannot_have_credentials_or_port() {
        return;
    }
    if value.is_empty() {
        url.port = None;
    } else {
        let _ = run(value, None, url, Some(State::Port));
    }
}

pub(crate) fn set_path(url: &mut Url, value: &str) {
    if !url.has_opaque_path() {
        url.path = Path::Segments(Vec::new());
        let _ = run(value, None, url, Some(State::PathStart));
    }
}

pub(crate) fn set_query(url: &mut Url, value: &str) {
    url.query = (!value.is_empty()).then(String::new);
    if url.query.is_some() {
        let _ = run(value.strip_prefix('?').unwrap_or(value), None, url, Some(State::Query));
    }
}

pub(crate) fn set_fragment(url: &mut Url, value: &str) {
    url.fragment = (!value.is_empty()).then(String::new);
    if url.fragment.is_some() {
        let _ = run(value.strip_prefix('#').unwrap_or(value), None, url, Some(State::Fragment));
    }
}

fn is_drive_letter(s: &[char]) -> bool {
    matches!(s, [a, ':' | '|'] if a.is_ascii_alphabetic())
}

fn starts_with_drive_letter(s: &[char]) -> bool {
    s.len() >= 2 && is_drive_letter(&s[..2]) && matches!(s.get(2), None | Some('/' | '\\' | '?' | '#'))
}

fn is_normalized_drive_letter(s: &str) -> bool {
    matches!(s.as_bytes(), [a, b':'] if a.is_ascii_alphabetic())
}

fn is_single_dot(s: &str) -> bool {
    s == "." || s.eq_ignore_ascii_case("%2e")
}

fn is_double_dot(s: &str) -> bool {
    matches!(s.to_ascii_lowercase().as_str(), ".." | ".%2e" | "%2e." | "%2e%2e")
}

fn segments(url: &mut Url) -> &mut Vec<String> {
    if url.has_opaque_path() {
        url.path = Path::Segments(Vec::new());
    }
    match &mut url.path {
        Path::Segments(segments) => segments,
        Path::Opaque(_) => unreachable!("se acaba de sustituir"),
    }
}

fn shorten(url: &mut Url) {
    let is_file = url.scheme == "file";
    let path = segments(url);
    // `file:///C:/..` se queda en la unidad.
    if !(is_file && path.len() == 1 && is_normalized_drive_letter(&path[0])) {
        path.pop();
    }
}

fn run(input: &str, base: Option<&Url>, url: &mut Url, stop_after: Option<State>) -> Result<(), ParseError> {
    let input: Vec<char> = input.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let setting = stop_after.is_some();
    let mut state = stop_after.unwrap_or(State::SchemeStart);
    let mut buffer = String::new();
    let (mut at_seen, mut in_brackets, mut password_seen) = (false, false, false);
    let mut i = 0usize;
    // Cada vuelta mira un carácter; la última, el final (`None`). `continue` sin avanzar `i` vuelve a mirarlo en otro estado,
    // que es lo que la norma escribe como «disminuye el puntero».
    loop {
        let c = input.get(i).copied();
        let rest = input.get(i + 1..).unwrap_or(&[]);
        let special = is_special(&url.scheme);
        let slash = c == Some('/') || (special && c == Some('\\'));
        let ends_authority = matches!(c, None | Some('/' | '?' | '#')) || slash;
        match state {
            State::SchemeStart => match c {
                Some(c) if c.is_ascii_alphabetic() => {
                    buffer.push(c.to_ascii_lowercase());
                    state = State::Scheme;
                }
                _ if setting => return Err(ParseError::InvalidChange),
                _ => {
                    state = State::NoScheme;
                    continue;
                }
            },
            State::Scheme => match c {
                Some(c) if c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.') => {
                    buffer.push(c.to_ascii_lowercase());
                }
                Some(':') if setting => {
                    let credentials = !url.username.is_empty() || !url.password.is_empty();
                    let impossible = special != is_special(&buffer)
                        || ((credentials || url.port.is_some()) && buffer == "file")
                        || (url.scheme == "file" && matches!(url.host, None | Some(Host::Empty)));
                    if !impossible {
                        url.scheme = buffer;
                        url.port = url.port.filter(|&p| default_port(&url.scheme) != Some(p));
                    }
                    return Ok(());
                }
                Some(':') => {
                    url.scheme = std::mem::take(&mut buffer);
                    state = if url.scheme == "file" {
                        State::File
                    } else if is_special(&url.scheme) {
                        match base {
                            Some(base) if base.scheme == url.scheme => State::SpecialRelativeOrAuthority,
                            _ => State::SpecialAuthoritySlashes,
                        }
                    } else if rest.first() == Some(&'/') {
                        i += 1;
                        State::PathOrAuthority
                    } else {
                        url.path = Path::Opaque(String::new());
                        State::OpaquePath
                    };
                }
                _ if setting => return Err(ParseError::InvalidChange),
                _ => {
                    // No era un esquema: se empieza de nuevo.
                    buffer.clear();
                    state = State::NoScheme;
                    i = 0;
                    continue;
                }
            },
            State::NoScheme => {
                let base = base.ok_or(ParseError::RelativeWithoutBase)?;
                if base.has_opaque_path() {
                    if c != Some('#') {
                        return Err(ParseError::RelativeWithoutBase);
                    }
                    *url = Url { fragment: Some(String::new()), ..base.clone() };
                    state = State::Fragment;
                } else {
                    state = if base.scheme == "file" { State::File } else { State::Relative };
                    continue;
                }
            }
            State::SpecialRelativeOrAuthority => {
                if c == Some('/') && rest.first() == Some(&'/') {
                    state = State::SpecialAuthorityIgnoreSlashes;
                    i += 1;
                } else {
                    state = State::Relative;
                    continue;
                }
            }
            State::PathOrAuthority => {
                if c == Some('/') {
                    state = State::Authority;
                } else {
                    state = State::Path;
                    continue;
                }
            }
            State::Relative => {
                let base = base.expect("solo se llega aquí con una base");
                url.scheme.clone_from(&base.scheme);
                if c == Some('/') || (is_special(&url.scheme) && c == Some('\\')) {
                    state = State::RelativeSlash;
                } else {
                    *url = Url { fragment: None, ..base.clone() };
                    match c {
                        Some('?') => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        Some(_) => {
                            url.query = None;
                            shorten(url);
                            state = State::Path;
                            continue;
                        }
                        None => {}
                    }
                }
            }
            State::RelativeSlash => {
                if special && matches!(c, Some('/' | '\\')) {
                    state = State::SpecialAuthorityIgnoreSlashes;
                } else if c == Some('/') {
                    state = State::Authority;
                } else {
                    let base = base.expect("solo se llega aquí con una base");
                    url.username.clone_from(&base.username);
                    url.password.clone_from(&base.password);
                    url.host.clone_from(&base.host);
                    url.port = base.port;
                    state = State::Path;
                    continue;
                }
            }
            State::SpecialAuthoritySlashes => {
                state = State::SpecialAuthorityIgnoreSlashes;
                if c == Some('/') && rest.first() == Some(&'/') {
                    i += 1;
                } else {
                    continue;
                }
            }
            State::SpecialAuthorityIgnoreSlashes => {
                if !matches!(c, Some('/' | '\\')) {
                    state = State::Authority;
                    continue;
                }
            }
            State::Authority => {
                if c == Some('@') {
                    // Solo la última `@` separa: las anteriores eran parte de la contraseña.
                    if at_seen {
                        buffer.insert_str(0, "%40");
                    }
                    at_seen = true;
                    for c in std::mem::take(&mut buffer).chars() {
                        if c == ':' && !password_seen {
                            password_seen = true;
                            continue;
                        }
                        let part = if password_seen { &mut url.password } else { &mut url.username };
                        percent::push(part, c, percent::is_userinfo);
                    }
                } else if ends_authority {
                    if at_seen && buffer.is_empty() {
                        return Err(ParseError::EmptyHost);
                    }
                    i -= buffer.chars().count();
                    buffer.clear();
                    state = State::Host;
                    continue;
                } else if let Some(c) = c {
                    buffer.push(c);
                }
            }
            State::Host | State::Hostname => {
                if setting && url.scheme == "file" {
                    state = State::FileHost;
                    continue;
                }
                if c == Some(':') && !in_brackets {
                    if buffer.is_empty() {
                        return Err(ParseError::EmptyHost);
                    }
                    if stop_after == Some(State::Hostname) {
                        return Err(ParseError::InvalidChange);
                    }
                    url.host = Some(Host::parse(&buffer, special)?);
                    buffer.clear();
                    state = State::Port;
                } else if ends_authority {
                    if buffer.is_empty() {
                        let used = !url.username.is_empty() || !url.password.is_empty() || url.port.is_some();
                        if special || (setting && used) {
                            return Err(ParseError::EmptyHost);
                        }
                    }
                    url.host = Some(Host::parse(&buffer, special)?);
                    buffer.clear();
                    if setting {
                        return Ok(());
                    }
                    state = State::PathStart;
                    continue;
                } else if let Some(c) = c {
                    in_brackets = (in_brackets || c == '[') && c != ']';
                    buffer.push(c);
                }
            }
            State::Port => {
                if let Some(digit) = c.filter(char::is_ascii_digit) {
                    buffer.push(digit);
                } else if ends_authority || setting {
                    if !buffer.is_empty() {
                        let port: u16 = buffer.parse().map_err(|_| ParseError::InvalidPort)?;
                        url.port = (default_port(&url.scheme) != Some(port)).then_some(port);
                        buffer.clear();
                        if setting {
                            return Ok(());
                        }
                    }
                    if setting {
                        return Err(ParseError::InvalidChange);
                    }
                    state = State::PathStart;
                    continue;
                } else {
                    return Err(ParseError::InvalidPort);
                }
            }
            State::File => {
                url.scheme = "file".into();
                url.host = Some(Host::Empty);
                let base = base.filter(|b| b.scheme == "file");
                if matches!(c, Some('/' | '\\')) {
                    state = State::FileSlash;
                } else if let Some(base) = base {
                    url.host.clone_from(&base.host);
                    url.path = base.path.clone();
                    url.query.clone_from(&base.query);
                    match c {
                        Some('?') => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        Some(_) => {
                            url.query = None;
                            if starts_with_drive_letter(&input[i..]) {
                                segments(url).clear();
                            } else {
                                shorten(url);
                            }
                            state = State::Path;
                            continue;
                        }
                        None => {}
                    }
                } else {
                    state = State::Path;
                    continue;
                }
            }
            State::FileSlash => {
                if matches!(c, Some('/' | '\\')) {
                    state = State::FileHost;
                } else {
                    if let Some(base) = base.filter(|b| b.scheme == "file") {
                        url.host.clone_from(&base.host);
                        let drive = base.path_segments().first().filter(|s| is_normalized_drive_letter(s));
                        if let Some(drive) = drive.filter(|_| !starts_with_drive_letter(input.get(i..).unwrap_or(&[])))
                        {
                            segments(url).push(drive.clone());
                        }
                    }
                    state = State::Path;
                    continue;
                }
            }
            State::FileHost => match c {
                Some(c) if !matches!(c, '/' | '\\' | '?' | '#') => buffer.push(c),
                _ => {
                    if !setting && is_drive_letter(&buffer.chars().collect::<Vec<_>>()) {
                        // `file://C:/a`: no era un servidor, sino una unidad. Sigue en `buffer` como primer trozo.
                        state = State::Path;
                        continue;
                    }
                    let host = Host::parse(&buffer, special)?;
                    url.host = Some(if host.to_string() == "localhost" { Host::Empty } else { host });
                    buffer.clear();
                    if setting {
                        return Ok(());
                    }
                    state = State::PathStart;
                    continue;
                }
            },
            State::PathStart => {
                if special {
                    state = State::Path;
                    if !matches!(c, Some('/' | '\\')) {
                        continue;
                    }
                } else {
                    match c {
                        Some('?') if !setting => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') if !setting => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        Some(c) => {
                            state = State::Path;
                            if c != '/' {
                                continue;
                            }
                        }
                        None if setting && url.host.is_none() => segments(url).push(String::new()),
                        None => {}
                    }
                }
            }
            State::Path => {
                let ends = slash || c.is_none() || (!setting && matches!(c, Some('?' | '#')));
                if !ends {
                    percent::push(&mut buffer, c.expect("no es el final"), percent::is_path);
                } else {
                    let segment = std::mem::take(&mut buffer);
                    if is_double_dot(&segment) {
                        shorten(url);
                        if !slash {
                            segments(url).push(String::new());
                        }
                    } else if is_single_dot(&segment) {
                        if !slash {
                            segments(url).push(String::new());
                        }
                    } else {
                        let is_file = url.scheme == "file";
                        let path = segments(url);
                        let chars: Vec<char> = segment.chars().take(3).collect();
                        if is_file && path.is_empty() && is_drive_letter(&chars) {
                            path.push(format!("{}:", chars[0]));
                        } else {
                            path.push(segment);
                        }
                    }
                    match c {
                        Some('?') if !setting => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') if !setting => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        _ => {}
                    }
                }
            }
            State::OpaquePath => match c {
                Some('?') => {
                    url.query = Some(String::new());
                    state = State::Query;
                }
                Some('#') => {
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                }
                Some(c) => {
                    if let Path::Opaque(path) = &mut url.path {
                        // Un espacio final desaparecería al volver a analizar la dirección, así que se escapa.
                        let exposed = c == ' ' && matches!(rest.first(), Some('?' | '#'));
                        percent::push(path, c, |c| exposed || percent::is_c0_control(c));
                    }
                }
                None => {}
            },
            State::Query => match c {
                Some('#') if !setting => {
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                }
                Some(c) => {
                    let set = if special { percent::is_special_query } else { percent::is_query };
                    percent::push(url.query.get_or_insert_default(), c, set);
                }
                None => {}
            },
            State::Fragment => {
                if let Some(c) = c {
                    percent::push(url.fragment.get_or_insert_default(), c, percent::is_fragment);
                }
            }
        }
        if c.is_none() {
            return Ok(());
        }
        i += 1;
    }
}
