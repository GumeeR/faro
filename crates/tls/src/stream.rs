use std::io::{self, Read, Write};
use std::sync::Arc;

use faro_crypto::SystemRandom;

use crate::client::{Client, ConnectionInfo};
use crate::config::Config;
use crate::error::Error;
use crate::time::UnixTime;
use crate::x509::ServerName;

/// Una conexión segura encima de otra cualquiera, por ejemplo un `TcpStream`. Se lee y se escribe como un archivo.
///
/// Los errores de TLS llegan como `io::Error` con el [`Error`] dentro; [`Stream::tls_error`] lo saca. Que la conexión se corte sin despedida
/// es [`io::ErrorKind::UnexpectedEof`]: quien ya sabe cuántos bytes esperaba, como HTTP con `Content-Length`, puede ignorarlo.
///
/// Si la conexión de debajo tiene un tiempo límite de lectura, `read` devuelve ese error y se puede volver a intentar sin perder nada.
///
/// ```no_run
/// use std::io::{Read, Write};
/// use std::net::TcpStream;
/// use std::sync::Arc;
/// use faro_tls::{Config, RootStore, ServerName, Stream};
///
/// let config = Arc::new(Config::new(Arc::new(RootStore::system()?)));
/// let tcp = TcpStream::connect("ejemplo.es:443")?;
/// let mut tls = Stream::connect(tcp, config, ServerName::parse("ejemplo.es")?)?;
/// tls.write_all(b"GET / HTTP/1.1\r\nHost: ejemplo.es\r\nConnection: close\r\n\r\n")?;
/// let mut respuesta = Vec::new();
/// tls.read_to_end(&mut respuesta)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Stream<S> {
    client: Client,
    inner: S,
    /// Lo que aún no ha aceptado la red.
    unsent: Vec<u8>,
}

fn into_io(error: Error) -> io::Error {
    let kind = match error {
        Error::Truncated => io::ErrorKind::UnexpectedEof,
        Error::NotConnected => io::ErrorKind::NotConnected,
        Error::InvalidServerName => io::ErrorKind::InvalidInput,
        _ => io::ErrorKind::InvalidData,
    };
    io::Error::new(kind, error)
}

impl<S: Read + Write> Stream<S> {
    /// Se presenta al servidor `name` y comprueba quién es. Cuando vuelve, ya se puede escribir.
    pub fn connect(inner: S, config: Arc<Config>, name: ServerName) -> io::Result<Stream<S>> {
        let random = Box::new(SystemRandom::new()?);
        let client = Client::new(config, name, UnixTime::now(), random).map_err(into_io)?;
        let mut stream = Stream::new(inner, client);
        stream.handshake()?;
        Ok(stream)
    }

    /// Usa un cliente ya creado, sin presentarse todavía: lo hará con la primera lectura o escritura, o con [`Stream::handshake`].
    pub fn new(inner: S, client: Client) -> Stream<S> {
        Stream { client, inner, unsent: Vec::new() }
    }

    /// Completa la presentación. No hace nada si ya estaba hecha.
    pub fn handshake(&mut self) -> io::Result<()> {
        while !self.client.is_connected() {
            // Tras un fallo no hay nada que esperar de la red.
            if let Some(error) = self.client.error() {
                return Err(into_io(error.clone()));
            }
            self.flush()?;
            self.pump()?;
        }
        self.flush()
    }

    /// Lo que se ha acordado. `None` si aún no se ha completado la presentación.
    pub fn info(&self) -> Option<&ConnectionInfo> {
        self.client.info()
    }

    /// La conexión de debajo, para cambiarle los tiempos límite. Leer o escribir en ella directamente la estropea.
    pub fn get_ref(&self) -> &S {
        &self.inner
    }

    /// El error de TLS que hay dentro de uno de entrada y salida, si lo es.
    pub fn tls_error(error: &io::Error) -> Option<&Error> {
        error.get_ref()?.downcast_ref()
    }

    /// Se despide del servidor. No espera a que conteste.
    pub fn close(&mut self) -> io::Result<()> {
        self.client.close();
        self.flush()
    }

    /// Lee una vez de la red. `Ok(false)` es que no va a llegar nada más.
    fn pump(&mut self) -> io::Result<bool> {
        let mut buffer = [0; 16 * 1024 + 512];
        let count = loop {
            match self.inner.read(&mut buffer) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                result => break result?,
            }
        };
        self.client.set_time(UnixTime::now());
        let result = match count {
            0 => self.client.receive_eof(),
            _ => self.client.receive(&buffer[..count]),
        };
        if let Err(error) = result {
            // El error que importa es este, no el de no poder avisar al servidor.
            let _ = self.flush();
            return Err(into_io(error));
        }
        Ok(count > 0)
    }
}

impl<S: Read + Write> Read for Stream<S> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while !out.is_empty() && self.client.available() == 0 {
            self.handshake()?;
            // Los primeros datos pueden llegar pegados al final de la presentación.
            if self.client.available() > 0 {
                break;
            }
            if self.client.is_peer_closed() || !self.pump()? {
                return Ok(0);
            }
            // Puede haber que contestar, por ejemplo a un cambio de clave.
            self.flush()?;
        }
        Ok(self.client.read(out))
    }
}

impl<S: Read + Write> Write for Stream<S> {
    /// Manda los datos ya: no hace falta `flush` para que salgan. Acepta como mucho 64 KiB cada vez, para no tener en memoria a la vez los
    /// datos y su versión cifrada; `write_all` se encarga.
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let data = &data[..data.len().min(64 * 1024)];
        // De paso manda lo que quedara pendiente. Si la red no lo admite, tampoco se aceptan datos nuevos.
        self.handshake()?;
        self.client.send(data).map_err(into_io)?;
        match self.flush() {
            // Los datos ya están cifrados y en cola: decir que no se han aceptado haría que se mandaran dos veces.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(data.len()),
            result => result.map(|()| data.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.unsent.append(&mut self.client.take_output());
        while !self.unsent.is_empty() {
            match self.inner.write(&self.unsent) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(count) => drop(self.unsent.drain(..count)),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        self.inner.flush()
    }
}
