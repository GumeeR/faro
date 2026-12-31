//! `@counter-style` (CSS Counter Styles 3 §2): cómo se escriben los números de una lista.

use std::fmt::Write;
use std::sync::Arc;

use crate::syntax::{Parser, declarations};
use crate::values::{CounterStyle, CustomIdent, Identifier, Quoted};

/// Cómo se forman los números a partir de los símbolos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CounterSystem {
    /// Da vueltas a los símbolos.
    Cyclic,
    /// Los usa una sola vez, empezando por ese número.
    Fixed(i32),
    /// Los repite cada vuelta una vez más: a, b, aa, bb.
    Symbolic,
    /// Como las columnas de una hoja de cálculo: a, b, aa, ab.
    Alphabetic,
    /// Son las cifras de una base.
    Numeric,
    /// Suma de símbolos con un valor cada uno, como los números romanos.
    Additive,
    /// Igual que otro estilo, con otros adornos.
    Extends(Arc<str>),
}

/// Un estilo de contador que define la página.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterStyleRule {
    /// Su nombre, el que se usa en `list-style-type` y en `counter()`.
    pub name: Arc<str>,
    /// Cómo se forman los números.
    pub system: CounterSystem,
    /// Símbolos, en orden.
    pub symbols: Vec<Arc<str>>,
    /// Símbolos con lo que vale cada uno, de mayor a menor.
    pub additive_symbols: Vec<(i32, Arc<str>)>,
    /// Lo que se pone delante y detrás de un número negativo.
    pub negative: (Arc<str>, Arc<str>),
    /// Lo que se pone delante en las listas.
    pub prefix: Arc<str>,
    /// Lo que se pone detrás en las listas.
    pub suffix: Arc<str>,
    /// Longitud mínima y símbolo con el que se rellena.
    pub pad: (i32, Arc<str>),
    /// Números para los que sirve; vacío es lo que admita el sistema.
    pub range: Vec<(i32, i32)>,
    /// Estilo que se usa para los números a los que no llega.
    pub fallback: Arc<str>,
    /// Descriptores que se escribieron, en su forma canónica y en el orden en que se serializan.
    texts: Vec<(&'static str, String)>,
}

/// Descriptores, en el orden en que se serializan.
const DESCRIPTORS: [&str; 10] =
    ["system", "symbols", "additive-symbols", "negative", "prefix", "suffix", "pad", "range", "fallback", "speak-as"];

impl CounterStyleRule {
    pub(super) fn parse(mut prelude: Parser<'_>, block: Parser<'_>) -> Option<CounterStyleRule> {
        // Estos son del navegador, y las páginas cuentan con ellos.
        let reserved = ["none", "decimal", "disc", "square", "circle", "disclosure-open", "disclosure-closed"];
        let name = CounterStyle::parse_name(&mut prelude, &reserved)?.0;
        prelude.finish()?;
        let mut rule = CounterStyleRule {
            name,
            system: CounterSystem::Symbolic,
            symbols: Vec::new(),
            additive_symbols: Vec::new(),
            negative: ("-".into(), "".into()),
            prefix: "".into(),
            suffix: ". ".into(),
            pad: (0, "".into()),
            range: Vec::new(),
            fallback: "decimal".into(),
            texts: Vec::new(),
        };
        for raw in declarations(block) {
            let Some(name) = DESCRIPTORS.iter().find(|known| known.eq_ignore_ascii_case(raw.name)) else { continue };
            let mut value = raw.value;
            if let Some(text) = rule.set(name, &mut value).filter(|_| value.is_done() && !raw.important) {
                rule.texts.retain(|(known, _)| known != name);
                rule.texts.push((name, text));
            }
        }
        let place = |name: &str| DESCRIPTORS.iter().position(|known| *known == name);
        rule.texts.sort_by_key(|(name, _)| place(name));
        Some(rule)
    }

    /// Verdadero si dice bastante para poder usarlo: los símbolos que pide su sistema.
    pub fn is_usable(&self) -> bool {
        match self.system {
            CounterSystem::Cyclic | CounterSystem::Fixed(_) | CounterSystem::Symbolic => !self.symbols.is_empty(),
            CounterSystem::Alphabetic | CounterSystem::Numeric => self.symbols.len() >= 2,
            CounterSystem::Additive => !self.additive_symbols.is_empty(),
            CounterSystem::Extends(_) => self.symbols.is_empty() && self.additive_symbols.is_empty(),
        }
    }

    pub(super) fn descriptors_text(&self) -> String {
        let mut out = String::new();
        for (name, text) in &self.texts {
            let _ = write!(out, "{name}: {text}; ");
        }
        out
    }

