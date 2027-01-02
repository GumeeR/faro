//! `juzga < peticiones`: cada línea es la dirección de la página, un tabulador, `guion` o cualquier otra cosa, otro tabulador y lo que se pide. Escribe
//! por cada una `pasa`, `no` o `suplente`, y al final lo que se ha tardado en decidirlo.

use std::io::Read as _;
use std::time::Instant;

use faro_filter::Blocker;
use faro_http::{Destination, Gate, Initiator, Request, Verdict};
use faro_url::Url;

fn main() {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).expect("se puede leer");
    let read = |line: &str| {
        let mut fields = line.split('\t').map(str::to_owned);
        let (page, kind, address) = (fields.next()?, fields.next()?, fields.next()?);
        let destination = if kind == "guion" { Destination::Script } else { Destination::Image };
        let from = Initiator::page(&Url::parse(&page).ok()?);
        Some(Request::subresource(Url::parse(&address).ok()?, destination, &from))
    };
    let requests: Vec<Option<Request>> = text.lines().map(read).collect();
    let blocker = Blocker::new();
    let judge = || requests.iter().map(|request| request.as_ref().map(|r| blocker.judge(r))).collect::<Vec<_>>();
    // La primera vuelta es para que esté todo a mano.
    let verdicts = judge();
    let start = Instant::now();
    assert_eq!(judge(), verdicts);
    let time = start.elapsed();
    for verdict in &verdicts {
        println!(
            "{}",
            match verdict {
                Some(Verdict::Stop) => "no",
                Some(Verdict::Answer(_)) => "suplente",
                Some(Verdict::Pass) => "pasa",
                None => "?",
            }
        );
    }
    eprintln!("{} peticiones, {:?} cada una", verdicts.len(), time / verdicts.len().max(1) as u32);
}
