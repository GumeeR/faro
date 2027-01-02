//! Los textos que da la página una y otra vez: cómo se llama un elemento y de qué espacio de nombres es.
//!
//! Una página pregunta cientos de miles de veces por unas pocas decenas de palabras, y hacer cada vez una cadena nueva costaba más que buscarlas. Además,
//! comparar con una cadena que ya se ha comparado antes es mirar si es la misma.

use std::cell::RefCell;

use faro_js::{JsString, StrView};

/// Cuántas se recuerdan. Cada una tiene un solo sitio, así que no crece.
const COUNT: usize = 256;

/// Lo más largo que se recuerda.
const MAX_LENGTH: usize = 64;

pub(super) struct Words(Box<[RefCell<Option<JsString>>]>);

impl Default for Words {
    fn default() -> Words {
        Words((0..COUNT).map(|_| RefCell::default()).collect())
    }
}

impl Words {
    /// Un texto como cadena de JavaScript.
    pub fn get(&self, text: &str) -> JsString {
        self.find(text, 0, |byte| byte, || JsString::new(text))
    }

    /// En mayúsculas.
    pub fn upper(&self, text: &str) -> JsString {
        self.find(text, COUNT / 2, |byte| byte.to_ascii_uppercase(), || JsString::new(&text.to_ascii_uppercase()))
    }

    /// El sitio sale de dónde está guardado el texto, que para un mismo nombre es siempre el mismo. Lo que haya ahí puede ser otra cosa, así que se compara.
    fn find(&self, text: &str, shift: usize, map: fn(u8) -> u8, make: impl FnOnce() -> JsString) -> JsString {
        if text.len() > MAX_LENGTH {
            return make();
        }
        let address = text.as_ptr() as usize;
        let mut slot = self.0[((address ^ (address >> 8)) + text.len() + shift) % COUNT].borrow_mut();
        if let Some(word) = &*slot
            && let StrView::Latin1(known) = word.view()
            && known.len() == text.len()
            && known.iter().zip(text.as_bytes()).all(|(known, byte)| *known == map(*byte) && byte.is_ascii())
        {
            return word.clone();
        }
        let word = make();
        *slot = Some(word.clone());
        word
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn da_siempre_el_texto_que_se_le_pide() {
        let words = Words::default();
        // Muchos más de los que caben, y los mismos sitios de la memoria con otra cosa dentro.
        for round in 0..3 {
            let mut all: Vec<String> = (0..600).map(|n| format!("x-{}-{n}", "abcé".repeat(n % 9))).collect();
            for text in &mut all {
                assert_eq!(words.get(text).to_std_string(), *text, "vuelta {round}");
                assert_eq!(words.upper(text).to_std_string(), text.to_ascii_uppercase());
                text.replace_range(..1, "y");
                assert_eq!(words.get(text).to_std_string(), *text);
                assert_eq!(words.upper(text).to_std_string(), text.to_ascii_uppercase());
            }
        }
    }

    #[test]
    fn un_mismo_nombre_es_la_misma_cadena() {
        let words = Words::default();
        let text = "article";
        let (a, b) = (words.get(text), words.get(text));
        let StrView::Latin1(a) = a.view() else { unreachable!() };
        let StrView::Latin1(b) = b.view() else { unreachable!() };
        assert!(std::ptr::eq(a, b) && words.upper(text) == "ARTICLE");
    }
}
