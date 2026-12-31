//! La capa de registros: trozos de hasta 16 KiB, cada uno cifrado y autenticado por separado (RFC 8446, 5; RFC 5246, 6).

use faro_crypto::aead::{AeadKey, NONCE_LEN, TAG_LEN};

use crate::error::{Alert, Error};
use crate::suite::{CipherSuite, Version};

/// Datos que caben en un registro.
pub(crate) const MAX_PLAINTEXT: usize = 1 << 14;

/// Lo que puede añadir el cifrado, según TLS 1.3. En 1.2 la norma permite más, pero los cifrados con autenticación nunca lo necesitan.
const MAX_EXPANSION: usize = 256;

const HEADER_LEN: usize = 5;

/// Registros con la misma clave. AES-GCM pierde seguridad a partir de unos 2²⁴·⁵ registros llenos (RFC 8446, 5.5).
const KEY_LIMIT: u64 = 1 << 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContentType {
    ChangeCipherSpec,
    Alert,
    Handshake,
    ApplicationData,
}

impl ContentType {
    const fn code(self) -> u8 {
        match self {
            ContentType::ChangeCipherSpec => 20,
            ContentType::Alert => 21,
            ContentType::Handshake => 22,
            ContentType::ApplicationData => 23,
        }
    }

    fn from_code(code: u8) -> Option<ContentType> {
        match code {
            20 => Some(ContentType::ChangeCipherSpec),
            21 => Some(ContentType::Alert),
            22 => Some(ContentType::Handshake),
            23 => Some(ContentType::ApplicationData),
            _ => None,
        }
    }
}

/// Un registro ya descifrado.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) kind: ContentType,
    pub(crate) data: Vec<u8>,
    /// Si iba cifrado. Un aviso en claro cuando ya hay claves no lo ha mandado el servidor.
    pub(crate) protected: bool,
}

/// La protección en un sentido de la conversación.
pub(crate) struct RecordCipher {
    key: AeadKey,
    iv: [u8; NONCE_LEN],
    sequence: u64,
    layout: Layout,
}

/// Qué cambia de una versión a otra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// El tipo de verdad va cifrado, al final, y puede llevar relleno detrás.
    Tls13,
    /// AES-GCM en TLS 1.2: 8 de los 12 bytes del `nonce` viajan delante de los datos (RFC 5288).
    Tls12Explicit,
    /// ChaCha20 en TLS 1.2: el `nonce` se calcula como en 1.3 (RFC 7905).
    Tls12,
}

impl RecordCipher {
    /// `iv` mide 12 bytes, salvo en AES-GCM con TLS 1.2, que son 4.
    pub(crate) fn new(suite: CipherSuite, key: &[u8], iv: &[u8]) -> RecordCipher {
        let layout = match (suite.version(), iv.len()) {
            (Version::Tls13, _) => Layout::Tls13,
            (Version::Tls12, 4) => Layout::Tls12Explicit,
            (Version::Tls12, _) => Layout::Tls12,
        };
        let mut full_iv = [0; NONCE_LEN];
        full_iv[..iv.len()].copy_from_slice(iv);
        let key = AeadKey::new(suite.aead(), key).expect("la clave se deriva con la longitud del cifrado");
        RecordCipher { key, iv: full_iv, sequence: 0, layout }
    }

    /// ¿Conviene ya cambiar de clave?
    pub(crate) fn is_worn_out(&self) -> bool {
        self.sequence >= KEY_LIMIT
    }

    /// El `nonce` de este registro: el número de orden sumado al vector inicial. Así no se repite y no hay que mandarlo.
    fn nonce(&self) -> [u8; NONCE_LEN] {
        let mut nonce = self.iv;
        nonce[4..].iter_mut().zip(self.sequence.to_be_bytes()).for_each(|(n, s)| *n ^= s);
        nonce
    }

    /// Los datos asociados de TLS 1.2: número de orden, tipo, versión y longitud sin cifrar.
    fn tls12_aad(&self, kind: ContentType, len: usize) -> [u8; 13] {
        let mut aad = [0; 13];
        aad[..8].copy_from_slice(&self.sequence.to_be_bytes());
        aad[8..11].copy_from_slice(&[kind.code(), 3, 3]);
        aad[11..].copy_from_slice(&(len as u16).to_be_bytes());
        aad
    }

