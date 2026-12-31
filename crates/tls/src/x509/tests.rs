//! Los certificados de `herramientas/tls_certificados.mjs`, uno por cada motivo de rechazo, con la opinión de OpenSSL al lado.

use std::fs;
use std::path::PathBuf;

use super::*;
use crate::pem;

fn pem_text(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/datos/certificados/{name}.pem"));
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub(super) fn der(name: &str) -> Vec<u8> {
    pem::certificates(&pem_text(name)).remove(0)
}

fn store(names: &str) -> RootStore {
    let mut store = RootStore::empty();
    names.split(' ').for_each(|name| assert_eq!(store.add_pem(&pem_text(name)), 1, "{name}"));
    store
}

fn chain(names: &str) -> Vec<Certificate> {
    let read = |name| Certificate::from_der(&der(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    names.split(' ').map(read).collect()
}

/// El nombre de la variante, sin sus datos.
fn verdict<T>(result: &Result<T, CertificateError>) -> String {
    match result {
        Ok(_) => "bien".to_owned(),
        Err(error) => format!("{error:?}").split([' ', '{']).next().unwrap().to_owned(),
    }
}

/// Dónde se aparta Faro de OpenSSL, y por qué.
const DIFFERENCES: [(&str, &str); 5] = [
    ("sitio intermedia-cruzada intermedia", "OpenSSL se queda en el primer camino aunque haya otro bueno"),
    ("firma-sha224", "ningún navegador admite SHA-224"),
    ("comodin-parcial", "los navegadores no admiten comodines dentro de una etiqueta"),
    ("curva-rara", "P-521 no está implementada"),
    ("solo-descifrar", "OpenSSL aún cuenta con el intercambio de claves RSA; Faro solo usa claves efímeras"),
];

#[test]
fn cada_certificado_se_acepta_o_se_rechaza_por_su_motivo() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/datos/certificados/casos.txt");
    let (mut count, mut accepted, mut different) = (0, 0, Vec::new());
    let cases = fs::read_to_string(path).unwrap();
    for line in cases.lines() {
        let [presented, roots, host, now, openssl, expected] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("caso mal escrito: {line}")
        };
        let name = ServerName::parse(host).unwrap();
        let result = verify_server(&chain(presented), &store(roots), &name, UnixTime(now.parse().unwrap()));
        assert_eq!(verdict(&result), expected, "{line}\n{result:?}");
        if result.is_ok() != (openssl == "bien") {
            different.push(presented);
        }
        count += 1;
        accepted += usize::from(result.is_ok());
    }
    assert!(count >= 65 && accepted >= 20, "faltan casos: {count}, {accepted}");
    assert_eq!(different, DIFFERENCES.map(|(presented, _)| presented));
}

#[test]
fn la_cadena_devuelta_va_del_sitio_a_la_raiz() {
    let presented = chain("sitio raiz desconocida intermedia-dos intermedia");
    let name = ServerName::parse("ejemplo.test").unwrap();
    let verified = verify_server(&presented, &store("raiz"), &name, UnixTime(1_782_864_000)).unwrap();
    assert_eq!(verified, chain("sitio intermedia raiz"));
}

#[test]
fn los_mensajes_se_entienden() {
    let now = UnixTime(1_782_864_000);
    let message = |names: &str, roots: &str, host: &str| {
        let name = ServerName::parse(host).unwrap();
        verify_server(&chain(names), &store(roots), &name, now).unwrap_err().to_string()
    };
    for (names, host, expected) in [
        ("caducado", "ejemplo.test", "el certificado del sitio caducó el 1 de marzo de 2026, 12:34 UTC"),
        ("otro", "ejemplo.test", "el certificado no es de «ejemplo.test», sino de «otro.test» y «www.otro.test»"),
        ("sin-nombres", "ejemplo.test", "el certificado no es de «ejemplo.test»: no dice para qué sitio es"),
        ("lejano", "malo.test", "el certificado no es de «malo.test», sino de «ejemplo.test» y otros 4 nombres"),
        ("sitio", "ejemplo.test", "el sitio no presenta el certificado de «Intermedia», que es quien responde por él"),
        (
            "de-desconocida desconocida",
            "ejemplo.test",
            "el certificado depende de «Raiz desconocida», que no está entre las autoridades de confianza",
        ),
        (
            "de-caducada intermedia-caducada",
            "ejemplo.test",
            "el certificado de la autoridad «Intermedia caducada» caducó el 1 de marzo de 2026, 00:00 UTC",
        ),
    ] {
        assert_eq!(message(names, "raiz", host), expected);
    }
}

#[test]
fn se_leen_los_datos_que_ensena_el_navegador() {
    let site = Certificate::from_der(&der("sitio")).unwrap();
    assert_eq!(site.subject().to_string(), "CN=sitio");
    assert_eq!(site.issuer().to_string(), "C=ES, O=Faro, CN=Intermedia");
    assert_eq!(site.dns_names().collect::<Vec<_>>(), ["ejemplo.test", "*.ejemplo.test", "localhost"]);
    assert_eq!(site.ip_addresses().map(|ip| ip.to_string()).collect::<Vec<_>>(), ["127.0.0.1", "::1"]);
    assert_eq!(site.not_before().to_string(), "1 de enero de 2026, 00:00 UTC");
    assert_eq!(site.der(), der("sitio"));
    assert!(!site.serial().is_empty());
}

/// Cambiar cualquier bit de un certificado bueno lo invalida: no hay ni un byte que no esté firmado o comprobado.
#[test]
fn ningun_bit_cambiado_pasa() {
    let (roots, name, now) = (store("raiz"), ServerName::parse("ejemplo.test").unwrap(), UnixTime(1_782_864_000));
    let good = der("lejano");
    let accepts = |der: &[u8]| {
        Certificate::from_der(der).is_ok_and(|certificate| verify_server(&[certificate], &roots, &name, now).is_ok())
    };
    assert!(accepts(&good));
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1 << (i % 8);
        assert!(!accepts(&bad), "byte {i} de {}", good.len());
        assert!(Certificate::from_der(&good[..i]).is_err(), "cortado en {i}");
    }
    assert!(Certificate::from_der(&[&good[..], &[0]].concat()).is_err());
}

