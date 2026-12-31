//! `Intl.supportedValuesOf`: qué monedas, unidades, zonas… se conocen.

use crate::locale::{LocaleData, split, world_section};
use crate::{Error, NumberFormat, TimeZone};

/// Las monedas retiradas a las que damos nombre y que V8 no anuncia.
const UNANNOUNCED: [&str; 8] = ["ATS", "DEM", "ESP", "FRF", "ITL", "PTE", "VEF", "XXX"];

/// Los valores que se admiten para una clave, en orden alfabético.
///
/// Las ordenaciones (`collation`) salen vacías: esta crate no compara textos.
///
/// ```
/// use faro_intl::supported_values_of;
/// assert!(supported_values_of("currency")?.contains(&"COP"));
/// assert_eq!(supported_values_of("calendar")?, ["gregory"]);
/// assert_eq!(supported_values_of("x").map_err(|e| e.to_string()), Err("Invalid key : x".to_string()));
/// # Ok::<(), faro_intl::Error>(())
/// ```
///
/// # Errors
///
/// Un `RangeError` si la clave no es una de las seis de ECMA-402.
pub fn supported_values_of(key: &str) -> Result<Vec<&'static str>, Error> {
    Ok(match key {
        "calendar" => vec!["gregory"],
        "collation" => Vec::new(),
        "currency" => {
            let mut codes: Vec<&str> = LocaleData::english()
                .entries("currency")
                .into_iter()
                .filter(|(code, value)| {
                    let names: [&str; 5] = split(value);
                    names[2..].iter().any(|n| !n.is_empty()) && !UNANNOUNCED.contains(code)
                })
                .map(|(code, _)| code)
                .collect();
            codes.sort_unstable();
            codes
        }
        "numberingSystem" => world_section("digits").iter().map(|(name, _)| *name).collect(),
        "timeZone" => TimeZone::available().collect(),
        "unit" => NumberFormat::units().to_vec(),
        _ => return Err(Error::range(format!("Invalid key : {key}"))),
    })
}