    fn advance(&mut self) -> Result<(), Error> {
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or(Error::protocol(Alert::INTERNAL_ERROR, "se han agotado los números de registro"))?;
        Ok(())
    }

    fn seal(&mut self, kind: ContentType, data: &[u8], out: &mut Vec<u8>) -> Result<(), Error> {
        let start = out.len();
        match self.layout {
            Layout::Tls13 => {
                write_header(out, ContentType::ApplicationData, data.len() + 1 + TAG_LEN);
                out.extend_from_slice(data);
                out.push(kind.code());
                let (header, body) = out[start..].split_at_mut(HEADER_LEN);
                let tag = self.key.seal(&self.nonce(), header, body);
                out.extend_from_slice(&tag);
            }
            Layout::Tls12Explicit | Layout::Tls12 => {
                let explicit = if self.layout == Layout::Tls12Explicit { 8 } else { 0 };
                write_header(out, kind, explicit + data.len() + TAG_LEN);
                // Vale cualquier valor que no se repita: el número de orden.
                out.extend_from_slice(&self.sequence.to_be_bytes()[..explicit]);
                out.extend_from_slice(data);
                let aad = self.tls12_aad(kind, data.len());
                let tag = self.key.seal(&self.nonce(), &aad, &mut out[start + HEADER_LEN + explicit..]);
                out.extend_from_slice(&tag);
            }
        }
        self.advance()
    }

    fn open(&mut self, header: [u8; HEADER_LEN], kind: ContentType, body: &[u8]) -> Result<Record, Error> {
        let bad = || Error::protocol(Alert::BAD_RECORD_MAC, "los datos han llegado alterados");
        let (ciphertext, tag) = body.split_last_chunk::<TAG_LEN>().ok_or_else(bad)?;
        let record = match self.layout {
            Layout::Tls13 => {
                let mut data = ciphertext.to_vec();
                self.key.open(&self.nonce(), &header, &mut data, tag).map_err(|_| bad())?;
                // El relleno también cuenta para el tope.
                if data.len() > MAX_PLAINTEXT + 1 {
                    return Err(overflow());
                }
                // El tipo es el último byte que no es cero; lo de detrás es relleno que oculta la longitud.
                let kind = loop {
                    match data.pop() {
                        Some(0) => {}
                        Some(code) => break ContentType::from_code(code),
                        None => break None,
                    }
                };
                let kind = kind
                    .filter(|kind| *kind != ContentType::ChangeCipherSpec)
                    .ok_or(Error::protocol(Alert::UNEXPECTED_MESSAGE, "un registro cifrado no dice de qué tipo es"))?;
                Record { kind, data, protected: true }
            }
            Layout::Tls12Explicit => {
                let (explicit, ciphertext) = ciphertext.split_first_chunk::<8>().ok_or_else(bad)?;
                let mut nonce = self.iv;
                nonce[4..].copy_from_slice(explicit);
                let mut data = ciphertext.to_vec();
                self.key.open(&nonce, &self.tls12_aad(kind, data.len()), &mut data, tag).map_err(|_| bad())?;
                Record { kind, data, protected: true }
            }
            Layout::Tls12 => {
                let mut data = ciphertext.to_vec();
                let aad = self.tls12_aad(kind, data.len());
                self.key.open(&self.nonce(), &aad, &mut data, tag).map_err(|_| bad())?;
                Record { kind, data, protected: true }
            }
        };
        self.advance()?;
        if record.data.len() > MAX_PLAINTEXT {
            return Err(overflow());
        }
        Ok(record)
    }
}

fn overflow() -> Error {
    Error::protocol(Alert::RECORD_OVERFLOW, "un registro es más grande de lo permitido")
}

fn write_header(out: &mut Vec<u8>, kind: ContentType, len: usize) {
    // La versión es siempre la de TLS 1.2: hay aparatos por el camino que cortan si ven otra.
    out.extend_from_slice(&[kind.code(), 3, 3]);
    out.extend_from_slice(&(len as u16).to_be_bytes());
}

/// Lo que sale: parte los datos en registros y los cifra cuando ya hay clave.
#[derive(Default)]
pub(crate) struct RecordWriter {
    cipher: Option<RecordCipher>,
}

