//! Entrada absurda por toda la interfaz pública: puede salir un error, pero nunca un pánico ni un texto sin fin.

use faro_base::rng::{Rng, check};
use faro_intl::*;

/// Un texto hecho de trozos que significan algo y de otros que no.
fn text(rng: &mut Rng, pieces: &[&str]) -> String {
    (0..rng.below(9)).map(|_| pieces[rng.below(pieces.len())]).collect()
}

const DATES: [&str; 40] = [
    "2024",
    "-",
    "T",
    "Z",
    ":",
    ".",
    "+",
    " ",
    "Dec",
    "25",
    ",",
    "/",
    "(",
    ")",
    "GMT",
    "PM",
    "am",
    "13",
    "00",
    "1",
    "999999999999999",
    "-000000",
    "+275760",
    "é",
    "\u{10ffff}",
    "\u{0}",
    "Thu",
    "sept",
    "EST",
    "UTC",
    "04:05",
    "0.123456789",
    "\t",
    "--",
    "24:00",
    "60",
    "Tz",
    "x",
    "1e5",
    "\u{a0}",
];

#[test]
fn ningun_texto_rompe_la_lectura_de_fechas() {
    let zone = TimeZone::get("America/Santiago").expect("está en el sistema");
    check("fechas", 30_000, |rng| {
        let time = parse_date(&text(rng, &DATES), &zone);
        assert!(time.is_nan() || (time.abs() <= 8.64e15 && time.fract() == 0.0));
    });
    for hostile in
        ["(".repeat(100_000), "9".repeat(100_000), "1 ".repeat(50_000), "a".repeat(100_000), ":".repeat(100_000)]
    {
        parse_date(&hostile, &zone);
    }
}

#[test]
fn ninguna_etiqueta_rompe_la_negociacion() {
    let pieces = [
        "es", "CO", "-", "-", "-", "u", "nu", "arab", "x", "t", "419", "Latn", "posix", "hc", "h23", "_", "é", "", "a",
        "1996", "true", "und", "ca", "-u-", "-t-", "m0", "zh",
    ];
    check("etiquetas", 30_000, |rng| {
        let tag = text(rng, &pieces);
        if let Ok(tag) = LanguageTag::parse(&tag) {
            let again = LanguageTag::parse(&tag.to_string()).expect("la forma canónica es válida");
            assert_eq!(again.to_string(), tag.to_string(), "y no cambia al repetirla");
            let full = tag.maximize();
            assert_eq!(full.maximize(), full, "{tag} ya estaba completa");
            assert_eq!(tag.minimize().maximize(), full, "{tag} se acorta sin perder nada");
            let _ = (tag.calendars(), tag.collations(), tag.hour_cycles(), tag.numbering_systems());
            let _ = (tag.time_zones(), tag.week_info(), tag.is_right_to_left());
            for (key, value) in [("ca", "abc"), ("kn", "true"), ("nu", ""), ("é", "abc"), ("fw", "sun-é")] {
                let mut changed = tag.clone();
                if changed.set_keyword(key, value).is_ok() {
                    assert_eq!(LanguageTag::parse(&changed.to_string()).as_ref(), Ok(&changed), "sigue siendo válida");
                }
            }
        }
    });
    assert!(LanguageTag::parse(&"es-".repeat(20_000)).is_err());
}

#[test]
fn ninguna_duracion_rompe_nada() {
    let pieces = [
        "P",
        "T",
        "1",
        "0",
        "9",
        "99999999999",
        ".",
        ",",
        "Y",
        "M",
        "W",
        "D",
        "H",
        "S",
        "-",
        "é",
        " ",
        "000000001",
        "1D",
        "T1H",
        "5M",
        "3S",
    ];
    let locales = Locales::new(&["es"]).expect("es válida");
    check("duraciones", 30_000, |rng| {
        let body = text(rng, &pieces);
        let duration = Duration::parse(&format!("{}{body}", ["", "P", "PT", "-P", "-PT1"][rng.below(5)]));
        let mut options = DurationFormatOptions::new(DurationStyle::ALL[rng.below(4)]);
        while let Some(unit) = options.next_unit() {
            let style = (rng.below(3) == 0).then(|| DurationUnitStyle::ALL[rng.below(5)]);
            let style = style.filter(|style| unit.parse_style(style.as_str()).is_some());
            if options.push_unit(style, [None, Some(true), Some(false)][rng.below(3)]).is_err() {
                return;
            }
        }
        options.fractional_digits = (rng.below(2) == 0).then(|| rng.below(10) as f64);
        let format = DurationFormat::new(&locales, options).expect("las opciones son correctas");
        if let Ok(duration) = duration {
            assert!(format.format(&duration).len() < 400);
        }
    });
    // Los extremos de cada campo.
    for value in [f64::MAX, f64::MIN, 2_f64.powi(63), 2_f64.powi(127), 9_007_199_254_740_991.0, 4_294_967_295.0, -0.0] {
        for at in 0..10 {
            let mut values = [0.0; 10];
            values[at] = value;
            let _ = Duration::new(values);
            let _ = Duration::new([value; 10]);
        }
    }
}

