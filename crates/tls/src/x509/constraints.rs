//! Restricciones de nombres (RFC 5280, 4.2.1.10): una autoridad intermedia que solo puede emitir para ciertos dominios.

use super::Certificate;
use super::extensions::GeneralName;
use super::name::Name;
use crate::der::{BadDer, Reader, tag};

/// Lo que una autoridad puede y no puede certificar.
#[derive(Debug, Clone, Default)]
pub(crate) struct NameConstraints {
    permitted: Vec<Subtree>,
    excluded: Vec<Subtree>,
}

/// Un conjunto de nombres.
#[derive(Debug, Clone)]
enum Subtree {
    /// El dominio y todos los que cuelgan de él; con un punto delante, solo los que cuelgan.
    Dns(String),
    /// Dirección y máscara, juntas.
    Ip(Vec<u8>),
    Directory(Name),
    /// Correos, URI y demás, con su etiqueta. No se saben comparar, así que un certificado con nombres de ese tipo no pasa.
    Other(u8),
}

impl NameConstraints {
    pub(crate) fn read(value: &[u8]) -> Result<NameConstraints, BadDer> {
        let mut outer = Reader::new(value);
        let mut fields = outer.sequence()?;
        outer.finish()?;
        let mut lists = [Vec::new(), Vec::new()];
        for (n, list) in lists.iter_mut().enumerate() {
            let Some(content) = fields.optional(tag::constructed(n as u8))? else { continue };
            let mut subtrees = Reader::new(content);
            while !subtrees.is_empty() {
                let mut subtree = subtrees.sequence()?;
                list.push(Subtree::read(&mut subtree)?);
                // `minimum` y `maximum`: la RFC prohíbe usarlos.
                subtree.finish()?;
            }
        }
        fields.finish()?;
        let [permitted, excluded] = lists;
        if permitted.is_empty() && excluded.is_empty() {
            return Err(BadDer);
        }
        Ok(NameConstraints { permitted, excluded })
    }

    /// ¿Respeta el certificado las restricciones? `None` si averiguarlo cuesta más de lo que queda en `work_left`.
    ///
    /// Hay que comparar cada nombre con cada restricción. Un servidor puede mandar decenas de miles de cada, porque hasta aquí se llega antes de
    /// saber si la cadena acaba en una raíz: sin tope, una visita bastaría para dejar el programa pensando un buen rato.
    pub(crate) fn allow(&self, certificate: &Certificate, work_left: &mut usize) -> Option<bool> {
        let subject = Some(&certificate.subject).filter(|name| !name.is_empty()).cloned().map(GeneralName::Directory);
        let names = || certificate.alternative_names.iter().chain(&subject);
        let subtrees = || self.permitted.iter().chain(&self.excluded);
        let (name_bytes, name_count) = names().fold((0, 0), |(bytes, count), name| (bytes + name.weight(), count + 1));
        let (tree_bytes, tree_count) = subtrees().fold((0, 0), |(bytes, count), t| (bytes + t.weight(), count + 1));
        *work_left = work_left.checked_sub(name_bytes * tree_count + tree_bytes * name_count)?;
        Some(names().all(|name| self.allow_name(name)))
    }

    fn allow_name(&self, name: &GeneralName) -> bool {
        // Solo cuentan las listas permitidas del mismo tipo: limitar los dominios no dice nada de las direcciones IP.
        let mut same_kind = self.permitted.iter().filter(|subtree| subtree.same_kind(name)).peekable();
        let permitted = same_kind.peek().is_none() || same_kind.any(|subtree| subtree.contains(name, false));
        permitted && !self.excluded.iter().any(|subtree| subtree.same_kind(name) && subtree.contains(name, true))
    }
}

