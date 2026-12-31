//! Animaciones y transiciones contra Chromium: por dónde pasa cada propiedad entre dos valores, qué empieza al cambiar un estilo y qué
//! progreso corresponde a cada instante.
//!
//! Los datos los escribe `herramientas/css_animaciones.mjs`.

use crate::comun::pagina::Page;
use crate::comun::{Known, Report, differs_only_in, fields, is_close, read};
use faro_css::values::{AnimationComposition, AnimationDirection, AnimationFillMode, Easing};
use faro_css::{
    AnimatedValues, AnimationTiming, DeclarationBlock, Keyframe, Keyframes, ParseContext, StyleRequest, Transition,
    Transitions, UsedValues,
};

/// Los mismos que en el guion.
const MOMENTS: [f64; 5] = [-0.5, 0.25, 0.5, 0.75, 1.5];

fn page() -> Page {
    Page::new(
        "@property --numero { syntax: '<number>'; inherits: false; initial-value: 0 }
         @property --largo { syntax: '<length>'; inherits: false; initial-value: 0px }
         @property --color { syntax: '<color>'; inherits: false; initial-value: black }",
    )
}

#[test]
fn contra_web_animations() {
    let page = page();
    let cx = ParseContext::default();
    let mut report = Report::new(Known::load("diferencias-animaciones.txt"));
    for line in read("animaciones.tsv").lines() {
        let row = fields(line);
        let [property, from, to, under, mode, expected @ ..] = &row[..] else { panic!("fila incompleta: {line}") };
        let mut inline = DeclarationBlock::default();
        inline.set_property(property, under, false, &cx);
        let composition = AnimationComposition::from_keyword(mode).expect("la escribe el guion");
        let frame = |offset, value: &str| Keyframe {
            offset,
            declarations: DeclarationBlock::parse(&format!("{property}: {value}"), &cx).into(),
        };
        let keyframes = Keyframes(vec![frame(0.0, from), frame(1.0, to)]);
        let base = page.style(&inline);
        let own: Vec<String> = page.with_request(&inline, |request| {
            let timeline = page.stylist.timeline(request, &base, &keyframes, &Easing::LINEAR);
            let sample = |moment: &f64| {
                let mut values = AnimatedValues::new();
                timeline.sample(*moment, &base, composition, &mut values);
                let request = StyleRequest { animations: &values, ..*request };
                page.stylist.style(&request).resolved_value(property, None)
            };
            MOMENTS.iter().map(sample).collect()
        });
        let same =
            own.len() == expected.len() && own.iter().zip(expected).all(|(own, expected)| is_close(own, expected));
        let show = |values: &[String]| values.join("  →  ");
        let difference = (!same).then(|| format!("    esperado {}\n    obtenido {}", show(expected), show(&own)));
        let over = match composition {
            AnimationComposition::Replace => String::new(),
            AnimationComposition::Add => format!(" | {under}"),
            AnimationComposition::Accumulate => format!(" | + {under}"),
        };
        report.case(&format!("{property}\t{from} → {to}{over}"), difference);
    }
    report.finish("animaciones");
}

/// Un fotograma ve las variables del elemento, y con `inherit`, las de su padre.
#[test]
fn variables_en_los_fotogramas() {
    let mut page = page();
    let cx = ParseContext::default();
    let block = |css: &str| DeclarationBlock::parse(css, &cx);
    page.parent = page.style(&block("--a: padre; --numero: 2"));
    let own = block("--a: propia; --numero: 3; --z: 7");
    let base = page.style(&own);
    // Lo que contesta Chromium con esos fotogramas en una animación parada.
    for (declarations, expected) in [
        ("--r: var(--z); --q: var(--numero)", ["propia", "3", "7", "3"]),
        ("--a: inherit; --numero: inherit", ["padre", "2", "", ""]),
        ("--a: inherit; --numero: inherit; --q: var(--numero); --r: var(--a)", ["padre", "2", "padre", "2"]),
        ("--a: unset; --numero: unset", ["padre", "0", "", ""]),
        ("--a: initial; --numero: initial", ["", "0", "", ""]),
    ] {
        let keyframe = Keyframe { offset: 0.0, declarations: block(declarations).into() };
        let (_, style) = page.with_request(&own, |request| page.stylist.keyframe_style(request, &base, &keyframe));
        let values = ["--a", "--numero", "--r", "--q"].map(|name| style.resolved_value(name, None));
        assert_eq!(values, expected, "{declarations}");
    }
}

