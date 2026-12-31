//! HTTP/2 (RFC 9113) sin sockets: tramas, compresión de cabeceras y la máquina de estados de una conexión.

mod connection;
mod frame;
mod hpack;
mod huffman;

pub(crate) use connection::{Connection, Event, Head};
