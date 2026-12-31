//! La crate frente a Node (V8 e ICU): miles de casos que escribe `herramientas/intl-casos.mjs`.
//!
//! `cargo test` usa la muestra de `tests/datos/`. Con `INTL_CASOS=carpeta` se comparan los de otra carpeta, y con `INTL_DETALLE=50`
//! se enseñan más diferencias.

use faro_base::Json;
use faro_intl::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write;

/// Un grupo de casos: la orden, sus argumentos y los pares de entrada y respuesta.
struct Group<'a> {
    args: Vec<&'a str>,
    cases: Vec<(&'a str, &'a str)>,
}

fn groups(text: &str) -> Vec<Group<'_>> {
    let mut out: Vec<Group> = Vec::new();
    for line in text.lines() {
        if let Some(head) = line.strip_prefix('@') {
            out.push(Group { args: head.split('\t').collect(), cases: Vec::new() });
        } else if let (Some(group), Some(case)) = (out.last_mut(), line.split_once('\t')) {
            group.cases.push(case);
        }
    }
    out
}

/// Compara un archivo. `known` dice por qué una diferencia es conocida; las demás hacen fallar la prueba.
fn compare(
    file: &str,
    known: impl Fn(&[&str], &str, &str) -> Option<&'static str>,
    answer: impl Fn(&[&str]) -> Box<dyn Fn(&str) -> String>,
) {
    let folder =
        std::env::var("INTL_CASOS").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/datos").to_string());
    let detail = std::env::var("INTL_DETALLE").ok().and_then(|n| n.parse().ok()).unwrap_or(25);
    let path = format!("{folder}/{file}.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("no se puede leer {path}: {e}"));
    let (mut total, mut wrong, mut excused) = (0, Vec::new(), BTreeMap::<&str, usize>::new());
    for group in groups(&text) {
        let answer = answer(&group.args);
        for (input, expected) in &group.cases {
            total += 1;
            let got = answer(input);
            if got == *expected {
                continue;
            }
            match known(&group.args, input, expected) {
                Some(reason) => *excused.entry(reason).or_default() += 1,
                None => {
                    wrong.push(format!("{} «{input}»\n    Node: {expected}\n    aquí: {got}", group.args.join(" ")))
                }
            }
        }
    }
    assert!(total > 0, "{path} está vacío");
    let good = total - wrong.len() - excused.values().sum::<usize>();
    eprintln!(
        "{file}: {good} de {total} iguales ({:.3} %), conocidas: {excused:?}",
        100.0 * good as f64 / total as f64
    );
    assert!(
        wrong.is_empty(),
        "{} diferencias en {file}:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(detail)].join("\n")
    );
}

fn number(text: &str) -> f64 {
    text.parse().unwrap_or(f64::NAN)
}

/// Como escribe JavaScript un instante.
fn time_text(t: f64) -> String {
    if t.is_nan() { "NaN".to_string() } else { (t as i64).to_string() }
}

fn zone(name: &str) -> std::sync::Arc<TimeZone> {
    TimeZone::get(name).unwrap_or_else(|| panic!("falta la zona {name}"))
}

fn no_exceptions(_: &[&str], _: &str, _: &str) -> Option<&'static str> {
    None
}

#[test]
fn desplazamientos_y_horas_locales() {
    compare("zona", newer_zones, |args| {
        let zone = zone(args[1]);
        match args[0] {
            "offset" => Box::new(move |t| (zone.offset_ms(number(t)) / 1000).to_string()),
            _ => Box::new(move |t| time_text(time_clip(zone.to_utc(number(t))))),
        }
    });
}

#[test]
fn lectura_y_escritura_de_fechas() {
    compare("texto", no_exceptions, |args| {
        let zone = zone(args[1]);
        match args[0] {
            "parse" => Box::new(move |text| {
                let text = Json::parse(text).expect("el caso es JSON");
                time_text(parse_date(text.as_str().expect("es un texto"), &zone))
            }),
            _ => Box::new(move |t| {
                let time = number(t);
                let locales = Locales::default();
                let text = DateText { zone: &zone, locales: &locales, now: 1.798e12 };
                let iso = to_iso_string(time).unwrap_or_default();
                [text.date_and_time(time), text.date(time), text.time(time), to_utc_string(time), iso].join("|")
            }),
        }
    });
}

