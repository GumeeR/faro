//! El recorrido de una petición (Fetch §4): de la dirección a la respuesta, pasando por las redirecciones que haga falta. Las reglas están en
//! `fetch`; aquí solo se ponen en orden.

use std::sync::Arc;
use std::time::Duration;

use faro_url::Url;

use super::{Inner, Served, Sighting, lock};
use crate::cache::{self, Entry, Key};
use crate::cancel::Canceller;
use crate::cookie::registrable_domain;
use crate::decode::BodyDecoder;
use crate::error::{Error, ErrorKind, Result};
use crate::fetch::cors::Grant;
use crate::fetch::outgoing::Trip;
use crate::fetch::redirect::{self, MAX_REDIRECTS};
use crate::fetch::referrer::ReferrerPolicy;
use crate::fetch::{cors, security};
use crate::gate::Verdict;
use crate::headers::Headers;
use crate::net::{Endpoint, Exchange, Reply, WireRequest};
use crate::request::{CacheMode, Credentials, Mode, RedirectMode, Request};
use crate::response::{Event, ResponseHead, Source, Visibility};
use crate::scheme::{self, Emit};

/// Veces que se intenta una petición que el servidor no llegó a atender.
const ATTEMPTS: usize = 3;
/// Cuerpo de una redirección que se lee hasta el final para poder reutilizar la conexión. Uno mayor cuesta más que abrir otra.
const MAX_DRAIN: usize = 64 * 1024;
const DRAIN_PATIENCE: Duration = Duration::from_millis(500);
/// Lo que se espera entre dos noticias de un `EventSource`. Si la conexión se pierde de verdad, lo dice el sistema.
const STREAM_PATIENCE: Duration = Duration::from_secs(24 * 3600);

/// Hace una petición entera. El último suceso es siempre `End` o `Failed`.
pub(super) fn run(inner: &Inner, request: Request, canceller: &Canceller, emit: Emit) {
    let mut emit_unless_cancelled = |event| !canceller.is_cancelled() && emit(event) && !canceller.is_cancelled();
    let mut has_ended = false;
    let result = Load { inner, canceller }.run(request, &mut |event| {
        let is_last = event.is_last();
        let is_wanted = emit_unless_cancelled(event);
        has_ended |= is_last && is_wanted;
        is_wanted
    });
    match result {
        Err(error) => drop(emit(Event::Failed(error))),
        Ok(()) if !has_ended => drop(emit(Event::Failed(Error::cancelled()))),
        Ok(()) => {}
    }
}

/// Lo que se contesta a una petición que no va a salir. `None` si sale.
pub(super) fn turn_away(inner: &Inner, request: &Request) -> Option<Vec<Event>> {
    match inner.judge(request) {
        Verdict::Pass => None,
        Verdict::Stop => Some(vec![Event::Failed(Error::filtered())]),
        Verdict::Answer(script) => {
            let trip = Trip::new(request.clone());
            let visibility = next_visibility(&trip, Visibility::Basic);
            Some(visibility.map_or_else(
                |error| vec![Event::Failed(error)],
                |visibility| substitute(trip, visibility, script).into(),
            ))
        }
    }
}

/// Un suplente llega como si lo hubiera mandado el servidor.
fn substitute(trip: Trip, visibility: Visibility, script: &str) -> [Event; 3] {
    let head = ResponseHead {
        visibility,
        redirects: trip.redirects,
        source: Source::Substitute,
        ..ResponseHead::local(trip.request.url, "text/javascript; charset=utf-8")
    };
    [Event::Response(Box::new(head)), Event::Data(script.as_bytes().to_vec()), Event::End]
}

struct Load<'a> {
    inner: &'a Inner,
    canceller: &'a Canceller,
}

/// La respuesta de una de las direcciones por las que pasa la petición.
struct Hop {
    status: u16,
    reason: String,
    headers: Headers,
    source: Source,
    body: Body,
}

enum Body {
    /// De la caché.
    Stored(Arc<Entry>),
    /// Está llegando. Si se puede guardar, dónde y con qué datos.
    Live(Exchange, Option<Storage>),
}

