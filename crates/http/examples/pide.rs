//! Pide direcciones y enseña lo que contestan, como `curl`.
//!
//! ```sh
//! cargo run -p faro-http --example pide -- [--raiz certificado.pem] [--cabeceras] dirección…
//! ```

use std::error::Error;
use std::io::{self, Write};

use faro_http::{Client, Event, Request, Tls};
use faro_tls::RootStore;
use faro_url::Url;

fn main() -> Result<(), Box<dyn Error>> {
    let mut builder = Client::builder();
    let (mut addresses, mut only_headers) = (Vec::new(), false);
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--raiz" => {
                let mut roots = RootStore::empty();
                roots.add_pem(&std::fs::read_to_string(arguments.next().ok_or("falta el certificado")?)?);
                builder = builder.tls(Tls::with_roots(roots));
            }
            "--cabeceras" => only_headers = true,
            _ => addresses.push(Url::parse(&argument)?),
        }
    }
    let client = builder.build();
    // Salen todas a la vez y se enseñan en orden.
    let fetches: Vec<_> = addresses.into_iter().map(|url| client.fetch(Request::navigate(url))).collect();
    let mut out = io::stdout().lock();
    for event in fetches.into_iter().flatten() {
        match event {
            Event::Response(head) => {
                eprintln!("{} {} {} ({:?})", head.url.href(), head.status, head.status_text, head.source);
                head.headers.iter().for_each(|(name, value)| eprintln!("  {name}: {value}"));
            }
            Event::Data(data) if !only_headers => out.write_all(&data)?,
            Event::Data(_) | Event::End => {}
            Event::Failed(error) => eprintln!("no se ha podido: {error}"),
        }
    }
    Ok(())
}
