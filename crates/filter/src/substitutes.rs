//! Los suplentes: guiones propios que se ponen en el sitio de los de las empresas de anuncios. Muchas webs esperan a que estos contesten, y sin ellos
//! se quedan a medias. Hacen lo que harían los de verdad cuando no hay ningún anuncio que poner, según lo que documenta cada empresa.

const GPT: &str = include_str!("substitutes/gpt.js");
const GTM: &str = include_str!("substitutes/gtm.js");
const ANALYTICS: &str = include_str!("substitutes/analytics.js");
const ADSENSE: &str = include_str!("substitutes/adsbygoogle.js");
const APSTAG: &str = include_str!("substitutes/apstag.js");

/// El suplente del guion que hay en esa dirección, si lo tiene.
pub(crate) fn find(host: &str, path: &str) -> Option<&'static str> {
    Some(match path {
        "/tag/js/gpt.js" if is_google_ads(host) => GPT,
        "/pagead/js/adsbygoogle.js" if is_google_ads(host) => ADSENSE,
        "/gtm.js" | "/gtag/js" if host == "www.googletagmanager.com" => GTM,
        "/analytics.js" if host.ends_with("google-analytics.com") => ANALYTICS,
        "/aax2/apstag.js" if host.ends_with("amazon-adsystem.com") => APSTAG,
        _ => return None,
    })
}

fn is_google_ads(host: &str) -> bool {
    ["doubleclick.net", "googlesyndication.com", "googletagservices.com"].iter().any(|owner| host.ends_with(owner))
}
