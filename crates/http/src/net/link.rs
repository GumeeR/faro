//! Una conexión vista desde el hilo que la maneja: un solo sitio donde esperar a que lleguen datos, a que quede sitio para mandar más o a que
//! alguien pida algo.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use super::{Duplex, TlsSession};
use crate::error::{Error, ErrorKind, Result};

/// Los trozos en los que se lee, y cuántos puede haber leídos sin procesar. Es lo que ocupa una conexión que nadie atiende.
const BUFFER: usize = 16 * 1024;
const BUFFERS: usize = 4;

pub(super) enum Input<C> {
    Read(Vec<u8>, io::Result<usize>),
    Command(C),
}

/// Con qué se despierta el hilo de una conexión.
#[derive(Debug)]
pub(crate) enum Wake<C> {
    /// Han llegado datos, ya descifrados.
    Data(Vec<u8>),
    /// Ya ha salido todo lo que había por mandar.
    Flushed,
    /// No va a llegar nada más. Con un error, si no ha sido un cierre normal.
    Closed(Option<Error>),
    Command(C),
    TimedOut,
}

/// Para mandar órdenes al hilo de una conexión desde otros.
pub(crate) struct Commander<C>(Sender<Input<C>>);

impl<C> Clone for Commander<C> {
    fn clone(&self) -> Self {
        Commander(self.0.clone())
    }
}

impl<C> Commander<C> {
    /// Si la conexión ya no existe, la orden se tira. Quien espere respuesta se entera porque lo que iba dentro avisa al destruirse.
    pub fn send(&self, command: C) {
        let _ = self.0.send(Input::Command(command));
    }
}

pub(crate) struct Link<C> {
    inputs: Receiver<Input<C>>,
    commander: Commander<C>,
    /// Devuelve los trozos al hilo que lee. Quedarse con ellos es la forma de pararlo.
    recycle: Sender<Vec<u8>>,
    held: Vec<Vec<u8>>,
    is_paused: bool,
    writer: Box<dyn Write + Send>,
    close: Arc<dyn Fn() + Send + Sync>,
    tls: Option<Box<dyn TlsSession>>,
    /// Bytes para el cable, y cuántos de ellos ya han salido.
    outgoing: Vec<u8>,
    sent: usize,
    has_write_failed: bool,
    /// Lo que ya se sabe que hay que contar en las próximas llamadas.
    ready: VecDeque<Wake<C>>,
    total_sent: u64,
}

impl<C: Send + 'static> Link<C> {
    /// Pone a leer un hilo. Si hay `tls`, falta el apretón de manos.
    pub fn new(duplex: Duplex, tls: Option<Box<dyn TlsSession>>) -> Result<Link<C>> {
        let (sender, inputs) = mpsc::channel();
        let (recycle, free) = mpsc::channel();
        for _ in 0..BUFFERS {
            let _ = recycle.send(vec![0; BUFFER]);
        }
        let Duplex { reader, writer, close } = duplex;
        let input = sender.clone();
        let reading = thread::Builder::new().name("faro-lee".into()).stack_size(128 * 1024);
        reading.spawn(move || read_all(reader, &free, &input)).map_err(|_| no_threads())?;
        Ok(Link {
            inputs,
            commander: Commander(sender),
            recycle,
            held: Vec::new(),
            is_paused: false,
            writer,
            close,
            tls,
            outgoing: Vec::new(),
            sent: 0,
            has_write_failed: false,
            ready: VecDeque::new(),
            total_sent: 0,
        })
    }
}

pub(super) fn no_threads() -> Error {
    Error::new(ErrorKind::Connect, "no quedan recursos en el equipo para otra conexión")
}

fn read_all<C>(mut reader: Box<dyn Read + Send>, free: &Receiver<Vec<u8>>, input: &Sender<Input<C>>) {
    while let Ok(mut buffer) = free.recv() {
        let result = loop {
            match reader.read(&mut buffer) {
                Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) => {}
                result => break result,
            }
        };
        let is_last = !matches!(result, Ok(1..));
        if input.send(Input::Read(buffer, result)).is_err() || is_last {
            return;
        }
    }
}

impl<C> Link<C> {
    pub fn commander(&self) -> Commander<C> {
        self.commander.clone()
    }

