//! La lista: tres textos ordenados que van dentro del programa. Se busca por mitades en el propio texto, así que no hay nada que leer al arrancar ni
//! nada que guardar en memoria.

use std::cmp::Ordering;
use std::iter;

/// Quien vende anuncios, los subasta, los sirve o comprueba que se ven. Cada línea es un dominio, y vale para todo lo que cuelga de él.
static ADS: List = List::new(include_str!("lists/ads.txt"));
/// Quien apunta lo que hace una persona, o recoge datos de uso para otros. Igual.
static METERS: List = List::new(include_str!("lists/meters.txt"));
/// De las empresas que hacen más cosas, solo lo suyo: un dominio, con lo que cuelga de él, y el principio de un camino. `*` es cualquier cosa.
static ROUTES: List = List::new(ROUTES_TEXT);
const ROUTES_TEXT: &str = include_str!("lists/routes.txt");

/// Un texto con las líneas en orden, y dónde empiezan las de cada letra: con eso se ahorra la mitad de la búsqueda.
struct List {
    text: &'static str,
    /// Para cada octeto de ASCII, la primera línea que empieza por él o por uno mayor.
    starts: [u16; 129],
}

/// Las líneas de [`ROUTES`] con `*` en el dominio: dónde empiezan y dónde acaban. No se pueden buscar por mitades, así que se apartan al compilar.
static STARRED: [(usize, usize); count_starred(ROUTES_TEXT.as_bytes())] = find_starred(ROUTES_TEXT.as_bytes());

/// Dónde acaba la línea que empieza en `at`, y si tiene `*` en el dominio.
const fn scan(text: &[u8], mut at: usize) -> (usize, bool) {
    let (mut is_starred, mut is_host) = (false, true);
    while at < text.len() && text[at] != b'\n' {
        is_host &= text[at] != b'/';
        is_starred |= is_host && text[at] == b'*';
        at += 1;
    }
    (at, is_starred)
}

const fn count_starred(text: &[u8]) -> usize {
    let (mut at, mut count) = (0, 0);
    while at < text.len() {
        let (end, is_starred) = scan(text, at);
        count += is_starred as usize;
        at = end + 1;
    }
    count
}

const fn find_starred<const N: usize>(text: &[u8]) -> [(usize, usize); N] {
    let (mut found, mut at, mut count) = ([(0, 0); N], 0, 0);
    while at < text.len() {
        let (end, is_starred) = scan(text, at);
        if is_starred {
            found[count] = (at, end);
            count += 1;
        }
        at = end + 1;
    }
    found
}

impl List {
    const fn new(text: &'static str) -> List {
        assert!(text.len() <= u16::MAX as usize, "los sitios se apuntan con dos octetos");
        let bytes = text.as_bytes();
        let (mut starts, mut at, mut letter) = ([text.len() as u16; 129], 0, 0);
        while at < bytes.len() {
            while letter <= bytes[at] as usize {
                starts[letter] = at as u16;
                letter += 1;
            }
            at = scan(bytes, at).0 + 1;
        }
        List { text, starts }
    }

    /// Las líneas desde la primera que no va antes de lo que se busca, que empieza por `first`. `compare` dice cómo queda una línea respecto a ello.
    fn lines_from(&self, first: u8, compare: impl Fn(&str) -> Ordering) -> impl Iterator<Item = &'static str> {
        let (text, bytes) = (self.text, self.text.as_bytes());
        let place = usize::from(first.min(127));
        // Las dos están siempre al principio de una línea, o al final del texto.
        let (mut low, mut high) = (usize::from(self.starts[place]), usize::from(self.starts[place + 1]));
        while low < high {
            let middle = low.midpoint(high);
            // Las líneas son cortas: a pie se llega antes que con las búsquedas de la biblioteca.
            let start = bytes[..middle].iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
            let end = bytes[middle..].iter().position(|&b| b == b'\n').map_or(text.len(), |at| middle + at);
            if compare(&text[start..end]).is_lt() {
                low = (end + 1).min(text.len());
            } else {
                high = start;
            }
        }
        text[low..].lines()
    }

    fn has(&self, line: &str) -> bool {
        let first = line.bytes().next().unwrap_or_default();
        self.lines_from(first, |other| other.cmp(line)).next() == Some(line)
    }
}

/// El dominio y los que lo contienen, del más largo al más corto. El último trozo solo, `com`, no es de nadie.
fn parents(host: &str) -> impl Iterator<Item = &str> {
    iter::successors(Some(host), |host| host.split_once('.').map(|(_, parent)| parent))
        .take_while(|host| host.contains('.'))
}

/// Lo que queda de `text` después de encontrar en él, en orden, los trozos de `pattern` que hay entre los `*`. El primero tiene que estar al
/// principio.
fn after<'a>(text: &'a str, pattern: &str) -> Option<&'a str> {
    let mut pieces = pattern.split('*');
    let rest = text.strip_prefix(pieces.next()?)?;
    pieces.try_fold(rest, |rest, piece| rest.find(piece).map(|at| &rest[at + piece.len()..]))
}

/// Si un dominio, o uno de los que lo contienen, es como dice `pattern` de principio a fin.
fn is_like(host: &str, pattern: &str) -> bool {
    let (head, tail) = pattern.rsplit_once('*').unwrap_or((pattern, ""));
    parents(host).any(|host| after(host, head).is_some_and(|rest| rest.ends_with(tail)))
}

/// Si la lista tiene esta dirección: `host` en minúsculas y `path` desde su primera barra.
pub(crate) fn has(host: &str, path: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host);
    parents(host).any(|host| ADS.has(host) || METERS.has(host) || has_route(host, path))
        || STARRED.iter().any(|&(start, end)| is_starred_route(&ROUTES.text[start..end], host, path))
}