impl Subtree {
    fn read(subtree: &mut Reader) -> Result<Subtree, BadDer> {
        let element = subtree.element()?;
        Ok(match GeneralName::read(element.tag, element.content, true)? {
            GeneralName::Dns(name) => Subtree::Dns(name),
            GeneralName::Ip(bytes) => {
                let (_, mask) = bytes.split_at(bytes.len() / 2);
                // La máscara son unos seguidos de ceros: cualquier otra cosa no describe una red.
                let ones = mask.iter().map(|b| b.leading_ones()).sum::<u32>();
                let expected = mask.iter().map(|b| b.count_ones()).sum::<u32>();
                let contiguous = mask.iter().skip_while(|b| **b == 0xff).skip(1).all(|b| *b == 0);
                if ones != expected || !contiguous {
                    return Err(BadDer);
                }
                Subtree::Ip(bytes)
            }
            GeneralName::Directory(name) => Subtree::Directory(name),
            GeneralName::Other(tag) => Subtree::Other(tag),
        })
    }

    /// Lo que cuesta compararlo, en bytes.
    fn weight(&self) -> usize {
        match self {
            Subtree::Dns(name) => name.len() + 1,
            Subtree::Ip(bytes) => bytes.len(),
            Subtree::Directory(name) => name.weight(),
            Subtree::Other(_) => 1,
        }
    }

    fn same_kind(&self, name: &GeneralName) -> bool {
        match (self, name) {
            (Subtree::Dns(_), GeneralName::Dns(_))
            | (Subtree::Ip(_), GeneralName::Ip(_))
            | (Subtree::Directory(_), GeneralName::Directory(_)) => true,
            (Subtree::Other(a), GeneralName::Other(b)) => a == b,
            _ => false,
        }
    }

    /// ¿Está el nombre en el conjunto? Con lo que no se sabe comparar, la respuesta es la que lleva a rechazar.
    fn contains(&self, name: &GeneralName, excluding: bool) -> bool {
        match (self, name) {
            (Subtree::Dns(base), GeneralName::Dns(name)) => dns_contains(base, name, excluding),
            (Subtree::Ip(network), GeneralName::Ip(ip)) => {
                let (address, mask) = network.split_at(network.len() / 2);
                ip.len() == address.len() && ip.iter().zip(address).zip(mask).all(|((ip, a), m)| ip & m == a & m)
            }
            (Subtree::Directory(base), GeneralName::Directory(name)) => name.is_within(base),
            _ => excluding,
        }
    }
}

