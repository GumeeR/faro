//! La conexión vista desde el navegador: bytes que entran, bytes que salen, datos y sucesos.

mod tls12;
mod tls13;

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use faro_crypto::Random;

use crate::codec::Reader;
use crate::config::Config;
use crate::error::{Alert, Error};
use crate::hello::{Offer, ServerHello, kind};
use crate::kx::Group;
use crate::record::{
    ContentType, HandshakeJoiner, MAX_PLAINTEXT, Message, Record, RecordCipher, RecordReader, RecordWriter,
};
use crate::suite::{CipherSuite, Version};
use crate::time::UnixTime;
use crate::x509::{Certificate, CertificateError, ServerName, verify_server};

/// Registros seguidos sin nada útil que se le aguantan al servidor. Gastan proceso y no aportan nada.
const MAX_USELESS_RECORDS: u32 = 32;

/// Lo que se ha acordado. Solo existe cuando ya se ha comprobado todo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionInfo {
    /// La versión.
    pub version: Version,
    /// El cifrado.
    pub suite: CipherSuite,
    /// Con qué se ha acordado la clave.
    pub group: Group,
    /// El protocolo elegido entre los de [`Config::alpn`].
    pub alpn: Option<String>,
    /// Si continúa una sesión anterior.
    pub resumed: bool,
    /// La cadena comprobada, del certificado del sitio a la autoridad de confianza. En una sesión reanudada es la de entonces.
    pub certificates: Arc<[Certificate]>,
}

/// Algo que ha pasado y que interesa a quien usa la conexión.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// El certificado es bueno y las claves están acordadas: ya se puede enviar.
    Connected,
    /// Hay datos nuevos en [`Client::read`].
    Data,
    /// El servidor se ha despedido: no va a mandar más.
    PeerClosed,
}

/// Un cliente de TLS que no toca la red.
///
/// Se le dan los bytes que llegan con [`Client::receive`] y se mandan los que devuelve [`Client::take_output`]. Así se puede probar entero sin
/// sockets y usar con hilos, con `poll` o con lo que sea. Para lo habitual, [`Stream`](crate::Stream) lo hace todo.
///
/// Nunca entrega datos ni avisa de [`Event::Connected`] antes de haber comprobado el certificado, la firma del servidor y su `Finished`.
/// Después de un error, la conexión no se puede volver a usar.
///
/// ```no_run
/// # fn red_recibir() -> Vec<u8> { Vec::new() }
/// # fn red_enviar(_: &[u8]) {}
/// use std::sync::Arc;
/// use faro_crypto::SystemRandom;
/// use faro_tls::{Client, Config, Event, RootStore, ServerName, UnixTime};
///
/// let config = Arc::new(Config::new(Arc::new(RootStore::system()?)));
/// let nombre = ServerName::parse("ejemplo.es")?;
/// let mut cliente = Client::new(config, nombre, UnixTime::now(), Box::new(SystemRandom::new()?))?;
/// loop {
///     red_enviar(&cliente.take_output());
///     if let Some(Event::Connected) = cliente.next_event() {
///         break;
///     }
///     let resultado = cliente.receive(&red_recibir());
///     if let Err(error) = resultado {
///         red_enviar(&cliente.take_output()); // Le dice al servidor por qué se corta.
///         return Err(error.into());
///     }
/// }
/// cliente.send(b"GET / HTTP/1.1\r\nHost: ejemplo.es\r\n\r\n")?;
/// red_enviar(&cliente.take_output());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Client {
    state: State,
    core: Core,
    /// Se ha recibido la despedida.
    peer_closed: bool,
    /// Se ha mandado.
    closed: bool,
    useless_records: u32,
}

enum State {
    /// Esperando a que el servidor elija.
    Hello(Box<Offer>),
    Handshake13(Box<tls13::Handshake>),
    Handshake12(Box<tls12::Handshake>),
    Open13(Box<tls13::Connection>),
    Open12,
    Failed(Error),
}

/// Lo que comparten las dos versiones.
struct Core {
    config: Arc<Config>,
    name: ServerName,
    now: UnixTime,
    random: Box<dyn Random + Send>,
    reader: RecordReader,
    writer: RecordWriter,
    joiner: HandshakeJoiner,
    output: Vec<u8>,
    received: VecDeque<u8>,
    events: VecDeque<Event>,
    info: Option<ConnectionInfo>,
}

fn unexpected() -> Error {
    Error::protocol(Alert::UNEXPECTED_MESSAGE, "el servidor manda un mensaje fuera de lugar")
}