/// Este Node trae la base de zonas 2026e y el sistema la 2026f, que cambia el futuro de estas dos.
/// Node trae la edición 2026e de la base de zonas y el sistema la 2026f, que cambia el futuro de tres zonas y el verano de 1965 en Brasil.
fn newer_zones(args: &[&str], input: &str, _: &str) -> Option<&'static str> {
    let has = |zone: &str| args[1..].iter().chain([&input]).any(|text| text.contains(zone));
    let any_time = |test: fn(f64) -> bool| input.split(' ').any(|t| t.parse().is_ok_and(test));
    let is_future = |t: f64| t > 1.78e12;
    // De abril de 1965 a marzo de 1966.
    let is_brazilian_summer = |t: f64| (-1.51e11..-1.2e11).contains(&t);
    ((FUTURE.iter().any(|z| has(z)) && any_time(is_future))
        || (BRAZIL.iter().any(|z| has(z)) && any_time(is_brazilian_summer)))
    .then_some("el sistema trae una base de zonas más nueva que Node")
}

const FUTURE: [&str; 3] = ["Africa/Casablanca", "Africa/El_Aaiun", "America/Havana"];

const BRAZIL: [&str; 16] = [
    "America/Araguaina",
    "America/Bahia",
    "America/Belem",
    "America/Boa_Vista",
    "America/Campo_Grande",
    "America/Cuiaba",
    "America/Eirunepe",
    "America/Fortaleza",
    "America/Maceio",
    "America/Manaus",
    "America/Noronha",
    "America/Porto_Velho",
    "America/Recife",
    "America/Rio_Branco",
    "America/Santarem",
    "America/Sao_Paulo",
];

/// Las opciones de un caso, en JSON, con los tipos de la crate.
struct Options(Json);

impl Options {
    fn new(text: &str) -> Options {
        Options(Json::parse(text).expect("las opciones son JSON"))
    }

    fn text(&self, key: &str) -> Option<String> {
        self.0.get(key).and_then(Json::as_str).map(str::to_string)
    }

    fn number(&self, key: &str) -> Option<f64> {
        self.0.get(key).and_then(Json::as_f64)
    }

    fn choice<T>(&self, key: &str, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
        self.0.get(key).and_then(Json::as_str).map(|v| parse(v).unwrap_or_else(|| panic!("{key} no admite {v}")))
    }

    fn digits(&self) -> DigitOptions {
        DigitOptions {
            minimum_integer_digits: self.number("minimumIntegerDigits"),
            minimum_fraction_digits: self.number("minimumFractionDigits"),
            maximum_fraction_digits: self.number("maximumFractionDigits"),
            minimum_significant_digits: self.number("minimumSignificantDigits"),
            maximum_significant_digits: self.number("maximumSignificantDigits"),
            rounding_increment: self.number("roundingIncrement"),
            rounding_mode: self.choice("roundingMode", RoundingMode::parse),
            rounding_priority: self.choice("roundingPriority", RoundingPriority::parse),
            trailing_zero_display: self.choice("trailingZeroDisplay", TrailingZeroDisplay::parse),
        }
    }

