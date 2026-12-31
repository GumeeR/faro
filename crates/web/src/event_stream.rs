//! El formato `text/event-stream` (HTML §9.2.6): líneas `campo: valor`, y una vacía al final de cada suceso.

/// Un suceso entero.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Dispatch {
    /// `message` si no dice otra cosa.
    pub kind: String,
    pub data: String,
    /// El último identificador que ha dado el servidor, que se queda para los siguientes.
    pub id: String,
}

/// Lo que puede ocupar un suceso. El que manda más no quiere avisar de nada: quiere llenar la memoria.
const MAX_EVENT: usize = 32 << 20;

/// Lee un flujo a trozos, partidos por donde sea.
#[derive(Default)]
pub(crate) struct Reader {
    /// La línea que está llegando.
    line: Vec<u8>,
    /// Lo último ha sido un retorno de carro: un salto de línea detrás es del mismo final.
    after_return: bool,
    has_started: bool,
    kind: String,
    data: String,
    id: String,
    /// Los milisegundos que hay que esperar antes de volver a conectar, si lo ha dicho.
    pub retry: Option<u64>,
}

impl Reader {
    /// Con el identificador que ya se tenía de la conexión anterior.
    pub fn new(id: String) -> Reader {
        Reader { id, ..Reader::default() }
    }

    /// Lee un trozo y añade a `out` los sucesos que se completen. Falso si uno es demasiado grande: no hay que seguir.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<Dispatch>) -> bool {
        let mut rest = bytes;
        if self.after_return && !rest.is_empty() {
            self.after_return = false;
            rest = rest.strip_prefix(b"\n").unwrap_or(rest);
        }
        while let Some(end) = rest.iter().position(|b| matches!(b, b'\n' | b'\r')) {
            self.line.extend_from_slice(&rest[..end]);
            let is_return = rest[end] == b'\r';
            rest = &rest[end + 1..];
            if is_return {
                match rest {
                    [] => self.after_return = true,
                    [b'\n', tail @ ..] => rest = tail,
                    _ => {}
                }
            }
            let line = std::mem::take(&mut self.line);
            self.finish_line(&line, out);
            if self.data.len() > MAX_EVENT {
                return false;
            }
        }
        self.line.extend_from_slice(rest);
        self.line.len() <= MAX_EVENT
    }

    fn finish_line(&mut self, line: &[u8], out: &mut Vec<Dispatch>) {
        let mut line = line;
        if !std::mem::replace(&mut self.has_started, true) {
            line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
        }
        if line.is_empty() {
            let (kind, mut data) = (std::mem::take(&mut self.kind), std::mem::take(&mut self.data));
            if data.pop().is_some() {
                let kind = if kind.is_empty() { "message".to_owned() } else { kind };
                out.push(Dispatch { kind, data, id: self.id.clone() });
            }
            return;
        }
        let (field, value) = match line.iter().position(|b| *b == b':') {
            // Un comentario: suele servir para que la conexión no parezca muerta.
            Some(0) => return,
            Some(at) => (&line[..at], line[at + 1..].strip_prefix(b" ").unwrap_or(&line[at + 1..])),
            None => (line, &line[line.len()..]),
        };
        let value = String::from_utf8_lossy(value);
        match field {
            b"event" => self.kind = value.into_owned(),
            b"data" => {
                self.data.push_str(&value);
                self.data.push('\n');
            }
            b"id" if !value.contains('\0') => self.id = value.into_owned(),
            b"retry" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                self.retry = value.parse().ok();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que sale, con el flujo partido en trozos de ese tamaño.
    fn read(text: &[u8], size: usize) -> (Vec<String>, Option<u64>) {
        let (mut reader, mut out) = (Reader::new("viejo".into()), Vec::new());
        assert!(text.chunks(size).all(|chunk| reader.push(chunk, &mut out)));
        (out.into_iter().map(|e| format!("{}|{}|{}", e.kind, e.data, e.id)).collect(), reader.retry)
    }

    #[test]
    fn sucesos_partidos_por_cualquier_sitio() {
        let text = "\u{feff}data: año\r\ndata:  dos\r\rid: 7\nevent: otro\ndata\n\n: nada\nid: a\0b\nretry: 1x\nretry: 250\ncosa: x\ndata: sin nombre\n\nevent: vacío\n\nid\ndata:fin\n\ndata: a medias\n";
        let expected = ["message|año\n dos|viejo", "otro||7", "message|sin nombre|7", "message|fin|"];
        for size in 1..text.len() {
            assert_eq!(
                read(text.as_bytes(), size),
                (expected.map(str::to_owned).to_vec(), Some(250)),
                "de {size} en {size}"
            );
        }
    }

    #[test]
    fn entradas_hostiles() {
        assert_eq!(
            read(b"data: \xff\xc3\n\nretry: 99999999999999999999999\n\n", 3),
            (vec!["message|\u{fffd}\u{fffd}|viejo".into()], None)
        );
        let (mut reader, mut out) = (Reader::default(), Vec::new());
        let chunk = vec![b'x'; 1 << 20];
        assert_eq!((0..64).take_while(|_| reader.push(&chunk, &mut out)).count(), 32, "una línea sin fin se corta");
        let (mut reader, chunk) = (Reader::default(), [b"data:".as_slice(), &chunk, b"\n"].concat());
        assert!((0..64).take_while(|_| reader.push(&chunk, &mut out)).count() <= 32, "y un suceso sin fin, también");
        assert!(out.is_empty());
    }
}