/// Si alguna de las rutas de ese dominio, y no de los que lo contienen, lleva a este camino.
fn has_route(host: &str, path: &str) -> bool {
    // Con la barra detrás van todas juntas.
    let compare = |line: &str| line.bytes().cmp(host.bytes().chain(iter::once(b'/')));
    let lines = ROUTES.lines_from(host.bytes().next().unwrap_or_default(), compare);
    let mut own = lines.map_while(|line| line.strip_prefix(host).filter(|rest| rest.starts_with('/')));
    own.any(|route| after(path, route).is_some())
}

fn is_starred_route(line: &str, host: &str, path: &str) -> bool {
    let at = line.find('/').unwrap_or(line.len());
    match (&line[..at], &line[at..]) {
        // De un archivo que se reconoce por su nombre da igual de quién sea y dónde esté.
        ("*", route) => {
            let name = route.trim_start_matches('/');
            let first = name.split('*').next().unwrap_or(name);
            path.find(first).is_some_and(|at| after(&path[at..], name).is_some())
        }
        (pattern, route) => is_like(host, pattern) && after(path, route).is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_lista_esta_ordenada_y_sin_repetidos() {
        for List { text, .. } in [&ADS, &METERS, &ROUTES] {
            assert!(text.ends_with('\n') && !text.contains('\r'));
            let lines: Vec<&str> = text.lines().collect();
            let wrong: Vec<_> = lines.windows(2).filter(|pair| pair[0] >= pair[1]).collect();
            assert!(wrong.is_empty(), "{wrong:?}");
            assert!(lines.iter().all(|line| !line.is_empty() && line.bytes().all(|b| b.is_ascii_graphic())));
        }
        for line in ADS.text.lines().chain(METERS.text.lines()) {
            assert!(line.contains('.') && !line.contains(['/', '*']) && line == line.to_ascii_lowercase(), "{line}");
            let above = parents(line).skip(1).find(|above| ADS.has(above) || METERS.has(above));
            assert_eq!(above, None, "{line} sobra");
            assert!(!(ADS.has(line) && METERS.has(line)), "{line} está en las dos");
        }
        for line in ROUTES.text.lines() {
            let host = line.split('/').next().unwrap();
            assert!(line.contains('/') && !host.is_empty(), "{line}");
            assert!(!ADS.has(host) && !METERS.has(host), "{line} sobra");
        }
    }

    #[test]
    fn cada_linea_se_encuentra_a_si_misma() {
        for line in ADS.text.lines().chain(METERS.text.lines()) {
            assert!(has(line, "/") && has(&format!("a.b.{line}"), "/x") && has(&format!("{line}."), "/"), "{line}");
            assert!(!has(&format!("no{line}"), "/") && !has(&format!("{line}.es"), "/"), "{line} vale para otros");
        }
        for line in ROUTES.text.lines() {
            let (host, path) =
                line.replace('*', "xx").split_once('/').map(|(a, b)| (a.to_owned(), format!("/{b}"))).unwrap();
            let host = if host == "xx" { "web.es".to_owned() } else { host };
            assert!(has(&host, &path) && has(&format!("a.{host}"), &format!("{path}mas")), "{line}");
        }
    }

    #[test]
    fn buscar_por_mitades_es_como_mirarlas_todas() {
        for text in ["", "a\n", "a\nb\n", "a\nb\nc", "aa\nb\nccccccccc\nd\n", "*\na\nab\nabc\nad\nz"] {
            let list = List::new(text);
            for what in ["*", "a", "aa", "ab", "abcd", "b", "c", "cc", "d", "e", "z", "zz"] {
                let found: Vec<&str> = list.lines_from(what.as_bytes()[0], |line| line.cmp(what)).collect();
                let all: Vec<&str> = text.lines().filter(|line| *line >= what).collect();
                assert_eq!(found, all, "{text:?} {what:?}");
                assert_eq!(list.has(what), text.lines().any(|line| line == what));
            }
        }
    }

    #[test]
    fn las_rutas() {
        for (address, expected) in [
            ("www.google.com.co/ads/ga-audiences", true),
            ("google.es/pagead/landing", true),
            ("www.google.es/search", false),
            ("migoogle.es/ads/", false),
            ("www.facebook.com/tr", true),
            ("www.facebook.com/plugins/like.php", false),
            ("connect.facebook.net/es_ES/fbevents.js", true),
            ("connect.facebook.net/es_ES/sdk.js", false),
            ("mon-va.tiktokv.com/x", true),
            ("mon-va.otra.com/x", false),
            ("cualquiera.es/js/prebid8.2.js", true),
            ("cualquiera.es/js/prebid", false),
            ("www.youtube.com/youtubei/v1/log_event", true),
            ("www.youtube.com/youtubei/v1/player", false),
            ("t.co/i/adsct", true),
            ("at.co/i/adsct", false),
        ] {
            let (host, path) = address.split_once('/').unwrap();
            assert_eq!(has(host, &format!("/{path}")), expected, "{address}");
        }
    }

    #[test]
    fn los_asteriscos() {
        for (host, pattern, expected) in [
            ("a.b", "a.*", true),
            ("a.b.c", "a.*", true),
            ("x.a.b", "a.*", true),
            ("xa.b", "a.*", false),
            ("m-1.t.com", "m-*.t.com", true),
            ("m-.t.com", "m-*.t.com", true),
            ("m.t.com", "m-*.t.com", false),
            ("m-1.t.com.es", "m-*.t.com", false),
            ("c.x.y.z", "c.*.z", true),
            ("c.z", "c.*.z", false),
        ] {
            assert_eq!(is_like(host, pattern), expected, "{host} {pattern}");
        }
    }
}