    fn dates(&self) -> DateTimeFormatOptions {
        let number = |key: &str| self.choice(key, NumericWidth::parse);
        let text = |key: &str| self.choice(key, TextWidth::parse);
        DateTimeFormatOptions {
            calendar: self.text("calendar"),
            numbering_system: self.text("numberingSystem"),
            hour12: self.0.get("hour12").and_then(Json::as_bool),
            hour_cycle: self.choice("hourCycle", HourCycle::parse),
            time_zone: self.text("timeZone"),
            weekday: text("weekday"),
            era: text("era"),
            year: number("year"),
            month: self.choice("month", TextOrNumericWidth::parse),
            day: number("day"),
            day_period: text("dayPeriod"),
            hour: number("hour"),
            minute: number("minute"),
            second: number("second"),
            fractional_second_digits: self.number("fractionalSecondDigits"),
            time_zone_name: self.choice("timeZoneName", TimeZoneStyle::parse),
            date_style: self.choice("dateStyle", DateTimeStyle::parse),
            time_style: self.choice("timeStyle", DateTimeStyle::parse),
        }
    }

    fn numbers(&self) -> NumberFormatOptions {
        NumberFormatOptions {
            numbering_system: self.text("numberingSystem"),
            style: self.choice("style", NumberStyle::parse),
            currency: self.text("currency"),
            currency_display: self.choice("currencyDisplay", CurrencyDisplay::parse),
            currency_sign: self.choice("currencySign", CurrencySign::parse),
            unit: self.text("unit"),
            unit_display: self.choice("unitDisplay", Width::parse),
            notation: self.choice("notation", Notation::parse),
            compact_display: self.choice("compactDisplay", CompactDisplay::parse),
            use_grouping: match self.0.get("useGrouping").and_then(Json::as_bool) {
                Some(false) => Some(UseGrouping::Never),
                _ => self.choice("useGrouping", UseGrouping::parse),
            },
            sign_display: self.choice("signDisplay", SignDisplay::parse),
            digits: self.digits(),
        }
    }
}

fn locales(tag: &str) -> Locales {
    Locales::new(&[tag]).expect("la etiqueta es válida")
}

/// Un valor de un caso: `12.5`, `123n` o `"12.5"`.
fn decimal(text: &str) -> Decimal {
    if let Some(integer) = text.strip_suffix('n') {
        Decimal::from_integer_text(integer)
    } else if let Some(string) = text.strip_prefix('"') {
        Decimal::parse(string.trim_end_matches('"'))
    } else {
        Decimal::from(number(text))
    }
}

fn error_text(error: &Error) -> String {
    let name = match error.kind() {
        ErrorKind::Range => "RangeError",
        ErrorKind::Type => "TypeError",
    };
    format!("!{name}: {error}")
}

fn parts_text(parts: &[Part], with_source: bool) -> String {
    let mut out = String::new();
    for part in parts {
        let source = match part.source {
            _ if !with_source => "",
            PartSource::Start => "s/",
            PartSource::End => "e/",
            PartSource::Shared => "c/",
        };
        let separator = if out.is_empty() { "" } else { "|" };
        write!(out, "{separator}{source}{}:{}", part.kind, part.value).expect("escribir en un String no falla");
    }
    out
}

fn or_error(result: Result<String, Error>) -> String {
    result.unwrap_or_else(|e| error_text(&e))
}

/// `resolvedOptions()` en JSON y en el orden de V8.
fn resolved_numbers(r: &ResolvedNumberOptions) -> String {
    let mut out = String::new();
    let mut put = |key: &str, value: String| {
        write!(out, "{}\"{key}\":{value}", if out.is_empty() { "" } else { "," }).expect("no falla");
    };
    let quoted = |text: &str| format!("\"{text}\"");
    put("locale", quoted(&r.locale));
    put("numberingSystem", quoted(r.numbering_system));
    put("style", quoted(r.style.as_str()));
    if let Some(currency) = &r.currency {
        put("currency", quoted(currency));
        put("currencyDisplay", quoted(r.currency_display.as_str()));
        put("currencySign", quoted(r.currency_sign.as_str()));
    }
    if let Some(unit) = &r.unit {
        put("unit", quoted(unit));
        put("unitDisplay", quoted(r.unit_display.as_str()));
    }
    put("minimumIntegerDigits", r.digits.minimum_integer.to_string());
    if let Some((min, max)) = r.digits.fraction {
        put("minimumFractionDigits", min.to_string());
        put("maximumFractionDigits", max.to_string());
    }
    if let Some((min, max)) = r.digits.significant {
        put("minimumSignificantDigits", min.to_string());
        put("maximumSignificantDigits", max.to_string());
    }
    let grouping =
        if r.use_grouping == UseGrouping::Never { "false".to_string() } else { quoted(r.use_grouping.as_str()) };
    put("useGrouping", grouping);
    put("notation", quoted(r.notation.as_str()));
    if r.notation == Notation::Compact {
        put("compactDisplay", quoted(r.compact_display.as_str()));
    }
    put("signDisplay", quoted(r.sign_display.as_str()));
    put("roundingIncrement", r.digits.increment.to_string());
    put("roundingMode", quoted(r.digits.mode.as_str()));
    put("roundingPriority", quoted(r.digits.priority.as_str()));
    put("trailingZeroDisplay", quoted(r.digits.trailing_zeros.as_str()));
    format!("{{{out}}}")
}

