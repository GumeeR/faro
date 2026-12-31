//! El contenido de una base de datos: sus almacenes, sus índices y lo que hace falta para deshacer lo que no llegue a confirmarse.
//!
//! Las claves están en memoria, en árboles; los valores, en el disco si lo hay. Una clave es una cadena de octetos hecha para que compararla octeto a
//! octeto dé el orden de la norma (`prelude/keys.js`), así que aquí no se sabe qué hay dentro.

use faro_base::hash::{HashMap, HashSet};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

use super::Trouble;

pub(crate) type Key = Box<[u8]>;

/// Lo que ocupa en memoria cada registro y cada entrada de índice, además de sus claves.
const RECORD_WEIGHT: usize = 112;
const ENTRY_WEIGHT: usize = 72;

/// Dónde está un valor.
#[derive(Clone, Debug)]
pub(super) enum Slot {
    Memory(Arc<[u8]>),
    /// En el diario: desde dónde, cuánto mide y su suma.
    Disk {
        at: u64,
        len: u32,
        sum: u32,
    },
}

impl Slot {
    pub fn len(&self) -> usize {
        match self {
            Slot::Memory(bytes) => bytes.len(),
            Slot::Disk { len, .. } => *len as usize,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Record {
    pub value: Slot,
    /// Con qué claves está en cada índice. Las de un índice que ya no existe no cuentan.
    pub entries: Vec<(u32, Key)>,
}

/// Cómo es un índice.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IndexPlan {
    pub name: Key,
    /// La ruta de su clave, como la escribe la parte de JavaScript.
    pub path: String,
    pub is_unique: bool,
    pub is_multiple: bool,
}

pub(super) struct Index {
    pub plan: IndexPlan,
    /// Clave del índice y clave del registro.
    pub entries: BTreeSet<(Key, Key)>,
}

pub(super) struct Store {
    pub name: Key,
    pub path: String,
    pub is_auto: bool,
    /// El siguiente número que dará su generador de claves.
    pub next: u64,
    pub records: BTreeMap<Key, Record>,
    pub indexes: BTreeMap<u32, Index>,
}

impl Store {
    pub fn new(name: Key, path: String, is_auto: bool) -> Store {
        Store { name, path, is_auto, next: 1, records: BTreeMap::new(), indexes: BTreeMap::new() }
    }
}

/// Lo que ocupa algo: en el disco, o donde estén los valores, y en memoria.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) struct Size {
    pub stored: usize,
    pub held: usize,
}

fn size_of(key: &[u8], record: &Record) -> Size {
    let len = record.value.len();
    let size = cost(key, len, &record.entries);
    let is_here = matches!(record.value, Slot::Memory(_));
    Size { held: if is_here { size.held } else { size.held - len }, ..size }
}

/// Lo que ocuparía un registro nuevo.
pub(super) fn cost(key: &[u8], len: usize, entries: &[(u32, Key)]) -> Size {
    let entries: usize = entries.iter().map(|(_, own)| ENTRY_WEIGHT + 2 * own.len() + key.len()).sum();
    Size { stored: key.len() + len + 32 + entries / 2, held: RECORD_WEIGHT + key.len() + entries + len }
}

/// Un trozo del orden de las claves.
#[derive(Clone, Debug, Default)]
pub(crate) struct Range {
    pub lower: Option<(Vec<u8>, bool)>,
    pub upper: Option<(Vec<u8>, bool)>,
}

impl Range {
    fn contains(&self, key: &[u8]) -> bool {
        let is_above = self.lower.as_ref().is_none_or(|(low, is_open)| key > &low[..] || (!is_open && key == &low[..]));
        is_above && self.upper.as_ref().is_none_or(|(high, is_open)| key < &high[..] || (!is_open && key == &high[..]))
    }

    /// No cabe nada: los árboles de la biblioteca no admiten que se les pida algo así.
    fn is_empty(&self) -> bool {
        match (&self.lower, &self.upper) {
            (Some((low, low_open)), Some((high, high_open))) => {
                low > high || (low == high && (*low_open || *high_open))
            }
            _ => false,
        }
    }

