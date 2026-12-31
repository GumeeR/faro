//! El analizador como filtro, para compararlo con otros desde un guion.
//!
//! ```text
//! cargo run -p faro-js-syntax --example analizar -- veredictos < programas
//! cargo run -p faro-js-syntax --example analizar -- estree < programas
//! cargo run -p faro-js-syntax --example analizar --release -- tiempo a.js b.js
//! ```
//!
//! Los programas llegan por la entrada estándar uno detrás de otro: una letra (`s` guion, `m` módulo, `e` guion
//! estricto), la longitud en cuatro bytes de menor a mayor y el texto. `veredictos` contesta con una línea por programa:
//! `ok`, o línea, columna y mensaje separados por tabuladores. `estree` contesta con el árbol en JSON, precedido de su
//! longitud en cuatro bytes, que es cero si el programa no vale.

#[path = "../tests/analizador/estree.rs"]
mod estree;

use std::io::{self, BufWriter, Read, Write};
use std::time::{Duration, Instant};

use faro_js_syntax::{ScriptOptions, SyntaxError, ast::Program, parse_module, parse_script};

fn main() -> io::Result<()> {
    // Los programas muy anidados necesitan la pila que tendrá el hilo de la página.
    let worker = std::thread::Builder::new().stack_size(256 << 20).spawn(run)?;
    worker.join().unwrap_or_else(|_| std::process::exit(101))
}

fn run() -> io::Result<()> {
    let mut arguments = std::env::args().skip(1);
    match arguments.next().as_deref() {
        Some("veredictos") => verdicts(),
        Some("estree") => trees(),
        Some("tiempo") => timing(arguments),
        _ => {
            eprintln!("uso: analizar veredictos | estree | tiempo ARCHIVO…");
            std::process::exit(2);
        }
    }
}

fn parse(goal: u8, source: &str) -> Result<Program, SyntaxError> {
    match goal {
        b'm' => parse_module(source),
        goal => parse_script(source, &ScriptOptions { strict: goal == b'e', ..ScriptOptions::default() }),
    }
}

/// Lee un programa. `None` al acabar la entrada.
fn read_program(input: &mut impl Read) -> io::Result<Option<(u8, String)>> {
    let mut head = [0; 5];
    if input.read(&mut head[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut head[1..])?;
    let length = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
    let mut text = vec![0; length as usize];
    input.read_exact(&mut text)?;
    let text = String::from_utf8(text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Some((head[0], text)))
}

fn verdicts() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = BufWriter::new(io::stdout().lock());
    while let Some((goal, source)) = read_program(&mut input)? {
        match parse(goal, &source) {
            Ok(_) => writeln!(output, "ok")?,
            Err(error) => writeln!(output, "{}\t{}\t{}", error.line, error.column, error.message)?,
        }
    }
    output.flush()
}

fn trees() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = BufWriter::new(io::stdout().lock());
    while let Some((goal, source)) = read_program(&mut input)? {
        let tree = parse(goal, &source).map_or_else(|_| String::new(), |program| estree::dump(&program, &source));
        output.write_all(&(tree.len() as u32).to_le_bytes())?;
        output.write_all(tree.as_bytes())?;
    }
    output.flush()
}

/// Analiza cada archivo varias veces y da el mejor tiempo.
fn timing(files: impl Iterator<Item = String>) -> io::Result<()> {
    let (mut bytes, mut total) = (0, Duration::ZERO);
    for file in files {
        let source = std::fs::read_to_string(&file)?;
        let mut best = Duration::MAX;
        for _ in 0..10 {
            let start = Instant::now();
            let result = parse(b's', &source).or_else(|_| parse(b'm', &source));
            best = best.min(start.elapsed());
            if let Err(error) = result {
                eprintln!("{file}: {error}");
                break;
            }
        }
        bytes += source.len();
        total += best;
        let speed = source.len() as f64 / 1e6 / best.as_secs_f64();
        println!("{:>8} kB  {best:>10.2?}  {speed:6.1} MB/s  {file}", source.len() / 1000);
    }
    println!(
        "total: {:.1} MB en {total:.1?}, {:.1} MB/s",
        bytes as f64 / 1e6,
        bytes as f64 / 1e6 / total.as_secs_f64()
    );
    Ok(())
}
