//! Lo que guarda un origen: sus bases, quién las tiene abiertas y qué transacciones hay en marcha.
//!
//! Las reglas son las de la norma de `IndexedDB`. Las peticiones de abrir o borrar una base se atienden de una en una y por orden. Las transacciones de
//! una base se ponen en fila: una espera a las que estén delante y toquen alguno de sus almacenes, salvo que las dos sean solo de lectura.

use faro_base::hash::HashMap;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use super::book::{Book, Changes, IndexPlan, Key, Size, Store};
use super::journal::{Journal, name_of};
use super::{BASE_WEIGHT, Trouble, Vault};

/// Bases sin nadie dentro cuyas claves se conservan en memoria, por si se vuelven a abrir enseguida.
const MAX_IDLE: usize = 4;

pub(super) type Listener = Arc<dyn Fn(News) + Send + Sync>;

/// Algo que le pasa a una petición, a una conexión o a una transacción de quien escucha.
#[derive(Debug)]
pub(crate) enum News {
    /// Otra conexión quiere cambiar la versión de la base, o borrarla (sin versión nueva). Hay que contestar con [`Desk::heard`](super::Desk::heard).
    VersionChange {
        connection: u64,
        old: u64,
        new: Option<u64>,
    },
    /// Alguien no ha cerrado su conexión, y se le espera.
    Blocked {
        request: u64,
        old: u64,
        new: Option<u64>,
    },
    /// Se ha abierto la base. Si `upgrade` lleva una transacción, hay que cambiar antes su versión, que era `old`.
    Opened {
        request: u64,
        connection: u64,
        old: u64,
        upgrade: Option<u64>,
        plan: Plan,
    },
    Deleted {
        request: u64,
        old: u64,
    },
    Failed {
        request: u64,
        trouble: Trouble,
    },
    /// Le ha llegado el turno a una transacción.
    Ready {
        transaction: u64,
    },
    /// Se ha cerrado sin que nadie lo pida, porque se han borrado los datos.
    Closed {
        connection: u64,
    },
}

/// Cómo es una base.
#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    pub version: u64,
    pub stores: Vec<StorePlan>,
}

#[derive(Clone, Debug)]
pub(crate) struct StorePlan {
    pub id: u32,
    pub name: Key,
    pub path: String,
    pub is_auto: bool,
    pub indexes: Vec<(u32, IndexPlan)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    Read,
    Write,
    /// Cambio de versión: puede tocarlo todo.
    Upgrade,
}

pub(super) struct Connection {
    pub id: u64,
    pub listener: Listener,
    /// Ya no admite nada nuevo, pero espera a que acaben sus transacciones.
    pub is_closing: bool,
}

pub(super) struct Transaction {
    pub id: u64,
    pub connection: u64,
    pub mode: Mode,
    pub stores: Vec<u32>,
    pub is_ready: bool,
    pub is_strict: bool,
    pub changes: Changes,
}

pub(super) struct Request {
    pub id: u64,
    pub listener: Listener,
    /// Borrarla, en vez de abrirla.
    pub is_delete: bool,
    pub version: Option<u64>,
    pub stage: Stage,
}

pub(super) enum Stage {
    Waiting,
    /// Se ha avisado a estas conexiones, y falta que contesten.
    Asking(BTreeSet<u64>),
    Blocked,
    /// Se está cambiando la versión.
    Upgrading,
}

#[derive(Default)]
pub(super) struct Base {
    pub file: Option<PathBuf>,
    /// Su contenido, si está leído, y su diario si se guarda.
    pub book: Option<(Book, Option<Journal>)>,
    pub connections: Vec<Connection>,
    pub transactions: Vec<Transaction>,
    pub requests: VecDeque<Request>,
    /// Lo que se ha apuntado de ella en las cuentas de todos.
    pub size: Size,
}

impl Base {
    /// Existe de verdad: no es solo una petición que espera.
    pub fn exists(&self) -> bool {
        self.file.is_some() || self.book.is_some()
    }

    pub fn is_idle(&self) -> bool {
        self.connections.is_empty() && self.requests.is_empty() && self.transactions.is_empty()
    }
}

pub(super) struct Site {
    pub name: String,
    pub dir: Option<PathBuf>,
    pub is_persisted: bool,
    pub used: SystemTime,
    pub size: Size,
    /// Se sabe qué bases hay en su carpeta.
    pub is_read: bool,
    pub bases: BTreeMap<Key, Base>,
    /// De qué base es cada conexión, transacción y petición.
    pub owners: HashMap<u64, Key>,
    pub last_id: u64,
    pub last_file: u64,
}

