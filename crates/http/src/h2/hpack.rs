//! HPACK (RFC 7541): las cabeceras de HTTP/2, comprimidas con dos tablas de las que ya se han usado.
//!
//! Los dos extremos tienen que llevar la tabla dinámica exactamente igual. Por eso el que lee procesa siempre el bloque entero, aunque la
//! petición ya no le interese a nadie, y cualquier error es de toda la conexión.

use std::collections::VecDeque;
use std::sync::Arc;

use super::huffman;
use crate::headers::{from_bytes, push_bytes};

/// Tabla estática (apéndice A). La posición 0 corresponde al índice 1.
#[rustfmt::skip]
const STATIC: [(&str, &str); 61] = [
    (":authority", ""), (":method", "GET"), (":method", "POST"), (":path", "/"), (":path", "/index.html"), (":scheme", "http"),
    (":scheme", "https"), (":status", "200"), (":status", "204"), (":status", "206"), (":status", "304"), (":status", "400"),
    (":status", "404"), (":status", "500"), ("accept-charset", ""), ("accept-encoding", "gzip, deflate"), ("accept-language", ""),
    ("accept-ranges", ""), ("accept", ""), ("access-control-allow-origin", ""), ("age", ""), ("allow", ""), ("authorization", ""),
    ("cache-control", ""), ("content-disposition", ""), ("content-encoding", ""), ("content-language", ""), ("content-length", ""),
    ("content-location", ""), ("content-range", ""), ("content-type", ""), ("cookie", ""), ("date", ""), ("etag", ""), ("expect", ""),
    ("expires", ""), ("from", ""), ("host", ""), ("if-match", ""), ("if-modified-since", ""), ("if-none-match", ""), ("if-range", ""),
    ("if-unmodified-since", ""), ("last-modified", ""), ("link", ""), ("location", ""), ("max-forwards", ""), ("proxy-authenticate", ""),
    ("proxy-authorization", ""), ("range", ""), ("referer", ""), ("refresh", ""), ("retry-after", ""), ("server", ""), ("set-cookie", ""),
    ("strict-transport-security", ""), ("transfer-encoding", ""), ("user-agent", ""), ("vary", ""), ("via", ""), ("www-authenticate", ""),
];

/// Lo que cuenta cada entrada además de sus textos (§4.1).
const ENTRY_OVERHEAD: usize = 32;
/// Tamaño de la tabla dinámica mientras nadie diga otra cosa.
pub(super) const DEFAULT_TABLE_SIZE: usize = 4096;

/// Un nombre y un valor, con un carácter por byte.
pub(crate) type Field = (String, String);

/// Un texto con lo que mide ya contado.
///
/// Un bloque puede nombrar la misma entrada enorme en cada byte: con copiarla o recorrerla una vez por mención, unos pocos kilobytes costarían
/// gigabytes de trabajo. Así, mencionarla no cuesta nada.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Text {
    text: Arc<str>,
    /// Bytes en la red. Un carácter es uno, aunque en memoria ocupe dos.
    size: usize,
}

impl Text {
    fn new(text: &str) -> Text {
        Text { text: text.into(), size: text.chars().count() }
    }
}

/// Un nombre y un valor como los guarda la tabla.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: Text,
    value: Text,
}

impl Entry {
    fn size(&self) -> usize {
        self.name.size + self.value.size + ENTRY_OVERHEAD
    }
}

/// Entradas recientes, la última delante.
#[derive(Debug)]
struct DynamicTable {
    entries: VecDeque<Entry>,
    size: usize,
    limit: usize,
}

impl DynamicTable {
    fn new() -> DynamicTable {
        DynamicTable { entries: VecDeque::new(), size: 0, limit: DEFAULT_TABLE_SIZE }
    }

    fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.evict(0);
    }

    /// Hace sitio para `incoming` bytes.
    fn evict(&mut self, incoming: usize) {
        while self.size + incoming > self.limit
            && let Some(oldest) = self.entries.pop_back()
        {
            self.size -= oldest.size();
        }
    }

    /// Una entrada que no cabe ni con la tabla vacía la deja vacía, y no es un error (§4.4).
    fn insert(&mut self, entry: Entry) {
        let size = entry.size();
        self.evict(size);
        if size <= self.limit {
            self.size += size;
            self.entries.push_front(entry);
        }
    }
}

/// Lo que ha salido de un bloque.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Block {
    /// Los campos, en orden.
    Fields(Vec<Field>),
    /// El bloque es correcto, pero sus campos pasan del límite y no se han guardado.
    TooLarge,
}

/// Lee bloques de cabeceras.
#[derive(Debug)]
pub(crate) struct Decoder {
    table: DynamicTable,
    /// Lo más que se le ha permitido al otro extremo.
    max_table_size: usize,
    /// Lo más que puede medir una lista de cabeceras ya descomprimida.
    max_list_size: usize,
}

/// El bloque no se puede leer, y con él se pierde la tabla: hay que cerrar la conexión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CompressionError;

impl Decoder {
    pub fn new(max_table_size: usize, max_list_size: usize) -> Decoder {
        Decoder { table: DynamicTable::new(), max_table_size, max_list_size }
    }

    pub fn decode(&mut self, block: &[u8]) -> Result<Block, CompressionError> {
        self.decode_fields(&mut Cursor(block)).ok_or(CompressionError)
    }

    fn decode_fields(&mut self, input: &mut Cursor) -> Option<Block> {
        let (mut fields, mut size, mut can_resize) = (Vec::new(), 0usize, true);
        while let Some(&first) = input.0.first() {
            let (entry, is_indexed) = match first {
                0x80.. => (self.lookup(input.integer(7)?)?, false),
                0x40.. => (self.literal(input, 6)?, true),
                0x20.. => {
                    // Los cambios de tamaño solo pueden ir al principio del bloque (§4.2).
                    let limit = input.integer(5)?;
                    if !can_resize || limit > self.max_table_size {
                        return None;
                    }
                    self.table.set_limit(limit);
                    continue;
                }
                _ => (self.literal(input, 4)?, false),
            };
            can_resize = false;
            size = size.saturating_add(entry.size());
            if size <= self.max_list_size {
                fields.push((entry.name.text.to_string(), entry.value.text.to_string()));
            } else {
                // Se deja de copiar, pero se sigue leyendo: la tabla tiene que quedar como la del otro extremo.
                fields = Vec::new();
            }
            if is_indexed {
                self.table.insert(entry);
            }
        }
        Some(if size <= self.max_list_size { Block::Fields(fields) } else { Block::TooLarge })
    }

    fn lookup(&self, index: usize) -> Option<Entry> {
        match index.checked_sub(1)? {
            at if at < STATIC.len() => Some(Entry { name: Text::new(STATIC[at].0), value: Text::new(STATIC[at].1) }),
            at => self.table.entries.get(at - STATIC.len()).cloned(),
        }
    }

    fn literal(&self, input: &mut Cursor, prefix: u32) -> Option<Entry> {
        let name = match input.integer(prefix)? {
            0 => Text::new(&input.string()?),
            index => self.lookup(index)?.name,
        };
        Some(Entry { name, value: Text::new(&input.string()?) })
    }
}

struct Cursor<'a>(&'a [u8]);

impl Cursor<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    /// Un entero que empieza en los `prefix` bits bajos del primer byte (§5.1).
    fn integer(&mut self, prefix: u32) -> Option<usize> {
        let mask = (1u32 << prefix) - 1;
        let mut value = u32::from(self.byte()?) & mask;
        if value < mask {
            return Some(value as usize);
        }
        // Cuatro bytes de siete bits dan hasta 2²⁸, mucho más que cualquier longitud legítima, y así no se puede desbordar.
        for shift in [0, 7, 14, 21] {
            let byte = self.byte()?;
            value += u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value as usize);
            }
        }
        None
    }

    fn string(&mut self) -> Option<String> {
        let is_huffman = self.0.first()? & 0x80 != 0;
        let length = self.integer(7)?;
        let (text, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        if !is_huffman {
            return Some(from_bytes(text));
        }
        let mut plain = Vec::with_capacity(length * 8 / 5);
        huffman::decode(text, &mut plain)?;
        Some(from_bytes(&plain))
    }
}

