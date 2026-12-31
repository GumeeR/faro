//! Sintaxis de `@property` (CSS Properties and Values API 1 §5): `"<length> | auto"`, `"<color>#"`…

use crate::context::{ComputeContext, ParseContext, with_absolute_context};
use crate::syntax::{Parser, Token, with_parser};
use crate::values::numeric::{Angle, Integer, Length, LengthPercentage, Number, Percentage, Resolution, Time};
use crate::values::{
    Animate, Blend, CustomIdent, Image, Parse, Specified, SpecifiedColor, SpecifiedUrl, ToComputed, ToCss, Transform,
    TransformFunction,
};

/// Tipos de datos con nombre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DataType {
    Length,
    Number,
    Percentage,
    LengthPercentage,
    Color,
    Image,
    Url,
    Integer,
    Angle,
    Time,
    Resolution,
    TransformFunction,
    CustomIdent,
    TransformList,
    Text,
}

const DATA_TYPES: [(&str, DataType); 15] = [
    ("length", DataType::Length),
    ("number", DataType::Number),
    ("percentage", DataType::Percentage),
    ("length-percentage", DataType::LengthPercentage),
    ("color", DataType::Color),
    ("image", DataType::Image),
    ("url", DataType::Url),
    ("integer", DataType::Integer),
    ("angle", DataType::Angle),
    ("time", DataType::Time),
    ("resolution", DataType::Resolution),
    ("transform-function", DataType::TransformFunction),
    ("custom-ident", DataType::CustomIdent),
    ("transform-list", DataType::TransformList),
    ("string", DataType::Text),
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Component {
    Type(DataType),
    /// Una palabra concreta, que distingue mayúsculas.
    Ident(String),
}

/// Cuántas veces se puede repetir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Multiplier {
    Once,
    /// `+`: separados por espacios.
    Spaces,
    /// `#`: separados por comas.
    Commas,
}

impl Multiplier {
    fn separator(self) -> &'static str {
        if self == Multiplier::Commas { ", " } else { " " }
    }
}

/// Definición de sintaxis. Vacía es `*`: cualquier cosa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Syntax(Vec<(Component, Multiplier)>);

impl Syntax {
    /// `*`.
    pub const UNIVERSAL: Syntax = Syntax(Vec::new());

    pub fn is_universal(&self) -> bool {
        self.0.is_empty()
    }

    /// Lee la cadena de `syntax:`.
    pub fn parse(text: &str) -> Option<Syntax> {
        with_parser(text, |p| Syntax::from_parser(*p))
    }

    /// Lee la definición de unos tokens, como en `type()`.
    pub fn from_parser(mut p: Parser<'_>) -> Option<Syntax> {
        if p.delim('*') {
            return p.is_done().then_some(Syntax::UNIVERSAL);
        }
        let mut components = Vec::new();
        loop {
            let component = if p.delim('<') {
                let name = p.ident()?;
                let kind = DATA_TYPES.iter().find(|(known, _)| *known == name)?.1;
                // `<length+>` no existe: el tipo va entero entre los ángulos.
                matches!(p.next_raw(), Some(Token::Delim('>'))).then_some(())?;
                Component::Type(kind)
            } else {
                Component::Ident(CustomIdent::parse_except(&mut p, &[])?.0.to_string())
            };
            let multiplier = match p.peek_raw() {
                Some(Token::Delim('+')) => Multiplier::Spaces,
                Some(Token::Delim('#')) => Multiplier::Commas,
                _ => Multiplier::Once,
            };
            if multiplier != Multiplier::Once {
                if component == Component::Type(DataType::TransformList) {
                    return None;
                }
                p.next_raw();
            }
            components.push((component, multiplier));
            if p.is_done() {
                return Some(Syntax(components));
            }
            p.delim('|').then_some(())?;
        }
    }

    /// Verdadero si el valor entero encaja.
    pub fn accepts(&self, p: Parser<'_>) -> bool {
        self.is_universal() || self.write(p, None).is_some()
    }

    /// El valor calculado como texto, o `None` si no encaja.
    pub fn compute(&self, p: Parser<'_>, cx: &ComputeContext<'_>) -> Option<String> {
        if self.is_universal() { Some(p.text().to_owned()) } else { self.write(p, Some(cx)) }
    }

    /// Mezcla dos valores ya calculados. `None` si no se puede.
    pub fn blend(&self, from: &str, to: &str, blend: Blend) -> Option<String> {
        with_parser(from, |from| {
            with_parser(to, |to| {
                self.0.iter().find_map(|(component, multiplier)| {
                    let (mut from, mut to) = (*from, *to);
                    let mut out = vec![component.blend(&mut from, &mut to, blend)?];
                    // Las dos listas tienen que ser igual de largas.
                    while !(from.is_done() && to.is_done()) {
                        match multiplier {
                            Multiplier::Once => return None,
                            Multiplier::Spaces => {}
                            Multiplier::Commas => (from.comma() && to.comma()).then_some(())?,
                        }
                        out.push(component.blend(&mut from, &mut to, blend)?);
                    }
                    Some(out.join(multiplier.separator()))
                })
            })
        })
    }