/// Sin firmas de por medio, para llegar a todos los rincones del lector: ni pánicos ni reservas grandes.
#[test]
fn leer_basura_no_rompe_nada() {
    let samples: Vec<Vec<u8>> =
        ["sitio", "de-limitada", "intermedia-limitada", "firma-pss-sha256", "critica-rara"].map(der).to_vec();
    faro_base::rng::check("certificados rotos", 20_000, |rng| {
        let mut bytes = rng.pick(&samples).clone();
        for _ in 0..=rng.below(4) {
            let at = rng.below(bytes.len());
            match rng.below(4) {
                0 => bytes[at] = rng.u64() as u8,
                1 => bytes[at] = *rng.pick(&[0, 1, 0x7f, 0x80, 0x81, 0x84, 0xff, 0x30, 0x31, 0xa0, 0xa3]),
                2 => drop(bytes.remove(at)),
                _ => bytes.insert(at, rng.u64() as u8),
            }
        }
        if let Ok(certificate) = Certificate::from_der(&bytes) {
            let _ = format!("{certificate:?} {}", certificate.label());
        }
        let noise = rng.below(60);
        let _ = Certificate::from_der(&rng.bytes(noise));
    });
}

/// Muchos certificados con el mismo nombre y claves distintas forman un número enorme de caminos. Tiene que rendirse pronto.
#[test]
fn una_cadena_enrevesada_no_cuelga() {
    let name = ServerName::parse("ejemplo.test").unwrap();
    let mut presented = chain("de-dos");
    let template = Certificate::from_der(&der("intermedia-dos")).unwrap();
    for i in 0..200_u8 {
        // Se llama como quien lo firma, así que cada uno puede ser el emisor de cualquier otro.
        let mut fake = template.clone();
        fake.issuer = fake.subject.clone();
        fake.key_info.push(i);
        fake.extensions.authority_key_id = None;
        presented.push(fake);
    }
    let result = verify_server(&presented, &store("raiz"), &name, UnixTime(1_782_864_000));
    assert_eq!(result, Err(CertificateError::TooComplex));
}