pub(super) fn create_private(dir: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// El nombre de la carpeta de un sitio. No sale de su dirección tal cual: podría no valer como nombre de archivo.
pub(super) fn folder(name: &str) -> String {
    let hash = faro_crypto::hash::HashAlgorithm::Sha256.digest(name.as_bytes());
    hash.iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

impl Site {
    pub fn new(name: String, dir: Option<PathBuf>) -> Site {
        Site {
            name,
            dir,
            is_persisted: false,
            used: SystemTime::now(),
            size: Size::default(),
            is_read: false,
            bases: BTreeMap::new(),
            owners: HashMap::default(),
            last_id: 0,
            last_file: 0,
        }
    }

    /// Uno que ya estaba en el disco. Solo se mira cuánto ocupa.
    pub fn read(dir: &Path) -> Option<Site> {
        let card = dir.join("sitio");
        let text = std::fs::read_to_string(&card).ok()?;
        let (name, rest) = text.split_once('\n')?;
        let mut site = Site::new(name.to_owned(), Some(dir.to_owned()));
        site.used = card.metadata().and_then(|data| data.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        site.is_persisted = rest.starts_with("persistente");
        for file in std::fs::read_dir(dir).ok()?.flatten() {
            if file.path().extension().is_some_and(|kind| kind == "db") {
                site.size.stored += BASE_WEIGHT + file.metadata().map_or(0, |data| data.len() as usize);
            }
        }
        Some(site)
    }

    pub fn is_open(&self) -> bool {
        !self.owners.is_empty()
    }

    /// Escribe de quién es la carpeta. De paso queda apuntado cuándo se usó.
    pub fn write_card(&self) -> io::Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        create_private(dir)?;
        let new = dir.join("sitio.nuevo");
        std::fs::write(&new, format!("{}\n{}\n", self.name, if self.is_persisted { "persistente" } else { "" }))?;
        std::fs::rename(new, dir.join("sitio"))
    }

    /// Mira qué bases hay en su carpeta.
    pub fn read_bases(&mut self, vault: &Vault) {
        self.used = SystemTime::now();
        if std::mem::replace(&mut self.is_read, true) {
            return;
        }
        let Some(files) = self.dir.as_ref().and_then(|dir| std::fs::read_dir(dir).ok()) else { return };
        let _ = self.write_card();
        vault.stored.fetch_sub(std::mem::take(&mut self.size.stored), Ordering::Relaxed);
        for path in files.flatten().map(|file| file.path()) {
            let number = path.file_stem().and_then(|stem| stem.to_str()).and_then(|stem| stem.parse().ok());
            if path.extension().is_none_or(|kind| kind != "db") {
                // Uno que se estaba escribiendo de nuevo cuando se cortó: el bueno es el otro.
                if path.extension().is_some_and(|kind| kind == "nuevo") {
                    let _ = std::fs::remove_file(path);
                }
                continue;
            }
            match name_of(&path) {
                Ok(name) => {
                    self.last_file = self.last_file.max(number.unwrap_or(0));
                    let len = path.metadata().map_or(0, |data| data.len() as usize);
                    let base = Base { file: Some(path), ..Base::default() };
                    let name: Key = name.into();
                    self.bases.insert(name.clone(), base);
                    self.account(vault, &name, Size { stored: BASE_WEIGHT + len, held: 0 });
                }
                // No llegó a tener ni su nombre.
                Err(error) if matches!(error.kind(), io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof) => {
                    let _ = std::fs::remove_file(path);
                }
                Err(_) => {}
            }
        }
    }

    // ------------------------------------------------------------------ las cuentas

    /// Pone al día lo que ocupa una base.
    fn account(&mut self, vault: &Vault, name: &[u8], new: Size) {
        let Some(base) = self.bases.get_mut(name) else { return };
        let old = std::mem::replace(&mut base.size, new);
        self.size.stored = self.size.stored + new.stored - old.stored;
        self.size.held = self.size.held + new.held - old.held;
        for (total, new, old) in [(&vault.stored, new.stored, old.stored), (&vault.held, new.held, old.held)] {
            total.fetch_add(new, Ordering::Relaxed);
            total.fetch_sub(old, Ordering::Relaxed);
        }
    }

    pub fn measure(&mut self, vault: &Vault, name: &[u8]) {
        let Some(base) = self.bases.get(name) else { return };
        let mut size = match &base.book {
            Some((book, journal)) => {
                // Lo que sobra en el archivo también está en el disco: así nunca ocupa más del doble de lo que se cuenta.
                let file = journal.as_ref().map_or(0, |journal| journal.end as usize);
                let total = book.total();
                Size { stored: total.stored.max(file / 2), ..total }
            }
            None if base.file.is_some() => Size { held: 0, ..base.size },
            None => Size::default(),
        };
        if base.book.is_some() {
            size.stored += BASE_WEIGHT;
        }
        size.held += base.transactions.iter().map(|transaction| transaction.changes.weight).sum::<usize>();
        self.account(vault, name, size);
    }

    /// Si cabe algo más.
    pub fn has_room(&mut self, vault: &Vault, more: Size) -> Result<(), Trouble> {
        let limits = &vault.limits;
        if self.size.held + more.held > limits.held {
            self.close_idle(vault, 0);
        }
        let fits = self.size.stored + more.stored <= limits.stored && self.size.held + more.held <= limits.held;
        if fits && vault.make_room(more.stored) && vault.free_memory(more.held) { Ok(()) } else { Err(Trouble::Full) }
    }

    /// Suelta el contenido de las bases que nadie usa, menos unas cuantas. Lo que no esté en el disco no se puede soltar.
    pub fn close_idle(&mut self, vault: &Vault, keep: usize) {
        let is_loose = |base: &Base| base.is_idle() && matches!(&base.book, Some((_, Some(_))));
        let names: Vec<Key> =
            self.bases.iter().filter(|(_, base)| is_loose(base)).map(|(name, _)| name.clone()).collect();
        for name in names.iter().skip(keep) {
            if let Some((_, Some(mut journal))) = self.bases.get_mut(name).and_then(|base| base.book.take()) {
                let _ = journal.sync();
            }
            self.measure(vault, name);
        }
    }

    // ------------------------------------------------------------------ abrir y borrar

    pub fn load(&mut self, vault: &Vault, name: &[u8]) -> Result<(), Trouble> {
        let Some(base) = self.bases.get_mut(name) else { return Err(Trouble::Gone) };
        if base.book.is_some() {
            return Ok(());
        }
        if let Some(path) = &base.file {
            match Journal::open(path) {
                Ok((journal, book)) => {
                    base.book = Some((book, Some(journal)));
                    self.measure(vault, name);
                    return Ok(());
                }
                // Lo que no se entiende no se puede arreglar. Se empieza de nuevo, como si no hubiera nada.
                Err(error) if matches!(error.kind(), io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof) => {
                    std::fs::remove_file(path)?;
                    base.file = None;
                    self.measure(vault, name);
                }
                Err(error) => return Err(error.into()),
            }
        }
        self.has_room(vault, Size { stored: BASE_WEIGHT, held: 0 })?;
        let mut journal = None;
        if let Some(dir) = &self.dir {
            if !dir.join("sitio").exists() {
                self.write_card()?;
            }
            self.last_file += 1;
            let path = dir.join(format!("{}.db", self.last_file));
            journal = Some(Journal::create(&path, name)?);
            if let Some(base) = self.bases.get_mut(name) {
                base.file = Some(path);
            }
        }
        if let Some(base) = self.bases.get_mut(name) {
            base.book = Some((Book::default(), journal));
        }
        self.measure(vault, name);
        Ok(())
    }

    /// Quita una base del todo, con su archivo.
    fn erase(&mut self, vault: &Vault, name: &[u8]) -> Result<(), Trouble> {
        let Some(base) = self.bases.get_mut(name) else { return Ok(()) };
        if let Some(path) = &base.file {
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
                _ => base.file = None,
            }
        }
        base.book = None;
        self.measure(vault, name);
        Ok(())
    }

    /// Borra todo lo del sitio, y cierra lo que esté abierto.
    pub fn clear(&mut self, vault: &Vault) {
        self.read_bases(vault);
        let names: Vec<Key> = self.bases.keys().cloned().collect();
        for name in names {
            let Some(base) = self.bases.get_mut(&name) else { continue };
            for transaction in std::mem::take(&mut base.transactions) {
                self.owners.remove(&transaction.id);
            }
            for connection in std::mem::take(&mut base.connections) {
                self.owners.remove(&connection.id);
                (connection.listener)(News::Closed { connection: connection.id });
            }
            // La que estaba a medias se ha quedado sin conexión; las demás empiezan de nuevo.
            if let Some(request) = base.requests.pop_front_if(|request| matches!(request.stage, Stage::Upgrading)) {
                self.owners.remove(&request.id);
            }
            let _ = self.erase(vault, &name);
            self.advance(vault, &name);
        }
    }

    /// Atiende las peticiones de una base mientras se pueda.
    pub fn advance(&mut self, vault: &Vault, name: &[u8]) {
        while self.attend(vault, name) {}
        let Some(base) = self.bases.get(name) else { return };
        if base.is_idle() && !base.exists() {
            self.bases.remove(name);
        } else if base.is_idle() {
            self.close_idle(vault, MAX_IDLE);
        }
    }

    /// Un paso de la primera petición. Falso si hay que esperar, o si no queda ninguna.
    fn attend(&mut self, vault: &Vault, name: &[u8]) -> bool {
        let Some(base) = self.bases.get_mut(name) else { return false };
        let is_new = !base.exists();
        let Some(request) = base.requests.front() else { return false };
        let (id, listener, is_delete) = (request.id, request.listener.clone(), request.is_delete);
        if matches!(request.stage, Stage::Upgrading) {
            return false;
        }
        let finish = |site: &mut Site, news: News| {
            if let Some(base) = site.bases.get_mut(name) {
                base.requests.pop_front();
            }
            site.owners.remove(&id);
            listener(news);
            true
        };
        if is_delete && is_new {
            return finish(self, News::Deleted { request: id, old: 0 });
        }
        if let Err(trouble) = self.load(vault, name) {
            return finish(self, News::Failed { request: id, trouble });
        }
        let Some(base) = self.bases.get_mut(name) else { return false };
        let (Some((book, _)), Some(request)) = (&mut base.book, base.requests.front_mut()) else { return false };
        let old = book.version;
        let new = if is_delete { None } else { Some(request.version.unwrap_or(old.max(1))) };
        if new.is_some_and(|new| new < old) {
            return finish(self, News::Failed { request: id, trouble: Trouble::Older(old) });
        }
        if new != Some(old) {
            match &request.stage {
                Stage::Waiting => {
                    let asked: BTreeSet<u64> =
                        base.connections.iter().filter(|c| !c.is_closing).map(|c| c.id).collect();
                    for connection in base.connections.iter().filter(|c| !c.is_closing) {
                        (connection.listener)(News::VersionChange { connection: connection.id, old, new });
                    }
                    request.stage = Stage::Asking(asked);
                    return true;
                }
                Stage::Asking(asked) if !asked.is_empty() => return false,
                Stage::Asking(_) if base.connections.iter().any(|c| !c.is_closing) => {
                    request.stage = Stage::Blocked;
                    listener(News::Blocked { request: id, old, new });
                    return false;
                }
                _ if !base.connections.is_empty() => return false,
                _ => {}
            }
        }
        if is_delete {
            return match self.erase(vault, name) {
                Ok(()) => finish(self, News::Deleted { request: id, old }),
                Err(trouble) => finish(self, News::Failed { request: id, trouble }),
            };
        }
        let connection = self.last_id + 1;
        self.last_id = connection;
        base.connections.push(Connection { id: connection, listener: listener.clone(), is_closing: false });
        self.owners.insert(connection, name.into());
        if new == Some(old) {
            let plan = plan_of(book);
            return finish(self, News::Opened { request: id, connection, old, upgrade: None, plan });
        }
        let transaction = connection + 1;
        self.last_id = transaction;
        let mut changes = Changes::default();
        book.set_version(&mut changes, new.unwrap_or(1));
        let plan = plan_of(book);
        request.stage = Stage::Upgrading;
        base.transactions.push(Transaction {
            id: transaction,
            connection,
            mode: Mode::Upgrade,
            stores: Vec::new(),
            is_ready: true,
            is_strict: false,
            changes,
        });
        self.owners.insert(transaction, name.into());
        listener(News::Opened { request: id, connection, old, upgrade: Some(transaction), plan });
        false
    }

    // ------------------------------------------------------------------ transacciones

    /// Da el turno a las que ya no tengan que esperar.
    fn start_ready(&mut self, name: &[u8]) {
        let Some(base) = self.bases.get_mut(name) else { return };
        // Lo que tienen cogido las de delante: verdadero si es para escribir.
        let mut taken: HashMap<u32, bool> = HashMap::default();
        for transaction in &mut base.transactions {
            let writes = transaction.mode != Mode::Read;
            let is_free =
                transaction.stores.iter().all(|id| taken.get(id).is_none_or(|is_writing| !is_writing && !writes));
            if is_free && !transaction.is_ready {
                transaction.is_ready = true;
                let listener =
                    base.connections.iter().find(|c| c.id == transaction.connection).map(|c| c.listener.clone());
                if let Some(listener) = listener {
                    listener(News::Ready { transaction: transaction.id });
                }
            }
            for id in &transaction.stores {
                *taken.entry(*id).or_default() |= writes;
            }
        }
    }

    /// Acaba una transacción, para bien o para mal.
    pub fn finish(&mut self, vault: &Vault, id: u64, is_commit: bool) -> Result<(), Trouble> {
        let name = self.owners.remove(&id).ok_or(Trouble::Gone)?;
        let base = self.bases.get_mut(&name).ok_or(Trouble::Gone)?;
        let at = base.transactions.iter().position(|transaction| transaction.id == id).ok_or(Trouble::Gone)?;
        let transaction = base.transactions.remove(at);
        let is_upgrade = transaction.mode == Mode::Upgrade;
        let (mut result, mut is_unborn) = (Ok(()), false);
        if let Some((book, journal)) = &mut base.book {
            let mut is_done = false;
            if is_commit {
                if transaction.changes.has_new_plan {
                    book.measure_plan();
                }
                let written = match journal {
                    Some(journal) => journal.commit(book, &transaction.changes, transaction.is_strict),
                    None => Ok(()),
                };
                match written {
                    Ok(()) => is_done = true,
                    Err(error) => result = Err(error.into()),
                }
            }
            if !is_done {
                let has_new_plan = transaction.changes.has_new_plan;
                book.undo(transaction.changes);
                if has_new_plan {
                    book.measure_plan();
                }
            }
            is_unborn = book.version == 0;
            let is_alone = base.transactions.iter().all(|other| other.mode == Mode::Read || !other.is_ready);
            if let Some(journal) = journal.as_mut().filter(|_| is_alone && !is_unborn) {
                // El tope de lo que puede sobrar es el sesentaicuatroavo de lo que cabe: 4 MB.
                journal.tidy(book, vault.limits.stored / 64);
            }
        }
        if is_upgrade {
            // Con ella acaba la petición que la abrió. Si se deshizo, la conexión no llega a existir.
            if let Some(request) = base.requests.pop_front_if(|request| matches!(request.stage, Stage::Upgrading)) {
                self.owners.remove(&request.id);
            }
            if !is_commit || result.is_err() {
                base.connections.retain(|connection| connection.id != transaction.connection);
                self.owners.remove(&transaction.connection);
            }
        }
        if is_unborn {
            let _ = self.erase(vault, &name);
        }
        self.drop_closed(&name);
        self.measure(vault, &name);
        self.start_ready(&name);
        self.advance(vault, &name);
        result
    }

    /// Quita las conexiones que estaban cerrándose y ya no tienen transacciones.
    fn drop_closed(&mut self, name: &[u8]) {
        let Some(base) = self.bases.get_mut(name) else { return };
        let (transactions, owners) = (&base.transactions, &mut self.owners);
        base.connections.retain(|connection| {
            let is_busy = transactions.iter().any(|transaction| transaction.connection == connection.id);
            let stays = !connection.is_closing || is_busy;
            if !stays {
                owners.remove(&connection.id);
            }
            stays
        });
    }

    pub fn close(&mut self, vault: &Vault, id: u64) {
        let Some(name) = self.owners.get(&id).cloned() else { return };
        if let Some(base) = self.bases.get_mut(&name) {
            base.connections.iter_mut().filter(|c| c.id == id).for_each(|c| c.is_closing = true);
        }
        self.heard(vault, id);
        self.drop_closed(&name);
        self.advance(vault, &name);
    }

    /// Una conexión ya sabe que otra quiere cambiar la versión.
    pub fn heard(&mut self, vault: &Vault, id: u64) {
        let Some(name) = self.owners.get(&id).cloned() else { return };
        let front = self.bases.get_mut(&name).and_then(|base| base.requests.front_mut());
        if let Some(Request { stage: Stage::Asking(asked), .. }) = front {
            asked.remove(&id);
            self.advance(vault, &name);
        }
    }

    /// El contenido de la base de una transacción a la que le ha llegado el turno, y lo que lleva cambiado.
    pub fn part(&mut self, id: u64) -> Result<(&mut Book, Option<&Journal>, &mut Transaction), Trouble> {
        let base = self.owners.get(&id).and_then(|name| self.bases.get_mut(name)).ok_or(Trouble::Gone)?;
        let transaction = base.transactions.iter_mut().find(|t| t.id == id && t.is_ready).ok_or(Trouble::Gone)?;
        let (book, journal) = base.book.as_mut().ok_or(Trouble::Gone)?;
        Ok((book, journal.as_ref(), transaction))
    }
}

fn plan_of(book: &Book) -> Plan {
    let store = |(id, store): (&u32, &Store)| StorePlan {
        id: *id,
        name: store.name.clone(),
        path: store.path.clone(),
        is_auto: store.is_auto,
        indexes: store.indexes.iter().map(|(id, index)| (*id, index.plan.clone())).collect(),
    };
    Plan { version: book.version, stores: book.stores.iter().map(store).collect() }
}
