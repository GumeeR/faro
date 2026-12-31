use std::fmt;

use crate::der::{BadDer, Reader, oid_to_string, tag};

const COMMON_NAME: &[u8] = &[0x55, 4, 3];
const ORGANIZATION: &[u8] = &[0x55, 4, 10];

/// El nombre de quien emite o recibe un certificado: una lista de atributos como el país, la organización o el nombre común.
///
/// Al comparar se ignoran las mayúsculas, los espacios repetidos y el tipo de cadena, como pide la RFC 5280, 7.1. Algunas autoridades
/// escriben su nombre de una forma en su certificado y de otra en los que firman.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Name {
    /// Cada elemento es un conjunto de atributos, casi siempre uno solo.
    parts: Vec<Vec<Attribute>>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Attribute {
    kind: Vec<u8>,
    value: Value,
}

#[derive(Debug, Clone)]
enum Value {
    Text(String),
    /// Un tipo que no es texto: se compara byte a byte.
    Other(Vec<u8>),
}

impl Value {
    fn read(tag: u8, content: &[u8]) -> Result<Value, BadDer> {
        let latin1 = || content.iter().map(|b| char::from(*b)).collect();
        Ok(match tag {
            // UTF8String
            0x0c => Value::Text(String::from_utf8(content.to_vec()).map_err(|_| BadDer)?),
            // NumericString, PrintableString, TeletexString e IA5String
            0x12 | 0x13 | 0x14 | 0x16 => Value::Text(latin1()),
            // BMPString: UTF-16 sin parejas sustitutas
            0x1e => {
                let (units, []) = content.as_chunks() else { return Err(BadDer) };
                let units = units.iter().map(|u| char::from_u32(u32::from(u16::from_be_bytes(*u))));
                Value::Text(units.collect::<Option<_>>().ok_or(BadDer)?)
            }
            // UniversalString: UTF-32. Nadie la usa, pero si no se entendiera serviría para escribir un nombre excluido sin que lo pareciera.
            0x1c => {
                let (units, []) = content.as_chunks() else { return Err(BadDer) };
                let units = units.iter().map(|u| char::from_u32(u32::from_be_bytes(*u)));
                Value::Text(units.collect::<Option<_>>().ok_or(BadDer)?)
            }
            _ => Value::Other([&[tag], content].concat()),
        })
    }

