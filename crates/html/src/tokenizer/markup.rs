//! Lo que empieza por `<!` y por `<?`: comentarios, `<!DOCTYPE>`, CDATA e instrucciones de proceso.

use super::{Progress, Sink, State, Tokenizer, is_space};

/// Por dónde va un comentario. Los estados que en la norma solo sirven para avisar de un `<!--` anidado no hacen falta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommentState {
    /// Justo después de `<!--`.
    Start,
    /// `<!---`.
    StartDash,
    Body,
    /// `-` que quizá empiece el final.
    EndDash,
    /// `--`.
    End,
    /// `--!`.
    EndBang,
}

/// Un `<!DOCTYPE>` tal como se ha leído. Que falte un identificador no es lo mismo que que esté vacío.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DoctypeToken {
    pub name: Option<String>,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
    /// Está tan mal escrito que el documento va en modo quirks diga lo que diga.
    pub force_quirks: bool,
}

impl Tokenizer {
    /// `rest` empieza por `<!`.
    pub(super) fn markup_declaration(&mut self, rest: &str, last: bool, sink: &impl Sink) -> Progress {
        const CDATA: &str = "<![CDATA[";
        const DOCTYPE: &str = "<!DOCTYPE";
        let starts = |wanted: &str| rest.get(..wanted.len()).is_some_and(|text| text.eq_ignore_ascii_case(wanted));
        let may_start = |wanted: &str| {
            !last
                && rest.len() < wanted.len()
                && wanted.get(..rest.len()).is_some_and(|text| text.eq_ignore_ascii_case(rest))
        };
        if rest.starts_with("<!--") {
            self.begin_buffer(State::Comment(CommentState::Start), 4)
        } else if starts(DOCTYPE) {
            self.begin_buffer(State::Doctype, DOCTYPE.len())
        } else if rest.starts_with(CDATA) && sink.allows_cdata() {
            self.begin_buffer(State::Cdata, CDATA.len())
        } else if may_start("<!--") || may_start(DOCTYPE) || (!last && CDATA.starts_with(rest)) {
            Progress::Short
        } else {
            self.begin_buffer(State::BogusComment, 2)
        }
    }

    pub(super) fn comment(&mut self, rest: &str, state: CommentState, sink: &mut impl Sink) -> Progress {
        use CommentState::{Body, End, EndBang, EndDash, Start, StartDash};
        let first = rest.as_bytes()[0];
        // Lo que se había leído como posible final y no lo era.
        let (next, pending) = match (state, first) {
            (Start, b'-') => (StartDash, ""),
            (StartDash | EndDash, b'-') => (End, ""),
            (Start | StartDash | End | EndBang, b'>') => {
                self.state = State::Data;
                sink.comment(&self.buffer);
                return Progress::Taken(1);
            }
            (End, b'!') => (EndBang, ""),
            (End, b'-') => (End, "-"),
            (EndBang, b'-') => (EndDash, "--!"),
            (Body, b'-') => (EndDash, ""),
            (Body, _) => {
                let end = rest.find('-').unwrap_or(rest.len());
                push_without_nulls(&mut self.buffer, &rest[..end]);
                return Progress::Taken(end);
            }
            (Start, _) => (Body, ""),
            (StartDash | EndDash, _) => (Body, "-"),
            (End, _) => (Body, "--"),
            (EndBang, _) => (Body, "--!"),
        };
        self.buffer.push_str(pending);
        self.state = State::Comment(next);
        // En el cuerpo se vuelve a mirar el mismo carácter.
        Progress::Taken(usize::from(next != Body))
    }

    /// Acumula hasta `>` lo que solo se puede interpretar entero.
    pub(super) fn until_gt(&mut self, rest: &str, sink: &mut impl Sink) -> Progress {
        let end = rest.find('>');
        push_without_nulls(&mut self.buffer, &rest[..end.unwrap_or(rest.len())]);
        if end.is_some() {
            self.finish_buffer(sink, false);
            self.state = State::Data;
        }
        Progress::Taken(end.map_or(rest.len(), |end| end + 1))
    }

    /// `is_eof`: el archivo se ha acabado sin el `>`.
    pub(super) fn finish_buffer(&mut self, sink: &mut impl Sink, is_eof: bool) {
        match self.state {
            State::Doctype => sink.doctype(parse_doctype(&self.buffer, is_eof)),
            State::Instruction => match parse_instruction(&self.buffer, is_eof) {
                Instruction::Valid(target, data) => sink.instruction(target, data),
                Instruction::Bogus => sink.comment(&format!("?{}", self.buffer)),
                Instruction::Dropped => {}
            },
            _ => sink.comment(&self.buffer),
        }
    }