fn number_answer(args: &[&str]) -> Box<dyn Fn(&str) -> String> {
    let format = match NumberFormat::new(&locales(args[1]), Options::new(args[2]).numbers()) {
        Ok(format) => format,
        Err(error) => return Box::new(move |_| error_text(&error)),
    };
    Box::new(move |input| {
        let words: Vec<&str> = input.split(' ').collect();
        match words[..] {
            ["resolved"] => resolved_numbers(format.resolved()),
            ["parts", v] => parts_text(&format.format_to_parts(&decimal(v)), false),
            ["range", a, b] => or_error(format.format_range(&decimal(a), &decimal(b))),
            ["rangeparts", a, b] => {
                or_error(format.format_range_to_parts(&decimal(a), &decimal(b)).map(|p| parts_text(&p, true)))
            }
            _ => format.format(&decimal(input)),
        }
    })
}

#[test]
fn numeros() {
    let bugs = |args: &[&str], input: &str, expected: &str| {
        let code_before_digits = expected.contains("|s/literal:\u{a0}|") && args[2].contains("currency");
        if expected == "!TypeError: Internal error. Icu error." {
            Some("ICU no admite incrementos con más de 33 cifras")
        } else if args[2].contains("roundingIncrement") && input.split(' ').any(|n| n.len() > 15) {
            Some("ICU pierde cifras al redondear números largos a un incremento")
        } else if input == "resolved" && args[2].contains("stripIfInteger") && expected.contains("Priority\":\"auto") {
            Some("V8 se olvida de la prioridad de redondeo si además se quitan ceros, aunque la aplica")
        } else if expected.contains('\u{fffd}') {
            Some("ICU parte en dos las cifras del exponente que ocupan un par de UTF-16")
        } else if input.starts_with("rangeparts") && code_before_digits {
            Some("ICU cuenta mal un lugar los extremos si añade un espacio tras el código de la moneda")
        } else {
            None
        }
    };
    compare("numeros", bugs, number_answer);
}

#[test]
fn monedas_unidades_y_notacion_compacta() {
    compare("nombres_de_numeros", no_exceptions, number_answer);
}

#[test]
fn plurales() {
    compare("plurales", no_exceptions, |args| {
        let o = Options::new(args[2]);
        let options = PluralRulesOptions {
            kind: o.choice("type", PluralType::parse),
            notation: o.choice("notation", Notation::parse),
            compact_display: None,
            digits: o.digits(),
        };
        match PluralRules::new(&locales(args[1]), options) {
            Err(error) => Box::new(move |_| error_text(&error)),
            Ok(rules) => Box::new(move |input| match input.split_once(' ') {
                Some((a, b)) => or_error(rules.select_range(&decimal(a), &decimal(b)).map(|c| c.to_string())),
                None if input == "categories" => {
                    rules.categories().iter().map(|c| c.as_str()).collect::<Vec<_>>().join(",")
                }
                None => rules.select(&decimal(input)).to_string(),
            }),
        }
    });
}