    fn bounds(&self) -> (Bound<&[u8]>, Bound<&[u8]>) {
        fn side(side: Option<&(Vec<u8>, bool)>) -> Bound<&[u8]> {
            match side {
                None => Bound::Unbounded,
                Some((key, true)) => Bound::Excluded(key),
                Some((key, false)) => Bound::Included(key),
            }
        }
        (side(self.lower.as_ref()), side(self.upper.as_ref()))
    }
}

/// Un registro encontrado: su clave en lo que se recorre, su clave de verdad y su valor.
pub(super) struct Found {
    pub key: Key,
    pub primary: Key,
    pub value: Slot,
}

/// Lo que ha cambiado una transacción, para escribirlo si se confirma y para deshacerlo si no.
#[derive(Default)]
pub(super) struct Changes {
    undo: Vec<Undo>,
    /// Los registros que hay que escribir, o borrar si ya no están. El booleano dice si solo han cambiado sus entradas.
    pub touched: BTreeMap<(u32, Key), bool>,
    /// Los almacenes que se han vaciado antes de lo que digan los demás campos.
    pub cleared: HashSet<u32>,
    /// Los generadores que han avanzado.
    pub counted: HashMap<u32, u64>,
    /// Han cambiado la versión, los almacenes o los índices.
    pub has_new_plan: bool,
    /// Los almacenes y los índices que no existían antes: de lo que tuvieran no hay que acordarse.
    created: HashSet<u32>,
    /// Lo que ocupa todo esto.
    pub weight: usize,
}

enum Undo {
    Version(u64),
    Record(u32, Key, Option<Record>),
    /// El contenido entero de un almacén.
    Contents(u32, BTreeMap<Key, Record>, HashMap<u32, BTreeSet<(Key, Key)>>),
    Store(u32, Option<Box<Store>>),
    StoreName(u32, Key),
    Index(u32, u32, Option<Index>),
    IndexName(u32, u32, Key),
}

#[derive(Default)]
pub(super) struct Book {
    pub version: u64,
    pub stores: BTreeMap<u32, Store>,
    /// El último número que se ha dado a un almacén o a un índice. No se repiten nunca.
    pub last_id: u32,
    pub size: Size,
    /// Lo que ocupa saber cómo es: los nombres y las rutas. Se mide cada vez que cambia.
    pub plan: usize,
}

impl Book {
    pub fn measure_plan(&mut self) {
        let index = |index: &Index| RECORD_WEIGHT + index.plan.name.len() + index.plan.path.len();
        let store = |store: &Store| {
            RECORD_WEIGHT + store.name.len() + store.path.len() + store.indexes.values().map(index).sum::<usize>()
        };
        self.plan = self.stores.values().map(store).sum();
    }

    /// Lo que ocupa todo.
    pub fn total(&self) -> Size {
        Size { stored: self.size.stored + self.plan, held: self.size.held + self.plan }
    }

    fn count(&mut self, size: Size, is_more: bool) {
        let change =
            |total: &mut usize, by: usize| *total = if is_more { *total + by } else { total.saturating_sub(by) };
        change(&mut self.size.stored, size.stored);
        change(&mut self.size.held, size.held);
    }

    /// Pone, cambia o quita un registro, con sus entradas en los índices. Devuelve el que había.
    pub fn replace(&mut self, store: u32, key: &[u8], new: Option<Record>) -> Option<Record> {
        let own = self.stores.get_mut(&store)?;
        let key: Key = key.into();
        let old = own.records.remove(&key);
        for (index, entry) in old.iter().flat_map(|record| &record.entries) {
            if let Some(index) = own.indexes.get_mut(index) {
                index.entries.remove(&(entry.clone(), key.clone()));
            }
        }
        let sizes = (old.as_ref().map(|r| size_of(&key, r)), new.as_ref().map(|r| size_of(&key, r)));
        if let Some(record) = new {
            for (index, entry) in &record.entries {
                if let Some(index) = own.indexes.get_mut(index) {
                    index.entries.insert((entry.clone(), key.clone()));
                }
            }
            own.records.insert(key, record);
        }
        if let Some(size) = sizes.0 {
            self.count(size, false);
        }
        if let Some(size) = sizes.1 {
            self.count(size, true);
        }
        old
    }

    /// El valor de un registro ya está escrito en ese sitio.
    pub fn settle(&mut self, store: u32, key: &[u8], slot: Slot) {
        let record = self.stores.get_mut(&store).and_then(|store| store.records.get_mut(key));
        if let Some(record) = record {
            let old = std::mem::replace(&mut record.value, slot);
            if let Slot::Memory(bytes) = old {
                self.size.held = self.size.held.saturating_sub(bytes.len());
            }
        }
    }

