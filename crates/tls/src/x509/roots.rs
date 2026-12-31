use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;

use faro_crypto::hash::HashAlgorithm;

use super::{Certificate, CertificateError, Name};
use crate::pem;

/// Dónde guarda cada sistema las autoridades de confianza: macOS, Debian y derivados, Fedora, openSUSE y Alpine.
const SYSTEM_FILES: [&str; 5] = [
    "/etc/ssl/cert.pem",
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
];

/// El llavero de autoridades de macOS y la lista de las que Apple da por buenas. `/etc/ssl/cert.pem` va bastante por detrás.
const MAC_KEYCHAIN: &str = "/System/Library/Keychains/SystemRootCertificates.keychain";
const MAC_SETTINGS: &str = "/System/Library/Keychains/SystemTrustSettings.plist";

/// Las autoridades en las que se confía. Toda cadena de certificados tiene que acabar en una de ellas.
#[derive(Debug, Clone, Default)]
pub struct RootStore {
    by_subject: HashMap<Name, Vec<Certificate>>,
}

impl RootStore {
    /// Sin ninguna: no se acepta ningún certificado.
    pub fn empty() -> RootStore {
        RootStore::default()
    }

    /// Las del sistema operativo. Leerlas cuesta unos milisegundos: conviene hacerlo una vez y compartirlas en un `Arc`.
    ///
    /// Falla si no hay ningún archivo conocido o si no tiene ni una autoridad legible. En macOS es la lista de Apple, sin lo que la
    /// persona haya cambiado en Acceso a Llaveros.
    pub fn system() -> io::Result<RootStore> {
        if let (Ok(keychain), Ok(settings)) = (std::fs::read(MAC_KEYCHAIN), std::fs::read_to_string(MAC_SETTINGS)) {
            let store = RootStore::from_keychain(&keychain, &trusted_hashes(&settings));
            if !store.is_empty() {
                return Ok(store);
            }
        }
        let path = SYSTEM_FILES.iter().map(Path::new).find(|path| path.exists());
        let path =
            path.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no se encuentra la lista de autoridades"))?;
        let mut store = RootStore::empty();
        if store.add_pem(&String::from_utf8_lossy(&std::fs::read(path)?)) == 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "la lista de autoridades del sistema está vacía"));
        }
        Ok(store)
    }

    /// Los certificados de un llavero que estén en la lista. No hace falta entender su formato: van enteros dentro de él, y la huella dice cuáles son.
    fn from_keychain(keychain: &[u8], trusted: &HashSet<Vec<u8>>) -> RootStore {
        let mut store = RootStore::empty();
        let mut at = 0;
        // Un certificado es una secuencia de DER con la longitud en dos bytes.
        while let Some(&[_, _, high, low]) = keychain.get(at..at + 4) {
            let end = at + 4 + usize::from(u16::from_be_bytes([high, low]));
            let der = keychain.get(at..end).filter(|der| der.starts_with(&[0x30, 0x82]));
            let is_trusted = |der: &&[u8]| trusted.contains(HashAlgorithm::Sha1.digest(der).as_ref());
            match der.filter(is_trusted) {
                Some(der) => {
                    // Uno que no se sepa leer no se puede usar.
                    let _ = store.add_der(der);
                    at = end;
                }
                None => at += 1,
            }
        }
        store
    }

    /// Añade los certificados de un texto PEM y dice cuántos eran legibles. Los demás no se pueden usar, y se ignoran.
    pub fn add_pem(&mut self, text: &str) -> usize {
        pem::certificates(text).iter().filter(|der| self.add_der(der).is_ok()).count()
    }

    /// Añade un certificado en DER.
    pub fn add_der(&mut self, der: &[u8]) -> Result<(), CertificateError> {
        let certificate = Certificate::from_der(der)?;
        let same_name = self.by_subject.entry(certificate.subject.clone()).or_default();
        if !same_name.contains(&certificate) {
            same_name.push(certificate);
        }
        Ok(())
    }

    /// Cuántas hay.
    pub fn len(&self) -> usize {
        self.by_subject.values().map(Vec::len).sum()
    }

    /// ¿No hay ninguna?
    pub fn is_empty(&self) -> bool {
        self.by_subject.is_empty()
    }

    /// Las que se llaman así: puede haber varias, con claves de distintos años.
    pub(crate) fn named(&self, name: &Name) -> &[Certificate] {
        self.by_subject.get(name).map_or(&[], Vec::as_slice)
    }
}

/// Las huellas SHA-1 de las autoridades en las que Apple confía sin condiciones. Las que solo sirven para algunos usos (`trustSettings`) quedan fuera.
fn trusted_hashes(settings: &str) -> HashSet<Vec<u8>> {
    let mut trusted = HashSet::new();
    let mut parts = settings.split("<key>").skip(1).peekable();
    while let Some(part) = parts.next() {
        let Some(hash) = part.split_once("</key>").and_then(|(key, _)| hex(key)) else { continue };
        // Lo suyo llega hasta la huella siguiente.
        let mut is_plain = true;
        while let Some(own) = parts.next_if(|p| p.split_once("</key>").is_none_or(|(key, _)| hex(key).is_none())) {
            is_plain &= !own.starts_with("trustSettings");
        }
        if is_plain {
            trusted.insert(hash);
        }
    }
    trusted
}

/// Una huella SHA-1 escrita en hexadecimal.
fn hex(text: &str) -> Option<Vec<u8>> {
    if text.len() != 40 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..20).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn las_raices_de_este_equipo_se_leen_todas() {
        let text = std::fs::read_to_string(SYSTEM_FILES[0]).unwrap();
        let expected = text.matches("-----BEGIN CERTIFICATE-----").count();
        assert!(expected > 50);
        assert_eq!(RootStore::empty().add_pem(&text), expected);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn el_llavero_del_sistema_tiene_todas_las_que_apple_da_por_buenas() {
        let trusted = trusted_hashes(&std::fs::read_to_string(MAC_SETTINGS).unwrap());
        assert!(trusted.len() > 50);
        assert_eq!(RootStore::from_keychain(&std::fs::read(MAC_KEYCHAIN).unwrap(), &trusted).len(), trusted.len());
        assert_eq!(RootStore::system().unwrap().len(), trusted.len());
    }

    #[test]
    fn una_autoridad_con_condiciones_no_entra() {
        let entry = |digit: &str, extra: &str| {
            format!("<key>{}</key><dict><key>issuerName</key><data>AA==</data>{extra}</dict>", digit.repeat(40))
        };
        let list = format!(
            "<key>trustList</key><dict>{}{}{}</dict>",
            entry("A", ""),
            entry("b", "<key>trustSettings</key><array/>"),
            entry("1", "")
        );
        assert_eq!(trusted_hashes(&list), HashSet::from([vec![0xaa; 20], vec![0x11; 20]]));
    }

    #[test]
    fn lo_que_no_es_un_certificado_no_entra() {
        let mut store = RootStore::empty();
        assert_eq!(store.add_pem("-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----"), 0);
        assert!(store.is_empty() && store.add_der(&[]).is_err());
    }
}