/// Lo que hace falta para guardar una respuesta cuando termine.
struct Storage {
    key: Key,
    reason: String,
    headers: Headers,
    /// Cabeceras de la petición.
    sent: Headers,
    times: (i64, i64),
    body: Vec<u8>,
}

impl Load<'_> {
    fn run(&self, request: Request, emit: Emit) -> Result<()> {
        if self.canceller.is_cancelled() {
            return Err(Error::cancelled());
        }
        request.validate()?;
        if let Some(result) = scheme::load(&request, &self.inner.blobs, self.inner.files_read_files, emit) {
            return result;
        }
        if !matches!(request.url.scheme(), "http" | "https") {
            let what = format!("Faro no sabe abrir direcciones «{}:»", request.url.scheme());
            return Err(Error::new(ErrorKind::UnsupportedScheme, what));
        }
        let mut trip = Trip::new(request);
        let mut visibility = Visibility::Basic;
        loop {
            self.secure(&mut trip)?;
            visibility = next_visibility(&trip, visibility)?;
            let has_credentials = match trip.request.credentials {
                Credentials::Omit => false,
                Credentials::SameOrigin => visibility == Visibility::Basic,
                Credentials::Include => true,
            };
            let is_cors = visibility == Visibility::Cors;
            if is_cors && cors::needs_preflight(&trip.request) {
                self.ask_first(&trip, has_credentials)?;
            }
            let hop = self.fetch(&trip, is_cors, has_credentials)?;
            self.check_permission(&trip, visibility, has_credentials, &hop.headers)?;
            if !redirect::is_redirect(hop.status, &hop.headers) {
                return self.deliver(trip, visibility, has_credentials, hop, emit);
            }
            match trip.request.redirect {
                RedirectMode::Follow => {}
                RedirectMode::Error => {
                    return Err(Error::new(
                        ErrorKind::Redirect,
                        "el servidor redirige a otra dirección y se pidió no seguirla",
                    ));
                }
                RedirectMode::Manual => {
                    return self.deliver(trip, Visibility::OpaqueRedirect, has_credentials, hop, emit);
                }
            }
            if trip.redirects.len() >= MAX_REDIRECTS {
                return Err(Error::new(
                    ErrorKind::Redirect,
                    "el servidor redirige una y otra vez sin llegar a ninguna parte",
                ));
            }
            self.finish(hop.status, hop.body);
            trip.settle_referrer();
            let previous = trip.request.url.clone();
            redirect::follow(&mut trip.request, hop.status, &hop.headers)?;
            trip.moved_from(previous);
            if let Some(policy) = ReferrerPolicy::from_headers(&hop.headers) {
                trip.request.referrer_policy = policy;
            }
            match self.inner.judge(&trip.request) {
                Verdict::Pass => {}
                Verdict::Stop => return Err(Error::filtered()),
                Verdict::Answer(script) => {
                    let visibility = next_visibility(&trip, visibility)?;
                    substitute(trip, visibility, script).into_iter().all(emit);
                    return Ok(());
                }
            }
        }
    }

    /// Pasa a HTTPS lo que tenga que ir por ahí y corta lo que no se puede pedir.
    fn secure(&self, trip: &mut Trip) -> Result<()> {
        if lock(&self.inner.hsts).applies_to(&trip.request.url, self.inner.now()) {
            trip.request.url = security::secured(&trip.request.url);
        }
        security::fix_mixed_content(&mut trip.request)?;
        security::check_port(&trip.request.url)
    }

    fn check_permission(
        &self,
        trip: &Trip,
        visibility: Visibility,
        has_credentials: bool,
        headers: &Headers,
    ) -> Result<()> {
        match visibility {
            Visibility::Cors => {
                let origin = trip.origin_text();
                cors::check_response(&trip.request, &origin, has_credentials, headers).inspect_err(|_| {
                    lock(&self.inner.preflights).remove(&origin, &trip.request, has_credentials);
                })
            }
            Visibility::Opaque => match trip.origin() {
                Some(origin) => cors::check_resource_policy(&trip.request, origin, headers),
                None => Ok(()),
            },
            Visibility::Basic | Visibility::OpaqueRedirect => Ok(()),
        }
    }

    /// La pregunta previa de CORS: ¿me dejarías hacer esto? Va sin cookies y sin el cuerpo.
    fn ask_first(&self, trip: &Trip, has_credentials: bool) -> Result<()> {
        let (request, origin) = (&trip.request, trip.origin_text());
        if lock(&self.inner.preflights).allows(&origin, request, has_credentials, self.inner.now()) {
            return Ok(());
        }
        let mut question = Trip { redirects: Vec::new(), ..trip.clone() };
        question.request = Request {
            method: "OPTIONS".into(),
            headers: cors::preflight_headers(request),
            body: None,
            cache: CacheMode::NoStore,
            ..request.clone()
        };
        let mut headers = question.headers(&self.inner.identity, true, "");
        self.inner.add_wishes(request, &mut headers);
        let (mut exchange, status, _, answer, _) = self.exchange(&question.request, headers)?;
        self.drain(&mut exchange);
        cors::check_response(request, &origin, has_credentials, &answer)?;
        let grant = Grant::from_response(request, status, &answer, has_credentials, self.inner.now())?;
        grant.check(request)?;
        lock(&self.inner.preflights).insert(&origin, request, has_credentials, grant, self.inner.now());
        Ok(())
    }

    /// Una respuesta para la dirección actual, de la caché o del servidor.
    fn fetch(&self, trip: &Trip, is_cors: bool, has_credentials: bool) -> Result<Hop> {
        let (inner, request) = (self.inner, &trip.request);
        let (sends, receives) = trip.cookie_contexts();
        let cookies =
            if has_credentials { inner.cookies.for_request(&request.url, sends, inner.now()) } else { String::new() };
        let mut sent = trip.headers(&inner.identity, is_cors, &cookies);
        inner.add_wishes(request, &mut sent);
        let mode = cache::effective_mode(request);
        let key = Key { partition: partition(request), url: request.url.without_fragment().href() };
        let mut stored = None;
        if !matches!(mode, CacheMode::NoStore | CacheMode::Reload) {
            stored = lock(&inner.cache).get(&key, &sent);
            let is_enough = |entry: &Entry| match mode {
                CacheMode::ForceCache | CacheMode::OnlyIfCached => true,
                CacheMode::NoCache => false,
                _ => entry.is_fresh(inner.now()),
            };
            if let Some(entry) = stored.take_if(|entry| is_enough(entry)) {
                return Ok(Hop::from_cache(entry, Source::Cache));
            }
            if mode == CacheMode::OnlyIfCached {
                return Err(Error::new(ErrorKind::NotCached, "la respuesta no está guardada"));
            }
        }
        // Las cachés que haya por el camino también tienen que enterarse de que se quiere algo nuevo.
        match request.cache {
            CacheMode::NoCache => sent.set_default("Cache-Control", "max-age=0"),
            CacheMode::NoStore | CacheMode::Reload => {
                sent.set_default("Pragma", "no-cache");
                sent.set_default("Cache-Control", "no-cache");
            }
            // La página pone sus propias condiciones: quiere que conteste el servidor, no una caché.
            _ if cache::has_conditions(&sent) => sent.set_default("Cache-Control", "max-age=0"),
            _ => {}
        }
        let mut conditional = sent.clone();
        let stored = stored.filter(|entry| entry.add_conditions(&mut conditional));
        let requested_at = inner.now();
        let (mut exchange, status, reason, headers, source) = self.exchange(request, conditional)?;
        let times = (requested_at, inner.now());
        if has_credentials {
            for cookie in headers.get_all("set-cookie") {
                inner.cookies.receive(cookie, &request.url, receives, times.1);
            }
        }
        lock(&inner.hsts).receive(&request.url, &headers, times.1);
        if let Some(entry) = stored.filter(|_| status == 304) {
            self.drain(&mut exchange);
            let entry = entry.refreshed(&headers, &sent, times);
            lock(&inner.cache).insert(key, entry.clone(), &sent);
            return Ok(Hop::from_cache(Arc::new(entry), Source::Revalidated));
        }
        if !request.is_safe_method() && status < 400 {
            lock(&inner.cache).remove(&key);
        }
        let is_storable = mode != CacheMode::NoStore && cache::is_storable(status, &headers);
        let storage = is_storable.then(|| Storage {
            key,
            reason: reason.clone(),
            headers: headers.clone(),
            sent,
            times,
            body: Vec::new(),
        });
        Ok(Hop { status, reason, headers, source, body: Body::Live(exchange, storage) })
    }

    /// Manda una petición y espera la cabecera de la respuesta, repitiendo si el servidor no llegó a atenderla.
    fn exchange(&self, request: &Request, headers: Headers) -> Result<(Exchange, u16, String, Headers, Source)> {
        let url = &request.url;
        let host = url
            .host()
            .ok_or_else(|| Error::new(ErrorKind::InvalidRequest, "la dirección no dice a qué servidor hay que ir"))?;
        let wire = WireRequest {
            method: request.method.clone(),
            scheme: url.scheme().to_owned(),
            authority: url.port().map_or(host.to_string(), |port| format!("{host}:{port}")),
            target: url.request_target(),
            headers,
            body: request.body.clone(),
            priority: request.priority,
        };
        let endpoint = Endpoint {
            is_secure: url.scheme() == "https",
            host: host.clone(),
            port: url.port_or_default().unwrap_or(80),
        };
        let mut attempt = 1;
        loop {
            let mut exchange = match &self.inner.server {
                Some(server) => answer(server(&sighting(request, &wire)), wire.clone()),
                None => self.inner.pool.send(&endpoint, wire.clone(), attempt > 1, self.canceller)?,
            };
            match exchange.next(self.inner.patience, self.canceller)? {
                Reply::Head { status, reason, headers, source } => {
                    return Ok((exchange, status, reason, headers, source));
                }
                Reply::Failed(error) if error.is_unprocessed() && attempt < ATTEMPTS => attempt += 1,
                Reply::Failed(error) => return Err(error),
                Reply::Data(_) | Reply::End => return Err(Error::protocol("la respuesta no tiene cabecera")),
            }
        }
    }

    /// Termina con la respuesta de una redirección: su cuerpo no interesa, pero ella se puede guardar.
    fn finish(&self, status: u16, body: Body) {
        if let Body::Live(mut exchange, storage) = body
            && let Some(body) = self.drain(&mut exchange)
            && let Some(storage) = storage
        {
            self.store(status, Storage { body, ..storage });
        }
    }

    fn store(&self, status: u16, storage: Storage) {
        let Storage { key, reason, headers, sent, times, body } = storage;
        let entry = Entry::new(status, reason, headers, body, &sent, times);
        lock(&self.inner.cache).insert(key, entry, &sent);
    }

    /// Lee lo que quede de una respuesta que no interesa. `None` si es demasiado o no llega entera.
    fn drain(&self, exchange: &mut Exchange) -> Option<Vec<u8>> {
        let (mut body, patience) = (Vec::new(), DRAIN_PATIENCE.min(self.inner.patience));
        while body.len() < MAX_DRAIN {
            match exchange.next(patience, self.canceller) {
                Ok(Reply::Data(data)) => body.extend_from_slice(&data),
                Ok(Reply::Head { .. }) => {}
                Ok(Reply::End) => return Some(body),
                Ok(Reply::Failed(_)) | Err(_) => return None,
            }
        }
        None
    }

    /// Entrega la respuesta definitiva.
    fn deliver(&self, trip: Trip, visibility: Visibility, has_credentials: bool, hop: Hop, emit: Emit) -> Result<()> {
        // Lo que llega por un `EventSource` se gasta según llega: no hay nada que limitar.
        let is_stream = trip.request.is_event_stream;
        let max_body = if is_stream { u64::MAX } else { self.inner.max_body };
        let patience = if is_stream { STREAM_PATIENCE } else { self.inner.patience };
        let mut decoder = BodyDecoder::new(&hop.headers, max_body)?;
        let head = ResponseHead {
            url: trip.request.url,
            status: hop.status,
            status_text: hop.reason,
            exposed_headers: cors::exposed_headers(&hop.headers, has_credentials),
            headers: hop.headers,
            visibility,
            redirects: trip.redirects,
            source: hop.source,
        };
        if !emit(Event::Response(Box::new(head))) {
            return Ok(());
        }
        let is_followed = visibility != Visibility::OpaqueRedirect;
        let mut is_wanted = true;
        let mut push = |data: Vec<u8>| -> Result<bool> {
            decoder.push(data, |plain| {
                is_wanted = is_wanted && emit(Event::Data(plain));
                is_wanted
            })?;
            Ok(is_wanted)
        };
        match hop.body {
            _ if !is_followed => {}
            Body::Stored(entry) => {
                // Un cuerpo comprimido que quede a medias no es un error: se enseña lo que hay, como con uno recién llegado.
                for chunk in entry.body.chunks(scheme::CHUNK) {
                    if !push(chunk.to_vec())? {
                        return Ok(());
                    }
                }
            }
            Body::Live(mut exchange, mut storage) => loop {
                match exchange.next(patience, self.canceller)? {
                    Reply::Data(data) => {
                        let limit = lock(&self.inner.cache).max_entry();
                        storage = storage.filter(|storage| storage.body.len() + data.len() <= limit);
                        if let Some(storage) = &mut storage {
                            storage.body.extend_from_slice(&data);
                        }
                        if !push(data)? {
                            return Ok(());
                        }
                    }
                    Reply::End => {
                        if let Some(storage) = storage {
                            self.store(hop.status, storage);
                        }
                        break;
                    }
                    Reply::Failed(error) => return Err(error),
                    Reply::Head { .. } => {}
                }
            },
        }
        emit(Event::End);
        Ok(())
    }
}

