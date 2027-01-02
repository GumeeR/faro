//! La página viva: carga, DOM en JavaScript, eventos, formularios, canvas, fetch y almacenamiento.

mod animation;
mod base64;
mod canvas;
mod core;
mod crypto;
mod database;
mod dates;
mod embedder;
mod event_stream;
mod fields;
mod frames;
mod images;
mod input;
mod js;
mod languages;
mod live;
mod mailbox;
mod network;
mod online;
mod page;
mod pickers;
mod player;
mod ramp;
mod reading;
mod rest;
mod sheets;
mod srcset;
mod vector;
mod webfonts;
mod workers;

pub use database::Vault;
pub use embedder::{Dialog, DialogReply, Embedder, StorageArea};
pub use input::{Caret, Choice, Edit, Glide, Modifiers, Mouse, Popup, Slope, Wheel, Wheeled};
pub use js::{ConsoleLine, Navigation};
pub use languages::Languages;
pub use network::{
    Answer, Failure, Network, Offline, Order, Outcome, Policy, Purpose, Reply, Socket, SocketSink, StreamSink,
    mime_for, read_local,
};
pub use online::Online;
pub use page::{Options, Page, STACK_SIZE};
pub use pickers::{Calendar, Suggestion};
pub use player::Screen;
pub use ramp::{Ramp, Urge};
pub use rest::{Awake, Rest};
