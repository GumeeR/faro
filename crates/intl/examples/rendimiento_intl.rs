//! Cuánto tarda cada cosa: `cargo run --release -p faro-intl --example rendimiento_intl`.
//!
//! La primera vez que se usa un idioma se leen sus datos, y eso se cuenta aparte.

use faro_intl::*;
use std::hint::black_box;
use std::time::Instant;

/// Tiempo medio de una vuelta, en el mejor de cinco intentos.
fn measure(name: &str, rounds: u32, mut work: impl FnMut(u32)) {
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let start = Instant::now();
        for i in 0..rounds {
            work(i);
        }
        best = best.min(start.elapsed().as_secs_f64() / f64::from(rounds));
    }
    println!("{name:<46} {:>9.0} ns", best * 1e9);
}

fn once(name: &str, work: impl FnOnce()) {
    let start = Instant::now();
    work();
    println!("{name:<46} {:>9.0} ns", start.elapsed().as_secs_f64() * 1e9);
}

fn main() -> Result<(), Error> {
    let locales = Locales::new(&["es-CO"])?;
    let zone = || Some("America/Bogota".to_string());
    let money = || NumberFormatOptions {
        style: Some(NumberStyle::Currency),
        currency: Some("COP".to_string()),
        ..Default::default()
    };
    let compact = || NumberFormatOptions { notation: Some(Notation::Compact), ..Default::default() };
    let unit = || NumberFormatOptions {
        style: Some(NumberStyle::Unit),
        unit: Some("kilometer-per-hour".to_string()),
        unit_display: Some(Width::Long),
        ..Default::default()
    };
    let numeric = || DateTimeFormatOptions { time_zone: zone(), ..Default::default() };
    let styles = || DateTimeFormatOptions {
        time_zone: zone(),
        date_style: Some(DateTimeStyle::Full),
        time_style: Some(DateTimeStyle::Full),
        ..Default::default()
    };
    let fields = || DateTimeFormatOptions {
        time_zone: zone(),
        weekday: Some(TextWidth::Long),
        year: Some(NumericWidth::Numeric),
        month: Some(TextOrNumericWidth::Long),
        day: Some(NumericWidth::Numeric),
        hour: Some(NumericWidth::Numeric),
        minute: Some(NumericWidth::Numeric),
        ..Default::default()
    };

    println!("La primera vez");
    once("  un formateador de números", || drop(black_box(NumberFormat::new(&locales, money()))));
    once("  uno de fechas", || drop(black_box(DateTimeFormat::new(&locales, fields()))));

    println!("Crear un formateador");
    measure("  número decimal", 5000, |_| drop(black_box(NumberFormat::new(&locales, Default::default()))));
    measure("  moneda", 5000, |_| drop(black_box(NumberFormat::new(&locales, money()))));
    measure("  compacta", 5000, |_| drop(black_box(NumberFormat::new(&locales, compact()))));
    measure("  unidad", 5000, |_| drop(black_box(NumberFormat::new(&locales, unit()))));
    measure("  fecha numérica", 5000, |_| drop(black_box(DateTimeFormat::new(&locales, numeric()))));
    measure("  fecha con estilos", 5000, |_| drop(black_box(DateTimeFormat::new(&locales, styles()))));
    measure("  fecha con seis campos", 5000, |_| drop(black_box(DateTimeFormat::new(&locales, fields()))));

    println!("Dar formato");
    let value = |i: u32| Decimal::from(f64::from(i) * 1234.567);
    for (name, options) in [
        ("  número decimal", NumberFormatOptions::default()),
        ("  moneda", money()),
        ("  compacta", compact()),
        ("  unidad", unit()),
    ] {
        let format = NumberFormat::new(&locales, options)?;
        measure(name, 50_000, |i| drop(black_box(format.format(&value(i)))));
    }
    let decimal = NumberFormat::new(&locales, NumberFormatOptions::default())?;
    measure("  número en trozos", 50_000, |i| drop(black_box(decimal.format_to_parts(&value(i)))));
    let time = |i: u32| 1.7e12 + f64::from(i) * 3.7e6;
    for (name, options) in [
        ("  fecha numérica", numeric()),
        ("  fecha con estilos y zona", styles()),
        ("  fecha con seis campos", fields()),
    ] {
        let format = DateTimeFormat::new(&locales, options)?;
        measure(name, 50_000, |i| drop(black_box(format.format(time(i)))));
    }
    let dates = DateTimeFormat::new(&locales, numeric())?;
    measure("  intervalo de fechas", 20_000, |i| drop(black_box(dates.format_range(time(i), time(i) + 9e8))));

    println!("Fechas y zonas");
    let bogota = TimeZone::get("America/Bogota").expect("está en el sistema");
    let madrid = TimeZone::get("Europe/Madrid").expect("está en el sistema");
    measure("  hora local de Madrid", 50_000, |i| {
        black_box(madrid.to_local(time(i)));
    });
    measure("  instante de una hora de Madrid", 50_000, |i| {
        black_box(madrid.to_utc(time(i)));
    });
    measure("  leer una fecha ISO", 50_000, |_| {
        black_box(parse_date("2024-01-05T15:07:09.045Z", &bogota));
    });
    measure("  leer «Dec 25, 1995 13:30 GMT+2»", 50_000, |_| {
        black_box(parse_date("Dec 25, 1995 13:30 GMT+2", &bogota));
    });
    Ok(())
}
