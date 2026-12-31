//! El hilo de una conexión HTTP/1.1: atiende peticiones de una en una hasta que alguno de los dos lados cierra.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::exchange::{Job, Reply};
use super::link::{Link, Wake};
use super::pool::{Command, Slot};
use crate::error::Error;
use crate::h1::{self, Event, ResponseParser};
use crate::response::Source;

/// Lo que se manda de una vez de un cuerpo largo. Entre una vez y otra se mira si el servidor ya ha contestado.
const BODY_STEP: usize = 64 * 1024;
/// Cuerpo recibido que nadie ha recogido antes de dejar de leer.
const MAX_UNREAD: usize = 256 * 1024;

pub(super) fn run(mut link: Link<Command>, slot: Slot) {
    let mut is_reused = false;
    loop {
        let idle_until = Instant::now() + slot.idle_timeout();
        let job = loop {
            match link.next(Some(idle_until)) {
                Wake::Command(Command::Start(job)) => break job,
                Wake::Command(Command::Consumed(..) | Command::Cancel(_)) | Wake::Flushed => {}
                // Nadie ha pedido nada: si el servidor habla, es para despedirse.
                Wake::Command(Command::Shutdown) | Wake::Data(_) | Wake::Closed(_) | Wake::TimedOut => return,
            }
        };
        let Some(mut done) = serve(&mut link, *job, is_reused) else { return };
        // La conexión vuelve a estar libre antes de decir que la respuesta ha terminado: así, quien pide una cosa detrás de otra
        // siempre encuentra la misma.
        if !done.can_reuse || !slot.release() {
            drop(slot);
            done.job.replier.send(Reply::End);
            return;
        }
        done.job.replier.send(Reply::End);
        is_reused = true;
    }
}

struct Done {
    job: Job,
    can_reuse: bool,
}

/// Atiende una petición. `None` si ha fallado o se ha cancelado: el fallo ya está contado y la conexión no sirve para más.
fn serve(link: &mut Link<Command>, mut job: Job, is_reused: bool) -> Option<Done> {
    let request = &job.request;
    let body = request.announced_body();
    let mut head = Vec::new();
    let length = body.as_ref().map(|body| body.len());
    h1::write_request(&mut head, &request.method, &request.target, &request.authority, &request.headers, length);
    let mut body: (Arc<[u8]>, usize) = (body.unwrap_or_else(|| Arc::from([])), 0);
    let can_repeat = is_reused && request.is_idempotent();
    let mut parser = ResponseParser::new(request.method == "HEAD");
    job.replier.is_started = true;
    link.send(head);
    let sent_before = link.total_sent();
    let mut unread = 0usize;
    let (mut events, mut has_leftovers) = (Vec::new(), false);
    loop {
        if link.backlog() == 0 && body.1 < body.0.len() {
            let end = (body.1 + BODY_STEP).min(body.0.len());
            link.send(body.0[body.1..end].to_vec());
            body.1 = end;
        }
        link.set_paused(unread > MAX_UNREAD);
        let result = match link.next(None) {
            Wake::Data(data) => parser.push(&data, &mut events).map(|used| has_leftovers |= used < data.len()),
            Wake::Closed(error) => match parser.finish(&mut events) {
                // Un cierre con error puede haberse llevado parte del cuerpo por delante.
                Ok(()) => error.map_or(Ok(()), Err),
                // El servidor puede cerrar una conexión sin uso justo cuando se le manda algo. Si no ha llegado ni un byte de respuesta y
                // repetir no hace daño, se repite.
                Err(_) if can_repeat && parser.is_untouched() => Err(Error::closed().unprocessed()),
                Err(e) => Err(error.unwrap_or(e)),
            },
            Wake::Command(Command::Consumed(id, bytes)) => {
                if id == job.id {
                    unread = unread.saturating_sub(bytes);
                }
                Ok(())
            }
            Wake::Command(Command::Cancel(id)) if id != job.id => Ok(()),
            Wake::Command(Command::Cancel(_) | Command::Shutdown) => return None,
            // Quien reparte las conexiones no da una ocupada; si pasara, la petición avisa sola al destruirse.
            Wake::Command(Command::Start(_)) | Wake::Flushed | Wake::TimedOut => Ok(()),
        };
        job.progress.store(link.total_sent() - sent_before, Ordering::Relaxed);
        for event in events.drain(..) {
            match event {
                Event::Head { status, reason, headers } => {
                    job.replier.send(Reply::Head { status, reason, headers, source: Source::Http1 });
                }
                Event::Body(data) => {
                    unread += data.len();
                    job.replier.send(Reply::Data(data));
                }
                Event::End => {}
            }
        }
        if let Err(error) = result {
            job.replier.send(Reply::Failed(error));
            return None;
        }
        if parser.is_done() {
            // Si ha contestado sin leer la petición entera, lo que falta por mandar se confundiría con la siguiente.
            let is_whole = link.backlog() == 0 && body.1 == body.0.len();
            return Some(Done { job, can_reuse: parser.can_reuse() && !has_leftovers && is_whole });
        }
    }
}
