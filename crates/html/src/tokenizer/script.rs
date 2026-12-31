//! El contenido de `<script>`.
//!
//! Los guiones antiguos se escondían de los navegadores que no los conocían metiéndolos en un comentario: `<script><!-- … --></script>`.
//! De ahí que, dentro de `<!--`, un `<script>` abra un nivel más cuyo `</script>` no cierra el de fuera.

use super::{Matched, Progress, Sink, Tokenizer, matches_name, text_run};

/// Hasta qué punto está escondido lo que se lee.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Escape {
    #[default]
    None,
    /// Dentro de `<!--`. Lleva cuántos guiones seguidos se acaban de leer, hasta dos.
    Comment(u8),
    /// Dentro de `<!-- <script>`.
    Script(u8),
}

impl Tokenizer {
    pub(super) fn script_data(&mut self, rest: &str, last: bool, sink: &mut impl Sink) -> Progress {
        let bytes = rest.as_bytes();
        let (dashes, is_double) = match self.script {
            Escape::None => return self.plain_script(rest, last, sink),
            Escape::Comment(dashes) => (dashes, false),
            Escape::Script(dashes) => (dashes, true),
        };
        let with_dashes = |n| if is_double { Escape::Script(n) } else { Escape::Comment(n) };
        match bytes[0] {
            b'-' => self.script = with_dashes((dashes + 1).min(2)),
            b'>' if dashes == 2 => self.script = Escape::None,
            b'<' => {
                if !is_double {
                    match self.matches_raw_end(rest, last) {
                        Matched::Yes(_) => return self.begin_tag(true, 2),
                        Matched::Unknown => return Progress::Short,
                        Matched::No => {}
                    }
                }
                self.script = with_dashes(0);
                match matches_name(rest, if is_double { "</" } else { "<" }, "script", last) {
                    Matched::Unknown => return Progress::Short,
                    Matched::No => {}
                    Matched::Yes(n) => {
                        self.script = if is_double { Escape::Comment(0) } else { Escape::Script(0) };
                        sink.text(&rest[..n]);
                        return Progress::Taken(n);
                    }
                }
            }
            _ => {
                self.script = with_dashes(0);
                return Progress::Taken(text_run(rest, |b| matches!(b, b'-' | b'<'), sink));
            }
        }
        sink.text(&rest[..1]);
        Progress::Taken(1)
    }

    fn plain_script(&mut self, rest: &str, last: bool, sink: &mut impl Sink) -> Progress {
        let taken = text_run(rest, |b| b == b'<', sink);
        if taken > 0 {
            return Progress::Taken(taken);
        }
        const OPEN: &str = "<!--";
        if rest.starts_with(OPEN) {
            // Estos dos guiones ya cuentan: en `<!-->` se acaba todo.
            self.script = Escape::Comment(2);
            sink.text(OPEN);
            return Progress::Taken(OPEN.len());
        }
        match self.matches_raw_end(rest, last) {
            Matched::Yes(_) => return self.begin_tag(true, 2),
            Matched::Unknown => return Progress::Short,
            Matched::No if !last && OPEN.starts_with(rest) => return Progress::Short,
            Matched::No => {}
        }
        sink.text("<");
        Progress::Taken(1)
    }
}