impl RecordWriter {
    pub(crate) fn set_cipher(&mut self, cipher: RecordCipher) {
        self.cipher = Some(cipher);
    }

    pub(crate) fn is_worn_out(&self) -> bool {
        self.cipher.as_ref().is_some_and(RecordCipher::is_worn_out)
    }

    /// Añade a `out` los registros necesarios. Sin datos no escribe nada.
    pub(crate) fn write(&mut self, kind: ContentType, data: &[u8], out: &mut Vec<u8>) -> Result<(), Error> {
        for chunk in data.chunks(MAX_PLAINTEXT) {
            match &mut self.cipher {
                Some(cipher) => cipher.seal(kind, chunk, out)?,
                None => {
                    write_header(out, kind, chunk.len());
                    out.extend_from_slice(chunk);
                }
            }
        }
        Ok(())
    }
}

/// Lo que entra: junta bytes hasta tener un registro entero y lo descifra.
#[derive(Default)]
pub(crate) struct RecordReader {
    cipher: Option<RecordCipher>,
    buffer: Vec<u8>,
    /// Lo que ya se ha leído de `buffer`.
    consumed: usize,
    /// Tras elegir la versión, todos los registros llevan la misma en la cabecera.
    version_settled: bool,
    /// ¿Ha llegado algún registro bien formado?
    any: bool,
}

impl RecordReader {
    pub(crate) fn set_cipher(&mut self, cipher: RecordCipher) {
        self.cipher = Some(cipher);
    }

    pub(crate) fn has_cipher(&self) -> bool {
        self.cipher.is_some()
    }

    pub(crate) fn settle_version(&mut self) {
        self.version_settled = true;
    }

    /// Añade bytes de la red. Entre llamadas nunca queda guardado más que un registro a medias.
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.buffer.drain(..self.consumed);
        self.consumed = 0;
        self.buffer.extend_from_slice(bytes);
    }

    /// Olvida lo que quede: tras una despedida o un error ya no importa.
    pub(crate) fn clear(&mut self) {
        (self.buffer, self.consumed) = (Vec::new(), 0);
    }

    /// El siguiente registro, si ya ha llegado entero.
    pub(crate) fn next(&mut self) -> Result<Option<Record>, Error> {
        let bytes = &self.buffer[self.consumed..];
        // La cabecera se comprueba en cuanto llega lo suficiente, sin esperar a un cuerpo que puede no existir.
        let kind = bytes.first().map(|code| ContentType::from_code(*code));
        let good_version = match bytes {
            [_, 3, minor, ..] => *minor == 3 || (!self.version_settled && *minor <= 4),
            [_, major, ..] => *major == 3,
            _ => true,
        };
        if kind == Some(None) || !good_version {
            return Err(if self.any {
                Error::protocol(Alert::DECODE_ERROR, "la cabecera de un registro no es válida")
            } else {
                Error::NotTls
            });
        }
        let (Some(Some(kind)), Some(header)) = (kind, bytes.first_chunk::<HEADER_LEN>()) else { return Ok(None) };
        let (header, len) = (*header, usize::from(u16::from_be_bytes([header[3], header[4]])));
        // El `change_cipher_spec` de compatibilidad de TLS 1.3 llega en claro aunque ya haya clave.
        let compatibility =
            kind == ContentType::ChangeCipherSpec && self.cipher.as_ref().is_some_and(|c| c.layout == Layout::Tls13);
        let cipher = self.cipher.as_mut().filter(|_| !compatibility);
        let max = MAX_PLAINTEXT + if cipher.is_some() { MAX_EXPANSION } else { 0 };
        if len > max {
            return Err(overflow());
        }
        let Some(body) = bytes.get(HEADER_LEN..HEADER_LEN + len) else { return Ok(None) };
        let record = match cipher {
            None => Record { kind, data: body.to_vec(), protected: false },
            // En 1.3, por fuera, todo lo cifrado parece datos de aplicación.
            Some(cipher) if cipher.layout == Layout::Tls13 && kind != ContentType::ApplicationData => {
                return Err(Error::protocol(
                    Alert::UNEXPECTED_MESSAGE,
                    "ha llegado sin cifrar algo que debía ir cifrado",
                ));
            }
            Some(cipher) => cipher.open(header, kind, body)?,
        };
        self.consumed += HEADER_LEN + len;
        self.any = true;
        Ok(Some(record))
    }
}

