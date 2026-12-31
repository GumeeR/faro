//! Lectura del banco de casos. El formato lo explica `herramientas/image_casos.mjs`.

use faro_base::Json;

/// Un archivo y lo que hace Chromium con él.
#[allow(dead_code, reason = "cada archivo de pruebas usa lo que necesita")]
pub struct Case {
    pub name: String,
    pub file: &'static [u8],
    pub expected: Json,
    /// Píxeles comprimidos con zlib, solo si se admite una diferencia.
    pub pixels: &'static [u8],
}

pub fn cases() -> Vec<Case> {
    fn take(rest: &mut &'static [u8], n: usize) -> &'static [u8] {
        let (taken, after) = rest.split_at(n);
        *rest = after;
        taken
    }
    fn field(rest: &mut &'static [u8]) -> &'static [u8] {
        let len = u32::from_le_bytes(take(rest, 4).try_into().unwrap());
        take(rest, len as usize)
    }
    let mut rest: &'static [u8] = include_bytes!("../datos/casos.bin");
    let mut cases = Vec::new();
    while !rest.is_empty() {
        let len = u16::from_le_bytes(take(&mut rest, 2).try_into().unwrap());
        let name = String::from_utf8(take(&mut rest, len.into()).to_vec()).unwrap();
        let file = field(&mut rest);
        let expected = Json::parse(std::str::from_utf8(field(&mut rest)).unwrap()).unwrap();
        cases.push(Case { name, file, expected, pixels: field(&mut rest) });
    }
    cases
}
