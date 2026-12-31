//! Graba lo que recibe una página y se lo vuelve a dar después, sin red.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use faro_url::Url;
use faro_web::{Answer, Network, Online, Order, Reply};

/// Separa las partes de un archivo de la grabación.
const END: &str = "\n\0\n";

fn name(method: &str, url: &Url, body: Option<&[u8]>) -> String {
    let mut hasher = DefaultHasher::new();
    (method, url.href(), body).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// La red de verdad, guardando las respuestas.
pub struct Record {
    folder: PathBuf,
    online: Online,
}

impl Record {
    pub fn new(folder: PathBuf, online: Online) -> Record {
        std::fs::create_dir_all(&folder).expect("no se puede crear la carpeta");
        Record { folder, online }
    }

    pub fn save(&self, method: &str, url: &Url, body: Option<&[u8]>, answer: &Answer) {
        write(&self.folder.join(name(method, url, body)), url, answer);
    }
}

fn write(path: &Path, asked: &Url, answer: &Answer) {
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    let mut head = format!("{}\n{}\n{}\n{}\n", asked.href(), answer.url.href(), answer.status, answer.kind);
    head += &format!("{}\n{}\n{}", answer.status_text, text(&answer.mime), text(&answer.charset));
    for (key, value) in &answer.headers {
        head += &format!("\n{key}: {value}");
    }
    let mut all = (head + END).into_bytes();
    all.extend_from_slice(&answer.body);
    std::fs::write(path, all).expect("no se puede grabar");
}

fn read(path: &Path) -> Option<(String, Answer)> {
    let all = std::fs::read(path).ok()?;
    let at = all.windows(END.len()).position(|window| window == END.as_bytes())?;
    let head = String::from_utf8_lossy(&all[..at]).into_owned();
    let mut lines = head.split('\n');
    let (asked, url, status) = (lines.next()?, lines.next()?, lines.next()?);
    let kind = ["basic", "cors", "opaque", "default", "error", "opaqueredirect"].into_iter();
    let wanted = lines.next()?;
    let some = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
    let mut answer = Answer::local(Url::parse(url).ok()?, None, all[at + END.len()..].to_vec());
    answer.status = status.parse().ok()?;
    answer.kind = kind.into_iter().find(|kind| *kind == wanted)?;
    answer.status_text = lines.next()?.to_owned();
    (answer.mime, answer.charset) = (some(lines.next()?), some(lines.next()?));
    answer.headers = lines.filter_map(|l| l.split_once(": ").map(|(k, v)| (k.to_owned(), v.to_owned()))).collect();
    Some((asked.to_owned(), answer))
}

impl Network for Record {
    fn start(&self, order: Order, reply: Reply) {
        let path = self.folder.join(name(&order.method, &order.url, order.body.as_deref()));
        let asked = order.url.clone();
        self.online.start(
            order,
            reply.watched(move |outcome| {
                if let Ok(answer) = outcome {
                    write(&path, &asked, answer);
                }
            }),
        );
    }

    fn cookies(&self, page: &Url) -> String {
        self.online.cookies(page)
    }

    fn set_cookie(&self, page: &Url, text: &str) {
        self.online.set_cookie(page, text);
    }
}

/// Lo grabado.
pub struct Replay {
    exact: HashMap<String, Answer>,
    /// Lo mismo sin mirar los parámetros, que a veces llevan la hora o un número al azar.
    similar: HashMap<String, Answer>,
}

fn without_query(url: &str) -> String {
    url.split(['?', '#']).next().unwrap_or_default().to_owned()
}

impl Replay {
    pub fn open(folder: &Path) -> Replay {
        let mut replay = Replay { exact: HashMap::new(), similar: HashMap::new() };
        let mut files: Vec<_> = std::fs::read_dir(folder).expect("no hay grabación").flatten().collect();
        files.sort_by_key(std::fs::DirEntry::file_name);
        for file in files {
            if let Some((asked, answer)) = read(&file.path()) {
                replay.similar.insert(without_query(&asked), answer.clone());
                replay.exact.insert(file.file_name().to_string_lossy().into_owned(), answer);
            }
        }
        replay
    }

    pub fn answer(&self, method: &str, url: &Url, body: Option<&[u8]>) -> Option<Answer> {
        let exact = self.exact.get(&name(method, url, body));
        exact.or_else(|| self.similar.get(&without_query(&url.href()))).cloned()
    }
}

impl Network for Replay {
    fn start(&self, order: Order, reply: Reply) {
        if matches!(order.url.scheme(), "data" | "file") {
            return reply.send(faro_web::read_local(&order.url));
        }
        let answer = self.answer(&order.method, &order.url, order.body.as_deref());
        reply.send(answer.ok_or_else(|| "no está grabado".to_owned()));
    }
}
