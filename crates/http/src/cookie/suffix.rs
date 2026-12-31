//! Sufijos públicos: las partes de un dominio que comparten personas que no se conocen, como `com`, `co.uk` o `github.io`. Nadie puede
//! poner una cookie para todas ellas, y marcan dónde acaba un sitio y empieza otro.

use std::sync::LazyLock;

/// Las reglas, ordenadas. `*.ck` vale por cualquier etiqueta delante de `ck`, y `!www.ck` es una excepción a la anterior.
static RULES: LazyLock<Vec<&str>> =
    LazyLock::new(|| include_str!("suffixes.txt").lines().filter(|line| !line.starts_with("//")).collect());

fn has_rule(mark: &str, name: &str) -> bool {
    // Todas las reglas con la misma marca están juntas y ordenadas entre sí, así que se compara como si estuvieran pegadas.
    let compare = |rule: &&str| rule.bytes().cmp(mark.bytes().chain(name.bytes()));
    RULES.binary_search_by(compare).is_ok()
}

/// El sufijo público de un dominio en ASCII y minúsculas. Lo que no está en la lista se trata como si cada dominio de primer nivel lo fuera.
///
/// El punto final de los nombres absolutos no cambia nada: el sufijo de `ejemplo.com.` es `com.`.
pub fn public_suffix(domain: &str) -> &str {
    let name = domain.strip_suffix('.').unwrap_or(domain);
    &domain[name.len() - suffix_of(name).len()..]
}

fn suffix_of(name: &str) -> &str {
    let mut rest = name;
    // De más largo a más corto: gana la primera regla que encaje.
    loop {
        let parent = rest.split_once('.').map(|(_, parent)| parent);
        if has_rule("!", rest) {
            return parent.unwrap_or(rest);
        }
        if has_rule("", rest) || parent.is_some_and(|parent| has_rule("*.", parent)) {
            return rest;
        }
        match parent {
            Some(parent) if !parent.is_empty() => rest = parent,
            _ => return rest,
        }
    }
}

/// El dominio que alguien registró: el sufijo público y una etiqueta más. `None` si el dominio entero es un sufijo, o si es una dirección IPv4: de sus
/// trozos no es dueño nadie, y `10.0.0.1` no tiene nada que ver con `10.9.0.1`.
pub fn registrable_domain(domain: &str) -> Option<&str> {
    // Un nombre que acaba en un número es siempre una dirección.
    if domain
        .rsplit('.')
        .next()
        .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit()) && last.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let before = domain.strip_suffix(public_suffix(domain))?.strip_suffix('.')?;
    let start = before.rfind('.').map_or(0, |dot| dot + 1);
    (start < before.len()).then(|| &domain[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn como_libpsl() {
        // Con la regla `*.ck`, libpsl da por hecho que `ck` también es un sufijo. El algoritmo de la lista no lo dice, y Chromium tampoco.
        let is_wildcard_base = |domain: &str| has_rule("*.", domain) && !has_rule("", domain);
        let (mut wrong, mut known) = (Vec::new(), 0);
        for line in include_str!("../../tests/datos/sufijos.txt").lines() {
            let (domain, expected) = line.split_once(' ').unwrap();
            let expected = Some(expected).filter(|&e| e != "-");
            let got = registrable_domain(domain);
            if got.is_some() && expected.is_none() && is_wildcard_base(domain) {
                known += 1;
            } else if got != expected {
                wrong.push((domain, got, expected));
            }
        }
        assert!(wrong.is_empty(), "{} distintos: {:?}", wrong.len(), &wrong[..wrong.len().min(10)]);
        assert_eq!(known, 51);
    }

    #[test]
    fn dominios_raros() {
        assert_eq!(registrable_domain(""), None);
        assert_eq!(registrable_domain("."), None);
        assert_eq!(registrable_domain(".com"), None);
        assert_eq!(registrable_domain("a.b.github.io"), Some("b.github.io"));
        assert_eq!(registrable_domain("www.city.kobe.jp"), Some("city.kobe.jp"));
        assert_eq!(registrable_domain("a.x.kobe.jp"), Some("a.x.kobe.jp"));
        // El punto final va con el nombre, pero no convierte en registrable lo que no lo es.
        assert_eq!(
            (public_suffix("ejemplo.com."), registrable_domain("a.ejemplo.com.")),
            ("com.", Some("ejemplo.com."))
        );
        assert_eq!((public_suffix("com."), registrable_domain("com.")), ("com.", None));
        assert_eq!((public_suffix("co.uk."), registrable_domain("co.uk.")), ("co.uk.", None));
        assert_eq!((public_suffix("ejemplo.com.."), public_suffix("")), ("com..", ""));
        assert_eq!((registrable_domain("10.0.0.1"), registrable_domain("127.0.0.1")), (None, None));
    }
}
