//! De selectores a texto, como lo devuelve `selectorText`.

use std::fmt::{self, Display, Formatter, Write};

use super::{
    AttributeCase, AttributeOperator, AttributeSelector, Combinator, Compound, Nth, PseudoElementSelector, Selector,
    SelectorList, Simple, TypeSelector, nth,
};
use crate::values::{Identifier, Quoted};

/// Escribe cosas con comas en medio.
fn commas<T: Display>(f: &mut Formatter<'_>, items: impl IntoIterator<Item = T>) -> fmt::Result {
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        item.fmt(f)?;
    }
    Ok(())
}

impl Display for SelectorList {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        commas(f, self.selectors())
    }
}

impl Display for Selector {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let mut start = true;
        for compound in self.compounds.iter().rev() {
            if matches!(compound.simples[..], [Simple::Anchor | Simple::ImplicitScope]) {
                continue;
            }
            match compound.combinator {
                Some(Combinator::Child) => f.write_str(if start { "> " } else { " > " })?,
                Some(Combinator::NextSibling) => f.write_str(if start { "+ " } else { " + " })?,
                Some(Combinator::LaterSibling) => f.write_str(if start { "~ " } else { " ~ " })?,
                Some(Combinator::Descendant) if !start => f.write_char(' ')?,
                Some(Combinator::Descendant) | None => {}
            }
            compound.fmt(f)?;
            start = false;
        }
        Ok(())
    }
}

impl Display for Compound {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.simples.iter().try_for_each(|simple| simple.fmt(f))
    }
}

impl Display for Simple {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Simple::Type(selector) => selector.fmt(f),
            Simple::Id(id) => write!(f, "#{}", Identifier(id)),
            Simple::Class(class) => write!(f, ".{}", Identifier(class)),
            Simple::Attribute(selector) => selector.fmt(f),
            Simple::PseudoClass(name, _) => write!(f, ":{name}"),
            Simple::Nth(nth) => nth.fmt(f),
            Simple::Is(name, list) => write!(f, ":{name}({list})"),
            Simple::Where(list) => write!(f, ":where({list})"),
            Simple::Not(list) => write!(f, ":not({list})"),
            Simple::Has(list) => write!(f, ":has({list})"),
            Simple::Lang(ranges) => {
                f.write_str(":lang(")?;
                commas(f, ranges.iter().map(|range| LanguageRange(range)))?;
                f.write_char(')')
            }
            Simple::Dir(direction) => write!(f, ":dir({})", Identifier(direction)),
            Simple::HostMatching { argument, context } => {
                write!(f, ":host{}({argument})", if *context { "-context" } else { "" })
            }
            Simple::Never(text) => write!(f, ":{text}"),
            Simple::Nesting(_) => f.write_char('&'),
            Simple::Anchor | Simple::ImplicitScope => Ok(()),
            Simple::PseudoElement(pseudo) => pseudo.fmt(f),
        }
    }
}

/// Un idioma de `:lang()`, entre comillas si no podría ir sin ellas.
struct LanguageRange<'a>(&'a str);

impl Display for LanguageRange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() || self.0.contains('*') { Quoted(self.0).fmt(f) } else { Identifier(self.0).fmt(f) }
    }
}

impl Display for TypeSelector {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.implicit {
            return Ok(());
        }
        if let Some(prefix) = &self.prefix {
            write_prefix(f, prefix)?;
        }
        match &self.name {
            Some(name) => Identifier(name).fmt(f),
            None => f.write_char('*'),
        }
    }
}

fn write_prefix(f: &mut Formatter<'_>, prefix: &str) -> fmt::Result {
    match prefix {
        "*" | "" => write!(f, "{prefix}|"),
        name => write!(f, "{}|", Identifier(name)),
    }
}

impl Display for AttributeSelector {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_char('[')?;
        if let Some(prefix) = &self.prefix {
            write_prefix(f, prefix)?;
        }
        Identifier(&self.name).fmt(f)?;
        if let Some((operator, value)) = &self.test {
            let operator = match operator {
                AttributeOperator::Equals => "=",
                AttributeOperator::Includes => "~=",
                AttributeOperator::Dash => "|=",
                AttributeOperator::Prefix => "^=",
                AttributeOperator::Suffix => "$=",
                AttributeOperator::Substring => "*=",
            };
            write!(f, "{operator}{}", Quoted(value))?;
            match self.case {
                AttributeCase::ByDocument => {}
                AttributeCase::Insensitive => f.write_str(" i")?,
                AttributeCase::Sensitive => f.write_str(" s")?,
            }
        }
        f.write_char(']')
    }
}

impl Display for Nth {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let name = match self.kind {
            nth::NthKind::Child => "nth-child",
            nth::NthKind::LastChild => "nth-last-child",
            nth::NthKind::OfType => "nth-of-type",
            nth::NthKind::LastOfType => "nth-last-of-type",
        };
        write!(f, ":{name}({}", self.formula)?;
        if let Some(of) = &self.of {
            write!(f, " of {of}")?;
        }
        f.write_char(')')
    }
}

impl Display for PseudoElementSelector {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            PseudoElementSelector::Named(_, name) => write!(f, "::{name}"),
            PseudoElementSelector::Slotted(list) => write!(f, "::slotted({list})"),
            PseudoElementSelector::Part(names) => {
                f.write_str("::part(")?;
                for (i, name) in names.iter().enumerate() {
                    write!(f, "{}{}", if i > 0 { " " } else { "" }, Identifier(name))?;
                }
                f.write_char(')')
            }
        }
    }
}