    pub(super) fn cdata(&mut self, rest: &str, last: bool, sink: &mut impl Sink) -> Progress {
        let (end, taken) = match rest.find("]]>") {
            Some(end) => (end, end + 3),
            None if last => (rest.len(), rest.len()),
            // Los últimos `]` podrían ser el principio del final.
            None => {
                let end = rest.trim_end_matches(']').len().max(rest.len().saturating_sub(2));
                (end, end)
            }
        };
        if taken == 0 {
            return Progress::Short;
        }
        for (i, piece) in rest[..end].split('\0').enumerate() {
            if i > 0 {
                sink.null();
            }
            if !piece.is_empty() {
                sink.text(piece);
            }
        }
        if taken > end {
            self.state = State::Data;
        }
        Progress::Taken(taken)
    }
}

pub(super) fn push_without_nulls(out: &mut String, text: &str) {
    if text.contains('\0') {
        out.push_str(&text.replace('\0', "\u{fffd}"));
    } else {
        out.push_str(text);
    }
}

/// Lee un `<!DOCTYPE>`. En todos sus estados un `>` lo termina, incluso entre comillas, así que se puede leer entero de una vez.
fn parse_doctype(text: &str, is_eof: bool) -> DoctypeToken {
    let mut token = DoctypeToken { force_quirks: is_eof, ..DoctypeToken::default() };
    let skip = |text: &'_ str| -> usize { text.bytes().take_while(|&b| is_space(b)).count() };
    let text = &text[skip(text)..];
    let end = text.bytes().position(is_space).unwrap_or(text.len());
    if end == 0 {
        token.force_quirks = true;
        return token;
    }
    token.name = Some(text[..end].to_ascii_lowercase());
    let mut rest = &text[end + skip(&text[end..])..];
    if rest.is_empty() {
        return token;
    }
    // Identificador entre comillas. Si no se cierra, vale lo que haya, pero en modo quirks.
    let quoted = |rest: &mut &str, force_quirks: &mut bool| -> Option<String> {
        let trimmed = &rest[skip(rest)..];
        let quote = trimmed.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let body = &trimmed[1..];
        let end = body.find(quote);
        *force_quirks |= end.is_none();
        *rest = end.map_or("", |end| &body[end + 1..]);
        Some(body[..end.unwrap_or(body.len())].to_owned())
    };
    let keyword = rest.get(..6).unwrap_or_default().to_ascii_lowercase();
    let mut is_broken = false;
    match &*keyword {
        "public" => {
            rest = &rest[6..];
            token.public_id = quoted(&mut rest, &mut is_broken);
            if token.public_id.is_some() && !is_broken {
                token.system_id = quoted(&mut rest, &mut is_broken);
                // El identificador de sistema se puede omitir, pero no cambiarlo por otra cosa.
                is_broken |= token.system_id.is_none() && !rest[skip(rest)..].is_empty();
            }
            is_broken |= token.public_id.is_none();
        }
        "system" => {
            rest = &rest[6..];
            token.system_id = quoted(&mut rest, &mut is_broken);
            is_broken |= token.system_id.is_none();
        }
        _ => is_broken = true,
    }
    // Con los dos identificadores ya leídos, lo que venga detrás no importa: ni siquiera que el archivo se acabe ahí.
    let is_complete = token.system_id.is_some() && !rest[skip(rest)..].is_empty();
    token.force_quirks = is_broken || (is_eof && !is_complete);
    token
}

enum Instruction<'a> {
    Valid(&'a str, &'a str),
    /// Se queda en comentario, que es lo que era antes cualquier `<?`.
    Bogus,
    /// Nada: el archivo se ha acabado a la mitad.
    Dropped,
}

/// Lee lo que sigue a `<?`. HTML reconoce instrucciones de proceso desde 2026: hasta entonces eran comentarios, y lo siguen siendo las que no
/// empiezan por un nombre y las que ponía XML (`<?xml …?>`).
fn parse_instruction(text: &str, is_eof: bool) -> Instruction<'_> {
    let is_name = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    let end = text.bytes().position(|b| !is_name(b)).unwrap_or(text.len());
    let (target, rest) = text.split_at(end);
    let starts_well = target.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let ends_well = rest.is_empty() || rest.starts_with('?') || is_space(rest.as_bytes()[0]);
    if is_eof && rest.is_empty() && (text.is_empty() || starts_well) {
        return Instruction::Dropped;
    }
    let is_xml = target.eq_ignore_ascii_case("xml") || target.eq_ignore_ascii_case("xml-stylesheet");
    if !starts_well || !ends_well || is_xml {
        return Instruction::Bogus;
    }
    if is_eof {
        return Instruction::Dropped;
    }
    let data = rest.trim_start_matches(|c: char| c.is_ascii() && is_space(c as u8));
    Instruction::Valid(target, data.strip_suffix('?').unwrap_or(data))
}
