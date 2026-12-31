use std::fmt;
use std::net::IpAddr;

use crate::error::Error;

/// Con quién se quiere hablar. El certificado tiene que ser suyo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ServerName {
    /// Un dominio en minúsculas, ya en ASCII (los internacionales, como `xn--…`) y sin punto final.
    Dns(DnsName),
    /// Una dirección IP. Los certificados las llevan aparte, y no se mandan en el saludo.
    Ip(IpAddr),
}

/// Un dominio que ya se ha comprobado que está bien escrito.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DnsName(String);

impl DnsName {
    /// El texto.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl ServerName {
    /// Interpreta el servidor de una URL. Admite IPv6 entre corchetes.
    ///
    /// ```
    /// use faro_tls::ServerName;
    ///
    /// assert_eq!(ServerName::parse("Ejemplo.ES.")?.to_string(), "ejemplo.es");
    /// assert!(matches!(ServerName::parse("[::1]")?, ServerName::Ip(_)));
    /// assert!(ServerName::parse("con espacio.es").is_err());
    /// # Ok::<(), faro_tls::Error>(())
    /// ```
    pub fn parse(text: &str) -> Result<ServerName, Error> {
        let bare = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or(text);
        if let Ok(ip) = bare.parse() {
            return Ok(ServerName::Ip(ip));
        }
        let name = text.strip_suffix('.').unwrap_or(text).to_ascii_lowercase();
        // Un dominio no puede acabar en un número: sería una dirección IP mal escrita, y hay quien la leería de otra forma.
        let numeric = name.rsplit('.').next().is_some_and(|last| last.bytes().all(|b| b.is_ascii_digit()));
        if name.len() > 253 || numeric || !name.split('.').all(valid_label) {
            return Err(Error::InvalidServerName);
        }
        Ok(ServerName::Dns(DnsName(name)))
    }
}

fn valid_label(label: &str) -> bool {
    // El guion bajo no es válido en un nombre de equipo, pero hay dominios que lo llevan y los navegadores los abren.
    (1..=63).contains(&label.len()) && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl fmt::Display for ServerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServerName::Dns(name) => f.write_str(&name.0),
            ServerName::Ip(ip) => ip.fmt(f),
        }
    }
}

/// ¿Vale el nombre `pattern` de un certificado para `name`? (RFC 6125, 6.4, y RFC 9525, 6.3.)
///
/// El comodín tiene que ser toda la primera etiqueta y sustituye exactamente a una: `*.ejemplo.es` vale para `www.ejemplo.es`, pero no
/// para `ejemplo.es` ni para `a.b.ejemplo.es`. `*.es` no vale para nada: sería un certificado para todo un país.
pub(crate) fn matches(pattern: &str, name: &DnsName) -> bool {
    let pattern = pattern.strip_suffix('.').unwrap_or(pattern);
    let Some(parent) = pattern.strip_prefix("*.") else {
        // Un `*` en cualquier otro sitio no coincide con nada, porque un dominio no puede llevarlo.
        return pattern.eq_ignore_ascii_case(&name.0);
    };
    let Some((_, name_parent)) = name.0.split_once('.') else { return false };
    parent.contains('.') && parent.eq_ignore_ascii_case(name_parent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dns(text: &str) -> DnsName {
        match ServerName::parse(text) {
            Ok(ServerName::Dns(name)) => name,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn nombres_que_no_valen() {
        let long = format!("{}.es", "a".repeat(64));
        let many = "a.".repeat(127) + "es";
        for bad in
            ["", ".", "a..b", ".es", "a b.es", "ñ.es", "a\0.es", "*.es", "1.2.3", "300.1.1.1", "[::1", &long, &many]
        {
            assert_eq!(ServerName::parse(bad), Err(Error::InvalidServerName), "{bad:?}");
        }
        assert_eq!(ServerName::parse("127.0.0.1"), Ok(ServerName::Ip([127, 0, 0, 1].into())));
        assert_eq!(dns("localhost").as_str(), "localhost");
        assert_eq!(dns("a_b.XN--d1acufc.es").as_str(), "a_b.xn--d1acufc.es");
    }

    #[test]
    fn comodines() {
        for (pattern, name) in [
            ("ejemplo.es", "ejemplo.es"),
            ("EJEMPLO.es", "Ejemplo.ES."),
            ("*.ejemplo.es", "www.ejemplo.es"),
            ("*.ejemplo.es", "xn--abc.ejemplo.es"),
            ("*.EJEMPLO.es.", "www.ejemplo.es"),
        ] {
            assert!(matches(pattern, &dns(name)), "{pattern} vale para {name}");
        }
        for (pattern, name) in [
            ("ejemplo.es", "www.ejemplo.es"),
            ("*.ejemplo.es", "ejemplo.es"),
            ("*.ejemplo.es", "a.b.ejemplo.es"),
            ("*.es", "ejemplo.es"),
            ("*", "localhost"),
            ("*.", "localhost"),
            ("w*.ejemplo.es", "www.ejemplo.es"),
            ("*w.ejemplo.es", "www.ejemplo.es"),
            ("www.*.es", "www.ejemplo.es"),
            ("*.*.es", "www.ejemplo.es"),
            ("ejemplo.es\0.malo.es", "ejemplo.es"),
            ("", "ejemplo.es"),
        ] {
            assert!(!matches(pattern, &dns(name)), "{pattern} no vale para {name}");
        }
    }
}
