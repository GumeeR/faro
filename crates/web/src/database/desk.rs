//! El almacén visto desde un documento o un `Worker`: todo lo que se le puede pedir.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::book::{Book, Changes, IndexPlan, Key, Range, Size, Slot, Store, cost};
use super::site::{Base, Listener, Mode, Request, Site, Stage, Transaction};
use super::{Trouble, Vault, lock};

/// Un registro leído.
#[derive(Debug, PartialEq)]
pub(crate) struct Row {
    pub key: Key,
    pub primary: Key,
    pub value: Option<Arc<[u8]>>,
}

/// Lo que se cuenta con `navigator.storage`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Estimate {
    pub usage: usize,
    pub quota: usize,
    pub is_persisted: bool,
}

/// Un documento o un `Worker`, visto desde el almacén. Al soltarlo se cierra todo lo que tuviera abierto.
pub(crate) struct Desk {
    vault: Arc<Vault>,
    site: Arc<Mutex<Site>>,
    listener: Listener,
    /// Lo que ha pedido y puede seguir en marcha.
    requests: RefCell<BTreeSet<u64>>,
}

impl Desk {
    /// `site` es el nombre de quien guarda, y `listener` recibe las noticias desde cualquier hilo. No puede llamar a su vez al almacén.
    pub fn new(vault: &Arc<Vault>, site: &str, listener: Listener) -> Desk {
        Desk { vault: vault.clone(), site: vault.site(site), listener, requests: Default::default() }
    }

    /// Pide abrir una base, con una versión o con la que tenga. O borrarla. Devuelve el número de la petición.
    pub fn open(&self, name: &[u8], version: Option<u64>, is_delete: bool) -> u64 {
        let mut site = lock(&self.site);
        site.read_bases(&self.vault);
        site.last_id += 1;
        let id = site.last_id;
        site.owners.insert(id, name.into());
        let request = Request { id, listener: self.listener.clone(), is_delete, version, stage: Stage::Waiting };
        site.bases.entry(name.into()).or_default().requests.push_back(request);
        self.requests.borrow_mut().insert(id);
        site.advance(&self.vault, name);
        id
    }

    /// Las bases que hay, con su versión.
    pub fn list(&self) -> Vec<(Key, u64)> {
        let mut site = lock(&self.site);
        site.read_bases(&self.vault);
        let names: Vec<Key> =
            site.bases.iter().filter(|(_, base)| base.exists()).map(|(name, _)| name.clone()).collect();
        let mut out = Vec::new();
        for name in names {
            let _ = site.load(&self.vault, &name);
            if let Some(Base { book: Some((book, _)), requests, .. }) = site.bases.get(&name) {
                // Mientras se está creando todavía no existe.
                let is_upgrading = matches!(requests.front(), Some(Request { stage: Stage::Upgrading, .. }));
                if book.version > 0 && !is_upgrading {
                    out.push((name.clone(), book.version));
                }
            }
            site.advance(&self.vault, &name);
        }
        out
    }

    pub fn close(&self, connection: u64) {
        lock(&self.site).close(&self.vault, connection);
    }

    pub fn heard(&self, connection: u64) {
        lock(&self.site).heard(&self.vault, connection);
    }

    /// Empieza una transacción. Verdadero si puede usarse ya; si no, llegará su turno con [`News::Ready`].
    pub fn begin(&self, connection: u64, stores: Vec<u32>, mode: Mode, is_strict: bool) -> Option<(u64, bool)> {
        let mut site = lock(&self.site);
        let name = site.owners.get(&connection)?.clone();
        site.last_id += 1;
        let id = site.last_id;
        let base = site.bases.get_mut(&name)?;
        let blocks = |other: &Transaction| {
            (other.mode != Mode::Read || mode != Mode::Read) && other.stores.iter().any(|id| stores.contains(id))
        };
        let is_ready = !base.transactions.iter().any(blocks);
        let changes = Changes::default();
        base.transactions.push(Transaction { id, connection, mode, stores, is_ready, is_strict, changes });
        site.owners.insert(id, name);
        Some((id, is_ready))
    }

    pub fn commit(&self, transaction: u64) -> Result<(), Trouble> {
        lock(&self.site).finish(&self.vault, transaction, true)
    }

