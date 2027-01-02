//! Las reglas del estándar Fetch, sin red: quién puede pedir qué, qué cabeceras acompañan a cada petición y qué se puede ver de la respuesta.

pub mod cors;
pub(crate) mod name;
pub(crate) mod outgoing;
pub(crate) mod redirect;
pub(crate) mod referrer;
pub(crate) mod security;
pub(crate) mod site;
