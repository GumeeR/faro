//! El resultado de cada patrón con cada texto, comparado con el de Node. Los datos los genera `herramientas/regex_casos.mjs`.

use faro_base::Json;
use faro_regex::{Flags, MatchError, Regex, Searcher};

/// Las mitades sueltas de una pareja vienen como U+F0000 más su valor.
fn units(json: &Json) -> Vec<u16> {
    let half =
        |c: char| u16::try_from(u32::from(c).wrapping_sub(0xf_0000)).ok().filter(|u| (0xd800..0xe000).contains(u));
    let text = json.as_str().unwrap();
    text.chars().flat_map(|c| half(c).map_or_else(|| c.encode_utf16(&mut [0; 2]).to_vec(), |unit| vec![unit])).collect()
}

/// Los extremos de los grupos, o el motivo por el que no los hay.
fn run(regex: &Regex, searcher: &mut Searcher, text: &[u16], from: usize) -> Vec<Result<Option<Vec<i64>>, MatchError>> {
    let numbers = |found: faro_regex::Match| {
        let pairs = found.groups().iter().map(|g| g.as_ref().map_or([-1, -1], |g| [g.start as i64, g.end as i64]));
        pairs.flatten().collect()
    };
    let mut results = vec![searcher.find(regex, text, from).map(|found| found.map(numbers))];
    // El mismo texto en Latin-1 tiene que dar lo mismo.
    if let Ok(latin) = text.iter().map(|&unit| u8::try_from(unit)).collect::<Result<Vec<u8>, _>>() {
        results.push(searcher.find(regex, latin.as_slice(), from).map(|found| found.map(numbers)));
    }
    results
}

fn compare(what: &str, data: &str) {
    let json = Json::parse(data).unwrap();
    let rows = json.as_array().unwrap();
    let mut wrong = Vec::new();
    let mut endless = 0;
    let mut searcher = Searcher::with_step_limit(100_000_000);
    for row in rows {
        let row = row.as_array().unwrap();
        let flags = Flags::parse(row[1].as_str().unwrap()).unwrap();
        let regex = Regex::new(&units(&row[0]), flags).map_err(|error| error.to_string());
        let mut fail = |got: String, want: String| {
            let input: String = row.iter().take(4).map(|v| format!("{v} ")).collect();
            wrong.push(format!("{input}\n  esperado {want}\n  obtenido {got}"));
        };
        let Some(result) = row.get(4) else {
            let want = String::from_utf16_lossy(&units(&row[2]));
            match regex {
                Err(message) if message == want => {}
                got => fail(format!("{:?}", got.err()), want),
            }
            continue;
        };
        let want = result.as_array().map(|list| list.iter().map(|n| n.as_f64().unwrap() as i64).collect::<Vec<_>>());
        match regex {
            Err(message) => fail(message, format!("{want:?}")),
            Ok(regex) => {
                let results = run(&regex, &mut searcher, &units(&row[2]), row[3].as_f64().unwrap() as usize);
                for got in results {
                    match got {
                        // Al azar sale alguna que otra búsqueda exponencial que V8 evita por saber algo más del patrón.
                        Err(MatchError::StepLimit) => endless += 1,
                        got if got.as_ref() == Ok(&want) => {}
                        got => fail(format!("{got:?}"), format!("{want:?}")),
                    }
                }
            }
        }
    }
    let shown = wrong.iter().take(30).cloned().collect::<Vec<_>>().join("\n");
    assert!(wrong.is_empty(), "{what}: {} fallos en {} casos\n{shown}", wrong.len(), rows.len());
    assert!(endless <= rows.len() / 10_000, "{what}: {endless} búsquedas sin terminar");
    println!("{what}: {} casos, {endless} búsquedas sin terminar", rows.len());
}

#[test]
fn patrones() {
    compare("patrones", include_str!("datos/patrones.json"));
}

#[test]
fn azar() {
    compare("azar", include_str!("datos/azar.json"));
}

/// Para campañas largas con otras semillas: `FARO_REGEX_CASOS` dice qué archivo probar.
#[test]
fn campaña() {
    if let Ok(file) = std::env::var("FARO_REGEX_CASOS") {
        compare("campaña", &std::fs::read_to_string(file).unwrap());
    }
}