    pub fn abort(&self, transaction: u64) {
        let _ = lock(&self.site).finish(&self.vault, transaction, false);
    }

    // ------------------------------------------------------------------ leer y escribir

    /// Hace algo que puede ocupar más, si cabe.
    fn change<T>(
        &self,
        id: u64,
        more: Size,
        work: impl FnOnce(&mut Book, &mut Changes) -> Result<T, Trouble>,
    ) -> Result<T, Trouble> {
        let mut site = lock(&self.site);
        if more != Size::default() {
            site.has_room(&self.vault, more)?;
        }
        let (book, _, transaction) = site.part(id)?;
        if transaction.mode == Mode::Read {
            return Err(Trouble::Gone);
        }
        let result = work(book, &mut transaction.changes);
        if let Some(name) = site.owners.get(&id).cloned() {
            site.measure(&self.vault, &name);
        }
        result
    }

    pub fn put(
        &self,
        transaction: u64,
        store: u32,
        key: &[u8],
        value: Vec<u8>,
        entries: Vec<(u32, Key)>,
        is_new: bool,
    ) -> Result<(), Trouble> {
        let size = cost(key, value.len(), &entries);
        let more = Size { held: size.held + 2 * key.len() + 128, ..size };
        self.change(transaction, more, |book, changes| book.put(changes, store, key, value, entries, is_new))
    }

    /// Las entradas de un índice recién creado para un registro que ya estaba.
    pub fn fill(&self, transaction: u64, store: u32, index: u32, key: &[u8], entries: Vec<Key>) -> Result<(), Trouble> {
        let list: Vec<(u32, Key)> = entries.iter().map(|entry| (index, entry.clone())).collect();
        self.change(transaction, cost(key, 0, &list), |book, changes| book.fill(changes, store, index, key, entries))
    }

    pub fn delete(&self, transaction: u64, store: u32, range: &Range) -> Result<(), Trouble> {
        self.change(transaction, Size::default(), |book, changes| {
            book.delete(changes, store, range);
            Ok(())
        })
    }

    pub fn clear(&self, transaction: u64, store: u32) -> Result<(), Trouble> {
        self.change(transaction, Size::default(), |book, changes| {
            book.clear(changes, store);
            Ok(())
        })
    }

    /// El siguiente número del generador de un almacén. Nada si ya no quedan.
    pub fn next_key(&self, transaction: u64, store: u32) -> Result<Option<u64>, Trouble> {
        self.change(transaction, Size::default(), |book, changes| Ok(book.next_key(changes, store)))
    }

    pub fn raise_key(&self, transaction: u64, store: u32, used: u64) -> Result<(), Trouble> {
        self.change(transaction, Size::default(), |book, changes| {
            book.raise_key(changes, store, used);
            Ok(())
        })
    }

    /// Los registros de un trozo, hasta `most` y sin pasar mucho de `room` octetos. Con `skip` se saltan unos cuantos.
    pub fn rows(&self, transaction: u64, walk: &Walk<'_>) -> Result<Vec<Row>, Trouble> {
        let mut site = lock(&self.site);
        let (book, journal, _) = site.part(transaction)?;
        let after = walk.after.as_ref().map(|(key, primary)| (&key[..], &primary[..]));
        let found = book.walk(walk.store, walk.index, walk.range, walk.is_back, walk.is_unique, after);
        let (mut out, mut size) = (Vec::new(), 0);
        for found in found.skip(walk.skip).take(walk.most) {
            size += found.key.len() + found.primary.len() + if walk.wants_values { found.value.len() } else { 0 };
            if size > walk.room && !out.is_empty() {
                break;
            }
            let value = match (&found.value, journal) {
                _ if !walk.wants_values => None,
                (Slot::Memory(bytes), _) => Some(bytes.clone()),
                (slot, Some(journal)) => Some(journal.read(slot)?),
                _ => return Err(Trouble::Gone),
            };
            out.push(Row { key: found.key, primary: found.primary, value });
        }
        Ok(out)
    }

