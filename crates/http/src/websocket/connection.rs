//! La conversación, sin sockets: tramas que se juntan en mensajes, señales de vida y el cierre acordado (§5 a §7).

use std::collections::VecDeque;

use crate::error::Error;

const CONTINUATION: u8 = 0;
const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// Códigos de cierre que usa el navegador por su cuenta.
const PROTOCOL_ERROR: u16 = 1002;
const NO_STATUS: u16 = 1005;
const INVALID_TEXT: u16 = 1007;
const TOO_BIG: u16 = 1009;

/// Un mensaje entero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Texto.
    Text(String),
    /// Bytes.
    Binary(Vec<u8>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Message(Message),
    /// Los dos extremos se han despedido. Con 1005, el otro no dijo por qué.
    Closed {
        code: u16,
        reason: String,
    },
    /// El servidor ha incumplido el protocolo. Lo que quede en la salida se lo dice; después hay que cortar.
    Failed(Error),
}

/// Por dónde va la trama que se está leyendo.
#[derive(Debug)]
enum State {
    /// Hacen falta más bytes para saber de qué trama se trata.
    Header,
    /// Contenido de un mensaje: se junta según llega, sin esperar a la trama entera.
    Data {
        left: usize,
        is_last: bool,
    },
    Control {
        opcode: u8,
        length: usize,
    },
}

/// Una conversación ya empezada.
pub(crate) struct Connection {
    state: State,
    input: Vec<u8>,
    output: Vec<u8>,
    events: VecDeque<Event>,
    /// El mensaje a medias y de qué tipo es.
    message: Option<(u8, Vec<u8>)>,
    max_message: usize,
    mask: Box<dyn FnMut() -> [u8; 4] + Send>,
    has_sent_close: bool,
    is_over: bool,
}