impl Hop {
    fn from_cache(entry: Arc<Entry>, source: Source) -> Hop {
        let (status, reason, headers) = (entry.status, entry.reason.clone(), entry.headers.clone());
        Hop { status, reason, headers, source, body: Body::Stored(entry) }
    }
}

/// Qué va a poder ver el guion de la siguiente respuesta (Fetch §4.1, «response tainting»). Una vez que la petición ha salido del origen de la
/// página, volver a él no le devuelve los permisos: quien está en medio ha podido elegir la dirección.
fn next_visibility(trip: &Trip, current: Visibility) -> Result<Visibility> {
    let is_same_origin = trip.origin().is_none_or(|origin| *origin == trip.request.url.origin());
    if current == Visibility::Basic && is_same_origin {
        return Ok(Visibility::Basic);
    }
    match trip.request.mode {
        Mode::Navigate => Ok(Visibility::Basic),
        Mode::NoCors => Ok(Visibility::Opaque),
        Mode::Cors => Ok(Visibility::Cors),
        Mode::SameOrigin => Err(Error::new(
            ErrorKind::Cors,
            format!("«{}» es de otro origen y solo se admite el propio", trip.request.url.href()),
        )),
    }
}

/// El sitio cuyo trozo de caché usa una petición: el del documento principal.
fn partition(request: &Request) -> String {
    let site = |url: &Url| {
        let host = url.host_str();
        format!("{}://{}", url.scheme(), registrable_domain(&host).unwrap_or(&host))
    };
    let is_new_page = request.destination == crate::request::Destination::Document;
    match &request.initiator {
        Some(page) if !is_new_page => site(page.top_level()),
        _ => site(&request.url),
    }
}

fn sighting(request: &Request, wire: &WireRequest) -> Sighting {
    Sighting {
        method: wire.method.clone(),
        url: request.url.without_fragment(),
        headers: wire.headers.clone(),
        body: wire.body.as_deref().unwrap_or_default().to_vec(),
    }
}

fn answer(served: Served, request: WireRequest) -> Exchange {
    let has_body = !served.body.is_empty() && request.method != "HEAD" && !matches!(served.status, 204 | 304);
    let head =
        Reply::Head { status: served.status, reason: String::new(), headers: served.headers, source: Source::Http1 };
    let body = has_body.then_some(Reply::Data(served.body));
    Exchange::canned(request, [head].into_iter().chain(body).chain([Reply::End]))
}