    fn write(&self, p: Parser<'_>, cx: Option<&ComputeContext<'_>>) -> Option<String> {
        self.0.iter().find_map(|(component, multiplier)| {
            let mut p = p;
            let mut out = vec![component.write(&mut p, cx)?];
            while !p.is_done() {
                match multiplier {
                    Multiplier::Once => return None,
                    Multiplier::Spaces => {}
                    Multiplier::Commas => p.comma().then_some(())?,
                }
                out.push(component.write(&mut p, cx)?);
            }
            Some(out.join(multiplier.separator()))
        })
    }
}

impl Component {
    /// Lee un valor y lo vuelve a escribir, calculado si hay contexto.
    fn write(&self, p: &mut Parser<'_>, cx: Option<&ComputeContext<'_>>) -> Option<String> {
        let kind = match self {
            Component::Type(kind) => *kind,
            Component::Ident(word) => return (p.ident()? == word).then(|| word.clone()),
        };
        match kind {
            DataType::Length => write::<Length>(p, cx),
            DataType::Number => write::<Number>(p, cx),
            DataType::Percentage => write::<Percentage>(p, cx),
            DataType::LengthPercentage => write::<LengthPercentage>(p, cx),
            DataType::Color => write::<SpecifiedColor>(p, cx),
            DataType::Image => write::<Image<Specified>>(p, cx),
            DataType::Url => write::<SpecifiedUrl>(p, cx),
            DataType::Integer => write::<Integer>(p, cx),
            DataType::Angle => write::<Angle>(p, cx),
            DataType::Time => write::<Time>(p, cx),
            DataType::Resolution => write::<Resolution>(p, cx),
            DataType::TransformFunction => write::<TransformFunction<Specified>>(p, cx),
            DataType::CustomIdent => write::<CustomIdent>(p, cx),
            DataType::Text => {
                let mut out = String::new();
                crate::values::serialize_string(&mut out, p.string()?);
                Some(out)
            }
            DataType::TransformList => {
                let functions = p.sequence(|p| write::<TransformFunction<Specified>>(p, cx))?;
                Some(functions.join(" "))
            }
        }
    }

    /// Lee un valor de cada lado y escribe la mezcla.
    fn blend(&self, from: &mut Parser<'_>, to: &mut Parser<'_>, blend: Blend) -> Option<String> {
        let Component::Type(kind) = self else { return None };
        match kind {
            DataType::Length => mix::<Length>(from, to, blend),
            DataType::Number => mix::<Number>(from, to, blend),
            DataType::Percentage => mix::<Percentage>(from, to, blend),
            DataType::LengthPercentage => mix::<LengthPercentage>(from, to, blend),
            DataType::Color => mix::<SpecifiedColor>(from, to, blend),
            DataType::Integer => mix::<Integer>(from, to, blend),
            DataType::Angle => mix::<Angle>(from, to, blend),
            DataType::Time => mix::<Time>(from, to, blend),
            DataType::Resolution => mix::<Resolution>(from, to, blend),
            DataType::TransformList | DataType::TransformFunction => mix::<Transform<Specified>>(from, to, blend),
            DataType::Image | DataType::Url | DataType::CustomIdent | DataType::Text => None,
        }
    }
}

fn mix<T>(from: &mut Parser<'_>, to: &mut Parser<'_>, blend: Blend) -> Option<String>
where
    T: Parse + ToComputed<Computed: ToCss + Animate>,
{
    let read = |p: &mut Parser<'_>| {
        let value = T::parse(p, &ParseContext::default())?;
        Some(with_absolute_context(|cx| value.to_computed(cx)))
    };
    let (from, to) = (read(from)?, read(to)?);
    from.animate(&to, blend).map(|value| value.to_css_string())
}

fn write<T>(p: &mut Parser<'_>, cx: Option<&ComputeContext<'_>>) -> Option<String>
where
    T: Parse + ToCss + ToComputed<Computed: ToCss>,
{
    let value = T::parse(p, &ParseContext::default())?;
    Some(match cx {
        Some(cx) => value.to_computed(cx).to_css_string(),
        None => value.to_css_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definiciones() {
        for text in ["*", "<length>", "<length> | auto", "<color>#", " a+ |b ", "<transform-list>", "<string>+"] {
            assert!(Syntax::parse(text).is_some(), "{text}");
        }
        for text in ["", "<nada>", "<length", "a b", "a |", "<transform-list>+", "inherit", "* | a", "<length>+#"] {
            assert!(Syntax::parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn valores_que_encajan() {
        let accepts = |syntax: &str, value: &str| {
            let syntax = Syntax::parse(syntax).unwrap();
            with_parser(value, |p| syntax.accepts(*p))
        };
        assert!(accepts("<length> | auto", "auto"));
        assert!(accepts("<length> | auto", " 3em "));
        assert!(!accepts("<length> | auto", "AUTO"));
        assert!(!accepts("<length>", "3em 4em"));
        assert!(accepts("<length>+", "3em 4em"));
        assert!(!accepts("<length>#", "3em 4em"));
        assert!(accepts("<length>#", "3em,4em"));
        assert!(accepts("*", "lo que sea [1]"));
        assert!(!accepts("<integer>", "1.5"));
    }
}
