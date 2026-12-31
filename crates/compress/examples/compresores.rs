//! Mide la descompresión, o comprime un archivo para comprobarlo con otra herramienta.
//!
//! ```text
//! cargo run --release -p faro-compress --example compresores -- {deflate|zlib|gzip|br} archivo…
//! cargo run --release -p faro-compress --example compresores -- comprimir {rapido|normal|mejor} archivo salida.gz
//! ```

use std::time::Instant;

use faro_compress::deflate::Level;
use faro_compress::{Decoder, Format, decompress, gzip};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["comprimir", level, input, output] => {
            let level = match level {
                "rapido" => Level::Fast,
                "mejor" => Level::Best,
                _ => Level::Default,
            };
            let data = std::fs::read(input)?;
            let start = Instant::now();
            let packed = gzip::compress(&data, level);
            let speed = data.len() as f64 / 1e6 / start.elapsed().as_secs_f64();
            println!("{input}: {} → {} bytes, {speed:.0} MB/s", data.len(), packed.len());
            std::fs::write(output, packed)?;
        }
        [format, ref files @ ..] => {
            let format = match format {
                "deflate" => Format::Deflate,
                "zlib" => Format::Zlib,
                "gzip" => Format::Gzip,
                _ => Format::Brotli,
            };
            for file in files {
                let data = std::fs::read(file)?;
                let len = decompress(format, &data, 1 << 30)?.len();
                let rounds = (100_000_000 / len.max(1)).clamp(3, 2000);
                // La mejor de varias tandas: las demás miden lo que hace el resto del equipo.
                let best = |f: &dyn Fn()| {
                    let times = (0..rounds).map(|_| {
                        let start = Instant::now();
                        f();
                        start.elapsed().as_secs_f64()
                    });
                    len as f64 / 1e6 / times.fold(f64::MAX, f64::min)
                };
                let whole = best(&|| drop(decompress(format, &data, 1 << 30)));
                let pieces = best(&|| {
                    let (mut decoder, mut out) = (Decoder::new(format, 1 << 30), Vec::with_capacity(len));
                    data.chunks(16 * 1024).try_for_each(|c| decoder.push(c, &mut out)).expect("ya se ha leído entero");
                });
                println!("{file}: {} → {len} bytes; de una vez {whole:.0} MB/s, a trozos {pieces:.0} MB/s", data.len());
            }
        }
        [] => println!("faltan argumentos: ver la cabecera del ejemplo"),
    }
    Ok(())
}