    /// Lo mismo, apuntándolo para poder deshacerlo.
    fn change(&mut self, changes: &mut Changes, store: u32, key: &[u8], new: Option<Record>) {
        let at = (store, Key::from(key));
        let old = self.replace(store, key, new);
        // Lo que ya se había tocado, o está en un almacén que se ha vaciado, ya tiene apuntado lo de antes.
        let is_known = changes.cleared.contains(&store) || changes.touched.contains_key(&at);
        if !is_known && !changes.created.contains(&store) {
            changes.weight += old.as_ref().map_or(0, |old| size_of(key, old).held);
            changes.undo.push(Undo::Record(store, key.into(), old));
        }
        if changes.touched.insert(at, false).is_none() {
            changes.weight += RECORD_WEIGHT + 2 * key.len();
        }
    }

    /// Guarda un registro. Con `is_new`, falla si esa clave ya está.
    pub fn put(
        &mut self,
        changes: &mut Changes,
        store: u32,
        key: &[u8],
        value: Vec<u8>,
        mut entries: Vec<(u32, Key)>,
        is_new: bool,
    ) -> Result<(), Trouble> {
        let own = self.stores.get(&store).ok_or(Trouble::Gone)?;
        if is_new && own.records.contains_key(key) {
            return Err(Trouble::Exists);
        }
        entries.sort_unstable();
        entries.dedup();
        for (index, entry) in &entries {
            let Some(index) = own.indexes.get(index) else { continue };
            let from = (Bound::Included((entry.clone(), Key::default())), Bound::Unbounded);
            let mut same = index.entries.range(from).take_while(|(other, _)| other == entry);
            if index.plan.is_unique && same.any(|(_, primary)| &**primary != key) {
                return Err(Trouble::Repeated(index.plan.name.clone()));
            }
        }
        self.change(changes, store, key, Some(Record { value: Slot::Memory(value.into()), entries }));
        Ok(())
    }

    /// Añade las entradas de un índice nuevo a un registro que ya estaba.
    pub fn fill(
        &mut self,
        changes: &mut Changes,
        store: u32,
        index: u32,
        key: &[u8],
        entries: Vec<Key>,
    ) -> Result<(), Trouble> {
        let own = self.stores.get(&store).ok_or(Trouble::Gone)?;
        let mut record = own.records.get(key).ok_or(Trouble::Gone)?.clone();
        let plan = &own.indexes.get(&index).ok_or(Trouble::Gone)?;
        for entry in &entries {
            let from = (Bound::Included((entry.clone(), Key::default())), Bound::Unbounded);
            if plan.plan.is_unique
                && plan.entries.range(from).next().is_some_and(|(other, primary)| other == entry && &**primary != key)
            {
                return Err(Trouble::Repeated(plan.plan.name.clone()));
            }
        }
        record.entries.extend(entries.into_iter().map(|entry| (index, entry)));
        self.replace(store, key, Some(record));
        // Si se deshace, el índice desaparece entero, y lo que quede apuntado de él no cuenta.
        changes.touched.entry((store, key.into())).or_insert(true);
        Ok(())
    }

    pub fn delete(&mut self, changes: &mut Changes, store: u32, range: &Range) {
        let Some(own) = self.stores.get(&store) else { return };
        if range.is_empty() {
            return;
        }
        let keys: Vec<Key> = own.records.range::<[u8], _>(range.bounds()).map(|(key, _)| key.clone()).collect();
        for key in keys {
            self.change(changes, store, &key, None);
        }
    }

    pub fn clear(&mut self, changes: &mut Changes, store: u32) {
        let Some(own) = self.stores.get_mut(&store) else { return };
        let records = std::mem::take(&mut own.records);
        let entries = own.indexes.iter_mut().map(|(id, index)| (*id, std::mem::take(&mut index.entries))).collect();
        for (key, record) in &records {
            self.count(size_of(key, record), false);
        }
        changes.touched.retain(|(own, _), _| *own != store);
        // Si ya se había vaciado, lo que hay ahora es de esta misma transacción y no hay que recuperarlo.
        if changes.cleared.insert(store) && !changes.created.contains(&store) {
            changes.undo.push(Undo::Contents(store, records, entries));
        }
    }

    /// El siguiente número del generador de claves, o nada si ya no quedan.
    pub fn next_key(&mut self, changes: &mut Changes, store: u32) -> Option<u64> {
        let next = self.stores.get(&store)?.next;
        (next <= MAX_KEY).then(|| self.raise_key(changes, store, next))?;
        Some(next)
    }

    /// Una clave puesta a mano hace que las siguientes sean mayores.
    pub fn raise_key(&mut self, changes: &mut Changes, store: u32, used: u64) {
        if let Some(own) = self.stores.get_mut(&store).filter(|own| used >= own.next) {
            changes.counted.entry(store).or_insert(own.next);
            own.next = used.min(MAX_KEY) + 1;
        }
    }