#[test]
fn ninguna_zona_se_sale_de_su_carpeta() {
    for name in [
        "",
        "/",
        "..",
        "../../../etc/passwd",
        "/etc/localtime",
        "Europe/../Europe/Madrid",
        "Europe",
        "+99:00",
        "+1",
        "\0",
        "tzdata.zi",
    ] {
        assert!(TimeZone::get(name).is_none(), "{name:?} no es una zona");
    }
}

#[test]
fn los_numeros_enormes_y_las_cadenas_raras_se_escriben_enteros() {
    let locales = Locales::new(&["es"]).expect("es válida");
    let plain = NumberFormat::new(&locales, NumberFormatOptions::default()).expect("sin opciones");
    let huge = "9".repeat(30_000);
    assert_eq!(plain.format(&Decimal::from_integer_text(&huge)).len(), 39_999);
    assert_eq!(plain.format(&Decimal::parse("1e999999999999")), "∞");
    assert_eq!(plain.format(&Decimal::parse("-1e-999999999999")), "-0");
    let pieces = ["1", "9", "0", ".", "e", "-", "+", "0x", "f", "Infinity", " ", "_", "é", "999999999", "000"];
    check("cadenas", 30_000, |rng| {
        assert!(plain.format(&Decimal::parse(&text(rng, &pieces))).len() < 700);
    });
}

#[test]
fn los_extremos_del_tiempo_tienen_fecha() {
    let locales = Locales::new(&["es", "en"]).expect("son válidas");
    for zone in ["UTC", "Pacific/Apia", "Africa/Casablanca", "-23:59"] {
        let options = DateTimeFormatOptions {
            date_style: Some(DateTimeStyle::Full),
            time_style: Some(DateTimeStyle::Full),
            time_zone: Some(zone.to_string()),
            ..Default::default()
        };
        let format = DateTimeFormat::new(&locales, options).expect("la zona existe");
        for time in [-8.64e15, 8.64e15, -0.0, 0.5] {
            format.format(time).expect("está dentro del intervalo");
            let zone = TimeZone::get(zone).expect("existe");
            zone.next_transition(time);
            zone.to_utc(time);
        }
        format.format_range(-8.64e15, 8.64e15).expect("están dentro del intervalo");
        for time in [f64::NAN, f64::INFINITY, 8.64e15 + 1.0] {
            assert!(format.format(time).is_err());
        }
    }
}

#[test]
fn ningun_codigo_rompe_los_nombres() {
    let locales = Locales::new(&["fr"]).expect("es válida");
    let pieces = ["es", "CO", "-", "419", "EUR", "Latn", "é", "", "none", "gregory", "day", "|", "\t", "/"];
    let kinds = ["language", "region", "script", "currency", "calendar", "dateTimeField"];
    let all: Vec<DisplayNames> = kinds
        .iter()
        .map(|k| {
            let kind = DisplayNameType::parse(k).expect("es de la norma");
            DisplayNames::new(&locales, kind, Width::Long, LanguageDisplay::Dialect)
        })
        .collect();
    check("códigos", 20_000, |rng| {
        let code = text(rng, &pieces);
        for names in &all {
            if let Ok(name) = names.of_or_code(&code) {
                // V8 da por buena la escritura vacía, y la devuelve.
                assert!((!name.is_empty() || code.is_empty()) && !name.contains('|'), "{code}: {name}");
            }
        }
    });
}