    pub fn count(&self, transaction: u64, store: u32, index: u32, range: &Range) -> Result<usize, Trouble> {
        let mut site = lock(&self.site);
        let (book, ..) = site.part(transaction)?;
        Ok(book.count_records(store, index, range))
    }

    // ------------------------------------------------------------------ cambiar cómo es

    pub fn create_store(&self, transaction: u64, name: &[u8], path: String, is_auto: bool) -> Result<u32, Trouble> {
        let more = Size { stored: 128 + name.len() + path.len(), held: 256 + name.len() + path.len() };
        self.change(transaction, more, |book, changes| {
            Ok(book.create_store(changes, Store::new(name.into(), path, is_auto)))
        })
    }

    pub fn create_index(&self, transaction: u64, store: u32, plan: IndexPlan) -> Result<u32, Trouble> {
        let size = plan.name.len() + plan.path.len();
        let more = Size { stored: 128 + size, held: 256 + size };
        self.change(transaction, more, |book, changes| Ok(book.create_index(changes, store, plan)))
    }

    /// Quita un almacén, o uno de sus índices.
    pub fn remove(&self, transaction: u64, store: u32, index: Option<u32>) -> Result<(), Trouble> {
        self.change(transaction, Size::default(), |book, changes| {
            match index {
                Some(index) => book.delete_index(changes, store, index),
                None => book.delete_store(changes, store),
            }
            Ok(())
        })
    }

    pub fn rename(&self, transaction: u64, store: u32, index: Option<u32>, name: &[u8]) -> Result<(), Trouble> {
        let more = Size { stored: name.len(), held: name.len() };
        self.change(transaction, more, |book, changes| {
            match index {
                Some(index) => book.rename_index(changes, store, index, name.into()),
                None => book.rename_store(changes, store, name.into()),
            }
            changes.weight += name.len() + 64;
            Ok(())
        })
    }

    // ------------------------------------------------------------------ cuánto

    pub fn estimate(&self) -> Estimate {
        let mut site = lock(&self.site);
        site.read_bases(&self.vault);
        Estimate { usage: site.size.stored, quota: self.vault.limits.stored, is_persisted: site.is_persisted }
    }

    /// Lo que ocupa una de sus bases.
    pub fn size_of(&self, name: &[u8]) -> usize {
        lock(&self.site).bases.get(name).map_or(0, |base| base.size.stored)
    }

    /// Pide que lo suyo no se borre para hacer sitio a otros.
    pub fn persist(&self) -> bool {
        let mut site = lock(&self.site);
        site.is_persisted = true;
        site.write_card().is_ok()
    }
}

/// Qué registros leer.
pub(crate) struct Walk<'a> {
    pub store: u32,
    /// 0 para el propio almacén.
    pub index: u32,
    pub range: &'a Range,
    pub is_back: bool,
    pub is_unique: bool,
    /// Los que haya después de este: su clave y la de su registro.
    pub after: Option<(Vec<u8>, Vec<u8>)>,
    pub skip: usize,
    pub most: usize,
    pub room: usize,
    pub wants_values: bool,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let mut site = lock(&self.site);
        let mine: Vec<u64> = site
            .bases
            .values()
            .flat_map(|base| &base.connections)
            .filter(|connection| Arc::ptr_eq(&connection.listener, &self.listener))
            .map(|connection| connection.id)
            .collect();
        for id in self.requests.take() {
            let Some(name) = site.owners.get(&id).cloned() else { continue };
            if let Some(base) = site.bases.get_mut(&name) {
                // La que está cambiando la versión acaba con su transacción.
                base.requests.retain(|request| request.id != id || matches!(request.stage, Stage::Upgrading));
                if !base.requests.iter().any(|request| request.id == id) {
                    site.owners.remove(&id);
                }
            }
            site.advance(&self.vault, &name);
        }
        for connection in mine {
            let Some(name) = site.owners.get(&connection).cloned() else { continue };
            let own = site.bases.get(&name).into_iter().flat_map(|base| &base.transactions);
            let own: Vec<u64> = own.filter(|t| t.connection == connection).map(|t| t.id).collect();
            for transaction in own {
                let _ = site.finish(&self.vault, transaction, false);
            }
            site.close(&self.vault, connection);
        }
    }
}