#[test]
fn transiciones() {
    let page = page();
    let parse = |text: &str| DeclarationBlock::parse(text, &ParseContext::default());
    let mut report = Report::new(Known::load("diferencias-transiciones.txt"));
    for line in read("transiciones.tsv").lines() {
        let row = fields(line);
        let mut steps = row[0].split(" => ");
        let mut before = page.style(&parse(steps.next().expect("hay al menos un estilo")));
        let (mut transitions, mut now, mut own) = (Transitions::default(), 0.0, Vec::new());
        for step in steps {
            if let Ok(milliseconds) = step.parse::<f64>() {
                now += milliseconds / 1000.0;
                continue;
            }
            let inline = parse(step);
            let after = page.style(&inline);
            transitions.update(&page.stylist, &before, &after, now);
            let describe = |transition: &Transition| {
                let value = |part: f64| {
                    let mut values = AnimatedValues::new();
                    transitions.sample(transition.start() + transition.duration() * part, &mut values);
                    page.with_request(&inline, |request| {
                        let request = StyleRequest { transitions: &values, ..*request };
                        // Las matrices solo se dan si el elemento tiene caja.
                        let used = (transition.name() == "transform").then(UsedValues::default);
                        page.stylist.style(&request).resolved_value(transition.name(), used.as_ref())
                    })
                };
                let (duration, delay) = (transition.duration(), transition.start() - transition.requested());
                let times = [duration, delay].map(|seconds| (seconds * 1e6).round() / 1000.0);
                format!(
                    "{} {} {} {} {} {}",
                    transition.name(),
                    times[0],
                    times[1],
                    value(0.0),
                    value(0.25),
                    value(0.999)
                )
            };
            let mut all: Vec<String> = transitions.iter().map(describe).collect();
            all.sort();
            own.push(all.join(" | "));
            before = after;
        }
        // Lo que Chromium da son medidas usadas, redondeadas a 1/64 de píxel.
        let same = own.len() == row.len() - 1
            && own
                .iter()
                .zip(&row[1..])
                .all(|(own, expected)| differs_only_in(own, expected, |a, b| (a - b).abs() <= 1.0 / 64.0));
        let difference =
            (!same).then(|| format!("    esperado {}\n    obtenido {}", row[1..].join("  ->  "), own.join("  ->  ")));
        report.case(&row[0], difference);
    }
    report.finish("transiciones");
}

#[test]
fn tiempos() {
    let mut report = Report::new(Known::none());
    for line in read("tiempos.tsv").lines() {
        let row = fields(line);
        let [delay, duration, iterations, direction, fill, time, progress, iteration] = &row[..] else {
            panic!("fila incompleta: {line}")
        };
        let number = |text: &str| if text == "infinite" { f64::INFINITY } else { text.parse().expect("es un número") };
        let timing = AnimationTiming {
            delay: number(delay),
            duration: number(duration),
            iterations: number(iterations),
            direction: AnimationDirection::from_keyword(direction).expect("es una dirección"),
            fill: AnimationFillMode::from_keyword(fill).expect("es un relleno"),
        };
        let moment = timing.at(number(time));
        // Sin efecto, Chromium no dice en qué repetición está.
        let own = moment.progress.map(|progress| (progress, moment.iteration));
        let expected = (!progress.is_empty())
            .then(|| (number(progress), if iteration == "Infinity" { f64::INFINITY } else { number(iteration) }));
        let same = match (own, expected) {
            (Some((p, i)), Some((q, j))) => (p - q).abs() < 1e-6 && i == j,
            (own, expected) => own.is_none() && expected.is_none(),
        };
        report.case(line, (!same).then(|| format!("    esperado {expected:?}\n    obtenido {own:?}")));
    }
    report.finish("tiempos");
}