fn dns_contains(base: &str, name: &str, excluding: bool) -> bool {
    // El punto final no cambia de quién es un dominio, y `server_name::matches` lo perdona: aquí hay que perdonarlo también, o un certificado
    // para `malo.ejemplo.es.` se saltaría la exclusión de `malo.ejemplo.es`.
    let [base, name] = [base, name].map(|text| text.strip_suffix('.').unwrap_or(text).to_ascii_lowercase());
    let within = |name: &str| match base.strip_prefix('.') {
        Some(_) => name.ends_with(&base),
        None => base.is_empty() || name.strip_suffix(&base).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')),
    };
    match name.strip_prefix("*.") {
        // `*.ejemplo.es` incluye `malo.ejemplo.es`: si este está excluido, el comodín tampoco puede pasar.
        Some(parent) if excluding => {
            let one_below = base.trim_start_matches('.').split_once('.').is_some_and(|(_, base)| base == parent);
            within(&name) || within(parent) || one_below
        }
        _ => within(&name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dns(name: &str) -> GeneralName {
        GeneralName::Dns(name.to_owned())
    }

    #[test]
    fn dominios_permitidos() {
        let only =
            |base: &str| NameConstraints { permitted: vec![Subtree::Dns(base.to_owned())], excluded: Vec::new() };
        for name in ["ejemplo.es", "a.b.EJEMPLO.es", "*.ejemplo.es"] {
            assert!(only("ejemplo.es").allow_name(&dns(name)), "{name}");
        }
        for name in ["malejemplo.es", "ejemplo.es.malo.com", "es", ""] {
            assert!(!only("ejemplo.es").allow_name(&dns(name)), "{name}");
        }
        assert!(only(".ejemplo.es").allow_name(&dns("a.ejemplo.es")));
        assert!(!only(".ejemplo.es").allow_name(&dns("ejemplo.es")));
        assert!(only("").allow_name(&dns("cualquiera.com")));
        assert!(only("ejemplo.es").allow_name(&GeneralName::Ip(vec![1, 2, 3, 4])), "de las IP no dice nada");
    }

    #[test]
    fn dominios_excluidos() {
        let except =
            |base: &str| NameConstraints { permitted: Vec::new(), excluded: vec![Subtree::Dns(base.to_owned())] };
        assert!(except("malo.ejemplo.es").allow_name(&dns("bueno.ejemplo.es")));
        for name in ["malo.ejemplo.es", "a.malo.ejemplo.es", "*.malo.ejemplo.es", "*.ejemplo.es"] {
            assert!(!except("malo.ejemplo.es").allow_name(&dns(name)), "{name}");
            // El punto final de los nombres absolutos no libra de la exclusión.
            assert!(!except("malo.ejemplo.es").allow_name(&dns(&format!("{name}."))), "{name}.");
            assert!(!except("malo.ejemplo.es.").allow_name(&dns(name)), "{name} contra un nombre absoluto");
        }
    }

    /// Veinte mil restricciones contra veinte mil nombres serían cuatrocientos millones de comparaciones.
    #[test]
    fn demasiadas_comparaciones() {
        let mut certificate = Certificate::from_der(&crate::x509::tests::der("sitio")).unwrap();
        let constraints = |n: usize| NameConstraints {
            permitted: Vec::new(),
            excluded: (0..n).map(|i| Subtree::Dns(format!("{i}.es"))).collect(),
        };
        let budget = 1_000_000;
        let mut left = budget;
        assert_eq!(constraints(100).allow(&certificate, &mut left), Some(true));
        assert!(left < budget && left > budget / 2, "{left}");
        certificate.alternative_names = (0..20_000).map(|i| dns(&format!("{i}.com"))).collect();
        assert_eq!(constraints(20_000).allow(&certificate, &mut left), None);
    }

    #[test]
    fn redes() {
        let network = |bytes: &[u8]| {
            let mut value = vec![tag::context(7), bytes.len() as u8];
            value.extend_from_slice(bytes);
            Subtree::read(&mut Reader::new(&value))
        };
        let only =
            NameConstraints { permitted: vec![network(&[10, 1, 0, 0, 255, 255, 0, 0]).unwrap()], excluded: Vec::new() };
        assert!(only.allow_name(&GeneralName::Ip(vec![10, 1, 200, 3])));
        assert!(!only.allow_name(&GeneralName::Ip(vec![10, 2, 0, 1])));
        assert!(!only.allow_name(&GeneralName::Ip(vec![0; 16])), "IPv6 tampoco está permitida");
        for bad in [&[10, 0, 0, 0, 255, 0, 255, 0][..], &[10, 0, 0, 0, 0b1010_0000, 0, 0, 0], &[10, 0, 0, 0], &[]] {
            assert!(network(bad).is_err(), "{bad:?}");
        }
        assert!(network(&[0; 8]).is_ok());
    }

    #[test]
    fn lo_que_no_se_sabe_comparar_se_rechaza() {
        let email = GeneralName::Other(tag::context(1));
        let permitted = NameConstraints { permitted: vec![Subtree::Other(tag::context(1))], excluded: Vec::new() };
        let excluded = NameConstraints { permitted: Vec::new(), excluded: vec![Subtree::Other(tag::context(1))] };
        assert!(!permitted.allow_name(&email) && !excluded.allow_name(&email));
        assert!(permitted.allow_name(&dns("ejemplo.es")));
    }
}
