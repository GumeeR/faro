//! De las reglas a texto, como lo devuelve `cssText`.

use std::fmt::Write;

use super::{Rule, RuleId, Stylesheet};
use crate::values::{Identifier, Quoted, ToCss};

impl Stylesheet {
    /// Una regla como texto (CSSOM 1 §6.4.2).
    pub fn css_text(&self, id: RuleId) -> String {
        let mut out = String::new();
        self.write(&mut out, id);
        out
    }

    fn write(&self, out: &mut String, id: RuleId) {
        // Escribir en un `String` no puede fallar.
        let _ = match self.rule(id) {
            Rule::Style(rule) => {
                let _ = write!(out, "{} {{", rule.selectors);
                let text = rule.declarations.css_text();
                if self.children(id).is_empty() {
                    if !text.is_empty() {
                        let _ = write!(out, " {text}");
                    }
                    write!(out, " }}")
                } else {
                    if !text.is_empty() {
                        let _ = write!(out, "\n  {text}");
                    }
                    return self.write_children(out, id);
                }
            }
            Rule::NestedDeclarations(declarations) => write!(out, "{}", declarations.css_text()),
            Rule::Media(media) => return self.write_group(out, id, &format!("@media {media}")),
            Rule::Supports(rule) => return self.write_group(out, id, &format!("@supports {}", rule.condition)),
            Rule::Container(rule) => {
                return self.write_group(out, id, &format!("@container {}", rule.condition_text()));
            }
            Rule::Layer(None) => return self.write_group(out, id, "@layer"),
            Rule::Layer(Some(name)) => return self.write_group(out, id, &format!("@layer {name}")),
            Rule::StartingStyle => return self.write_group(out, id, "@starting-style"),
            Rule::Scope(rule) => {
                let mut head = "@scope".to_owned();
                if let Some(start) = &rule.start {
                    let _ = write!(head, " ({start})");
                }
                if let Some(end) = &rule.end {
                    let _ = write!(head, " to ({end})");
                }
                return self.write_group(out, id, &head);
            }
            Rule::LayerStatement(names) => {
                let names: Vec<String> = names.iter().map(ToString::to_string).collect();
                write!(out, "@layer {};", names.join(", "))
            }
            Rule::Import(rule) => {
                let _ = write!(out, "@import url({})", Quoted(&rule.href));
                match &rule.layer {
                    Some(Some(name)) => write!(out, " layer({name})").unwrap_or_default(),
                    Some(None) => out.push_str(" layer"),
                    None => {}
                }
                if let Some(rule) = &rule.supports {
                    let _ = write!(out, " supports({})", rule.condition);
                }
                if !rule.media.is_empty() {
                    let _ = write!(out, " {}", rule.media);
                }
                write!(out, ";")
            }
            Rule::Namespace(rule) => {
                out.push_str("@namespace ");
                if let Some(prefix) = &rule.prefix {
                    let _ = write!(out, "{} ", Identifier(prefix));
                }
                write!(out, "url({});", Quoted(&rule.url))
            }
            Rule::FontFace(rule) => write!(out, "@font-face {{ {}}}", rule.descriptors_text()),
            Rule::Keyframes(rule) => {
                let vendor = if rule.prefixed { "-webkit-" } else { "" };
                let _ = write!(out, "@{vendor}keyframes {} {{ ", Identifier(&rule.name));
                return self.write_children(out, id);
            }
            Rule::Keyframe(rule) => {
                let offsets: Vec<String> =
                    rule.offsets.iter().map(|offset| format!("{}%", (offset * 100.0).to_css_string())).collect();
                write_block(out, &offsets.join(", "), &rule.declarations.css_text())
            }
            Rule::Property(rule) => {
                let _ =
                    write!(out, "@property {} {{ syntax: {};", Identifier(rule.property.name()), Quoted(&rule.syntax));
                let _ = write!(out, " inherits: {};", rule.property.inherits);
                if let Some(initial) = &rule.initial_value {
                    let _ = write!(out, " initial-value: {initial};");
                }
                write!(out, " }}")
            }
            Rule::CounterStyle(rule) => {
                write!(out, "@counter-style {} {{ {}}}", Identifier(&rule.name), rule.descriptors_text())
            }
            Rule::PositionTry(rule) => {
                let head = format!("@position-try {}", Identifier(&rule.name.0));
                write_block(out, &head, &rule.declarations.css_text())
            }
            Rule::Page(rule) => {
                let space = if rule.selector.is_empty() { "" } else { " " };
                write_block(out, &format!("@page{space}{}", rule.selector), &rule.declarations.css_text())
            }
        };
    }

    fn write_group(&self, out: &mut String, id: RuleId, head: &str) {
        let _ = write!(out, "{head} {{");
        self.write_children(out, id);
    }

    /// Cada hija en su línea, sin sangrar lo que lleve dentro: es lo que hacen todos los navegadores.
    fn write_children(&self, out: &mut String, id: RuleId) {
        for child in self.children(id) {
            out.push_str("\n  ");
            self.write(out, *child);
        }
        out.push_str("\n}");
    }
}

fn write_block(out: &mut String, head: &str, declarations: &str) -> std::fmt::Result {
    if declarations.is_empty() { write!(out, "{head} {{ }}") } else { write!(out, "{head} {{ {declarations} }}") }
}
