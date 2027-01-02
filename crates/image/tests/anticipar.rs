//! Lo que promete `foresee` sin leer los píxeles se cumple al leerlos, también con archivos cortados y dañados.

mod comun;

use comun::cases;
use faro_base::rng::{Rng, check};
use faro_image::{decode, dimensions, foresee};

/// Falso si no ha prometido nada.
fn examine(name: &str, data: &[u8]) -> bool {
    // Unas medidas disparatadas solo harían la prueba más lenta.
    if dimensions(data).is_ok_and(|(width, height)| u64::from(width) * u64::from(height) > 250_000) {
        return true;
    }
    let Some(size) = foresee(data) else { return false };
    let decoded = decode(data).unwrap_or_else(|error| panic!("{name}: se iba a poder leer y {error}"));
    assert_eq!(size, (decoded.image().width(), decoded.image().height()), "{name}");
    true
}

#[test]
fn de_las_enteras_casi_siempre_se_sabe() {
    for case in cases() {
        let is_known = examine(&case.name, case.file);
        if !is_known && let Ok(decoded) = decode(case.file) {
            // Las que hay que leer enteras, y las cortadas.
            let is_slow = case.name.ends_with(".ico")
                || case.name.ends_with(".cur")
                || case.file.windows(4).any(|w| w == b"VP8L");
            assert!(is_slow || !decoded.complete, "{}", case.name);
        }
    }
}

#[test]
fn cortadas() {
    for case in cases() {
        for cut in (0..case.file.len()).step_by((case.file.len() / 200).max(1)) {
            examine(&format!("{} cortado en {cut}", case.name), &case.file[..cut]);
        }
    }
}

#[test]
fn danadas() {
    let cases = cases();
    let sure = std::cell::Cell::new(0);
    check("danadas", 4000, |rng: &mut Rng| {
        let case = rng.pick(&cases);
        let mut data = case.file.to_vec();
        for _ in 0..1 + rng.below(4) {
            // Casi todos los daños, en la cabecera o donde empiezan los píxeles.
            let reach = if rng.chance(0.7) { data.len().min(700) } else { data.len() };
            let at = rng.below(reach);
            match rng.below(4) {
                0 => data[at] ^= 1 << rng.below(8),
                1 => data[at] = rng.below(256) as u8,
                2 => drop(data.drain(at..(at + 1 + rng.below(20)).min(data.len()))),
                _ => data[at] = *rng.pick(&[0, 0xff]),
            }
            if data.is_empty() {
                return;
            }
        }
        sure.set(sure.get() + u32::from(examine(&case.name, &data)));
    });
    assert!(sure.get() > 500, "de las dañadas casi nunca se sabe: {}", sure.get());
}