/// Los mensajes del saludo pueden venir partidos en varios registros, o varios en uno.
#[derive(Default)]
pub(crate) struct HandshakeJoiner {
    buffer: Vec<u8>,
}

/// Un mensaje del saludo.
pub(crate) struct Message {
    /// Con su cabecera, que también entra en la transcripción.
    pub(crate) raw: Vec<u8>,
}

impl Message {
    pub(crate) fn kind(&self) -> u8 {
        self.raw[0]
    }

    pub(crate) fn body(&self) -> &[u8] {
        &self.raw[4..]
    }
}

impl HandshakeJoiner {
    /// Tope de un mensaje. Las cadenas de certificados más largas que se ven rondan los 20 KiB.
    const MAX_MESSAGE: usize = 128 * 1024;

    pub(crate) fn push(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub(crate) fn next(&mut self) -> Result<Option<Message>, Error> {
        let [_, a, b, c, ..] = self.buffer[..] else { return Ok(None) };
        let len = usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c);
        if len > HandshakeJoiner::MAX_MESSAGE {
            return Err(Error::protocol(Alert::ILLEGAL_PARAMETER, "un mensaje del servidor es demasiado grande"));
        }
        if self.buffer.len() < 4 + len {
            return Ok(None);
        }
        let rest = self.buffer.split_off(4 + len);
        Ok(Some(Message { raw: std::mem::replace(&mut self.buffer, rest) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUITES: [(CipherSuite, usize); 4] = [
        (CipherSuite::Aes128GcmSha256, 12),
        (CipherSuite::ChaCha20Poly1305Sha256, 12),
        (CipherSuite::EcdheRsaAes256GcmSha384, 4),
        (CipherSuite::EcdheRsaChaCha20Poly1305Sha256, 12),
    ];

    fn pair(suite: CipherSuite, iv_len: usize) -> (RecordWriter, RecordReader) {
        let cipher = || RecordCipher::new(suite, &vec![1; suite.aead().key_len()], &vec![2; iv_len]);
        let (mut writer, mut reader) = (RecordWriter::default(), RecordReader::default());
        writer.set_cipher(cipher());
        reader.set_cipher(cipher());
        reader.settle_version();
        (writer, reader)
    }

    #[test]
    fn de_ida_y_vuelta_partiendo_por_cualquier_sitio() {
        for (suite, iv_len) in SUITES {
            let (mut writer, mut reader) = pair(suite, iv_len);
            let data: Vec<u8> = (0..40_000).map(|i| i as u8).collect();
            let mut wire = Vec::new();
            writer.write(ContentType::ApplicationData, &data, &mut wire).unwrap();
            writer.write(ContentType::Alert, &[1, 0], &mut wire).unwrap();
            let mut received = Vec::new();
            let mut kinds = Vec::new();
            for piece in wire.chunks(977) {
                reader.push(piece);
                while let Some(record) = reader.next().unwrap() {
                    kinds.push(record.kind);
                    received.extend_from_slice(&record.data);
                }
            }
            assert_eq!(reader.consumed, reader.buffer.len(), "no sobra nada");
            assert_eq!(kinds.len(), 4, "tres trozos de datos y un aviso");
            assert_eq!(received[..data.len()], data);
            assert_eq!(received[data.len()..], [1, 0]);
        }
    }

    #[test]
    fn repetir_perder_o_cambiar_un_registro_se_nota() {
        for (suite, iv_len) in SUITES {
            let (mut writer, _) = pair(suite, iv_len);
            let (mut first, mut second) = (Vec::new(), Vec::new());
            writer.write(ContentType::ApplicationData, b"uno", &mut first).unwrap();
            writer.write(ContentType::ApplicationData, b"dos", &mut second).unwrap();
            let read = |wire: &[u8]| {
                let (_, mut reader) = pair(suite, iv_len);
                reader.push(wire);
                std::iter::from_fn(|| reader.next().transpose()).collect::<Result<Vec<_>, _>>()
            };
            assert_eq!(read(&[&first[..], &second].concat()).unwrap().len(), 2);
            assert!(read(&[&first[..], &first].concat()).is_err());
            assert!(read(&second).is_err(), "falta el primero");
            for i in 0..first.len() {
                let mut bad = first.clone();
                bad[i] ^= 1;
                // Con una longitud mayor, el registro se queda a medias y tampoco se entrega.
                assert!(read(&bad).is_ok_and(|records| records.is_empty()) || read(&bad).is_err(), "byte {i}");
            }
        }
    }

    #[test]
    fn el_relleno_se_quita_y_sin_tipo_es_un_error() {
        let suite = CipherSuite::Aes128GcmSha256;
        for (inner, expected) in [
            (&b"hola\x17\0\0\0"[..], Some(&b"hola"[..])),
            (b"\x17", Some(b"")),
            (b"\0\0\0", None),
            (b"", None),
            (b"x\x14", None),
        ] {
            let key = AeadKey::new(suite.aead(), &[1; 16]).unwrap();
            let mut wire = Vec::new();
            write_header(&mut wire, ContentType::ApplicationData, inner.len() + TAG_LEN);
            let mut body = inner.to_vec();
            let tag = key.seal(&[2; 12], &wire, &mut body);
            wire.extend_from_slice(&body);
            wire.extend_from_slice(&tag);
            let (_, mut reader) = pair(suite, 12);
            reader.push(&wire);
            let record = reader.next();
            assert_eq!(record.ok().flatten().map(|r| r.data).as_deref(), expected, "{inner:?}");
        }
    }

    #[test]
    fn el_relleno_cuenta_para_el_tope() {
        let suite = CipherSuite::Aes128GcmSha256;
        for (padding, fits) in [(MAX_PLAINTEXT - 4, true), (MAX_PLAINTEXT - 3, false)] {
            let mut body = [&b"hola\x17"[..], &vec![0; padding]].concat();
            let mut wire = Vec::new();
            write_header(&mut wire, ContentType::ApplicationData, body.len() + TAG_LEN);
            let tag = AeadKey::new(suite.aead(), &[1; 16]).unwrap().seal(&[2; 12], &wire, &mut body);
            let (_, mut reader) = pair(suite, 12);
            reader.push(&[&wire[..], &body, &tag].concat());
            assert_eq!(reader.next().is_ok(), fits, "{padding} bytes de relleno");
        }
    }

    #[test]
    fn las_claves_se_gastan() {
        let mut cipher = RecordCipher::new(CipherSuite::Aes128GcmSha256, &[1; 16], &[2; 12]);
        assert!(!cipher.is_worn_out());
        cipher.sequence = KEY_LIMIT;
        assert!(cipher.is_worn_out());
        cipher.sequence = u64::MAX;
        assert!(cipher.seal(ContentType::Alert, &[1, 0], &mut Vec::new()).is_err(), "no se vuelve a empezar");
    }

    #[test]
    fn cabeceras_malas() {
        let read = |bytes: &[u8]| {
            let mut reader = RecordReader::default();
            reader.push(bytes);
            reader.next()
        };
        assert_eq!(read(b"HTTP/1.1 400 Bad Request"), Err(Error::NotTls));
        assert_eq!(read(&[22, 2, 0]), Err(Error::NotTls));
        for len in 0..5 {
            assert_eq!(read(&[22, 3, 1, 0, 9][..len]), Ok(None), "los {len} primeros bytes");
        }
        assert!(matches!(read(&[22, 3, 3, 0x40, 1]), Err(Error::Protocol { alert: Alert::RECORD_OVERFLOW, .. })));
        assert_eq!(read(&[22, 3, 3, 0x40, 0]), Ok(None));
    }

    #[test]
    fn mensajes_partidos_y_juntos() {
        let mut joiner = HandshakeJoiner::default();
        joiner.push(&[1, 0, 0]);
        assert!(joiner.next().unwrap().is_none());
        joiner.push(&[2, 7, 8, 5, 0, 0, 0, 9]);
        assert_eq!(joiner.next().unwrap().unwrap().body(), [7, 8]);
        assert_eq!(joiner.next().unwrap().unwrap().kind(), 5);
        assert!(joiner.next().unwrap().is_none() && !joiner.is_empty());
        joiner.push(&[0xff, 0xff, 0xff]);
        assert!(joiner.next().is_err());
    }
}