    /// Interpreta un descriptor y devuelve cómo se escribe.
    fn set(&mut self, name: &str, p: &mut Parser<'_>) -> Option<String> {
        match name {
            "system" => {
                let (system, text) = system(p)?;
                self.system = system;
                Some(text)
            }
            "symbols" => {
                let (symbols, texts): (Vec<_>, Vec<_>) = p.sequence(symbol)?.into_iter().unzip();
                self.symbols = symbols;
                Some(texts.join(" "))
            }
            "additive-symbols" => {
                let list = p.comma_list(weighted)?;
                // Tienen que ir de mayor a menor, sin repetir ninguno.
                if !list.windows(2).all(|pair| pair[0].0 > pair[1].0) {
                    return None;
                }
                let texts: Vec<String> = list.iter().map(|(weight, _, text)| format!("{weight} {text}")).collect();
                self.additive_symbols = list.into_iter().map(|(weight, symbol, _)| (weight, symbol)).collect();
                Some(texts.join(", "))
            }
            "negative" => {
                let (before, mut text) = symbol(p)?;
                let mut after: Arc<str> = "".into();
                if let Some((symbol, second)) = p.attempt(symbol) {
                    after = symbol;
                    let _ = write!(text, " {second}");
                }
                self.negative = (before, after);
                Some(text)
            }
            "prefix" | "suffix" => {
                let (value, text) = symbol(p)?;
                *(if name == "prefix" { &mut self.prefix } else { &mut self.suffix }) = value;
                Some(text)
            }
            "pad" => {
                let (length, value, text) = weighted(p)?;
                self.pad = (length, value);
                Some(format!("{length} {text}"))
            }
            "range" => {
                if p.keyword("auto") {
                    self.range.clear();
                    return Some("auto".to_owned());
                }
                let bound = |p: &mut Parser<'_>, infinite: i32| {
                    if p.keyword("infinite") { Some(infinite) } else { p.integer() }
                };
                let ranges = p.comma_list(|p| {
                    let (from, to) = (bound(p, i32::MIN)?, bound(p, i32::MAX)?);
                    (from <= to).then_some((from, to))
                })?;
                let write = |value: i32| match value {
                    i32::MIN | i32::MAX => "infinite".to_owned(),
                    value => value.to_string(),
                };
                let texts: Vec<String> =
                    ranges.iter().map(|(from, to)| format!("{} {}", write(*from), write(*to))).collect();
                self.range = ranges;
                Some(texts.join(", "))
            }
            "fallback" => {
                self.fallback = CounterStyle::parse_name(p, &["none"])?.0;
                Some(Identifier(&self.fallback).to_string())
            }
            // Cómo se lee en voz alta: solo se guarda.
            _ => {
                let words = ["auto", "bullets", "numbers", "words", "spell-out"];
                let name = CounterStyle::parse_name(p, &["none"])?.or_keyword(&words);
                Some(Identifier(&name.0).to_string())
            }
        }
    }
}

fn system(p: &mut Parser<'_>) -> Option<(CounterSystem, String)> {
    let word = p.ident()?.to_ascii_lowercase();
    let system = match &*word {
        "cyclic" => CounterSystem::Cyclic,
        "symbolic" => CounterSystem::Symbolic,
        "alphabetic" => CounterSystem::Alphabetic,
        "numeric" => CounterSystem::Numeric,
        "additive" => CounterSystem::Additive,
        "fixed" => {
            let first = p.integer();
            let text = first.map_or_else(|| word.clone(), |first| format!("fixed {first}"));
            return Some((CounterSystem::Fixed(first.unwrap_or(1)), text));
        }
        "extends" => {
            let name = CounterStyle::parse_name(p, &["none"])?.0;
            let text = format!("extends {}", Identifier(&name));
            return Some((CounterSystem::Extends(name), text));
        }
        _ => return None,
    };
    Some((system, word))
}

/// Un símbolo y cómo se escribe: una cadena o un identificador. Los que son imágenes no los admite ningún navegador.
fn symbol(p: &mut Parser<'_>) -> Option<(Arc<str>, String)> {
    if let Some(text) = p.string() {
        return Some((text.into(), Quoted(text).to_string()));
    }
    let name = CustomIdent::parse_except(p, &[])?.0;
    let text = Identifier(&name).to_string();
    Some((name, text))
}

/// Un símbolo con un entero no negativo, en cualquier orden.
fn weighted(p: &mut Parser<'_>) -> Option<(i32, Arc<str>, String)> {
    let before = p.integer();
    let (value, text) = symbol(p)?;
    let weight = before.or_else(|| p.integer()).filter(|weight| *weight >= 0)?;
    Some((weight, value, text))
}