impl Core {
    fn send_handshake(&mut self, message: &[u8]) -> Result<(), Error> {
        self.writer.write(ContentType::Handshake, message, &mut self.output)
    }

    fn send_change_cipher_spec(&mut self) -> Result<(), Error> {
        self.writer.write(ContentType::ChangeCipherSpec, &[1], &mut self.output)
    }

    /// Empieza a descifrar con otra clave. Lo que siga con la anterior en el mismo registro se ha colado: no lo cubre ninguna de las dos
    /// comprobaciones.
    fn change_read_cipher(&mut self, cipher: RecordCipher) -> Result<(), Error> {
        if !self.joiner.is_empty() {
            return Err(unexpected());
        }
        self.reader.set_cipher(cipher);
        Ok(())
    }

    /// Lee la lista de certificados y comprueba que demuestra que se habla con quien se quería.
    fn verify_chain(&self, list: &[&[u8]]) -> Result<Vec<Certificate>, Error> {
        // Un servidor normal manda dos o tres.
        const MAX_CERTIFICATES: usize = 32;
        let (leaf, others) = list
            .split_first()
            .ok_or(Error::protocol(Alert::DECODE_ERROR, "el servidor no presenta ningún certificado"))?;
        if others.len() >= MAX_CERTIFICATES {
            return Err(CertificateError::TooComplex.into());
        }
        let mut presented = vec![Certificate::from_der(leaf)?];
        // Los intermedios ilegibles no estorban: si alguno hacía falta, la cadena no se completará.
        presented.extend(others.iter().filter_map(|der| Certificate::from_der(der).ok()));
        Ok(verify_server(&presented, &self.config.roots, &self.name, self.now)?)
    }

    fn connected(&mut self, info: ConnectionInfo) {
        self.info = Some(info);
        self.events.push_back(Event::Connected);
    }
}

impl Client {
    /// Prepara una conexión y deja el saludo listo en [`Client::take_output`].
    ///
    /// `random` tiene que ser imprevisible: lo normal es [`SystemRandom`](faro_crypto::SystemRandom).
    pub fn new(
        config: Arc<Config>,
        name: ServerName,
        now: UnixTime,
        mut random: Box<dyn Random + Send>,
    ) -> Result<Client, Error> {
        let offers_13 = config.accepts(Version::Tls13);
        let session = config.sessions.as_ref().filter(|_| offers_13).and_then(|store| {
            let hashes: Vec<_> =
                config.offered_suites().filter(|s| s.version() == Version::Tls13).map(CipherSuite::hash).collect();
            store.take(&name, now, |session| hashes.contains(&session.suite.hash()))
        });
        let offer = Offer::new(&config, &name, session, now, &mut *random)?;
        let mut core = Core {
            config,
            name,
            now,
            random,
            reader: RecordReader::default(),
            writer: RecordWriter::default(),
            joiner: HandshakeJoiner::default(),
            output: Vec::new(),
            received: VecDeque::new(),
            events: VecDeque::new(),
            info: None,
        };
        core.send_handshake(&offer.message)?;
        Ok(Client { state: State::Hello(Box::new(offer)), core, peer_closed: false, closed: false, useless_records: 0 })
    }

