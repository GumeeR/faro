//! `Referer` y la política que dice cuánto cuenta (Referrer Policy §8).

use faro_url::Url;

use crate::fetch::site;
use crate::headers::Headers;

/// Cuánto se le dice a un servidor de la página desde la que se le pide algo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(missing_docs, reason = "son los nombres de la norma")]
pub enum ReferrerPolicy {
    NoReferrer,
    NoReferrerWhenDowngrade,
    SameOrigin,
    Origin,
    StrictOrigin,
    OriginWhenCrossOrigin,
    /// La que se usa si nadie dice otra.
    #[default]
    StrictOriginWhenCrossOrigin,
    UnsafeUrl,
}

impl ReferrerPolicy {
    /// La de un atributo o de un elemento de la cabecera. `None` si no se conoce.
    pub fn from_name(name: &str) -> Option<ReferrerPolicy> {
        Some(match name.to_ascii_lowercase().as_str() {
            "no-referrer" => ReferrerPolicy::NoReferrer,
            "no-referrer-when-downgrade" => ReferrerPolicy::NoReferrerWhenDowngrade,
            "same-origin" => ReferrerPolicy::SameOrigin,
            "origin" => ReferrerPolicy::Origin,
            "strict-origin" => ReferrerPolicy::StrictOrigin,
            "origin-when-cross-origin" => ReferrerPolicy::OriginWhenCrossOrigin,
            "strict-origin-when-cross-origin" => ReferrerPolicy::StrictOriginWhenCrossOrigin,
            "unsafe-url" => ReferrerPolicy::UnsafeUrl,
            _ => return None,
        })
    }

    /// La que pone la cabecera `Referrer-Policy` de una respuesta: la última que se entienda, para que se puedan añadir nuevas detrás de
    /// una antigua.
    pub fn from_headers(headers: &Headers) -> Option<ReferrerPolicy> {
        headers.list("referrer-policy").filter_map(ReferrerPolicy::from_name).last()
    }

    /// Valor de `Referer` al pedir `target` desde `source`, que es también el de `document.referrer` al llegar. `None` si no se manda.
    pub fn referrer_for(self, source: &Url, target: &Url) -> Option<String> {
        if !matches!(source.scheme(), "http" | "https") {
            return None;
        }
        let mut full = source.without_fragment();
        full.set_username("");
        full.set_password("");
        let origin = format!("{}/", source.origin());
        // Una dirección kilométrica no cabría en la cabecera de muchos servidores.
        let full = Some(full.href()).filter(|href| href.len() <= 4096).unwrap_or_else(|| origin.clone());
        let is_same_origin = source.origin() == target.origin();
        let is_downgrade = site::is_trustworthy(source) && !site::is_trustworthy(target);
        match self {
            ReferrerPolicy::NoReferrer => None,
            ReferrerPolicy::UnsafeUrl => Some(full),
            ReferrerPolicy::Origin => Some(origin),
            ReferrerPolicy::SameOrigin => is_same_origin.then_some(full),
            ReferrerPolicy::NoReferrerWhenDowngrade => (!is_downgrade).then_some(full),
            ReferrerPolicy::StrictOrigin => (!is_downgrade).then_some(origin),
            ReferrerPolicy::OriginWhenCrossOrigin => Some(if is_same_origin { full } else { origin }),
            ReferrerPolicy::StrictOriginWhenCrossOrigin if is_same_origin => Some(full),
            ReferrerPolicy::StrictOriginWhenCrossOrigin => (!is_downgrade).then_some(origin),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_politica_en_cada_caso() {
        use ReferrerPolicy::*;
        let source = Url::parse("https://ana:clave@a.es/x?y#z").unwrap();
        let [same, cross, downgrade] =
            ["https://a.es/", "https://b.es/", "http://a.es/"].map(|u| Url::parse(u).unwrap());
        let (full, origin) = (Some("https://a.es/x?y"), Some("https://a.es/"));
        for (policy, expected) in [
            (NoReferrer, [None, None, None]),
            (NoReferrerWhenDowngrade, [full, full, None]),
            (SameOrigin, [full, None, None]),
            (Origin, [origin, origin, origin]),
            (StrictOrigin, [origin, origin, None]),
            (OriginWhenCrossOrigin, [full, origin, origin]),
            (StrictOriginWhenCrossOrigin, [full, origin, None]),
            (UnsafeUrl, [full, full, full]),
        ] {
            let got = [&same, &cross, &downgrade].map(|target| policy.referrer_for(&source, target));
            assert_eq!(got.each_ref().map(Option::as_deref), expected, "{policy:?}");
        }
        assert_eq!(UnsafeUrl.referrer_for(&Url::parse("file:///a").unwrap(), &same), None);
        let long = source.join(&"a".repeat(5000)).unwrap();
        assert_eq!(UnsafeUrl.referrer_for(&long, &same).as_deref(), origin);
    }

    #[test]
    fn la_ultima_conocida_de_la_cabecera() {
        let headers = Headers::from([("Referrer-Policy", "no-referrer, Origin"), ("referrer-policy", "inventada")]);
        assert_eq!(ReferrerPolicy::from_headers(&headers), Some(ReferrerPolicy::Origin));
        assert_eq!(ReferrerPolicy::from_headers(&Headers::new()), None);
    }
}
