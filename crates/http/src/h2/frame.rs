//! Las tramas de HTTP/2: nueve bytes de cabecera y su contenido (RFC 9113 §4 y §6).

/// Lo que se anuncia antes de la primera trama.
pub(super) const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
/// Lo más que puede medir una trama si nadie dice otra cosa. Faro no pide más.
pub(super) const DEFAULT_MAX_SIZE: usize = 16_384;

pub(super) const END_STREAM: u8 = 0x1;
pub(super) const ACK: u8 = 0x1;
pub(super) const END_HEADERS: u8 = 0x4;
const PADDED: u8 = 0x8;
const PRIORITY: u8 = 0x20;

/// Tipos de trama, con su número en la red.
pub(super) mod kind {
    pub const DATA: u8 = 0;
    pub const HEADERS: u8 = 1;
    pub const PRIORITY: u8 = 2;
    pub const RST_STREAM: u8 = 3;
    pub const SETTINGS: u8 = 4;
    pub const PUSH_PROMISE: u8 = 5;
    pub const PING: u8 = 6;
    pub const GOAWAY: u8 = 7;
    pub const WINDOW_UPDATE: u8 = 8;
    pub const CONTINUATION: u8 = 9;
}

/// Ajustes, con su número en la red.
pub(super) mod setting {
    pub const HEADER_TABLE_SIZE: u16 = 1;
    pub const ENABLE_PUSH: u16 = 2;
    pub const MAX_CONCURRENT_STREAMS: u16 = 3;
    pub const INITIAL_WINDOW_SIZE: u16 = 4;
    pub const MAX_FRAME_SIZE: u16 = 5;
    pub const MAX_HEADER_LIST_SIZE: u16 = 6;
}

/// Códigos de error (RFC 9113 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum Code {
    NoError = 0,
    Protocol = 1,
    FlowControl = 3,
    FrameSize = 6,
    RefusedStream = 7,
    Cancel = 8,
    Compression = 9,
    EnhanceYourCalm = 11,
}

/// Una trama recibida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Frame<'a> {
    pub kind: u8,
    pub flags: u8,
    pub stream: u32,
    pub payload: &'a [u8],
}

impl<'a> Frame<'a> {
    /// La primera trama de unos datos y lo que ocupa. `None` si falta un trozo; `Err` si mide más de lo permitido.
    pub fn parse(data: &'a [u8]) -> Result<Option<(Frame<'a>, usize)>, Code> {
        let Some((header, rest)) = data.split_at_checked(9) else { return Ok(None) };
        let length = u32::from_be_bytes([0, header[0], header[1], header[2]]) as usize;
        if length > DEFAULT_MAX_SIZE {
            return Err(Code::FrameSize);
        }
        let stream = u32::from_be_bytes([header[5], header[6], header[7], header[8]]) & 0x7fff_ffff;
        let frame = |payload| (Frame { kind: header[3], flags: header[4], stream, payload }, 9 + length);
        Ok(rest.get(..length).map(frame))
    }

    pub fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    /// El contenido de DATA o HEADERS sin el relleno ni la prioridad antigua, que ya no significa nada.
    pub fn content(&self) -> Result<&'a [u8], Code> {
        let mut content = self.payload;
        let mut padding = 0;
        if self.has(PADDED) {
            let (&length, rest) = content.split_first().ok_or(Code::FrameSize)?;
            (padding, content) = (usize::from(length), rest);
        }
        if self.kind == kind::HEADERS && self.has(PRIORITY) {
            content = content.get(5..).ok_or(Code::FrameSize)?;
        }
        content.len().checked_sub(padding).map(|end| &content[..end]).ok_or(Code::Protocol)
    }

    /// El contenido de las tramas que son un solo número de 32 bits.
    pub fn number(&self) -> Result<u32, Code> {
        self.payload.try_into().map(u32::from_be_bytes).map_err(|_| Code::FrameSize)
    }
}

pub(super) fn write(out: &mut Vec<u8>, kind: u8, flags: u8, stream: u32, payload: &[u8]) {
    debug_assert!(payload.len() < 1 << 24);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes()[1..]);
    out.extend_from_slice(&[kind, flags]);
    out.extend_from_slice(&stream.to_be_bytes());
    out.extend_from_slice(payload);
}

/// Un bloque de cabeceras, en las tramas que haga falta.
pub(super) fn write_headers(out: &mut Vec<u8>, stream: u32, block: &[u8], end_stream: bool, max_size: usize) {
    let mut pieces = block.chunks(max_size).peekable();
    let mut kind = kind::HEADERS;
    let mut flags = if end_stream { END_STREAM } else { 0 };
    while let Some(piece) = pieces.next() {
        if pieces.peek().is_none() {
            flags |= END_HEADERS;
        }
        write(out, kind, flags, stream, piece);
        (kind, flags) = (kind::CONTINUATION, 0);
    }
}

pub(super) fn write_settings(out: &mut Vec<u8>, settings: &[(u16, u32)]) {
    let payload: Vec<u8> =
        settings.iter().flat_map(|(id, value)| [&id.to_be_bytes()[..], &value.to_be_bytes()].concat()).collect();
    write(out, kind::SETTINGS, 0, 0, &payload);
}