/// Códigos que puede llevar un cierre (§7.4). Los demás están reservados o solo se usan dentro del navegador.
pub(crate) fn is_valid_close_code(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

impl Connection {
    /// `mask` da una máscara nueva para cada trama; tiene que ser imprevisible, para que un guion no pueda elegir los bytes exactos que
    /// viajan y engañar a un intermediario.
    pub fn new(max_message: usize, mask: Box<dyn FnMut() -> [u8; 4] + Send>) -> Connection {
        Connection {
            state: State::Header,
            input: Vec::new(),
            output: Vec::new(),
            events: VecDeque::new(),
            message: None,
            max_message,
            mask,
            has_sent_close: false,
            is_over: false,
        }
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output)
    }

    /// Manda un mensaje. Después de despedirse ya no se manda nada.
    pub fn send(&mut self, message: &Message) {
        if self.has_sent_close {
            return;
        }
        match message {
            Message::Text(text) => self.write_frame(TEXT, text.as_bytes()),
            Message::Binary(data) => self.write_frame(BINARY, data),
        }
    }

    /// Empieza a despedirse. El otro tiene que contestar.
    pub fn close(&mut self, code: Option<u16>, reason: &str) {
        if !self.has_sent_close {
            let code = code.map(u16::to_be_bytes);
            let payload = [code.as_ref().map_or(&[][..], |c| c), reason.as_bytes()].concat();
            self.write_frame(CLOSE, &payload[..payload.len().min(125)]);
            self.has_sent_close = true;
        }
    }

    fn write_frame(&mut self, opcode: u8, payload: &[u8]) {
        self.output.push(0x80 | opcode);
        match payload.len() {
            length @ 0..126 => self.output.push(0x80 | length as u8),
            length @ 126..0x1_0000 => {
                self.output.push(0x80 | 126);
                self.output.extend_from_slice(&(length as u16).to_be_bytes());
            }
            length => {
                self.output.push(0x80 | 127);
                self.output.extend_from_slice(&(length as u64).to_be_bytes());
            }
        }
        let mask = (self.mask)();
        self.output.extend_from_slice(&mask);
        self.output.extend(payload.iter().zip(mask.iter().cycle()).map(|(byte, mask)| byte ^ mask));
    }

    pub fn receive(&mut self, data: &[u8]) {
        if self.is_over {
            return;
        }
        self.input.extend_from_slice(data);
        let input = std::mem::take(&mut self.input);
        let mut at = 0;
        while !self.is_over {
            match self.step(&input[at..]) {
                Ok(Some(used)) => at += used,
                Ok(None) => break,
                Err((code, what)) => {
                    self.close(Some(code), "");
                    self.is_over = true;
                    self.events
                        .push_back(Event::Failed(Error::protocol(format!("el servidor incumple WebSocket: {what}"))));
                }
            }
        }
        self.input = input[at..].to_vec();
    }

    /// Avanza un paso y devuelve cuántos bytes ha usado. `None` si faltan datos.
    fn step(&mut self, input: &[u8]) -> Result<Option<usize>, (u16, &'static str)> {
        match self.state {
            State::Header => self.read_header(input),
            State::Data { left, is_last } => {
                let take = left.min(input.len());
                if take == 0 && left > 0 {
                    return Ok(None);
                }
                if let Some((_, message)) = &mut self.message {
                    message.extend_from_slice(&input[..take]);
                }
                self.state = State::Data { left: left - take, is_last };
                if left == take {
                    self.state = State::Header;
                    if is_last {
                        self.finish_message()?;
                    }
                }
                Ok(Some(take))
            }
            State::Control { opcode, length } => {
                let Some(payload) = input.get(..length) else { return Ok(None) };
                self.state = State::Header;
                self.on_control(opcode, payload)?;
                Ok(Some(length))
            }
        }
    }

    fn read_header(&mut self, input: &[u8]) -> Result<Option<usize>, (u16, &'static str)> {
        let &[first, second, ref rest @ ..] = input else { return Ok(None) };
        let (is_last, opcode) = (first & 0x80 != 0, first & 0x0f);
        if first & 0x70 != 0 {
            return Err((PROTOCOL_ERROR, "usa una extensión que no se ha pedido"));
        }
        if second & 0x80 != 0 {
            return Err((PROTOCOL_ERROR, "enmascara sus mensajes"));
        }
        let (length, size) = match second {
            126 => {
                let Some(bytes) = rest.first_chunk::<2>() else { return Ok(None) };
                (u64::from(u16::from_be_bytes(*bytes)), 4)
            }
            127 => {
                let Some(bytes) = rest.first_chunk::<8>() else { return Ok(None) };
                (u64::from_be_bytes(*bytes), 10)
            }
            short => (u64::from(short), 2),
        };
        let is_shortest = match size {
            4 => length > 125,
            10 => (0x1_0000..1 << 63).contains(&length),
            _ => true,
        };
        if !is_shortest {
            return Err((PROTOCOL_ERROR, "escribe mal una longitud"));
        }
        if opcode >= CLOSE {
            if !is_last || length > 125 || opcode > PONG {
                return Err((PROTOCOL_ERROR, "manda una trama de control imposible"));
            }
            self.state = State::Control { opcode, length: length as usize };
            return Ok(Some(size));
        }
        match opcode {
            CONTINUATION if self.message.is_none() => {
                return Err((PROTOCOL_ERROR, "continúa un mensaje que no ha empezado"));
            }
            CONTINUATION => {}
            TEXT | BINARY if self.message.is_some() => {
                return Err((PROTOCOL_ERROR, "empieza un mensaje sin acabar el anterior"));
            }
            TEXT | BINARY => self.message = Some((opcode, Vec::new())),
            _ => return Err((PROTOCOL_ERROR, "manda una trama de un tipo desconocido")),
        }
        let so_far = self.message.as_ref().map_or(0, |(_, data)| data.len()) as u64;
        // `length` no llega a 2⁶³: la suma no se desborda.
        if so_far + length > self.max_message as u64 {
            return Err((TOO_BIG, "manda un mensaje demasiado grande"));
        }
        self.state = State::Data { left: length as usize, is_last };
        Ok(Some(size))
    }

    fn finish_message(&mut self) -> Result<(), (u16, &'static str)> {
        let Some((opcode, data)) = self.message.take() else { return Ok(()) };
        let message = if opcode == TEXT {
            Message::Text(String::from_utf8(data).map_err(|_| (INVALID_TEXT, "manda un texto que no es UTF-8"))?)
        } else {
            Message::Binary(data)
        };
        self.events.push_back(Event::Message(message));
        Ok(())
    }

    fn on_control(&mut self, opcode: u8, payload: &[u8]) -> Result<(), (u16, &'static str)> {
        match opcode {
            PING if !self.has_sent_close => self.write_frame(PONG, payload),
            CLOSE => {
                let (code, reason) = match payload {
                    [] => (None, ""),
                    [high, low, reason @ ..] => {
                        let code = u16::from_be_bytes([*high, *low]);
                        if !is_valid_close_code(code) {
                            return Err((PROTOCOL_ERROR, "se despide con un código imposible"));
                        }
                        let reason = std::str::from_utf8(reason);
                        (Some(code), reason.map_err(|_| (INVALID_TEXT, "se despide con un texto que no es UTF-8"))?)
                    }
                    [_] => return Err((PROTOCOL_ERROR, "se despide con medio código")),
                };
                // Se contesta con el mismo código, salvo que la despedida la empezara este lado.
                self.close(code, "");
                self.is_over = true;
                self.events.push_back(Event::Closed { code: code.unwrap_or(NO_STATUS), reason: reason.to_owned() });
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection() -> Connection {
        Connection::new(100_000, Box::new(|| [1, 2, 3, 4]))
    }

    /// Los sucesos y lo contestado tras recibir unos bytes, partidos de `step` en `step`.
    fn run(wire: &[u8], step: usize) -> (Vec<Event>, Vec<u8>) {
        let mut connection = connection();
        wire.chunks(step).for_each(|piece| connection.receive(piece));
        (std::iter::from_fn(|| connection.next_event()).collect(), connection.take_output())
    }

    fn text(text: &str) -> Event {
        Event::Message(Message::Text(text.into()))
    }

    fn frame(first: u8, payload: &[u8]) -> Vec<u8> {
        let head = match payload.len() {
            n @ 0..126 => vec![first, n as u8],
            n @ 126..65536 => vec![first, 126, (n >> 8) as u8, n as u8],
            n => [&[first, 127][..], &(n as u64).to_be_bytes()].concat(),
        };
        [&head, payload].concat()
    }

    #[test]
    fn mensajes_enteros_y_a_trozos() {
        let long = "ñ".repeat(40_000);
        let wire = [
            frame(0x81, b"hola"),
            frame(0x01, b"\xc3"),
            frame(0x89, b"sigues?"),
            frame(0x00, b""),
            frame(0x80, b"\xb1"),
            frame(0x82, &[7; 300]),
            frame(0x81, b""),
            frame(0x81, long.as_bytes()),
            frame(0x8a, b"nadie lo ha pedido"),
            frame(0x88, b"\x03\xe8adi\xc3\xb3s"),
            frame(0x81, b"ya es tarde"),
        ]
        .concat();
        for step in [1, 3, 1000, usize::MAX] {
            let (events, output) = run(&wire, step);
            let expected = [
                text("hola"),
                text("ñ"),
                Event::Message(Message::Binary(vec![7; 300])),
                text(""),
                text(&long),
                Event::Closed { code: 1000, reason: "adiós".into() },
            ];
            assert_eq!(events, expected);
            let pong = [
                &[0x8a, 0x87, 1, 2, 3, 4][..],
                &b"sigues?".iter().zip([1, 2, 3, 4].iter().cycle()).map(|(a, b)| a ^ b).collect::<Vec<_>>(),
            ];
            assert_eq!(output, [&pong.concat()[..], &[0x88, 0x82, 1, 2, 3, 4, 3 ^ 1, 0xe8 ^ 2]].concat());
        }
        assert_eq!(run(&[0x88, 0], 1).0, [Event::Closed { code: NO_STATUS, reason: String::new() }]);
    }

    #[test]
    fn tramas_que_se_rechazan() {
        for (why, wire, code) in [
            ("reservado", vec![0xc1, 0], PROTOCOL_ERROR),
            ("enmascarada", vec![0x81, 0x80, 0, 0, 0, 0], PROTOCOL_ERROR),
            ("tipo desconocido", vec![0x83, 0], PROTOCOL_ERROR),
            ("control desconocido", vec![0x8b, 0], PROTOCOL_ERROR),
            ("control partido", vec![0x09, 0], PROTOCOL_ERROR),
            ("control largo", vec![0x89, 126, 0, 126], PROTOCOL_ERROR),
            ("longitud corta en 16 bits", vec![0x82, 126, 0, 125], PROTOCOL_ERROR),
            ("longitud corta en 64 bits", vec![0x82, 127, 0, 0, 0, 0, 0, 0, 0xff, 0xff], PROTOCOL_ERROR),
            ("longitud negativa", [&[0x82, 127][..], &[0xff; 8]].concat(), PROTOCOL_ERROR),
            ("longitud enorme", vec![0x82, 127, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff], TOO_BIG),
            ("continuación suelta", vec![0x80, 0], PROTOCOL_ERROR),
            ("dos principios", vec![0x01, 0, 0x81, 0], PROTOCOL_ERROR),
            ("texto roto", vec![0x81, 1, 0xff], INVALID_TEXT),
            ("medio código", vec![0x88, 1, 3], PROTOCOL_ERROR),
            ("código reservado", vec![0x88, 2, 3, 0xed], PROTOCOL_ERROR),
            ("motivo roto", vec![0x88, 3, 3, 0xe8, 0xff], INVALID_TEXT),
            (
                "mensaje que crece sin fin",
                [frame(0x01, &[b'a'; 60_000]), frame(0x00, &[b'a'; 60_000])].concat(),
                TOO_BIG,
            ),
        ] {
            let (events, output) = run(&wire, 1);
            assert!(matches!(events.last(), Some(Event::Failed(_))), "{why}: {events:?}");
            let [high, low] = code.to_be_bytes();
            assert_eq!(output, [0x88, 0x82, 1, 2, 3, 4, high ^ 1, low ^ 2], "{why}");
        }
    }

    #[test]
    fn cierre_empezado_por_el_navegador() {
        let mut connection = connection();
        connection.close(Some(3000), "fin");
        connection.send(&Message::Text("no sale".into()));
        assert_eq!(connection.take_output().len(), 2 + 4 + 5);
        connection.receive(&frame(0x81, b"en camino"));
        connection.receive(&frame(0x89, b"ping"));
        connection.receive(&frame(0x88, &3000u16.to_be_bytes()));
        assert_eq!(connection.next_event(), Some(text("en camino")));
        assert_eq!(connection.next_event(), Some(Event::Closed { code: 3000, reason: String::new() }));
        assert_eq!(connection.take_output(), []);
    }

    #[test]
    fn tramas_al_azar() {
        faro_base::rng::check("websocket al azar", 20_000, |rng| {
            let mut wire = Vec::new();
            for _ in 0..rng.below(6) {
                let n = rng.below(6);
                let first = *rng.pick(&[0x81, 0x01, 0x00, 0x80, 0x82, 0x89, 0x88, 0x8a, 0xff]);
                wire.extend(frame(first, &rng.bytes(n)));
            }
            if rng.chance(0.5) && !wire.is_empty() {
                let at = rng.below(wire.len());
                wire[at] = rng.u64() as u8;
            }
            assert_eq!(run(&wire, 1 + rng.below(5)), run(&wire, usize::MAX), "{wire:02x?}");
        });
    }
}