/// `resolvedOptions()` en JSON y en el orden de V8, sin lo que solo depende de la negociación.
fn resolved_dates(r: &ResolvedDateTimeOptions) -> String {
    let mut fields = Vec::new();
    let mut put = |key: &str, value: Option<String>| fields.extend(value.map(|v| format!("\"{key}\":{v}")));
    fn quoted<T: std::fmt::Display>(value: Option<T>) -> Option<String> {
        value.map(|v| format!("\"{v}\""))
    }
    put("hourCycle", quoted(r.hour_cycle));
    put("hour12", r.hour_cycle.map(|h| h.is_12_hour().to_string()));
    put("weekday", quoted(r.weekday));
    put("era", quoted(r.era));
    put("year", quoted(r.year));
    put("month", quoted(r.month));
    put("day", quoted(r.day));
    put("dayPeriod", quoted(r.day_period));
    put("hour", quoted(r.hour));
    put("minute", quoted(r.minute));
    put("second", quoted(r.second));
    put("fractionalSecondDigits", r.fractional_second_digits.map(|n| n.to_string()));
    put("timeZoneName", quoted(r.time_zone_name));
    put("dateStyle", quoted(r.date_style));
    put("timeStyle", quoted(r.time_style));
    format!("{{{}}}", fields.join(","))
}

fn date_answer(args: &[&str]) -> Box<dyn Fn(&str) -> String> {
    let format = match DateTimeFormat::new(&locales(args[1]), Options::new(args[2]).dates()) {
        Ok(format) => format,
        Err(error) => return Box::new(move |_| error_text(&error)),
    };
    Box::new(move |input| {
        let words: Vec<&str> = input.split(' ').collect();
        match words[..] {
            ["resolved"] => resolved_dates(format.resolved()),
            ["parts", t] => or_error(format.format_to_parts(number(t)).map(|p| parts_text(&p, false))),
            ["range", a, b] => or_error(format.format_range(number(a), number(b))),
            ["rangeparts", a, b] => {
                or_error(format.format_range_to_parts(number(a), number(b)).map(|p| parts_text(&p, true)))
            }
            _ => or_error(format.format(number(input))),
        }
    })
}

#[test]
fn fechas() {
    compare("fechas", newer_zones, date_answer);
}

#[test]
fn patrones_de_fecha() {
    compare("patrones", newer_zones, date_answer);
}

#[test]
fn nombres_de_zona() {
    compare("nombres_de_zona", newer_zones, |args| {
        let (locales, style) = (locales(args[1]), args[2].to_string());
        // Cada zona sale varias veces seguidas.
        let last: RefCell<Option<(String, DateTimeFormat)>> = RefCell::new(None);
        Box::new(move |input| {
            let (zone, time) = input.split_once(' ').expect("zona e instante");
            let mut last = last.borrow_mut();
            if last.as_ref().is_none_or(|(z, _)| z != zone) {
                let options = DateTimeFormatOptions {
                    time_zone: Some(zone.to_string()),
                    minute: Some(NumericWidth::Numeric),
                    time_zone_name: TimeZoneStyle::parse(&style),
                    ..DateTimeFormatOptions::default()
                };
                let format = DateTimeFormat::new(&locales, options).expect("opciones válidas");
                *last = Some((zone.to_string(), format));
            }
            let (_, format) = last.as_ref().expect("se acaba de crear");
            let parts = format.format_to_parts(number(time)).expect("instante válido");
            parts.into_iter().find(|p| p.kind == PartKind::TimeZoneName).map_or(String::new(), |p| p.value)
        })
    });
}