    /// Espera a que pase algo. Mientras haya algo por mandar, lo va mandando.
    pub fn next(&mut self, deadline: Option<Instant>) -> Wake<C> {
        loop {
            if let Some(wake) = self.ready.pop_front() {
                return wake;
            }
            let input = if self.backlog() > 0 {
                match self.inputs.try_recv() {
                    Ok(input) => input,
                    Err(TryRecvError::Empty) => {
                        self.write_some();
                        if self.backlog() == 0 {
                            return Wake::Flushed;
                        }
                        if deadline.is_some_and(|deadline| deadline <= Instant::now()) {
                            return Wake::TimedOut;
                        }
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => return Wake::Closed(None),
                }
            } else {
                let received = match deadline {
                    None => self.inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(deadline) => self.inputs.recv_timeout(deadline.saturating_duration_since(Instant::now())),
                };
                match received {
                    Ok(input) => input,
                    Err(RecvTimeoutError::Timeout) => return Wake::TimedOut,
                    Err(RecvTimeoutError::Disconnected) => return Wake::Closed(None),
                }
            };
            match input {
                Input::Command(command) => return Wake::Command(command),
                Input::Read(_, Ok(0)) => return Wake::Closed(None),
                Input::Read(_, Err(e)) => return Wake::Closed(Some(describe(&e))),
                Input::Read(buffer, Ok(n)) => {
                    self.on_read(&buffer[..n]);
                    if self.is_paused {
                        self.held.push(buffer);
                    } else {
                        let _ = self.recycle.send(buffer);
                    }
                }
            }
        }
    }

    fn on_read(&mut self, wire: &[u8]) {
        let Some(tls) = &mut self.tls else {
            self.ready.push_back(Wake::Data(wire.to_vec()));
            return;
        };
        let was_ready = tls.is_ready();
        let mut plain = Vec::new();
        let result = tls.receive(wire, &mut plain);
        let output = tls.take_output();
        let (is_closed, is_now_ready) = (tls.is_closed(), !was_ready && tls.is_ready());
        self.queue_wire(output);
        if !plain.is_empty() {
            self.ready.push_back(Wake::Data(plain));
        } else if is_now_ready && result.is_ok() && !is_closed {
            // Quien espera el apretón de manos tiene que enterarse aunque no haya llegado nada más.
            self.ready.push_back(Wake::Flushed);
        }
        match result {
            Err(error) => self.ready.push_back(Wake::Closed(Some(error))),
            Ok(()) if is_closed => self.ready.push_back(Wake::Closed(None)),
            Ok(()) => {}
        }
    }

    /// Termina el apretón de manos de TLS. Cualquier orden lo interrumpe: la única que puede llegar es la de cancelar.
    pub fn handshake(&mut self, deadline: Instant) -> Result<()> {
        let mut early = VecDeque::new();
        loop {
            let Some(tls) = &mut self.tls else { return Ok(()) };
            let output = tls.take_output();
            let is_ready = tls.is_ready();
            self.queue_wire(output);
            if is_ready {
                early.append(&mut self.ready);
                self.ready = early;
                return Ok(());
            }
            match self.next(Some(deadline)) {
                Wake::Flushed => {}
                data @ Wake::Data(_) => early.push_back(data),
                Wake::Closed(error) => {
                    self.flush(Duration::from_millis(200));
                    let cut = || {
                        Error::new(
                            ErrorKind::Tls,
                            "el servidor ha cortado la conexión al ponerse de acuerdo en el cifrado",
                        )
                    };
                    return Err(error.unwrap_or_else(cut));
                }
                Wake::Command(_) => return Err(Error::cancelled()),
                Wake::TimedOut => {
                    return Err(Error::new(
                        ErrorKind::Timeout,
                        "el servidor tarda demasiado en establecer la conexión segura",
                    ));
                }
            }
        }
    }

    /// El protocolo elegido por ALPN.
    pub fn protocol(&self) -> Option<String> {
        self.tls.as_ref()?.protocol()
    }

    /// Manda datos. No espera: salen durante las siguientes llamadas a [`next`](Self::next).
    pub fn send(&mut self, data: Vec<u8>) {
        let Some(tls) = &mut self.tls else { return self.queue_wire(data) };
        if tls.send(&data).is_err() {
            self.has_write_failed = true;
        }
        let output = tls.take_output();
        self.queue_wire(output);
    }

    fn queue_wire(&mut self, data: Vec<u8>) {
        if self.has_write_failed {
            return;
        }
        if self.backlog() == 0 {
            (self.outgoing, self.sent) = (data, 0);
        } else {
            self.outgoing.extend_from_slice(&data);
        }
    }

    /// Bytes que esperan a salir.
    pub fn backlog(&self) -> usize {
        self.outgoing.len() - self.sent
    }

    /// Bytes que han salido desde el principio: mientras crezca, la conexión sigue viva.
    pub fn total_sent(&self) -> u64 {
        self.total_sent
    }

    /// Un intento de escribir. Si falla se deja de escribir, pero no de leer: un servidor que rechaza una subida contesta y cierra sin leerla
    /// entera, y esa respuesta interesa.
    fn write_some(&mut self) {
        match self.writer.write(&self.outgoing[self.sent..]) {
            Ok(n) if n > 0 => {
                self.sent += n;
                self.total_sent += n as u64;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) => {}
            _ => {
                self.has_write_failed = true;
                (self.outgoing, self.sent) = (Vec::new(), 0);
            }
        }
    }

    /// Deja de leer, o sigue. Lo que ya estaba leído llega igualmente.
    pub fn set_paused(&mut self, is_paused: bool) {
        self.is_paused = is_paused;
        if !is_paused {
            for buffer in self.held.drain(..) {
                let _ = self.recycle.send(buffer);
            }
        }
    }

    /// Manda lo que quede antes de cerrar, sin esperar más de `patience`.
    pub fn flush(&mut self, patience: Duration) {
        let deadline = Instant::now() + patience;
        while self.backlog() > 0 && Instant::now() < deadline {
            self.write_some();
        }
    }
}

impl<C> Drop for Link<C> {
    fn drop(&mut self) {
        if let Some(tls) = &mut self.tls {
            tls.close();
            let goodbye = tls.take_output();
            if self.backlog() == 0 {
                self.queue_wire(goodbye);
                if self.backlog() > 0 {
                    self.write_some();
                }
            }
        }
        (self.close)();
    }
}

fn describe(error: &io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted | io::ErrorKind::BrokenPipe => {
            Error::new(ErrorKind::Closed, "el servidor ha cortado la conexión")
        }
        io::ErrorKind::TimedOut => Error::new(ErrorKind::Timeout, "la conexión se ha perdido"),
        _ => Error::new(ErrorKind::Closed, format!("la conexión ha fallado: {error}")),
    }
}