/// Escribe bloques de cabeceras.
#[derive(Debug)]
pub(crate) struct Encoder {
    table: DynamicTable,
    /// El tamaño ha cambiado y hay que decirlo en el próximo bloque: el menor por el que se ha pasado y el definitivo.
    resized: Option<usize>,
}

impl Encoder {
    pub fn new() -> Encoder {
        Encoder { table: DynamicTable::new(), resized: None }
    }

    /// El otro extremo dice cuánto admite. No se usa más de lo normal aunque ofrezca más: es memoria que no compensa.
    pub fn set_max_table_size(&mut self, size: usize) {
        let limit = size.min(DEFAULT_TABLE_SIZE);
        if limit != self.table.limit {
            self.resized = Some(self.resized.map_or(limit, |lowest| lowest.min(limit)));
            self.table.set_limit(limit);
        }
    }

    pub fn encode<'a>(&mut self, fields: impl IntoIterator<Item = (&'a str, &'a str)>, out: &mut Vec<u8>) {
        if let Some(lowest) = self.resized.take() {
            // Si bajó y volvió a subir, el otro tiene que enterarse de que por el camino se vaciaron entradas (§4.2).
            if lowest < self.table.limit {
                write_integer(out, 0x20, 5, lowest);
            }
            write_integer(out, 0x20, 5, self.table.limit);
        }
        for (name, value) in fields {
            self.encode_field(name, value, out);
        }
    }

    fn encode_field(&mut self, name: &str, value: &str, out: &mut Vec<u8>) {
        let known = STATIC.iter().copied().chain(self.table.entries.iter().map(|e| (&*e.name.text, &*e.value.text)));
        let mut same_name = 0;
        for (at, (known_name, known_value)) in known.enumerate() {
            if known_name == name {
                if known_value == value {
                    return write_integer(out, 0x80, 7, at + 1);
                }
                if same_name == 0 {
                    same_name = at + 1;
                }
            }
        }
        // Una clave no entra en ninguna tabla, ni aquí ni en los intermediarios: midiendo lo que ocupa el bloque se podría adivinar poco a
        // poco (§7.1.3). Una ruta tampoco, porque casi nunca se repite y echaría a lo que sí.
        let is_secret =
            matches!(name, "authorization" | "proxy-authorization") || (name == "cookie" && value.len() < 20);
        let is_unique = matches!(name, ":path" | "content-length" | "if-none-match" | "if-modified-since" | "range");
        let (flag, prefix) = if is_secret {
            (0x10, 4)
        } else if is_unique {
            (0x00, 4)
        } else {
            (0x40, 6)
        };
        write_integer(out, flag, prefix, same_name);
        if same_name == 0 {
            write_string(out, name);
        }
        write_string(out, value);
        if flag == 0x40 {
            self.table.insert(Entry { name: Text::new(name), value: Text::new(value) });
        }
    }
}

fn write_integer(out: &mut Vec<u8>, flags: u8, prefix: u32, value: usize) {
    let mask = (1usize << prefix) - 1;
    if value < mask {
        out.push(flags | value as u8);
        return;
    }
    out.push(flags | mask as u8);
    let mut left = value - mask;
    while left >= 0x80 {
        out.push(left as u8 | 0x80);
        left >>= 7;
    }
    out.push(left as u8);
}

