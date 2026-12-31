//! Una conexión HTTP/2 vista desde el cliente: muchas peticiones a la vez, cada una en su flujo.
//!
//! No hay sockets ni relojes. Entran bytes con [`Connection::receive`], salen bytes con [`Connection::take_output`] y los sucesos se
//! recogen en orden con [`Connection::next_event`].

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use super::frame::{self, Code, Frame, kind, setting};
use super::hpack::{self, Block};
use crate::error::{Error, ErrorKind};
use crate::headers::Headers;
use crate::syntax;

/// Cuánto cuerpo puede mandar el servidor en un flujo antes de que alguien lo lea. Es también lo que puede ocupar en memoria.
pub(crate) const STREAM_WINDOW: u32 = 1 << 20;
/// Lo mismo para la conexión entera. Se devuelve según llega: un flujo parado no debe frenar a los demás.
const CONNECTION_WINDOW: u32 = 16 << 20;
/// Lo que mide la ventana de la conexión antes de ampliarla (§6.9.2).
const INITIAL_WINDOW: u32 = 65_535;
const MAX_WINDOW: i64 = 0x7fff_ffff;
/// Lo que puede medir un bloque de cabeceras, comprimido y descomprimido.
const MAX_HEADER_LIST: usize = 256 * 1024;
const TABLE_SIZE: usize = 64 * 1024;
/// Flujos a la vez hasta que el servidor diga cuántos quiere.
const ASSUMED_STREAMS: u32 = 100;
/// Tramas seguidas que no aportan nada (PING, SETTINGS, DATA vacías, flujos cancelados…) antes de darlo por un abuso.
const MAX_IDLE_FRAMES: u32 = 10_000;

/// Lo que se pide.
#[derive(Debug, Clone)]
pub(crate) struct Head<'a> {
    pub method: &'a str,
    pub scheme: &'a str,
    pub authority: &'a str,
    pub path: &'a str,
    pub headers: &'a Headers,
}

/// Lo que va pasando en cada flujo.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Head {
        stream: u32,
        status: u16,
        headers: Headers,
    },
    /// Quien lo reciba tiene que avisar con [`Connection::consumed`] cuando ya no lo tenga en memoria.
    Data {
        stream: u32,
        data: Vec<u8>,
    },
    End {
        stream: u32,
    },
    /// El flujo ha fallado y ya no existe.
    Failed {
        stream: u32,
        error: Error,
    },
}

#[derive(Debug)]
struct Stream {
    is_head_request: bool,
    /// Lo que queda por mandar del cuerpo.
    body: Option<(Arc<[u8]>, usize)>,
    /// Cuánto se puede mandar. Puede ser negativo si el servidor encoge la ventana a mitad.
    send_window: i64,
    receive_window: i64,
    /// Lo leído que aún no se ha devuelto con WINDOW_UPDATE.
    consumed: u32,
    has_head: bool,
    expected: Option<u64>,
    received: u64,
}

/// Un bloque de cabeceras que sigue en tramas CONTINUATION.
#[derive(Debug)]
struct PartialBlock {
    stream: u32,
    end_stream: bool,
    block: Vec<u8>,
}