    // ------------------------------------------------------------------ buscar

    /// Lo que hay en un trozo de un almacén o de uno de sus índices, en orden o al revés, desde después de `after`, que es una clave y la del registro.
    /// Con `is_unique`, de cada clave solo el primero.
    pub fn walk<'a>(
        &'a self,
        store: u32,
        index: u32,
        range: &Range,
        is_back: bool,
        is_unique: bool,
        after: Option<(&[u8], &[u8])>,
    ) -> Box<dyn Iterator<Item = Found> + 'a> {
        let Some(own) = self.stores.get(&store) else { return Box::new(std::iter::empty()) };
        let mut range = range.clone();
        // Lo que ya se ha visto queda fuera.
        if let Some((key, _)) = after {
            let is_open = index == 0 || is_unique;
            let side = Some((key.to_vec(), is_open));
            if range.contains(key) {
                *(if is_back { &mut range.upper } else { &mut range.lower }) = side;
            }
        }
        if range.is_empty() {
            return Box::new(std::iter::empty());
        }
        if index == 0 {
            let found = |(key, record): (&Key, &Record)| Found {
                key: key.clone(),
                primary: key.clone(),
                value: record.value.clone(),
            };
            let all = own.records.range::<[u8], _>(range.bounds());
            return if is_back { Box::new(all.rev().map(found)) } else { Box::new(all.map(found)) };
        }
        let Some(index) = own.indexes.get(&index) else { return Box::new(std::iter::empty()) };
        let low = match &range.lower {
            None => Bound::Unbounded,
            // Después de todos los que tengan esa clave: la menor que es mayor que ella acaba en un cero.
            Some((key, true)) => Bound::Included(([&key[..], &[0]].concat().into(), Key::default())),
            Some((key, false)) => Bound::Included((key.clone().into(), Key::default())),
        };
        let high = match &range.upper {
            None => Bound::Unbounded,
            Some((key, true)) => Bound::Excluded((key.clone().into(), Key::default())),
            Some((key, false)) => Bound::Excluded(([&key[..], &[0]].concat().into(), Key::default())),
        };
        // Entre los que comparten clave, se sigue por donde se iba.
        let seen = after.filter(|(key, _)| !is_unique && range.contains(key));
        let seen = seen.map(|(key, primary)| Bound::Excluded((Key::from(key), Key::from(primary))));
        let (low, high) = match seen {
            Some(seen) if is_back => (low, seen),
            Some(seen) => (seen, high),
            None => (low, high),
        };
        let found = |(key, primary): &(Key, Key)| {
            let value = own.records.get(primary)?.value.clone();
            Some(Found { key: key.clone(), primary: primary.clone(), value })
        };
        let all = index.entries.range((low, high));
        if !is_back {
            let mut last: Option<Key> = None;
            let is_first = move |entry: &&(Key, Key)| {
                let is_repeated = is_unique && last.as_ref() == Some(&entry.0);
                last = Some(entry.0.clone());
                !is_repeated
            };
            return Box::new(all.filter(is_first).filter_map(found));
        }
        if !is_unique {
            return Box::new(all.rev().filter_map(found));
        }
        // Al revés y sin repetir, de cada clave se da el primero, no el último.
        let mut last: Option<Key> = None;
        let entries = &index.entries;
        let firsts = all.rev().filter_map(move |(key, _)| {
            if last.as_ref() == Some(key) {
                return None;
            }
            last = Some(key.clone());
            entries.range((Bound::Included((key.clone(), Key::default())), Bound::Unbounded)).next()
        });
        Box::new(firsts.filter_map(found))
    }

    pub fn count_records(&self, store: u32, index: u32, range: &Range) -> usize {
        let is_whole = range.lower.is_none() && range.upper.is_none();
        match self.stores.get(&store) {
            Some(own) if is_whole && index == 0 => own.records.len(),
            Some(own) if is_whole => own.indexes.get(&index).map_or(0, |index| index.entries.len()),
            _ => self.walk(store, index, range, false, false, None).count(),
        }
    }

    // ------------------------------------------------------------------ cambiar cómo es

    pub fn set_version(&mut self, changes: &mut Changes, version: u64) {
        changes.has_new_plan = true;
        changes.undo.push(Undo::Version(std::mem::replace(&mut self.version, version)));
    }

    pub fn create_store(&mut self, changes: &mut Changes, store: Store) -> u32 {
        self.last_id += 1;
        changes.weight += store.name.len() + store.path.len();
        changes.has_new_plan = true;
        changes.created.insert(self.last_id);
        changes.weight += RECORD_WEIGHT;
        changes.undo.push(Undo::Store(self.last_id, None));
        self.stores.insert(self.last_id, store);
        self.last_id
    }

    pub fn delete_store(&mut self, changes: &mut Changes, id: u32) {
        let Some(store) = self.stores.remove(&id) else { return };
        for (key, record) in &store.records {
            self.count(size_of(key, record), false);
        }
        changes.has_new_plan = true;
        changes.touched.retain(|(own, _), _| *own != id);
        if !changes.created.contains(&id) {
            changes.weight += store.records.iter().map(|(key, record)| size_of(key, record).held).sum::<usize>();
            changes.undo.push(Undo::Store(id, Some(Box::new(store))));
        }
    }

    pub fn rename_store(&mut self, changes: &mut Changes, id: u32, name: Key) {
        if let Some(store) = self.stores.get_mut(&id) {
            changes.has_new_plan = true;
            changes.undo.push(Undo::StoreName(id, std::mem::replace(&mut store.name, name)));
        }
    }

    pub fn create_index(&mut self, changes: &mut Changes, store: u32, plan: IndexPlan) -> u32 {
        self.last_id += 1;
        changes.weight += plan.name.len() + plan.path.len();
        if let Some(own) = self.stores.get_mut(&store) {
            own.indexes.insert(self.last_id, Index { plan, entries: BTreeSet::new() });
            changes.has_new_plan = true;
            changes.created.insert(self.last_id);
            changes.weight += RECORD_WEIGHT;
            changes.undo.push(Undo::Index(store, self.last_id, None));
        }
        self.last_id
    }

    pub fn delete_index(&mut self, changes: &mut Changes, store: u32, id: u32) {
        if let Some(index) = self.stores.get_mut(&store).and_then(|own| own.indexes.remove(&id)) {
            changes.has_new_plan = true;
            // Las entradas siguen contadas en sus registros.
            if !changes.created.contains(&id) {
                changes.undo.push(Undo::Index(store, id, Some(index)));
            }
        }
    }

    pub fn rename_index(&mut self, changes: &mut Changes, store: u32, id: u32, name: Key) {
        if let Some(index) = self.stores.get_mut(&store).and_then(|own| own.indexes.get_mut(&id)) {
            changes.has_new_plan = true;
            changes.undo.push(Undo::IndexName(store, id, std::mem::replace(&mut index.plan.name, name)));
        }
    }

    /// Deja todo como estaba.
    pub fn undo(&mut self, changes: Changes) {
        for (id, next) in changes.counted {
            if let Some(store) = self.stores.get_mut(&id) {
                store.next = next;
            }
        }
        for undo in changes.undo.into_iter().rev() {
            match undo {
                Undo::Version(version) => self.version = version,
                Undo::Record(store, key, old) => drop(self.replace(store, &key, old)),
                Undo::Contents(store, records, entries) => {
                    let current: Vec<Key> =
                        self.stores.get(&store).map_or(Vec::new(), |own| own.records.keys().cloned().collect());
                    current.iter().for_each(|key| drop(self.replace(store, key, None)));
                    records.iter().for_each(|(key, record)| self.count(size_of(key, record), true));
                    if let Some(own) = self.stores.get_mut(&store) {
                        own.records = records;
                        for (id, entries) in entries {
                            if let Some(index) = own.indexes.get_mut(&id) {
                                index.entries = entries;
                            }
                        }
                    }
                }
                Undo::Store(id, old) => {
                    if let Some(store) = self.stores.remove(&id) {
                        store.records.iter().for_each(|(key, record)| self.count(size_of(key, record), false));
                    }
                    if let Some(store) = old {
                        store.records.iter().for_each(|(key, record)| self.count(size_of(key, record), true));
                        self.stores.insert(id, *store);
                    }
                }
                Undo::StoreName(id, name) => {
                    if let Some(store) = self.stores.get_mut(&id) {
                        store.name = name;
                    }
                }
                Undo::Index(store, id, old) => {
                    if let Some(own) = self.stores.get_mut(&store) {
                        own.indexes.remove(&id);
                        if let Some(index) = old {
                            own.indexes.insert(id, index);
                        }
                    }
                }
                Undo::IndexName(store, id, name) => {
                    if let Some(index) = self.stores.get_mut(&store).and_then(|own| own.indexes.get_mut(&id)) {
                        index.plan.name = name;
                    }
                }
            }
        }
    }
}

/// La mayor clave que da un generador: desde ahí un `Number` ya no distingue un entero del siguiente.
pub(super) const MAX_KEY: u64 = 1 << 53;