fn write_string(out: &mut Vec<u8>, text: &str) {
    let mut bytes = Vec::with_capacity(text.len());
    push_bytes(&mut bytes, text);
    let packed = huffman::encoded_len(&bytes);
    if packed < bytes.len() {
        write_integer(out, 0x80, 7, packed);
        huffman::encode(&bytes, out);
    } else {
        write_integer(out, 0, 7, bytes.len());
        out.extend_from_slice(&bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
        digits.chunks(2).map(|pair| pair[0] << 4 | pair[1]).collect()
    }

    fn fields(pairs: &[(&str, &str)]) -> Block {
        Block::Fields(pairs.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect())
    }

    const FIRST: &[(&str, &str)] =
        &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com")];

    #[test]
    fn peticiones_del_apendice_c() {
        let second = [FIRST, &[("cache-control", "no-cache")]].concat();
        let third = [
            (":method", "GET"),
            (":scheme", "https"),
            (":path", "/index.html"),
            (":authority", "www.example.com"),
            ("custom-key", "custom-value"),
        ];
        let plain = [
            "828684410f7777772e6578616d706c652e636f6d",
            "828684be58086e6f2d6361636865",
            "828785bf400a637573746f6d2d6b65790c637573746f6d2d76616c7565",
        ];
        let packed = [
            "828684418cf1e3c2e5f23a6ba0ab90f4ff",
            "828684be5886a8eb10649cbf",
            "828785bf408825a849e95ba97d7f8925a849e95bb8e8b4bf",
        ];
        for blocks in [plain, packed] {
            let mut decoder = Decoder::new(DEFAULT_TABLE_SIZE, 1 << 16);
            for (block, expected) in blocks.iter().zip([FIRST, &second, &third]) {
                assert_eq!(decoder.decode(&hex(block)), Ok(fields(expected)));
            }
            assert_eq!(decoder.table.size, 164);
        }
        let mut encoder = Encoder::new();
        for (block, list) in packed.iter().zip([FIRST, &second, &third]) {
            let mut out = Vec::new();
            encoder.encode(list.iter().copied(), &mut out);
            assert_eq!(out, hex(block));
        }
    }

    /// C.6: con una tabla de 256 bytes, cada respuesta expulsa entradas de la anterior.
    #[test]
    fn respuestas_que_expulsan_entradas() {
        let mut decoder = Decoder::new(DEFAULT_TABLE_SIZE, 1 << 16);
        decoder.table.set_limit(256);
        let date = "Mon, 21 Oct 2013 20:13:21 GMT";
        let blocks = [
            "488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82ae43d3",
            "4883640effc1c0bf",
            "88c16196d07abe941054d444a8200595040b8166e084a62d1bffc05a839bd9ab77ad94e7821dd7f2e6c7b335dfdfcd5b3960d5af27087f3672c1ab270fb5291f9587316065c003ed4ee5b1063d5007",
        ];
        let common = |status, date| {
            [(":status", status), ("cache-control", "private"), ("date", date), ("location", "https://www.example.com")]
        };
        let last = [
            (":status", "200"),
            ("cache-control", "private"),
            ("date", "Mon, 21 Oct 2013 20:13:22 GMT"),
            ("location", "https://www.example.com"),
            ("content-encoding", "gzip"),
            ("set-cookie", "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1"),
        ];
        assert_eq!(decoder.decode(&hex(blocks[0])), Ok(fields(&common("302", date))));
        assert_eq!(decoder.decode(&hex(blocks[1])), Ok(fields(&common("307", date))));
        assert_eq!(decoder.decode(&hex(blocks[2])), Ok(fields(&last)));
        assert_eq!(decoder.table.size, 215);
    }

    #[test]
    fn bloques_que_se_rechazan() {
        let cases = [
            ("80", "índice cero"),
            ("be", "entrada dinámica que no existe"),
            ("ff8080808001", "entero demasiado largo"),
            ("ff", "entero cortado"),
            ("4003616263", "falta el valor"),
            ("40056162", "texto cortado"),
            ("408100", "relleno de Huffman incorrecto"),
            ("8220", "cambio de tamaño a mitad del bloque"),
            ("3fe21f", "tabla mayor que lo permitido"),
            ("7f", "índice cortado"),
        ];
        for (block, why) in cases {
            assert_eq!(Decoder::new(DEFAULT_TABLE_SIZE, 1 << 16).decode(&hex(block)), Err(CompressionError), "{why}");
        }
        assert_eq!(
            Decoder::new(DEFAULT_TABLE_SIZE, 1 << 16).decode(&hex("203fe11f82")),
            Ok(fields(&[(":method", "GET")]))
        );
    }

    #[test]
    fn una_bomba_no_ocupa_memoria() {
        let mut decoder = Decoder::new(DEFAULT_TABLE_SIZE, 1 << 14);
        let mut block = vec![0x40, 1, b'a'];
        write_integer(&mut block, 0, 7, 4000);
        block.resize(block.len() + 4000, b'x');
        block.resize(block.len() + 100_000, 0xbe);
        assert_eq!(decoder.decode(&block), Ok(Block::TooLarge));
        assert_eq!(decoder.decode(&[0xbe]), Ok(fields(&[("a", &"x".repeat(4000))])), "la tabla sigue en su sitio");
    }

    /// Cada byte del bloque menciona una entrada de casi 64 KB, entera o solo su nombre: copiarla cada vez serían dieciséis gigabytes.
    #[test]
    fn mencionar_una_entrada_enorme_no_cuesta() {
        let start = std::time::Instant::now();
        let mut decoder = Decoder::new(1 << 16, 1 << 18);
        let mut block = vec![0x3f, 0xe1, 0xff, 0x03, 0x40];
        write_integer(&mut block, 0, 7, 65_000);
        block.resize(block.len() + 65_000, b'x');
        block.push(0);
        block.resize(block.len() + 250_000, 0xbe);
        // Literales sin indexar con el nombre de esa entrada y el valor vacío.
        for _ in 0..80_000 {
            write_integer(&mut block, 0, 4, 62);
            block.push(0);
        }
        assert_eq!(decoder.decode(&block), Ok(Block::TooLarge));
        assert_eq!(decoder.table.size, 65_032);
        assert!(start.elapsed() < std::time::Duration::from_secs(1), "{:?}", start.elapsed());
    }

    #[test]
    fn los_dos_extremos_se_entienden_aunque_cambie_la_tabla() {
        let names = [":path", "accept", "cookie", "x-a", "x-b", "authorization", "ñ"];
        faro_base::rng::check("hpack", 500, |rng| {
            let (mut encoder, mut decoder) = (Encoder::new(), Decoder::new(DEFAULT_TABLE_SIZE, 1 << 20));
            for _ in 0..20 {
                if rng.chance(0.3) {
                    encoder.set_max_table_size(rng.below(5000));
                }
                if rng.chance(0.1) {
                    encoder.set_max_table_size(rng.below(200));
                }
                let list: Vec<Field> = (0..rng.below(8))
                    .map(|_| {
                        let length = if rng.chance(0.1) { rng.below(5000) } else { rng.below(4) };
                        (
                            rng.pick(&names).to_string(),
                            from_bytes(&rng.bytes(length)).replace(|c: char| c > '\u{90}', "a"),
                        )
                    })
                    .collect();
                let mut block = Vec::new();
                encoder.encode(list.iter().map(|(n, v)| (n.as_str(), v.as_str())), &mut block);
                assert_eq!(decoder.decode(&block), Ok(Block::Fields(list)));
                assert_eq!(encoder.table.entries, decoder.table.entries);
            }
        });
    }

    #[test]
    fn bloques_al_azar() {
        faro_base::rng::check("bloques al azar", 20_000, |rng| {
            let mut decoder = Decoder::new(DEFAULT_TABLE_SIZE, 1 << 14);
            for _ in 0..3 {
                let n = rng.below(60);
                let _ = decoder.decode(&rng.bytes(n));
                assert!(decoder.table.size <= DEFAULT_TABLE_SIZE);
            }
        });
    }
}
