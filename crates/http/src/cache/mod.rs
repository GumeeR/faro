//! Caché en memoria: las respuestas se guardan como llegaron, comprimidas, hasta un límite de bytes.

mod policy;

use std::collections::HashMap;
use std::sync::Arc;

pub(crate) use policy::{effective_mode, has_conditions, is_storable};

use crate::headers::Headers;

/// Dónde se guarda una respuesta. Cada sitio tiene su parte: si la compartieran, una página sabría por el tiempo que tarda una imagen si la
/// persona ha visitado otra.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    /// Sitio del documento principal.
    pub partition: String,
    /// Dirección sin fragmento.
    pub url: String,
}

/// Una respuesta guardada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub status: u16,
    pub reason: String,
    pub headers: Headers,
    /// Como viajó, sin descomprimir.
    pub body: Arc<[u8]>,
    /// Lo que decían en la petición las cabeceras que nombra `Vary`.
    varying: Vec<(String, Option<String>)>,
    requested_at: i64,
    received_at: i64,
}

impl Entry {
    /// `sent` son las cabeceras de la petición, tal como salieron.
    pub fn new(
        status: u16,
        reason: String,
        headers: Headers,
        body: Vec<u8>,
        sent: &Headers,
        times: (i64, i64),
    ) -> Entry {
        let varying = headers.list("vary").map(|name| (name.to_ascii_lowercase(), sent.get_joined(name))).collect();
        Entry { status, reason, headers, body: body.into(), varying, requested_at: times.0, received_at: times.1 }
    }

    /// Si respondería lo mismo a una petición con estas cabeceras.
    fn is_for(&self, sent: &Headers) -> bool {
        self.varying.iter().all(|(name, value)| sent.get_joined(name) == *value)
    }

    /// Si se puede usar sin preguntar al servidor.
    pub fn is_fresh(&self, now: i64) -> bool {
        let lifetime = policy::lifetime(self.status, &self.headers, self.received_at);
        lifetime > policy::age(&self.headers, self.requested_at, self.received_at, now)
    }

    /// Añade a una petición las condiciones para que el servidor conteste 304 si la respuesta guardada sigue valiendo. Devuelve si había con
    /// qué preguntar.
    pub fn add_conditions(&self, headers: &mut Headers) -> bool {
        let (etag, modified) = (self.headers.get("etag"), self.headers.get("last-modified"));
        if let Some(etag) = etag {
            headers.set("If-None-Match", etag);
        }
        if let Some(modified) = modified {
            headers.set("If-Modified-Since", modified);
        }
        etag.is_some() || modified.is_some()
    }

    /// La misma respuesta, puesta al día con las cabeceras de un 304.
    pub fn refreshed(&self, headers: &Headers, sent: &Headers, times: (i64, i64)) -> Entry {
        let mut merged = self.headers.clone();
        policy::refresh(&mut merged, headers);
        let varying = merged.list("vary").map(|name| (name.to_ascii_lowercase(), sent.get_joined(name))).collect();
        Entry { headers: merged, varying, requested_at: times.0, received_at: times.1, ..self.clone() }
    }

    /// Lo que ocupa, más o menos, guardada en `key`. Las cabeceras cuentan el doble por cómo se guardan.
    ///
    /// Cuenta todo lo que elige el servidor o la página, también la dirección y lo de `Vary`: con respuestas vacías de direcciones larguísimas,
    /// o con miles de nombres en `Vary`, se podría pasar muchas veces del límite sin que se notara.
    fn size(&self, key: &Key) -> usize {
        let text = |name: &str, value: &str| 2 * (name.len() + value.len()) + 64;
        let headers = self.headers.iter().map(|(name, value)| text(name, value)).sum::<usize>();
        let varying =
            self.varying.iter().map(|(name, value)| text(name, value.as_deref().unwrap_or(""))).sum::<usize>();
        self.body.len() + headers + varying + key.url.len() + key.partition.len() + 256
    }
}

/// La caché.
#[derive(Debug)]
pub(crate) struct Cache {
    /// Las respuestas de cada dirección, una por cada variante, y cuándo se usaron por última vez.
    entries: HashMap<Key, Vec<(Arc<Entry>, u64)>>,
    size: usize,
    limit: usize,
    ticks: u64,
}

impl Cache {
    pub fn new(limit: usize) -> Cache {
        Cache { entries: HashMap::new(), size: 0, limit, ticks: 0 }
    }

    /// Lo más que puede medir una respuesta para que valga la pena guardarla: una sola no debe echar a todas las demás.
    pub fn max_entry(&self) -> usize {
        self.limit / 8
    }

    /// La respuesta guardada para una petición, esté fresca o no.
    pub fn get(&mut self, key: &Key, sent: &Headers) -> Option<Arc<Entry>> {
        self.ticks += 1;
        let (entry, used) = self.entries.get_mut(key)?.iter_mut().rev().find(|(entry, _)| entry.is_for(sent))?;
        *used = self.ticks;
        Some(entry.clone())
    }

    /// Guarda una respuesta en lugar de la que hubiera para la misma petición.
    pub fn insert(&mut self, key: Key, entry: Entry, sent: &Headers) {
        self.ticks += 1;
        let size = entry.size(&key);
        let variants = self.entries.entry(key.clone()).or_default();
        variants.retain(|(old, _)| {
            let is_replaced = old.is_for(sent);
            if is_replaced {
                self.size -= old.size(&key);
            }
            !is_replaced
        });
        if size <= self.limit / 8 {
            self.size += size;
            variants.push((Arc::new(entry), self.ticks));
        }
        self.evict();
    }

