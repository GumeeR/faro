//! Decodifica imágenes: para medir, para verlas o para compararlas con otro decodificador.
//!
//! ```text
//! cargo run --release -p faro-image --example decodificar -- medir archivo…
//! cargo run --release -p faro-image --example decodificar -- png archivo salida.png
//! cargo run --release -p faro-image --example decodificar -- volcar carpeta archivo…
//! ```
//!
//! `volcar` escribe en la carpeta, por cada archivo, `nombre.json` con sus datos y `nombre.rgba` con los píxeles de todos los fotogramas.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Instant;

use faro_image::{decode, dimensions, png};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["medir", ref files @ ..] => files.iter().try_for_each(|file| measure(file)),
        ["png", input, output] => Ok(fs::write(output, png::encode(decode(&fs::read(input)?)?.image()))?),
        ["volcar", folder, ref files @ ..] => files.iter().try_for_each(|file| dump(folder, file)),
        _ => Err("faltan argumentos: ver la cabecera del ejemplo".into()),
    }
}

fn measure(file: &str) -> Result<(), Box<dyn Error>> {
    let data = fs::read(file)?;
    let decoded = decode(&data)?;
    let image = decoded.image();
    let megapixels = decoded.frames.len() as f64 * f64::from(image.width()) * f64::from(image.height()) / 1e6;
    let times = (0..15).map(|_| {
        let start = Instant::now();
        let _ = decode(&data);
        start.elapsed().as_secs_f64() * 1000.0
    });
    let best = times.fold(f64::MAX, f64::min);
    println!("{file}: {}×{}, {best:.1} ms, {:.1} ms por megapíxel", image.width(), image.height(), best / megapixels);
    Ok(())
}

fn dump(folder: &str, file: &str) -> Result<(), Box<dyn Error>> {
    let data = fs::read(file)?;
    let name = Path::new(file).file_name().ok_or("sin nombre")?.to_string_lossy();
    let base = Path::new(folder).join(&*name);
    let (json, pixels) = match decode(&data) {
        Ok(decoded) => {
            let frames: Vec<String> = decoded.frames.iter().map(|f| f.duration.as_millis().to_string()).collect();
            let json = format!(
                r#"{{"width":{},"height":{},"durations":[{}],"plays":{},"complete":{},"dimensions":{}}}"#,
                decoded.image().width(),
                decoded.image().height(),
                frames.join(","),
                decoded.plays.map_or("null".into(), |n| n.to_string()),
                decoded.complete,
                dimensions(&data).is_ok_and(|size| size == (decoded.image().width(), decoded.image().height()))
            );
            (json, decoded.frames.iter().flat_map(|f| f.image.data()).copied().collect())
        }
        Err(e) => (format!(r#"{{"error":"{e}"}}"#), Vec::new()),
    };
    fs::write(base.with_added_extension("json"), json)?;
    fs::write(base.with_added_extension("rgba"), pixels)?;
    Ok(())
}