    /// Procesa bytes que han llegado, en trozos de cualquier tamaño.
    ///
    /// Si devuelve un error, en [`Client::take_output`] queda el aviso para el servidor. Los datos que ya se habían comprobado se pueden seguir
    /// leyendo.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if let Some(error) = self.error() {
            return Err(error.clone());
        }
        // Lo que venga detrás de la despedida no cuenta.
        if self.peer_closed {
            return Ok(());
        }
        self.core.reader.push(bytes);
        self.process().map_err(|error| self.fail(error))
    }

    /// La red se ha cerrado. Sin la despedida de TLS no se sabe si falta algo: cualquiera puede cortar un cable.
    pub fn receive_eof(&mut self) -> Result<(), Error> {
        if let Some(error) = self.error() {
            return Err(error.clone());
        }
        if self.peer_closed { Ok(()) } else { Err(self.fail(Error::Truncated)) }
    }

    /// Los bytes que hay que mandar al servidor.
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.core.output)
    }

    /// ¿Hay algo que mandar?
    pub fn has_output(&self) -> bool {
        !self.core.output.is_empty()
    }

    /// Cifra datos para el servidor. Falla si la conexión aún no está abierta o ya se ha cerrado.
    pub fn send(&mut self, data: &[u8]) -> Result<(), Error> {
        if self.closed || !self.is_connected() {
            return Err(self.error().cloned().unwrap_or(Error::NotConnected));
        }
        for chunk in data.chunks(MAX_PLAINTEXT) {
            if let State::Open13(connection) = &mut self.state
                && self.core.writer.is_worn_out()
            {
                connection.update_write_key(&mut self.core)?;
            }
            self.core.writer.write(ContentType::ApplicationData, chunk, &mut self.core.output)?;
        }
        Ok(())
    }

    /// Copia en `out` datos ya descifrados y comprobados, y dice cuántos bytes. `0` es que ahora no hay.
    pub fn read(&mut self, out: &mut [u8]) -> usize {
        // Leer de una cola en memoria no falla nunca.
        std::io::Read::read(&mut self.core.received, out).unwrap_or(0)
    }

    /// Bytes que esperan en [`Client::read`].
    pub fn available(&self) -> usize {
        self.core.received.len()
    }

    /// Se despide. Se puede seguir recibiendo, pero no enviando.
    pub fn close(&mut self) {
        if !self.closed && !matches!(self.state, State::Failed(_)) {
            self.send_alert(Alert::CLOSE_NOTIFY);
        }
        self.closed = true;
    }

    /// El siguiente suceso, en el orden en el que han pasado.
    pub fn next_event(&mut self) -> Option<Event> {
        self.core.events.pop_front()
    }

    /// ¿Está abierta?
    pub fn is_connected(&self) -> bool {
        matches!(self.state, State::Open13(_) | State::Open12)
    }

    /// El error que ha acabado con la conexión, si lo ha habido.
    pub fn error(&self) -> Option<&Error> {
        match &self.state {
            State::Failed(error) => Some(error),
            _ => None,
        }
    }

    /// ¿Se ha despedido el servidor?
    pub fn is_peer_closed(&self) -> bool {
        self.peer_closed
    }

    /// Lo que se ha acordado, desde [`Event::Connected`].
    pub fn info(&self) -> Option<&ConnectionInfo> {
        self.core.info.as_ref()
    }

    /// Pone el reloj en hora. Solo importa en conexiones largas: es la fecha que se apunta en los pases para reanudar.
    pub fn set_time(&mut self, now: UnixTime) {
        self.core.now = now;
    }

    fn send_alert(&mut self, alert: Alert) {
        // Todos los avisos de error son fatales; la despedida y el rechazo a renegociar, no.
        let level = if matches!(alert, Alert::CLOSE_NOTIFY | Alert::NO_RENEGOTIATION) { 1 } else { 2 };
        // Si ni siquiera se puede cifrar un aviso, no hay nada más que hacer con esta conexión.
        let _ = self.core.writer.write(ContentType::Alert, &[level, alert.0], &mut self.core.output);
    }

    fn fail(&mut self, error: Error) -> Error {
        if let Some(alert) = error.alert().filter(|_| !self.closed) {
            self.send_alert(alert);
        }
        self.state = State::Failed(error.clone());
        self.core.reader.clear();
        error
    }

    fn process(&mut self) -> Result<(), Error> {
        while let Some(record) = self.core.reader.next()? {
            // Un mensaje partido no puede llevar otra cosa en medio.
            if record.kind != ContentType::Handshake && !self.core.joiner.is_empty() {
                return Err(unexpected());
            }
            match record.kind {
                ContentType::Handshake => {
                    if record.data.is_empty() {
                        return Err(unexpected());
                    }
                    self.core.joiner.push(&record.data);
                    while let Some(message) = self.core.joiner.next()? {
                        self.handle(message)?;
                    }
                }
                ContentType::ApplicationData => self.handle_data(&record)?,
                ContentType::Alert => self.handle_alert(&record)?,
                ContentType::ChangeCipherSpec => self.handle_change_cipher_spec(&record)?,
            }
            if self.peer_closed {
                self.core.reader.clear();
            }
        }
        Ok(())
    }

    fn useless_record(&mut self) -> Result<(), Error> {
        self.useless_records += 1;
        if self.useless_records > MAX_USELESS_RECORDS {
            return Err(Error::protocol(Alert::UNEXPECTED_MESSAGE, "el servidor manda demasiados mensajes vacíos"));
        }
        Ok(())
    }

    fn handle_data(&mut self, record: &Record) -> Result<(), Error> {
        if !self.is_connected() || !record.protected {
            return Err(unexpected());
        }
        if record.data.is_empty() {
            return self.useless_record();
        }
        self.useless_records = 0;
        self.core.received.extend(&record.data);
        if self.core.events.back() != Some(&Event::Data) {
            self.core.events.push_back(Event::Data);
        }
        Ok(())
    }

    fn handle_alert(&mut self, record: &Record) -> Result<(), Error> {
        let mut reader = Reader::new(&record.data);
        let (level, alert) = (reader.u8()?, Alert(reader.u8()?));
        reader.finish()?;
        let is_13 = matches!(self.state, State::Handshake13(_) | State::Open13(_));
        match alert {
            Alert::CLOSE_NOTIFY if self.is_connected() => {
                self.peer_closed = true;
                self.core.events.push_back(Event::PeerClosed);
                Ok(())
            }
            Alert::USER_CANCELED => self.useless_record(),
            // En TLS 1.3 el nivel no significa nada: todos los errores son fatales.
            _ if level == 1 && !is_13 && alert != Alert::CLOSE_NOTIFY => self.useless_record(),
            _ => Err(Error::AlertReceived(alert)),
        }
    }

    fn handle_change_cipher_spec(&mut self, record: &Record) -> Result<(), Error> {
        if record.data != [1] {
            return Err(unexpected());
        }
        match &mut self.state {
            State::Handshake12(handshake) => handshake.change_cipher_spec(&mut self.core),
            // TLS 1.3 lo manda sin que signifique nada, para que la conexión se parezca a una reanudación de 1.2.
            State::Handshake13(_) => self.useless_record(),
            State::Hello(offer) if offer.retry.is_some() => self.useless_record(),
            _ => Err(unexpected()),
        }
    }

    fn handle(&mut self, message: Message) -> Result<(), Error> {
        let core = &mut self.core;
        let next = match &mut self.state {
            State::Hello(offer) => {
                if message.kind() != kind::SERVER_HELLO {
                    return Err(unexpected());
                }
                let hello = ServerHello::read(message.body(), offer, &core.config)?;
                core.reader.settle_version();
                if hello.is_retry {
                    if !core.joiner.is_empty() {
                        return Err(unexpected());
                    }
                    offer.retry(&core.config, &core.name, core.now, &hello, &message.raw, &mut *core.random)?;
                    core.send_change_cipher_spec()?;
                    core.send_handshake(&offer.message)?;
                    return Ok(());
                }
                match hello.version {
                    Version::Tls13 => {
                        State::Handshake13(Box::new(tls13::Handshake::new(core, offer, &hello, &message)?))
                    }
                    Version::Tls12 => {
                        State::Handshake12(Box::new(tls12::Handshake::new(core, offer, &hello, &message)?))
                    }
                }
            }
            State::Handshake13(handshake) => match handshake.handle(core, &message)? {
                Some(connection) => State::Open13(Box::new(connection)),
                None => return Ok(()),
            },
            State::Handshake12(handshake) => {
                if !handshake.handle(core, &message)? {
                    return Ok(());
                }
                State::Open12
            }
            State::Open13(connection) => {
                connection.handle(core, &message)?;
                return self.useless_record_unless_ticket(&message);
            }
            State::Open12 => {
                // El servidor quiere volver a negociar. Se le dice que no, como hacen los navegadores: ha sido fuente de ataques.
                if message.kind() != kind::HELLO_REQUEST || !message.body().is_empty() {
                    return Err(unexpected());
                }
                self.send_alert(Alert::NO_RENEGOTIATION);
                return self.useless_record();
            }
            State::Failed(error) => return Err(error.clone()),
        };
        self.state = next;
        self.useless_records = 0;
        Ok(())
    }

    /// Los cambios de clave cuestan proceso y el servidor puede pedir los que quiera.
    fn useless_record_unless_ticket(&mut self, message: &Message) -> Result<(), Error> {
        if message.kind() == kind::NEW_SESSION_TICKET { Ok(()) } else { self.useless_record() }
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = match &self.state {
            State::Hello(_) => "esperando la respuesta al saludo",
            State::Handshake13(_) | State::Handshake12(_) => "acordando las claves",
            State::Open13(_) | State::Open12 if self.peer_closed => "despedida",
            State::Open13(_) | State::Open12 => "abierta",
            State::Failed(_) => "fallida",
        };
        f.debug_struct("Client")
            .field("name", &self.core.name)
            .field("state", &state)
            .field("info", &self.core.info)
            .finish_non_exhaustive()
    }
}