/// Por qué se estropea algo: la conexión entera o solo un flujo.
#[derive(Debug)]
enum Fault {
    Connection(Code, &'static str),
    Stream(u32, Code, &'static str),
}

/// Una conexión.
#[derive(Debug)]
pub(crate) struct Connection {
    decoder: hpack::Decoder,
    encoder: hpack::Encoder,
    /// Bytes que no completan una trama.
    input: Vec<u8>,
    output: Vec<u8>,
    events: VecDeque<Event>,
    streams: BTreeMap<u32, Stream>,
    next_stream: u32,
    /// Por qué flujo toca seguir mandando cuerpos, para que uno grande no deje sin turno a los demás.
    turn: u32,
    partial: Option<PartialBlock>,
    send_window: i64,
    receive_window: i64,
    unreturned: u32,
    peer_streams: u32,
    peer_initial_window: i64,
    peer_max_frame: usize,
    has_settings: bool,
    /// El servidor ha pedido que no se abran más flujos.
    is_draining: bool,
    idle_frames: u32,
    has_failed: bool,
}

impl Connection {
    pub fn new() -> Connection {
        let mut output = frame::PREFACE.to_vec();
        let settings = [
            (setting::HEADER_TABLE_SIZE, TABLE_SIZE as u32),
            (setting::ENABLE_PUSH, 0),
            (setting::INITIAL_WINDOW_SIZE, STREAM_WINDOW),
            (setting::MAX_HEADER_LIST_SIZE, MAX_HEADER_LIST as u32),
        ];
        frame::write_settings(&mut output, &settings);
        let extra = CONNECTION_WINDOW - INITIAL_WINDOW;
        frame::write(&mut output, kind::WINDOW_UPDATE, 0, 0, &extra.to_be_bytes());
        Connection {
            decoder: hpack::Decoder::new(TABLE_SIZE, MAX_HEADER_LIST),
            encoder: hpack::Encoder::new(),
            input: Vec::new(),
            output,
            events: VecDeque::new(),
            streams: BTreeMap::new(),
            next_stream: 1,
            turn: 0,
            partial: None,
            send_window: i64::from(INITIAL_WINDOW),
            receive_window: i64::from(CONNECTION_WINDOW),
            unreturned: 0,
            peer_streams: ASSUMED_STREAMS,
            peer_initial_window: i64::from(INITIAL_WINDOW),
            peer_max_frame: frame::DEFAULT_MAX_SIZE,
            has_settings: false,
            is_draining: false,
            idle_frames: 0,
            has_failed: false,
        }
    }

    /// Si se puede abrir otro flujo ahora mismo.
    pub fn can_open(&self) -> bool {
        self.accepts_requests() && self.streams.len() < self.peer_streams as usize
    }

    /// Si se podrá abrir otro flujo, aunque haya que esperar a que acabe alguno.
    pub fn accepts_requests(&self) -> bool {
        !self.is_draining && !self.has_failed && self.next_stream < MAX_WINDOW as u32
    }

    /// Manda una petición y devuelve su flujo. Hay que preguntar antes a [`can_open`](Self::can_open).
    pub fn open(&mut self, head: &Head, body: Option<Arc<[u8]>>) -> u32 {
        debug_assert!(self.can_open());
        let id = self.next_stream;
        self.next_stream += 2;
        let length = body.as_ref().map(|body| body.len().to_string());
        let names: Vec<(String, &str)> = head.headers.iter().map(|(n, v)| (n.to_ascii_lowercase(), v)).collect();
        let mut fields = vec![
            (":method", head.method),
            (":authority", head.authority),
            (":scheme", head.scheme),
            (":path", head.path),
        ];
        if let Some(length) = &length {
            fields.push(("content-length", length));
        }
        for (name, value) in &names {
            // Partidas, las cookies que no cambian de una petición a otra se quedan en la tabla (§8.2.3).
            let parts = value.split("; ").filter(|_| name == "cookie");
            fields.extend(parts.map(|part| (name.as_str(), part)));
            if name != "cookie" {
                fields.push((name, value));
            }
        }
        let mut block = Vec::new();
        self.encoder.encode(fields, &mut block);
        let body = body.filter(|body| !body.is_empty());
        frame::write_headers(&mut self.output, id, &block, body.is_none(), self.peer_max_frame);
        let stream = Stream {
            is_head_request: head.method == "HEAD",
            body: body.map(|body| (body, 0)),
            send_window: self.peer_initial_window,
            receive_window: i64::from(STREAM_WINDOW),
            consumed: 0,
            has_head: false,
            expected: None,
            received: 0,
        };
        self.streams.insert(id, stream);
        id
    }

    /// Deja un flujo a medias. No genera sucesos.
    pub fn cancel(&mut self, stream: u32) {
        if self.streams.remove(&stream).is_some() {
            self.reset(stream, Code::Cancel);
        }
    }

    /// Los datos de un flujo ya no ocupan memoria: el servidor puede mandar otros tantos.
    pub fn consumed(&mut self, stream: u32, bytes: usize) {
        let Some(state) = self.streams.get_mut(&stream) else { return };
        state.consumed += bytes as u32;
        // Se avisa a mitad de ventana: antes serían demasiadas tramas y después el servidor llegaría a pararse.
        if state.consumed >= STREAM_WINDOW / 2 {
            state.receive_window += i64::from(state.consumed);
            let credit = std::mem::take(&mut state.consumed);
            frame::write(&mut self.output, kind::WINDOW_UPDATE, 0, stream, &credit.to_be_bytes());
        }
    }

    /// Pide una señal de vida: el servidor tiene que contestar, y cualquier cosa que llegue demuestra que la conexión sigue ahí.
    pub fn ping(&mut self) {
        frame::write(&mut self.output, kind::PING, 0, 0, b"faro\0\0\0\0");
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Se lleva lo que hay que mandar, después de completarlo con trozos de los cuerpos hasta unos `limit` bytes.
    pub fn take_output(&mut self, limit: usize) -> Vec<u8> {
        while self.output.len() < limit && self.write_data() {}
        std::mem::take(&mut self.output)
    }

    /// Bytes que ya están escritos y esperan a que alguien se los lleve.
    pub fn pending_output(&self) -> usize {
        self.output.len()
    }

    /// Una trama DATA del siguiente flujo que tenga algo que mandar y sitio para ello.
    fn write_data(&mut self) -> bool {
        let is_ready = |(_, s): &(&u32, &Stream)| s.body.is_some() && s.send_window > 0;
        let next = self.streams.range(self.turn + 1..).find(is_ready).or_else(|| self.streams.iter().find(is_ready));
        let Some(id) = next.map(|(&id, _)| id).filter(|_| self.send_window > 0 && !self.has_failed) else {
            return false;
        };
        self.turn = id;
        let Some(stream) = self.streams.get_mut(&id) else { return false };
        let Some((body, sent)) = &mut stream.body else { return false };
        let room = stream.send_window.min(self.send_window) as usize;
        let size = (body.len() - *sent).min(room).min(self.peer_max_frame);
        let is_last = *sent + size == body.len();
        let flags = if is_last { frame::END_STREAM } else { 0 };
        frame::write(&mut self.output, kind::DATA, flags, id, &body[*sent..*sent + size]);
        *sent += size;
        stream.send_window -= size as i64;
        self.send_window -= size as i64;
        if is_last {
            stream.body = None;
        }
        true
    }

    /// Lee lo que llegue. Un error es del protocolo entero: todos los flujos han fallado ya, la despedida está en la salida y no queda más
    /// que mandarla y cerrar.
    pub fn receive(&mut self, data: &[u8]) -> Result<(), Error> {
        if self.has_failed {
            return Err(Error::closed());
        }
        self.input.extend_from_slice(data);
        let input = std::mem::take(&mut self.input);
        let mut at = 0;
        loop {
            let result = match Frame::parse(&input[at..]) {
                Ok(None) => break,
                Ok(Some((frame, size))) => {
                    at += size;
                    self.handle(frame)
                }
                Err(code) => Err(Fault::Connection(code, "una trama demasiado grande")),
            };
            match result {
                Ok(()) => {}
                Err(Fault::Stream(stream, code, what)) => {
                    self.reset(stream, code);
                    self.fail_stream(stream, Error::protocol(format!("la respuesta HTTP/2 es incorrecta: {what}")));
                }
                Err(Fault::Connection(code, what)) => return Err(self.fail(code, what)),
            }
        }
        self.input = input[at..].to_vec();
        Ok(())
    }

    /// El servidor ha cerrado la conexión: los flujos que queden no van a terminar.
    pub fn closed(&mut self) {
        self.has_failed = true;
        for id in std::mem::take(&mut self.streams).into_keys() {
            self.events.push_back(Event::Failed { stream: id, error: Error::closed() });
        }
    }

    fn fail(&mut self, code: Code, what: &str) -> Error {
        let error = Error::protocol(format!("el servidor incumple HTTP/2: {what}"));
        let payload = [[0; 4], (code as u32).to_be_bytes()].concat();
        frame::write(&mut self.output, kind::GOAWAY, 0, 0, &payload);
        self.has_failed = true;
        for id in std::mem::take(&mut self.streams).into_keys() {
            self.events.push_back(Event::Failed { stream: id, error: error.clone() });
        }
        error
    }

    fn reset(&mut self, stream: u32, code: Code) {
        frame::write(&mut self.output, kind::RST_STREAM, 0, stream, &(code as u32).to_be_bytes());
    }

    fn fail_stream(&mut self, stream: u32, error: Error) {
        if self.streams.remove(&stream).is_some() {
            self.events.push_back(Event::Failed { stream, error });
        }
    }

    fn handle(&mut self, frame: Frame) -> Result<(), Fault> {
        let connection = |code, what| Err(Fault::Connection(code, what));
        if !self.has_settings && (frame.kind != kind::SETTINGS || frame.has(frame::ACK)) {
            return connection(Code::Protocol, "no empieza por sus ajustes");
        }
        // Un bloque de cabeceras partido no admite nada en medio.
        if self.partial.is_some() != (frame.kind == kind::CONTINUATION) {
            return connection(Code::Protocol, "un bloque de cabeceras interrumpido");
        }
        let is_progress = matches!(frame.kind, kind::DATA | kind::HEADERS) && !frame.payload.is_empty();
        self.idle_frames = if is_progress { 0 } else { self.idle_frames + 1 };
        if self.idle_frames > MAX_IDLE_FRAMES {
            return connection(Code::EnhanceYourCalm, "demasiadas tramas sin contenido");
        }
        let needs_stream =
            matches!(frame.kind, kind::DATA | kind::HEADERS | kind::RST_STREAM | kind::CONTINUATION | kind::PRIORITY);
        let forbids_stream = matches!(frame.kind, kind::SETTINGS | kind::PING | kind::GOAWAY);
        if needs_stream && frame.stream == 0 || forbids_stream && frame.stream != 0 {
            return connection(Code::Protocol, "una trama en un flujo que no le corresponde");
        }
        // Todos los flujos los abre el cliente, con números impares. Uno que ya no está se ha cerrado; uno que no ha existido es un error.
        let never_opened = frame.stream.is_multiple_of(2) || frame.stream >= self.next_stream;
        if frame.stream != 0
            && never_opened
            && matches!(frame.kind, kind::DATA..=kind::HEADERS | kind::RST_STREAM | kind::WINDOW_UPDATE)
        {
            return connection(Code::Protocol, "una trama de un flujo que nadie ha abierto");
        }
        let size_error = |code| Fault::Connection(code, "una trama de tamaño incorrecto");
        match frame.kind {
            kind::DATA => self.on_data(frame),
            kind::HEADERS => {
                let block = frame.content().map_err(size_error)?.to_vec();
                let partial = PartialBlock { stream: frame.stream, end_stream: frame.has(frame::END_STREAM), block };
                self.on_block(partial, frame.has(frame::END_HEADERS))
            }
            kind::CONTINUATION => {
                let Some(mut partial) = self.partial.take().filter(|p| p.stream == frame.stream) else {
                    return connection(Code::Protocol, "un bloque de cabeceras que sigue en otro flujo");
                };
                partial.block.extend_from_slice(frame.payload);
                if partial.block.len() > MAX_HEADER_LIST {
                    return connection(Code::EnhanceYourCalm, "unas cabeceras interminables");
                }
                self.on_block(partial, frame.has(frame::END_HEADERS))
            }
            kind::RST_STREAM => {
                let code = frame.number().map_err(size_error)?;
                self.fail_stream(frame.stream, describe_reset(code));
                Ok(())
            }
            kind::SETTINGS => self.on_settings(frame),
            kind::PING if frame.payload.len() != 8 => Err(size_error(Code::FrameSize)),
            kind::PING => {
                if !frame.has(frame::ACK) {
                    frame::write(&mut self.output, kind::PING, frame::ACK, 0, frame.payload);
                }
                Ok(())
            }
            kind::GOAWAY => self.on_goaway(frame),
            kind::WINDOW_UPDATE => self.on_window_update(frame),
            kind::PUSH_PROMISE => connection(Code::Protocol, "manda respuestas que nadie ha pedido"),
            // Las prioridades ya no significan nada y lo desconocido se ignora, para que el protocolo pueda crecer.
            _ => Ok(()),
        }
    }

    fn on_data(&mut self, frame: Frame) -> Result<(), Fault> {
        let data = frame.content().map_err(|code| Fault::Connection(code, "una trama con relleno imposible"))?;
        // El relleno también gasta ventana. Y lo de un flujo ya cancelado: el servidor lo mandó antes de enterarse.
        let size = frame.payload.len() as u32;
        self.receive_window -= i64::from(size);
        if self.receive_window < 0 {
            return Err(Fault::Connection(Code::FlowControl, "manda más datos de los permitidos"));
        }
        self.unreturned += size;
        if self.unreturned >= CONNECTION_WINDOW / 2 {
            self.receive_window += i64::from(self.unreturned);
            let credit = std::mem::take(&mut self.unreturned);
            frame::write(&mut self.output, kind::WINDOW_UPDATE, 0, 0, &credit.to_be_bytes());
        }
        let id = frame.stream;
        let Some(stream) = self.streams.get_mut(&id) else { return Ok(()) };
        stream.receive_window -= i64::from(size);
        if stream.receive_window < 0 {
            return Err(Fault::Stream(id, Code::FlowControl, "manda más datos de los permitidos"));
        }
        if !stream.has_head {
            return Err(Fault::Stream(id, Code::Protocol, "el cuerpo llega antes que la cabecera"));
        }
        stream.received += data.len() as u64;
        if stream.expected.is_some_and(|expected| stream.received > expected) {
            return Err(Fault::Stream(id, Code::Protocol, "el cuerpo no mide lo que declara"));
        }
        if !data.is_empty() {
            self.events.push_back(Event::Data { stream: id, data: data.to_vec() });
        }
        self.consumed(id, size as usize - data.len());
        if frame.has(frame::END_STREAM) { self.end_stream(id) } else { Ok(()) }
    }

    fn end_stream(&mut self, id: u32) -> Result<(), Fault> {
        let Some(stream) = self.streams.get(&id) else { return Ok(()) };
        if stream.expected.is_some_and(|expected| stream.received != expected) {
            return Err(Fault::Stream(id, Code::Protocol, "el cuerpo no mide lo que declara"));
        }
        if stream.body.is_some() {
            // Ha contestado sin leer la petición entera: mandarle el resto no serviría de nada.
            self.reset(id, Code::NoError);
        }
        self.streams.remove(&id);
        self.events.push_back(Event::End { stream: id });
        Ok(())
    }

    fn on_block(&mut self, partial: PartialBlock, is_complete: bool) -> Result<(), Fault> {
        if !is_complete {
            self.partial = Some(partial);
            return Ok(());
        }
        // Se descomprime aunque el flujo ya no exista: si no, la tabla se quedaría atrás.
        let block = self.decoder.decode(&partial.block);
        let block = block.map_err(|_| Fault::Connection(Code::Compression, "unas cabeceras mal comprimidas"))?;
        let id = partial.stream;
        let Some(stream) = self.streams.get_mut(&id) else { return Ok(()) };
        let malformed = |what| Fault::Stream(id, Code::Protocol, what);
        let Block::Fields(fields) = block else {
            self.reset(id, Code::Cancel);
            self.fail_stream(id, Error::new(ErrorKind::TooLarge, "la cabecera de la respuesta es demasiado larga"));
            return Ok(());
        };
        if stream.has_head {
            // Detrás del cuerpo solo puede haber un bloque más, y con él se acaba.
            return if partial.end_stream {
                self.end_stream(id)
            } else {
                Err(malformed("cabeceras en mitad del cuerpo"))
            };
        }
        let (status, headers) = read_fields(fields).map_err(malformed)?;
        if status < 200 {
            return if partial.end_stream || status == 101 {
                Err(malformed("una respuesta provisional que no acaba"))
            } else {
                Ok(())
            };
        }
        stream.has_head = true;
        if !stream.is_head_request && !matches!(status, 204 | 304) {
            let mut lengths = headers.list("content-length");
            if let Some(length) = lengths.next() {
                stream.expected = Some(syntax::digits(length).ok_or_else(|| malformed("una longitud imposible"))?);
            }
            if lengths.any(|other| syntax::digits(other) != stream.expected) {
                return Err(malformed("dos longitudes distintas"));
            }
        }
        self.events.push_back(Event::Head { stream: id, status, headers });
        if partial.end_stream { self.end_stream(id) } else { Ok(()) }
    }

    fn on_settings(&mut self, frame: Frame) -> Result<(), Fault> {
        let connection = |code, what| Err(Fault::Connection(code, what));
        if frame.has(frame::ACK) {
            return if frame.payload.is_empty() {
                Ok(())
            } else {
                connection(Code::FrameSize, "una confirmación con contenido")
            };
        }
        if !frame.payload.len().is_multiple_of(6) {
            return connection(Code::FrameSize, "unos ajustes de tamaño incorrecto");
        }
        for entry in frame.payload.as_chunks::<6>().0 {
            let value = u32::from_be_bytes([entry[2], entry[3], entry[4], entry[5]]);
            match u16::from_be_bytes([entry[0], entry[1]]) {
                setting::HEADER_TABLE_SIZE => self.encoder.set_max_table_size(value as usize),
                setting::ENABLE_PUSH if value != 0 => {
                    return connection(Code::Protocol, "un ajuste que solo puede poner el cliente");
                }
                setting::MAX_CONCURRENT_STREAMS => self.peer_streams = value,
                setting::INITIAL_WINDOW_SIZE => {
                    if i64::from(value) > MAX_WINDOW {
                        return connection(Code::FlowControl, "una ventana imposible");
                    }
                    // El cambio vale también para los flujos abiertos, y puede dejarlos en números rojos (§6.9.2).
                    let change = i64::from(value) - self.peer_initial_window;
                    self.peer_initial_window = value.into();
                    for stream in self.streams.values_mut() {
                        stream.send_window += change;
                        if stream.send_window > MAX_WINDOW {
                            return connection(Code::FlowControl, "una ventana imposible");
                        }
                    }
                }
                setting::MAX_FRAME_SIZE => {
                    if !(frame::DEFAULT_MAX_SIZE..1 << 24).contains(&(value as usize)) {
                        return connection(Code::Protocol, "un tamaño de trama imposible");
                    }
                    // Tramas mayores no ahorran nada y retrasarían a los demás flujos.
                    self.peer_max_frame = frame::DEFAULT_MAX_SIZE;
                }
                _ => {}
            }
        }
        self.has_settings = true;
        frame::write(&mut self.output, kind::SETTINGS, frame::ACK, 0, &[]);
        Ok(())
    }

    fn on_goaway(&mut self, frame: Frame) -> Result<(), Fault> {
        let Some((last, rest)) = frame.payload.split_first_chunk::<4>().filter(|(_, rest)| rest.len() >= 4) else {
            return Err(Fault::Connection(Code::FrameSize, "una despedida incompleta"));
        };
        let last = u32::from_be_bytes(*last) & 0x7fff_ffff;
        self.is_draining = true;
        let is_abuse = rest[..4] == (Code::EnhanceYourCalm as u32).to_be_bytes();
        // Lo que no llegó a mirar se puede pedir otra vez por otra conexión, sea lo que sea. Salvo que se queje de que pedimos demasiado.
        let unseen: Vec<u32> = self.streams.range(last.saturating_add(1)..).map(|(&id, _)| id).collect();
        for id in unseen {
            let error = Error::new(ErrorKind::Closed, "el servidor ha cerrado la conexión sin atender la petición");
            self.fail_stream(id, if is_abuse { error } else { error.unprocessed() });
        }
        Ok(())
    }

    fn on_window_update(&mut self, frame: Frame) -> Result<(), Fault> {
        let increment =
            frame.number().map_err(|code| Fault::Connection(code, "una ventana de tamaño incorrecto"))? & 0x7fff_ffff;
        let id = frame.stream;
        if id == 0 {
            self.send_window += i64::from(increment);
            if increment == 0 || self.send_window > MAX_WINDOW {
                return Err(Fault::Connection(Code::FlowControl, "una ventana imposible"));
            }
        } else if let Some(stream) = self.streams.get_mut(&id) {
            stream.send_window += i64::from(increment);
            if increment == 0 || stream.send_window > MAX_WINDOW {
                return Err(Fault::Stream(id, Code::FlowControl, "una ventana imposible"));
            }
        }
        Ok(())
    }
}

fn describe_reset(code: u32) -> Error {
    if code == Code::RefusedStream as u32 {
        return Error::new(ErrorKind::Closed, "el servidor no ha querido atender la petición").unprocessed();
    }
    let reason = match code {
        0 | 8 => "ha dejado la respuesta a medias",
        2 => "ha tenido un fallo interno",
        11 => "dice que recibe demasiadas peticiones",
        13 => "exige HTTP/1.1 para esta dirección",
        _ => "ha rechazado la petición por un error de protocolo",
    };
    Error::new(ErrorKind::Closed, format!("el servidor {reason}"))
}

/// Separa el estado de las cabeceras y comprueba lo que la norma obliga a rechazar (§8.2 y §8.3).
fn read_fields(fields: Vec<hpack::Field>) -> Result<(u16, Headers), &'static str> {
    let (mut status, mut headers) = (None, Headers::new());
    for (name, value) in fields {
        if name.starts_with(':') {
            let digits = value.len() == 3 && value.bytes().all(|b| b.is_ascii_digit());
            let number = value.parse().ok().filter(|n| digits && *n >= 100);
            if name != ":status" || status.is_some() || !headers.is_empty() || number.is_none() {
                return Err("un estado mal formado");
            }
            status = number;
            continue;
        }
        let value = syntax::trim(&value);
        if !Headers::is_valid_name(&name)
            || name.bytes().any(|b| b.is_ascii_uppercase())
            || !Headers::is_valid_value(value)
        {
            return Err("una cabecera mal formada");
        }
        // Las que hablan de la conexión no pintan nada aquí. La norma pide rechazar la respuesta; los navegadores las pasan por alto.
        if !matches!(name.as_str(), "connection" | "keep-alive" | "proxy-connection" | "transfer-encoding" | "upgrade")
        {
            headers.append(&name, value);
        }
    }
    status.map(|status| (status, headers)).ok_or("falta el estado")
}

#[cfg(test)]
mod tests;