#[test]
fn tiempo_relativo() {
    compare("relativos", no_exceptions, |args| {
        let o = Options::new(args[2]);
        let options = RelativeTimeFormatOptions {
            numbering_system: o.text("numberingSystem"),
            style: o.choice("style", Width::parse),
            numeric: o.choice("numeric", RelativeNumeric::parse),
        };
        let format = RelativeTimeFormat::new(&locales(args[1]), options).expect("opciones válidas");
        Box::new(move |input| {
            let words: Vec<&str> = input.split(' ').collect();
            let unit = RelativeUnit::from_argument(words[words.len() - 1]).expect("unidad válida");
            match words[..] {
                ["parts", v, _] => or_error(format.format_to_parts(number(v), unit).map(|p| parts_text(&p, false))),
                _ => or_error(format.format(number(words[0]), unit)),
            }
        })
    });
}

#[test]
fn listas() {
    compare("listas", no_exceptions, |args| {
        let o = Options::new(args[2]);
        let kind = o.choice("type", ListType::parse).expect("el tipo va siempre");
        let list = ListFormat::new(&locales(args[1]), kind, o.choice("style", Width::parse).expect("y el ancho"));
        Box::new(move |input| {
            let (parts, json) = input.strip_prefix("parts ").map_or((false, input), |rest| (true, rest));
            let items = Json::parse(json).expect("una lista en JSON");
            let items: Vec<&str> = items.as_array().expect("lista").iter().filter_map(Json::as_str).collect();
            if parts { parts_text(&list.format_to_parts(&items), false) } else { list.format(&items) }
        })
    });
}

#[test]
fn nombres_de_idiomas_regiones_y_monedas() {
    compare("nombres", no_exceptions, |args| {
        let o = Options::new(args[2]);
        let names = DisplayNames::new(
            &locales(args[1]),
            o.choice("type", DisplayNameType::parse).expect("el tipo va siempre"),
            o.choice("style", Width::parse).expect("y el ancho"),
            o.choice("languageDisplay", LanguageDisplay::parse).expect("y las variedades"),
        );
        Box::new(move |input| match input.strip_suffix(" none") {
            Some(code) => or_error(names.of(code).map(|n| n.unwrap_or("undefined".to_string()))),
            None => or_error(names.of_or_code(input)),
        })
    });
}

#[test]
fn etiquetas_y_negociacion() {
    let calendars = |_: &[&str], tag: &str, _: &str| {
        let other = tag.contains("ca-buddhist") || tag.contains("ca-islamicc");
        other.then_some("solo se admite el calendario gregoriano")
    };
    compare("etiquetas", calendars, |_| {
        Box::new(|tag| {
            if let Some(tag) = tag.strip_prefix("only ") {
                return or_error(LanguageTag::parse(tag).map(|t| t.to_string()));
            }
            let describe = || {
                let locales = Locales::new(&[tag])?;
                let dates = DateTimeFormatOptions { hour: Some(NumericWidth::Numeric), ..Default::default() };
                let dates = DateTimeFormat::new(&locales, dates)?;
                let numbers = NumberFormat::new(&locales, NumberFormatOptions::default())?;
                let dates = dates.resolved();
                Ok(format!(
                    "{} {} {} {} {} {}",
                    locales.canonical().next().unwrap_or_default(),
                    locales.supported().len(),
                    numbers.resolved().locale,
                    dates.locale,
                    dates.numbering_system,
                    dates.hour_cycle.map_or("", HourCycle::as_str),
                ))
            };
            or_error(describe())
        })
    });
}

#[test]
fn metodos_de_fecha() {
    compare("metodos_de_fecha", newer_zones, |args| {
        let defaults = match args[0] {
            "toLocaleDateString" => DefaultFields::Date,
            "toLocaleTimeString" => DefaultFields::Time,
            _ => DefaultFields::DateAndTime,
        };
        match DateTimeFormat::with_defaults(&locales(args[1]), Options::new(args[2]).dates(), defaults) {
            Err(error) => Box::new(move |_| error_text(&error)),
            Ok(format) => Box::new(move |t| or_error(format.format(number(t)))),
        }
    });
}

#[test]
fn valores_admitidos() {
    compare("admitidos", no_exceptions, |_| Box::new(|key| or_error(supported_values_of(key).map(|v| v.join(" ")))));
}
