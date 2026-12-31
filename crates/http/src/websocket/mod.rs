//! WebSocket (RFC 6455): el apretón de manos sobre HTTP/1.1 y la conversación de mensajes que viene después.

mod connection;
mod handshake;
mod sha1;

pub use connection::Message;
pub(crate) use connection::{Connection, Event, is_valid_close_code};
pub(crate) use handshake::Handshake;