    /// La forma que se compara.
    fn key(&self) -> (String, &[u8]) {
        match self {
            Value::Text(text) => (text.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>().join(" "), &[]),
            Value::Other(bytes) => (String::new(), bytes),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Value {}

impl PartialOrd for Value {
    fn partial_cmp(&self, other: &Value) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Value {
    fn cmp(&self, other: &Value) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

impl std::hash::Hash for Value {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

impl Name {
    /// Lee un `Name` cuyo `SEQUENCE` exterior ya se ha abierto.
    pub(crate) fn read(mut list: Reader) -> Result<Name, BadDer> {
        let mut parts = Vec::new();
        while !list.is_empty() {
            let mut set = list.nested(tag::SET)?;
            let mut attributes = Vec::new();
            while !set.is_empty() {
                let mut pair = set.sequence()?;
                let kind = pair.expect(tag::OID)?.to_vec();
                let value = pair.element()?;
                pair.finish()?;
                attributes.push(Attribute { kind, value: Value::read(value.tag, value.content)? });
            }
            if attributes.is_empty() {
                return Err(BadDer);
            }
            attributes.sort();
            parts.push(attributes);
        }
        Ok(Name { parts })
    }

    /// ¿Está vacío? Lo está en muchos certificados que solo usan nombres alternativos.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Bytes de todos sus valores: lo que cuesta compararlo.
    pub(crate) fn weight(&self) -> usize {
        let value = |attribute: &Attribute| match &attribute.value {
            Value::Text(text) => text.len(),
            Value::Other(bytes) => bytes.len(),
        };
        self.parts.iter().flatten().map(|attribute| attribute.kind.len() + value(attribute)).sum()
    }

    /// ¿Cuelga de `base`? Lo está si empieza por los mismos elementos. Lo usan las restricciones de nombres.
    pub(crate) fn is_within(&self, base: &Name) -> bool {
        self.parts.starts_with(&base.parts)
    }

    fn attribute(&self, kind: &[u8]) -> Option<&str> {
        self.parts.iter().flatten().rev().filter(|a| a.kind == kind).find_map(|a| match &a.value {
            Value::Text(text) => Some(text.as_str()),
            Value::Other(_) => None,
        })
    }

    /// El nombre corto para enseñar: el común y, si no hay, la organización.
    pub fn common_name(&self) -> Option<&str> {
        self.attribute(COMMON_NAME).or_else(|| self.attribute(ORGANIZATION))
    }

    /// La organización.
    pub fn organization(&self) -> Option<&str> {
        self.attribute(ORGANIZATION)
    }
}

/// `C=ES, O=Faro, CN=Raíz`, en el orden del certificado.
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, attribute) in self.parts.iter().flatten().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            match attribute.kind[..] {
                [0x55, 4, 3] => f.write_str("CN")?,
                [0x55, 4, 5] => f.write_str("serialNumber")?,
                [0x55, 4, 6] => f.write_str("C")?,
                [0x55, 4, 7] => f.write_str("L")?,
                [0x55, 4, 8] => f.write_str("ST")?,
                [0x55, 4, 10] => f.write_str("O")?,
                [0x55, 4, 11] => f.write_str("OU")?,
                _ => f.write_str(&oid_to_string(&attribute.kind))?,
            }
            match &attribute.value {
                Value::Text(text) => write!(f, "={text}")?,
                Value::Other(bytes) => write!(f, "=<{} bytes>", bytes.len())?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un nombre con un solo atributo por elemento.
    fn name(parts: &[(u8, u8, &[u8])]) -> Result<Name, BadDer> {
        let wrap = |tag: u8, content: &[u8]| [&[tag, content.len() as u8], content].concat();
        let sets: Vec<u8> = parts
            .iter()
            .flat_map(|(kind, tag, value)| {
                let pair = [wrap(tag::OID, &[0x55, 4, *kind]), wrap(*tag, value)].concat();
                wrap(tag::SET, &wrap(tag::SEQUENCE, &pair))
            })
            .collect();
        Name::read(Reader::new(&sets))
    }

    #[test]
    fn comparar_sin_mirar_la_forma() {
        let printable = name(&[(6, 0x13, b"ES"), (3, 0x13, b"Faro  Uno ")]).unwrap();
        let utf8 = name(&[(6, 0x13, b"es"), (3, 0x0c, b"faro uno")]).unwrap();
        assert_eq!(printable, utf8);
        assert_eq!(name(&[(3, 0x1e, &[0, b'A', 0x01, 0x31])]), name(&[(3, 0x0c, "aı".as_bytes())]));
        assert_ne!(utf8, name(&[(6, 0x13, b"ES"), (3, 0x0c, b"farouno")]).unwrap());
        assert_ne!(utf8, name(&[(3, 0x0c, b"faro uno"), (6, 0x13, b"ES")]).unwrap(), "el orden importa");
        assert!(printable.is_within(&name(&[(6, 0x13, b"ES")]).unwrap()));
        assert!(!printable.is_within(&name(&[(6, 0x13, b"PT")]).unwrap()));
        assert_eq!(printable.to_string(), "C=ES, CN=Faro  Uno ");
        assert_eq!(utf8.common_name(), Some("faro uno"));
    }

    #[test]
    fn nombres_rotos() {
        assert!(name(&[(3, 0x0c, b"\xff")]).is_err());
        assert!(name(&[(3, 0x1e, b"abc")]).is_err());
        assert_eq!(name(&[(3, 0x1c, &[0, 0, 0, b'A'])]), name(&[(3, 0x0c, b"a")]));
        assert!(name(&[(3, 0x1c, &[0, 0, b'A'])]).is_err());
        assert!(name(&[(3, 0x1e, &[0xd8, 0])]).is_err());
        assert!(Name::read(Reader::new(&[tag::SET, 0])).is_err());
    }
}
