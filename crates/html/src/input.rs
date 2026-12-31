//! El texto que falta por analizar, con puntos de inserción para `document.write`.

use std::collections::VecDeque;

/// Un trozo de entrada, con los saltos de línea ya convertidos en `\n`.
#[derive(Debug, Default)]
struct Chunk {
    text: String,
    /// Lo leído hasta ahora.
    at: usize,
    /// El original empezaba por `\n`. Si lo anterior acababa en `\r`, los dos juntos son un solo salto.
    starts_with_lf: bool,
    /// El original acababa en `\r`.
    ends_with_cr: bool,
}

impl Chunk {
    fn new(text: String) -> Chunk {
        let (starts_with_lf, ends_with_cr) = (text.starts_with('\n'), text.ends_with('\r'));
        let text = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text };
        Chunk { text, at: 0, starts_with_lf, ends_with_cr }
    }

    fn unread(&self) -> &str {
        &self.text[self.at..]
    }

    /// Antepone `prefix` a lo que queda por leer. Si cabe en lo ya leído lo escribe encima: así continuar un documento de varios megas
    /// detrás de una etiqueta a medio escribir no lo mueve entero.
    fn prepend(&mut self, prefix: &str) {
        let start = self.text.floor_char_boundary(self.at.saturating_sub(prefix.len()));
        let padding = (self.at - start).saturating_sub(prefix.len());
        self.text.replace_range(start..self.at, &format!("{:padding$}{prefix}", ""));
        self.at = start + padding;
    }
}

/// Cola de trozos.
///
/// Mientras se ejecuta un guion, lo que queda del documento se aparta y solo se lee lo que el guion escribe. Como lo escrito puede traer
/// a su vez guiones que escriban, los puntos de inserción se apilan.
#[derive(Debug, Default)]
pub(crate) struct Input {
    /// Lo que se está leyendo.
    current: Chunk,
    /// Lo que viene detrás, hasta el punto de inserción más interno.
    queue: VecDeque<Chunk>,
    /// Lo que hay más allá de cada punto de inserción abierto. El último es el más interno.
    aside: Vec<VecDeque<Chunk>>,
    /// Ya no llegará más texto del documento.
    closed: bool,
}

impl Input {
    /// Añade texto al final del documento, detrás de todo lo demás.
    pub fn push(&mut self, text: String) {
        if !text.is_empty() {
            self.aside.first_mut().unwrap_or(&mut self.queue).push_back(Chunk::new(text));
        }
    }

    /// Añade texto en el punto de inserción: detrás de lo que ya se haya escrito en él.
    pub fn insert(&mut self, text: String) {
        if !text.is_empty() {
            self.queue.push_back(Chunk::new(text));
        }
    }

    /// Avisa de que no habrá más [`Input::push`].
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Aparta lo que queda y abre un punto de inserción.
    pub fn open_insertion_point(&mut self) {
        let mut rest = std::mem::take(&mut self.queue);
        if !self.current.unread().is_empty() {
            rest.push_front(std::mem::take(&mut self.current));
        }
        self.aside.push(rest);
    }

    /// Cierra el último punto de inserción: detrás de lo escrito vuelve a venir lo que se apartó.
    pub fn close_insertion_point(&mut self) {
        self.queue.extend(self.aside.pop().unwrap_or_default());
    }

    /// Lo que se puede leer sin cambiar de trozo. Vacío si el actual se ha acabado.
    pub fn rest(&self) -> &str {
        self.current.unread()
    }

    /// Da por leídos `n` bytes de [`Input::rest`].
    pub fn advance(&mut self, n: usize) {
        self.current.at += n;
    }

    /// Añade a [`Input::rest`] el trozo siguiente. Dice si había alguno antes del punto de inserción.
    pub fn extend(&mut self) -> bool {
        let Some(mut next) = self.queue.pop_front() else { return false };
        if self.current.ends_with_cr && next.starts_with_lf {
            next.at = 1;
        }
        next.prepend(self.current.unread());
        next.starts_with_lf = false;
        self.current = next;
        true
    }

    /// Si [`Input::rest`] es lo último que habrá.
    pub fn is_last(&self) -> bool {
        self.closed && self.queue.is_empty() && self.aside.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lee lo que se puede leer sin pasar del punto de inserción.
    fn drain(input: &mut Input) -> String {
        let mut out = String::new();
        loop {
            out.push_str(input.rest());
            input.advance(input.rest().len());
            if !input.extend() {
                return out;
            }
        }
    }

    #[test]
    fn los_saltos_de_linea_se_normalizan_aunque_esten_partidos() {
        for (pieces, expected) in [
            (vec!["a\r\nb\rc\nd"], "a\nb\nc\nd"),
            (vec!["a\r", "\nb"], "a\nb"),
            (vec!["a\r", "", "\nb"], "a\nb"),
            (vec!["a\r", "\n", "\nb"], "a\n\nb"),
            (vec!["a\r", "\r\nb"], "a\n\nb"),
            (vec!["a\n", "\nb"], "a\n\nb"),
            (vec!["\r", "\r", "\n", "\r"], "\n\n\n"),
        ] {
            let mut input = Input::default();
            pieces.iter().for_each(|piece| input.push((*piece).to_owned()));
            assert_eq!(drain(&mut input), expected, "{pieces:?}");
        }
    }

    #[test]
    fn lo_escrito_va_en_el_punto_de_insercion() {
        let mut input = Input::default();
        input.push("0123".into());
        input.extend();
        input.advance(2);
        input.open_insertion_point();
        assert_eq!(drain(&mut input), "");
        input.insert("ab".into());
        input.push("45".into());
        input.insert("cd".into());
        input.extend();
        input.advance(1);
        // Un guion dentro de lo escrito por otro.
        input.open_insertion_point();
        input.insert("X".into());
        assert_eq!(drain(&mut input), "X");
        input.close_insertion_point();
        assert_eq!(drain(&mut input), "bcd");
        input.close_insertion_point();
        input.close();
        assert!(!input.is_last());
        assert_eq!(drain(&mut input), "2345");
        assert!(input.is_last());
    }

    #[test]
    fn lo_que_queda_a_medias_se_junta_con_lo_siguiente() {
        for consumed in 0..=9 {
            let mut input = Input::default();
            input.push("ñañaña fin".into());
            input.extend();
            let at = input.rest().floor_char_boundary(consumed);
            let tail = input.rest()[at..].to_owned();
            input.advance(at);
            input.open_insertion_point();
            input.insert("<p t='é".into());
            input.extend();
            input.advance(1);
            input.close_insertion_point();
            assert!(input.extend());
            assert_eq!(input.rest(), format!("p t='é{tail}"));
        }
    }

    #[test]
    fn un_salto_partido_por_un_punto_de_insercion() {
        let mut input = Input::default();
        input.push("a\r".into());
        assert_eq!(drain(&mut input), "a\n");
        input.open_insertion_point();
        input.insert("\nb\r".into());
        assert_eq!(drain(&mut input), "b\n");
        input.close_insertion_point();
        input.push("\nc".into());
        assert_eq!(drain(&mut input), "c");
    }
}