    /// Olvida una dirección: algo la ha cambiado en el servidor.
    pub fn remove(&mut self, key: &Key) {
        let removed = self.entries.remove(key).unwrap_or_default();
        self.size -= removed.iter().map(|(entry, _)| entry.size(key)).sum::<usize>();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.size = 0;
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Quita lo que hace más que no se usa hasta dejar un margen, para no tener que repetirlo con cada respuesta.
    fn evict(&mut self) {
        self.entries.retain(|_, variants| !variants.is_empty());
        if self.size <= self.limit {
            return;
        }
        let sizes = self.entries.iter().flat_map(|(key, variants)| variants.iter().map(move |v| (v.1, v.0.size(key))));
        let mut order: Vec<(u64, usize)> = sizes.collect();
        order.sort_unstable();
        let mut excess = self.size - self.limit * 9 / 10;
        let mut oldest_kept = 0;
        for (used, size) in order {
            oldest_kept = used + 1;
            excess = excess.saturating_sub(size);
            if excess == 0 {
                break;
            }
        }
        for (key, variants) in &mut self.entries {
            variants.retain(|(entry, used)| {
                let is_kept = *used >= oldest_kept;
                if !is_kept {
                    self.size -= entry.size(key);
                }
                is_kept
            });
        }
        self.entries.retain(|_, variants| !variants.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(url: &str) -> Key {
        Key { partition: String::new(), url: url.into() }
    }

    fn entry(body: &str, pairs: &[(&str, &str)], sent: &Headers) -> Entry {
        Entry::new(200, String::new(), pairs.iter().copied().collect(), body.into(), sent, (0, 0))
    }

    #[test]
    fn variantes() {
        let mut cache = Cache::new(1 << 20);
        let (es, en, none) =
            (Headers::from([("Accept-Language", "es")]), Headers::from([("accept-language", "en")]), Headers::new());
        let vary = [("Vary", "Accept-Language")];
        cache.insert(key("a"), entry("hola", &vary, &es), &es);
        cache.insert(key("a"), entry("hello", &vary, &en), &en);
        cache.insert(key("a"), entry("adiós", &vary, &es), &es);
        let mut body =
            |sent: &Headers| cache.get(&key("a"), sent).map(|e| String::from_utf8_lossy(&e.body).into_owned());
        assert_eq!((body(&es).as_deref(), body(&en).as_deref(), body(&none)), (Some("adiós"), Some("hello"), None));
        assert_eq!(cache.get(&key("b"), &es), None);
        cache.remove(&key("a"));
        assert_eq!((cache.size(), cache.entries.len()), (0, 0));
    }

    #[test]
    fn se_va_lo_menos_usado() {
        let (mut cache, sent) = (Cache::new(10_000), Headers::new());
        for i in 0..9 {
            cache.insert(key(&i.to_string()), entry(&"x".repeat(800), &[], &sent), &sent);
        }
        assert!(cache.get(&key("0"), &sent).is_some());
        cache.insert(key("9"), entry(&"x".repeat(800), &[], &sent), &sent);
        let left: Vec<bool> = (0..10).map(|i| cache.entries.contains_key(&key(&i.to_string()))).collect();
        assert_eq!(left, [true, false, false, true, true, true, true, true, true, true]);
        let sizes =
            cache.entries.iter().map(|(key, variants)| variants.iter().map(|(e, _)| e.size(key)).sum::<usize>());
        assert_eq!(cache.size(), sizes.sum::<usize>());
        cache.insert(key("0"), entry(&"x".repeat(5000), &[], &sent), &sent);
        assert_eq!(cache.get(&key("0"), &sent), None, "demasiado grande: se olvida la antigua y no se guarda la nueva");
    }

    /// Respuestas sin cuerpo ni cabeceras, pero con una dirección larguísima o miles de nombres en `Vary`.
    #[test]
    fn lo_que_no_es_cuerpo_tambien_ocupa() {
        let sent = Headers::new();
        let mut cache = Cache::new(1 << 20);
        for i in 0..100 {
            cache.insert(key(&format!("{i}{}", "x".repeat(100_000))), entry("", &[], &sent), &sent);
        }
        assert!(cache.entries.len() <= 10, "{}", cache.entries.len());
        let vary = "a,".repeat(5000);
        cache.insert(key("v"), entry("", &[("Vary", &vary)], &sent), &sent);
        assert_eq!(cache.get(&key("v"), &sent), None, "ocuparía más de lo que se admite para una sola");
    }

    #[test]
    fn frescura_y_condiciones() {
        let sent = Headers::new();
        let old = entry("x", &[("Cache-Control", "max-age=10"), ("ETag", "\"1\""), ("Last-Modified", "ayer")], &sent);
        assert!(old.is_fresh(9) && !old.is_fresh(10));
        let mut conditions = Headers::new();
        assert!(old.add_conditions(&mut conditions));
        assert_eq!(conditions, Headers::from([("If-None-Match", "\"1\""), ("If-Modified-Since", "ayer")]));
        let refreshed = old.refreshed(&Headers::from([("Cache-Control", "max-age=100")]), &sent, (20, 20));
        assert!(refreshed.is_fresh(119) && !refreshed.is_fresh(120) && refreshed.body == old.body);
        assert!(!entry("x", &[], &sent).add_conditions(&mut Headers::new()));
    }
}
