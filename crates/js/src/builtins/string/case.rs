//! Lo que cambia los caracteres de un texto según las tablas de Unicode: mayúsculas, minúsculas y formas normales.

use faro_unicode::{CaseLanguage, Form};

use super::receiver;
use crate::builtins::locale;
use crate::string::{StrView, StringBuilder};
use crate::{Args, Context, JsResult, JsString, Value};

/// `toLowerCase` y `toUpperCase`.
pub(super) fn convert(ctx: &mut Context, this: &Value, method: &str, upper: bool) -> JsResult {
    let text = receiver(ctx, this, method)?;
    finish(ctx, text, upper, CaseLanguage::Other)
}

/// `toLocaleLowerCase` y `toLocaleUpperCase`: hay idiomas con reglas propias, como el turco, que distingue la `i` con punto de la `ı`.
pub(super) fn convert_in_language(ctx: &mut Context, this: &Value, args: &[Value], upper: bool) -> JsResult {
    let text = receiver(ctx, this, if upper { "toLocaleUpperCase" } else { "toLocaleLowerCase" })?;
    let tag = locale::first_language(ctx, args.arg(0))?;
    finish(ctx, text, upper, CaseLanguage::from_tag(&tag))
}

fn finish(ctx: &mut Context, text: JsString, upper: bool, language: CaseLanguage) -> JsResult {
    let is_plain = matches!(language, CaseLanguage::Other | CaseLanguage::Dutch);
    if is_plain && let Some(ascii) = text.view().as_ascii() {
        let has_changes = ascii.bytes().any(|b| if upper { b.is_ascii_lowercase() } else { b.is_ascii_uppercase() });
        if !has_changes {
            return Ok(Value::String(text));
        }
        let converted = if upper { ascii.to_ascii_uppercase() } else { ascii.to_ascii_lowercase() };
        return Ok(Value::String(JsString::from_latin1(converted.as_bytes())));
    }
    ctx.finish_string(change(text.view(), upper, language)).map(Value::String)
}

/// Sin idioma se usa la biblioteca de Rust, que aplica las mismas reglas de Unicode que JavaScript, también la de la sigma final.
fn change(text: StrView<'_>, upper: bool, language: CaseLanguage) -> StringBuilder {
    // Lo de alrededor influye: no se puede cortar en ningún otro sitio.
    by_pieces(
        text,
        |_| false,
        |piece| match (language, upper) {
            (CaseLanguage::Other | CaseLanguage::Dutch, true) => piece.to_uppercase(),
            (CaseLanguage::Other | CaseLanguage::Dutch, false) => piece.to_lowercase(),
            (_, true) => faro_unicode::uppercase(piece, language),
            (_, false) => faro_unicode::lowercase(piece, language),
        },
    )
}

/// Convierte por trozos sin sustitutos sueltos, que ni cambian ni influyen en sus vecinos. Un trozo largo se corta también delante de los
/// caracteres que diga `can_cut`: así, el que crece mucho se detiene al pasarse del máximo y no después de haberlo escrito entero.
fn by_pieces(text: StrView<'_>, can_cut: fn(char) -> bool, change: impl Fn(&str) -> String) -> StringBuilder {
    const LONG: usize = 1 << 16;
    let mut out = StringBuilder::with_capacity(text.len());
    let mut piece = String::new();
    let flush = |piece: &mut String, out: &mut StringBuilder| {
        out.push_str(&change(piece));
        piece.clear();
    };
    for point in text.code_points() {
        match char::from_u32(point) {
            Some(c) => {
                if piece.len() >= LONG && can_cut(c) {
                    flush(&mut piece, &mut out);
                    if out.is_full() {
                        return out;
                    }
                }
                piece.push(c);
            }
            None => {
                flush(&mut piece, &mut out);
                out.push_code_point(point);
            }
        }
    }
    flush(&mut piece, &mut out);
    out
}

/// `String.prototype.normalize`
pub(super) fn normalize(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let text = receiver(ctx, this, "normalize")?;
    let form = match args.arg(0) {
        Value::Undefined => Some(Form::Nfc),
        value => match value.to_js_string(ctx)?.to_std_string().as_str() {
            "NFC" => Some(Form::Nfc),
            "NFD" => Some(Form::Nfd),
            "NFKC" => Some(Form::Nfkc),
            "NFKD" => Some(Form::Nfkd),
            _ => None,
        },
    };
    let Some(form) = form else {
        return Err(ctx.range_error("The normalization form should be one of NFC, NFD, NFKC, NFKD."));
    };
    if text.view().as_ascii().is_some() {
        return Ok(Value::String(text));
    }
    ctx.finish_string(normalized(text.view(), form)).map(Value::String)
}

fn normalized(text: StrView<'_>, form: Form) -> StringBuilder {
    // Ninguno de estos se une al anterior, y entre ellos están los que más crecen: `ﷺ` pasa a ser dieciocho caracteres.
    let can_cut = |c: char| {
        c.is_ascii() || matches!(c, '\u{3300}'..='\u{33ff}' | '\u{4e00}'..='\u{9fff}' | '\u{fb50}'..='\u{fdff}')
    };
    by_pieces(text, can_cut, |piece| faro_unicode::normalize(piece, form))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both(text: &str) -> (String, String) {
        let convert = |upper| {
            let changed = change(JsString::new(text).view(), upper, CaseLanguage::Other);
            changed.finish().unwrap().to_std_string()
        };
        (convert(false), convert(true))
    }

    #[test]
    fn casos_que_cambian_de_longitud() {
        assert_eq!(both("Straße ŉ ﬃ"), ("straße ŉ ﬃ".into(), "STRASSE ʼN FFI".into()));
        assert_eq!(both("ΑΣ ΣΑ Σ"), ("ας σα σ".into(), "ΑΣ ΣΑ Σ".into()));
        assert_eq!(both("İ").0, "i\u{307}");
    }

    #[test]
    fn un_sustituto_suelto_corta_la_palabra() {
        let text = JsString::from_utf16(&[0x391, 0x3a3, 0xd800, 0x391]);
        let lower = change(text.view(), false, CaseLanguage::Other);
        assert_eq!(lower.finish().unwrap().to_vec(), [0x3b1, 0x3c2, 0xd800, 0x3b1]);
    }

    #[test]
    fn normalizar_por_trozos_da_lo_mismo_que_de_una_vez() {
        let text = "e\u{301}\u{fdfa}한ñ a\u{323}\u{307}㌀ﬁ中".repeat(9000);
        for form in [Form::Nfc, Form::Nfd, Form::Nfkc, Form::Nfkd] {
            let pieces = normalized(JsString::new(&text).view(), form).finish().unwrap().to_std_string();
            assert!(pieces == faro_unicode::normalize(&text, form), "{form:?}");
        }
    }
}
