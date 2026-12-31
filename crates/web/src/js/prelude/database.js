// `indexedDB`. Lo que se guarda lo lleva la parte de Rust; aquí están las reglas: cuándo se puede usar una transacción, en qué orden se atiende lo que se
// pide, qué sucesos salen y qué pasa cuando algo falla.
//
// Cada petición es una tarea. Se hace justo antes de contar cómo ha ido, y mientras se cuenta, con las microtareas de cada función incluidas, se puede
// pedir más en su transacción. Cuando no queda nada pedido, la transacción se confirma sola.
const G = globalThis, { fail, fire } = faro, { publish, made, illegal, on } = faro.streams;
const { need, isBinary, encode, decode, compare, keyOf, limits, limitsOf, NUMBER, isObject, isPath, toPath, extract, entriesOf, canInject, inject, packPath, unpackPath } = faro.keys;
const GONE = 'The object store has been deleted.', INDEX_GONE = 'The index or its object store has been deleted.', TAKEN = 'An object store with the specified name already exists.', INDEX_TAKEN = 'An index with the specified name already exists.', NO_STORE = 'The specified object store was not found.', NO_INDEX = 'The specified index was not found.';
const FINISHED = 'The transaction has finished.', INACTIVE = 'The transaction is not active.', READ_ONLY = 'The transaction is read-only.', NOT_UPGRADE = 'The database is not running a version change transaction.', MOVING = 'The cursor is being iterated or has iterated past its end.';
const AGAIN = Symbol('otra vez'), DIRECTIONS = ['next', 'nextunique', 'prev', 'prevunique'], MAX_VALUE = 127 * 1048576, BATCH = 256;

const names = (all) => G.DOMStringList.from([...all].sort((a, b) => compare(a, b)));
const error = (name, message) => new DOMException(message, name);
/** Un entero de los de Web IDL con `[EnforceRange]`. */
const whole = (x, most, what, type) => {
  const n = Math.trunc(Number(x));
  if (!Number.isFinite(n)) throw new TypeError(`${what}Value is not of type '${type}'.`);
  if (n < 0 || n > most) throw new TypeError(`${what}Value is outside the '${type}' value range.`);
  return n + 0;
};
const oneOf = (x, list, type, what) => { x = String(x); if (!list.includes(x)) throw new TypeError(`${what}The provided value '${x}' is not a valid enum value of type ${type}.`); return x; };
/** Lo que contesta la parte de Rust cuando no puede. `why` es cada motivo, con su error. */
const KINDS = new Set(['gone', 'exists', 'repeated', 'full', 'disk']), troubleOf = (answer) => (Array.isArray(answer) && answer.length === 2 && KINDS.has(answer[0]) ? answer : null);
/** Algo que no solo estropea una petición, sino la transacción entera. */
class Ruin { constructor(cause) { this.cause = cause; } }
const quota = () => error('QuotaExceededError', 'The current transaction exceeded its quota limitations.');
const checked = (answer) => {
  const trouble = troubleOf(answer);
  if (!trouble) return answer;
  const [kind, more] = trouble;
  if (kind === 'exists') throw error('ConstraintError', 'Key already exists in the object store.');
  if (kind === 'repeated') throw error('ConstraintError', repeated(more));
  throw new Ruin(kind === 'full' ? quota() : error('UnknownError', kind === 'disk' ? `Internal error: ${more}` : 'Internal error.'));
};
const repeated = (name) => `Unable to add key to index '${name}': at least one key does not satisfy the uniqueness requirements.`;

// ---------------------------------------------------------------------- peticiones

let stateOf, databaseOf, transactionOf, storeOf, indexOf, cursorOf;
const forbid = (key, name) => { if (key !== made) throw new TypeError(`Failed to construct '${name}': Illegal constructor`); };
class IDBRequest extends EventTarget {
  #s;
  static { stateOf = (x) => (isObject(x) && #s in x ? x.#s : illegal()); }
  constructor(key, source = null, transaction = null) {
    forbid(key, new.target.name);
    super();
    this.#s = { self: this, source, transaction, isDone: false, result: undefined, error: null, work: null };
    if (transaction) faro.setParent(this, transaction);
  }
  get result() { return finished(this, 'result').result; }
  get error() { return finished(this, 'error').error; }
  get source() { return stateOf(this).source; }
  get transaction() { return stateOf(this).transaction; }
  get readyState() { return stateOf(this).isDone ? 'done' : 'pending'; }
}
const finished = (r, name) => { const s = stateOf(r); return s.isDone ? s : fail('InvalidStateError', `Failed to read the '${name}' property from 'IDBRequest': The request has not finished.`); };
class IDBOpenDBRequest extends IDBRequest {}
faro.handlers(IDBRequest.prototype, ['success', 'error']);
faro.handlers(IDBOpenDBRequest.prototype, ['blocked', 'upgradeneeded']);

class IDBVersionChangeEvent extends Event {
  #old; #new; #loss;
  constructor(type, init = {}) {
    if (!arguments.length) throw new TypeError("Failed to construct 'IDBVersionChangeEvent': 1 argument required, but only 0 present.");
    super(type);
    const { newVersion = null, oldVersion = 0, dataLoss = 'none' } = init ?? {};
    this.#new = newVersion === null ? null : Number(newVersion); this.#old = Number(oldVersion); this.#loss = String(dataLoss);
  }
  get oldVersion() { return this.#old; }
  get newVersion() { return this.#new; }
  get dataLoss() { return this.#loss; }
  get dataLossMessage() { return ''; }
}
const changed = (type, oldVersion, newVersion) => new IDBVersionChangeEvent(type, { oldVersion, newVersion });

// ---------------------------------------------------------------------- transacciones

const running = new Map();
const newTransaction = (db, id, isReady, mode, scope, durability, opener = null) => {
  const t = { self: null, db, id, isReady, mode, scope, durability, opener, error: null, status: 'active', queue: [], current: null, stores: new Map(), before: null };
  t.self = new IDBTransaction(made, t);
  faro.setParent(t.self, db.self);
  running.set(id, t);
  return t;
};
/** Deja algo hecho a nombre de una transacción: una petición, si `request` lo es, o algo de lo que no se avisa. */
const place = (t, request, work) => {
  if (request) { const s = stateOf(request); s.isDone = false; s.result = undefined; s.error = null; s.work = work; t.queue.push(s); } else t.queue.push({ self: null, work });
  if (t.isReady) schedule(t);
  return request;
};
const ask = (t, source, work) => place(t, new IDBRequest(made, source, t.self), work);
const schedule = (t) => faro.dispatchLater(() => step(t), (isAllowed, hasFailed) => afterEvent(t, isAllowed, hasFailed));
const step = (t) => {
  if (t.status === 'finished' || !t.queue.length) return undefined;
  const s = t.queue[0];
  let result, cause = null;
  try { result = s.work(); } catch (e) {
    if (e instanceof Ruin) { abort(t, e.cause); return undefined; }
    cause = e;
  }
  if (result === AGAIN) { schedule(t); return undefined; }
  t.queue.shift();
  if (!s.self) { if (cause) abort(t, cause); else finish(t); return undefined; }
  s.isDone = true; s.result = result; s.error = cause; s.work = null;
  t.current = cause;
  if (t.status === 'inactive') t.status = 'active';
  return [s.self, cause ? new Event('error', { bubbles: true, cancelable: true }) : new Event('success')];
};
/** Ya se ha contado cómo ha ido algo de una transacción. */
const afterEvent = (t, isAllowed, hasFailed) => {
  const cause = t.current;
  t.current = null;
  if (t.status === 'active') t.status = 'inactive';
  if (t.status === 'finished') return;
  if (hasFailed) abort(t, error('AbortError', 'Uncaught exception in event handler.'));
  else if (cause && isAllowed) abort(t, cause);
  else finish(t);
};
/** La confirma si no le queda nada por hacer. */
const finish = (t) => {
  if (t.queue.length || t.status === 'finished' || t.status === 'active') return;
  // Aunque no le haya llegado el turno, ya no admite nada.
  if (!t.isReady) { t.status = 'committing'; return; }
  t.status = 'finished';
  running.delete(t.id);
  const trouble = troubleOf(faro.databaseCommit(t.id));
  if (trouble) { fallen(t, trouble[0] === 'full' ? quota() : error('UnknownError', `Internal error committing transaction.`)); return; }
  faro.dispatchLater(() => [t.self, new Event('complete')], () => {
    const { opener, db } = t;
    if (!opener) return;
    db.upgrade = null;
    opener.transaction = null;
    faro.setParent(opener.self, null);
    if (db.isClosing) refuse(opener, error('AbortError', 'The connection was closed.')); else faro.dispatchLater(() => [opener.self, new Event('success')], () => {});
  });
};
const abort = (t, cause) => {
  if (t.status === 'finished') return;
  t.status = 'finished';
  running.delete(t.id);
  faro.databaseAbort(t.id);
  fallen(t, cause);
};
/** Lo que se cuenta de una transacción que se ha deshecho. */
const fallen = (t, cause) => {
  t.error = cause;
  if (t.before) restore(t);
  for (const s of t.queue.splice(0)) {
    if (!s.self) continue;
    s.work = null;
    faro.dispatchLater(() => { s.isDone = true; s.result = undefined; s.error = error('AbortError', 'The transaction was aborted, so the request cannot be fulfilled.'); return [s.self, new Event('error', { bubbles: true, cancelable: true })]; }, () => {});
  }
  faro.dispatchLater(() => [t.self, new Event('abort', { bubbles: true })], () => {
    if (!t.opener) return;
    t.db.upgrade = null;
    refuse(t.opener, error('AbortError', 'Version change transaction was aborted in upgradeneeded event handler.'));
  });
};
/** Una petición de abrir o borrar que acaba mal. */
const refuse = (s, cause) => faro.dispatchLater(() => { s.isDone = true; s.result = undefined; s.error = cause; s.transaction = null; faro.setParent(s.self, null); return [s.self, new Event('error', { bubbles: true, cancelable: true })]; }, () => {});

/** Los almacenes y los índices vuelven a ser los de antes. */
const restore = (t) => {
  const { version, stores } = t.before, { db } = t, kept = new Set();
  db.version = version;
  db.stores = new Map();
  for (const [own, name, indexes] of stores) {
    kept.add(own);
    own.name = name; own.isGone = false; own.indexes = new Map();
    for (const [index, name] of indexes) { index.name = name; index.isGone = false; own.indexes.set(name, index); }
    db.stores.set(name, own);
  }
  for (const own of t.before.made) if (!kept.has(own)) { own.isGone = true; own.indexes = new Map(); }
};

class IDBTransaction extends EventTarget {
  #t;
  static { transactionOf = (x) => (isObject(x) && #t in x ? x.#t : illegal()); }
  constructor(key, t) { forbid(key, 'IDBTransaction'); super(); this.#t = t; }
  get objectStoreNames() { const t = transactionOf(this); return names(t.opener ? t.db.stores.keys() : t.scope); }
  get mode() { return transactionOf(this).mode; }
  get durability() { return transactionOf(this).durability; }
  get db() { return transactionOf(this).db.self; }
  get error() { return transactionOf(this).error; }
  objectStore(name) {
    const what = need(arguments, 1, 'objectStore', 'IDBTransaction'), t = transactionOf(this);
    name = String(name);
    if (t.status === 'finished' || t.status === 'committing') fail('InvalidStateError', what + FINISHED);
    const own = t.opener || t.scope.includes(name) ? t.db.stores.get(name) : undefined;
    return own ? handleOf(t, own) : fail('NotFoundError', what + NO_STORE);
  }
  commit() {
    const t = transactionOf(this), what = on('commit', 'IDBTransaction');
    if (t.status === 'finished' || t.status === 'committing') fail('InvalidStateError', what + FINISHED);
    if (t.status !== 'active') fail('InvalidStateError', what + INACTIVE);
    t.status = 'committing';
    finish(t);
  }
  abort() {
    const t = transactionOf(this);
    if (t.status === 'finished' || t.status === 'committing') fail('InvalidStateError', on('abort', 'IDBTransaction') + FINISHED);
    abort(t, null);
  }
}
faro.handlers(IDBTransaction.prototype, ['abort', 'complete', 'error']);
/** Comprueba que se le puede pedir algo. */
const ready = (t, what, isWrite = false, readOnly = READ_ONLY) => {
  if (t.status !== 'active') fail('TransactionInactiveError', what + (t.status === 'inactive' ? INACTIVE : FINISHED));
  if (isWrite && t.mode === 'readonly') fail('ReadOnlyError', what + readOnly);
};

// ---------------------------------------------------------------------- bases

const connections = new Map(), opening = new Map();
const planned = ([version, stores]) => [version, new Map(stores.map(([id, name, path, isAuto, indexes]) => [name, { id, name, keyPath: unpackPath(path), isAuto, isGone: false, indexes: new Map(indexes.map(([id, name, path, unique, multiEntry]) => [name, { id, name, keyPath: unpackPath(path), unique, multiEntry, isGone: false }])) }]))];

class IDBDatabase extends EventTarget {
  #d;
  static { databaseOf = (x) => (isObject(x) && #d in x ? x.#d : illegal()); }
  constructor(key, d) { forbid(key, 'IDBDatabase'); super(); this.#d = d; }
  get name() { return databaseOf(this).name; }
  get version() { return databaseOf(this).version; }
  get objectStoreNames() { return names(databaseOf(this).stores.keys()); }
  close() { const d = databaseOf(this); if (!d.isClosing) { d.isClosing = true; connections.delete(d.id); faro.databaseClose(d.id); } }
  createObjectStore(name, options = undefined) {
    const what = need(arguments, 1, 'createObjectStore', 'IDBDatabase'), d = databaseOf(this), t = d.upgrade;
    name = String(name);
    const path = options?.keyPath ?? null, isAuto = !!options?.autoIncrement, keyPath = path === null ? null : toPath(path);
    if (!t) fail('InvalidStateError', what + NOT_UPGRADE);
    ready(t, what);
    if (keyPath !== null && !isPath(keyPath)) fail('SyntaxError', what + 'The keyPath option is not a valid key path.');
    if (d.stores.has(name)) fail('ConstraintError', what + TAKEN);
    if (isAuto && (keyPath === '' || Array.isArray(keyPath))) fail('InvalidAccessError', what + 'The autoIncrement option was set but the keyPath option was empty or an array.');
    const id = plan(t, faro.databaseCreateStore(t.id, name, packPath(keyPath), isAuto)), own = { id, name, keyPath, isAuto, isGone: false, indexes: new Map() };
    d.stores.set(name, own);
    t.before.made.add(own);
    return handleOf(t, own);
  }
  deleteObjectStore(name) {
    const what = need(arguments, 1, 'deleteObjectStore', 'IDBDatabase'), d = databaseOf(this), t = d.upgrade;
    if (!t) fail('InvalidStateError', what + NOT_UPGRADE);
    ready(t, what);
    const own = d.stores.get(String(name)) ?? fail('NotFoundError', what + NO_STORE);
    d.stores.delete(own.name);
    own.isGone = true;
    for (const index of own.indexes.values()) index.isGone = true;
    place(t, null, () => checked(faro.databaseRemove(t.id, own.id, 0)));
  }
  transaction(scope, mode = 'readonly', options = undefined) {
    const what = need(arguments, 1, 'transaction', 'IDBDatabase'), d = databaseOf(this);
    let all = toPath(scope);
    all = [...new Set(Array.isArray(all) ? all : [all])];
    mode = oneOf(mode, ['readonly', 'readwrite', 'versionchange'], 'IDBTransactionMode', what);
    const durability = options?.durability === undefined ? 'default' : oneOf(options.durability, ['default', 'strict', 'relaxed'], 'IDBTransactionDurability', `${what}Failed to read the 'durability' property from 'IDBTransactionOptions': `);
    if (d.upgrade) fail('InvalidStateError', what + 'A version change transaction is running.');
    if (d.isClosing) fail('InvalidStateError', what + 'The database connection is closing.');
    if (!all.length) fail('InvalidAccessError', what + 'The storeNames parameter was empty.');
    const ids = all.map((name) => (d.stores.get(name) ?? fail('NotFoundError', what + 'One of the specified object stores was not found.')).id);
    if (mode === 'versionchange') throw new TypeError(what + "The mode provided ('versionchange') is not one of 'readonly' or 'readwrite'.");
    const begun = faro.databaseBegin(d.id, ids, mode === 'readwrite', durability === 'strict');
    if (troubleOf(begun)) fail('InvalidStateError', what + 'The database connection is closing.');
    const t = newTransaction(d, begun[0], begun[1], mode, all, durability);
    rest(t);
    return t.self;
  }
}
faro.handlers(IDBDatabase.prototype, ['abort', 'close', 'error', 'versionchange']);
/** Una transacción nueva se puede usar hasta que acabe lo que está en marcha. */
const rest = (t) => faro.afterJobs(() => { if (t.status === 'active') { t.status = 'inactive'; finish(t); } });
/** Lo que contesta la parte de Rust al cambiar cómo es la base. Si no cabe, se deshace todo. */
const plan = (t, answer) => {
  if (!troubleOf(answer)) return answer;
  abort(t, quota());
  throw t.error;
};

const requestOpen = (name, version, isDelete, what) => {
  const id = faro.canStore() ? faro.databaseOpen(name, version, isDelete) : undefined;
  if (id === undefined) fail('SecurityError', what + 'access to the Indexed Database API is denied in this context.');
  const request = new IDBOpenDBRequest(made);
  opening.set(id, { s: stateOf(request), name, version });
  return request;
};
class IDBFactory {
  constructor(key) { forbid(key, 'IDBFactory'); }
  open(name, version = undefined) {
    const what = need(arguments, 1, 'open', 'IDBFactory');
    name = `${name}`;
    if (version !== undefined) { version = whole(version, Number.MAX_SAFE_INTEGER, what, 'unsigned long long'); if (version === 0) throw new TypeError(what + 'The version provided must not be 0.'); }
    return requestOpen(name, version, false, what);
  }
  deleteDatabase(name) { const what = need(arguments, 1, 'deleteDatabase', 'IDBFactory'); return requestOpen(`${name}`, undefined, true, what); }
  cmp(first, second) { const what = need(arguments, 2, 'cmp', 'IDBFactory'), a = keyOf(first, what); return compare(a, keyOf(second, what)); }
  async databases() {
    const all = faro.canStore() ? faro.databaseList() : undefined;
    if (!all) fail('SecurityError', on('databases', 'IDBFactory') + 'Access to the IndexedDB API is denied in this context.');
    return all.map(([name, version]) => ({ name, version }));
  }
}

const opened = (id, connection, oldVersion, upgrade, plan) => {
  const own = opening.get(id), { s, name } = own ?? {};
  opening.delete(id);
  if (own?.opened) { own.opened(connection, upgrade, plan[1]); return; }
  if (!s) { faro.databaseClose(connection); return; }
  const [version, stores] = planned(plan), d = { self: null, id: connection, name, version, stores, isClosing: false, upgrade: null };
  d.self = new IDBDatabase(made, d);
  connections.set(connection, d);
  s.result = d.self;
  if (upgrade === null) { faro.dispatchLater(() => { s.isDone = true; return [s.self, new Event('success')]; }, () => {}); return; }
  const t = newTransaction(d, upgrade, true, 'versionchange', [], 'default', s);
  t.status = 'inactive';
  t.before = { version: oldVersion, made: new Set(), stores: [...stores.values()].map((own) => [own, own.name, [...own.indexes.values()].map((index) => [index, index.name])]) };
  d.upgrade = t;
  faro.dispatchLater(() => { s.isDone = true; s.transaction = t.self; t.status = 'active'; return [s.self, changed('upgradeneeded', oldVersion, version)]; }, (isAllowed, hasFailed) => afterEvent(t, true, hasFailed));
};
const NEWS = {
  opened,
  versionchange(id, oldVersion, newVersion) {
    faro.dispatchLater(() => {
      const d = connections.get(id);
      if (d?.self) return [d.self, changed('versionchange', oldVersion, newVersion)];
      faro.databaseHeard(id);
      return undefined;
    }, () => faro.databaseHeard(id));
  },
  blocked(id, oldVersion, newVersion) { const own = opening.get(id); if (own) faro.dispatchLater(() => [own.s.self, changed('blocked', oldVersion, newVersion)], () => {}); },
  deleted(id, oldVersion) {
    const own = opening.get(id);
    opening.delete(id);
    if (own) faro.dispatchLater(() => { own.s.isDone = true; return [own.s.self, changed('success', oldVersion, null)]; }, () => {});
  },
  failed(id, [kind, more]) {
    const own = opening.get(id);
    opening.delete(id);
    if (own?.failed) own.failed(kind === 'full' ? quota() : error('UnknownError', 'Unexpected internal error.'));
    else if (own) refuse(own.s, kind === 'older' ? error('VersionError', `The requested version (${own.version}) is less than the existing version (${more}).`) : kind === 'full' ? quota() : error('UnknownError', 'Internal error opening backing store for indexedDB.open.'));
  },
  ready(id) {
    const t = running.get(id);
    if (!t) return;
    if (t.go) { t.go(); return; }
    t.isReady = true;
    if (t.queue.length) t.queue.forEach(() => schedule(t)); else finish(t);
  },
  closed(id) {
    const d = connections.get(id);
    connections.delete(id);
    if (!d) return;
    if (d.closed) { d.closed(); return; }
    d.isClosing = true;
    for (const t of [...running.values()]) if (t.db === d) abort(t, error('AbortError', 'The database was closed because its data was cleared.'));
    faro.dispatchLater(() => [d.self, new Event('close')], () => {});
  },
};
faro.hook('databaseNews', (kind, ...args) => NEWS[kind](...args));
/** Lo que necesita `caches`, que guarda lo suyo en una base que no es de `indexedDB`. */
faro.database = { checked, troubleOf, opening, connections, running, reasonOf: (e) => (e instanceof Ruin ? e.cause : e), bytesFrom: (list) => { const bytes = faro.databasePack(list); return typeof bytes === 'string' ? bytes : fail('QuotaExceededError', 'Quota exceeded.'); } };

// ---------------------------------------------------------------------- leer: lo que comparten almacenes e índices

/** De dónde se lee: `{t, store, index, self}`. `check` comprueba que se puede. */
const rows = (from, [low, high, lowOpen, highOpen], flags, after, skip, most) => checked(faro.databaseRows(from.t.id, from.store.id, from.index?.id ?? 0, low, high, lowOpen, highOpen, flags, after?.[0], after?.[1], skip, most));
const open = (list) => faro.unpack(faro.unflat(list))[0];
const readOne = (from, query, what, wantsValue) => {
  ready(from.t, what);
  const range = limits(query, what, false);
  return ask(from.t, from.self, () => { const [, primary, list] = rows(from, range, wantsValue ? 4 : 0, null, 0, 1); return primary === undefined ? undefined : wantsValue ? open(list) : decode(primary); });
};
const count = (from, query, what) => {
  ready(from.t, what);
  const range = limits(query, what, true);
  return ask(from.t, from.self, () => checked(faro.databaseCount(from.t.id, from.store.id, from.index?.id ?? 0, ...range)));
};
/** Los argumentos de `getAll` y sus parecidas: sueltos o en un objeto. */
const isOptions = (x) => isObject(x) && !limitsOf(x) && !Array.isArray(x) && !isBinary(x) && faro.classOf(x) !== 'Date';
const readAll = (from, query, most, what, wantsValue, show) => {
  let direction = 'next';
  if (isOptions(query)) { most = query.count; direction = query.direction === undefined ? 'next' : oneOf(query.direction, DIRECTIONS, 'IDBCursorDirection', `${what}Failed to read the 'direction' property from 'IDBGetAllOptions': `); query = query.query; }
  most = most === undefined ? 0 : whole(most, 4294967295, what, 'unsigned long');
  ready(from.t, what);
  const range = limits(query, what, true), flags = flagsOf(direction) | (wantsValue ? 4 : 0);
  most ||= Infinity;
  return ask(from.t, from.self, () => {
    const out = [];
    for (let after = null; out.length < most;) {
      const found = rows(from, range, flags, after, 0, Math.min(BATCH * 16, most - out.length));
      if (!found.length) break;
      for (let i = 0; i < found.length; i += 3) out.push(show(found[i], found[i + 1], found[i + 2]));
      after = [found.at(-3), found.at(-2)];
    }
    return out;
  });
};
const flagsOf = (direction) => (direction.startsWith('prev') ? 1 : 0) | (direction.endsWith('unique') ? 2 : 0);
class IDBRecord {
  #key; #primary; #value;
  constructor(key, ...parts) { forbid(key, 'IDBRecord'); [this.#key, this.#primary, this.#value] = parts; }
  get key() { return this.#key; }
  get primaryKey() { return this.#primary; }
  get value() { return this.#value; }
}
const openCursor = (from, query, direction, what, wantsValue) => {
  direction = oneOf(direction, DIRECTIONS, 'IDBCursorDirection', what);
  ready(from.t, what);
  const c = { from, direction, range: limits(query, what, true), wantsValue, key: undefined, primary: undefined, value: undefined, isHere: false, self: null, request: null, shown: null };
  c.request = ask(from.t, from.self, () => move(c, 0, null, null));
  return c.request;
};

// ---------------------------------------------------------------------- almacenes

const handleOf = (t, own) => { let handle = t.stores.get(own); if (!handle) t.stores.set(own, (handle = new IDBObjectStore(made, { t, store: own, index: null, self: null, indexes: new Map() }))); return handle; };
/** Guarda un valor. `source` es quien lo pide, y `fixed`, la clave que tiene que tener si lo pide un cursor. */
const put = (from, source, value, key, isNew, what, name, fixed = null) => {
  const { t, store } = from, { keyPath, isAuto } = store;
  if (keyPath !== null && key !== undefined) fail('DataError', what + 'The object store uses in-line keys and the key parameter was provided.');
  if (keyPath === null && !isAuto && key === undefined && fixed === null) fail('DataError', what + 'The object store uses out-of-line keys and has no key generator and the key parameter was not provided.');
  let own = fixed ?? (key === undefined ? undefined : keyOf(key, what)), list, bytes;
  // Copiar puede ejecutar código de la página, que no debe poder usar la transacción.
  t.status = 'inactive';
  try { list = faro.flat(faro.pack(value, name)); } finally { if (t.status === 'inactive') t.status = 'active'; }
  if (t.status !== 'active') ready(t, what);
  const pack = (list) => { const bytes = faro.databasePack(list); return typeof bytes === 'string' ? bytes : fail('UnknownError', `${what}The serialized keys and/or value are too large (size=${bytes} bytes, max=${MAX_VALUE} bytes).`); };
  bytes = pack(list);
  const indexes = [...store.indexes.values()], copy = keyPath !== null || indexes.length ? open(list) : undefined;
  list = undefined;
  if (keyPath !== null) {
    const found = extract(copy, keyPath);
    if (fixed !== null) { if (found !== fixed) fail('DataError', what + "The effective object store of this cursor uses in-line keys and evaluating the key path of the value parameter results in a different value than the cursor's effective key."); }
    else if (found === null) fail('DataError', what + "Evaluating the object store's key path yielded a value that is not a valid key.");
    else if (found !== undefined) own = found;
    else if (!isAuto) fail('DataError', what + "Evaluating the object store's key path did not yield a value.");
    else if (!canInject(copy, keyPath)) fail('DataError', what + 'A generated key could not be inserted into the value.');
  }
  return ask(t, source, () => {
    let key = own;
    if (key === undefined) {
      const next = checked(faro.databaseNextKey(t.id, store.id));
      if (next === null) throw error('ConstraintError', 'Maximum key generator value reached.');
      key = encode(next);
      if (keyPath !== null) { inject(copy, keyPath, next); bytes = pack(faro.flat(faro.pack(copy, name))); }
    } else if (isAuto && fixed === null && key[0] === NUMBER) { const n = decode(key); if (n >= 1) checked(faro.databaseRaiseKey(t.id, store.id, Math.min(Math.floor(n), 2 ** 53))); }
    const entries = [];
    for (const index of indexes) for (const entry of entriesOf(copy, index)) entries.push(index.id, entry);
    checked(faro.databasePut(t.id, store.id, key, bytes, entries, isNew));
    return decode(key);
  });
};
const renamed = (from, own, all, name, what, taken, gone, index) => {
  const { t } = from;
  name = String(name);
  if (!t.opener) fail('InvalidStateError', what + NOT_UPGRADE);
  if (own.isGone) fail('InvalidStateError', what + gone);
  ready(t, what);
  if (own.name === name) return;
  if (all.has(name)) fail('ConstraintError', what + taken);
  plan(t, faro.databaseRename(t.id, from.store.id, index, name));
  all.delete(own.name);
  own.name = name;
  all.set(name, own);
};
const alive = (from, what, isWrite = false) => { if (from.store.isGone) fail('InvalidStateError', what + GONE); ready(from.t, what, isWrite); return from; };

class IDBObjectStore {
  #o;
  static { storeOf = (x) => (isObject(x) && #o in x ? x.#o : illegal()); }
  constructor(key, o) { forbid(key, 'IDBObjectStore'); this.#o = o; o.self = this; }
  get name() { return storeOf(this).store.name; }
  set name(name) { const o = storeOf(this); renamed(o, o.store, o.t.db.stores, name, "Failed to set the 'name' property on 'IDBObjectStore': ", TAKEN, GONE, 0); }
  get keyPath() { const { store } = storeOf(this); return store.keyPath; }
  get indexNames() { return names(storeOf(this).store.indexes.keys()); }
  get transaction() { return storeOf(this).t.self; }
  get autoIncrement() { return storeOf(this).store.isAuto; }
  add(value, key = undefined) { const what = need(arguments, 1, 'add', 'IDBObjectStore'); return put(alive(storeOf(this), what, true), this, value, key, true, what, "'add' on 'IDBObjectStore'"); }
  clear() { const what = on('clear', 'IDBObjectStore'), { t, store } = alive(storeOf(this), what, true); return ask(t, this, () => checked(faro.databaseClear(t.id, store.id))); }
  count(query = undefined) { const what = on('count', 'IDBObjectStore'); return count(alive(storeOf(this), what), query, what); }
  createIndex(name, path, options = undefined) {
    const what = need(arguments, 2, 'createIndex', 'IDBObjectStore'), o = storeOf(this), { t, store } = o;
    name = String(name);
    const keyPath = toPath(path), unique = !!options?.unique, multiEntry = !!options?.multiEntry;
    if (!t.opener) fail('InvalidStateError', what + NOT_UPGRADE);
    alive(o, what);
    if (store.indexes.has(name)) fail('ConstraintError', what + INDEX_TAKEN);
    if (!isPath(keyPath)) fail('SyntaxError', what + 'The keyPath argument contains an invalid key path.');
    if (Array.isArray(keyPath) && multiEntry) fail('InvalidAccessError', what + 'The keyPath argument was an array and the multiEntry option is true.');
    const id = plan(t, faro.databaseCreateIndex(t.id, store.id, name, packPath(keyPath), unique, multiEntry)), index = { id, name, keyPath, unique, multiEntry, isGone: false };
    store.indexes.set(name, index);
    // Lo que ya hubiera se mira cuando le toque, detrás de lo que se haya pedido guardar antes.
    let after = null;
    place(t, null, () => {
      const found = rows({ t, store, index: null }, limits(undefined, what, true), 4, after, 0, BATCH);
      for (let i = 0; i < found.length; i += 3) {
        const entries = entriesOf(open(found[i + 2]), index);
        if (entries.length) checked(faro.databaseFill(t.id, store.id, id, found[i], entries));
      }
      if (!found.length) return undefined;
      after = [found.at(-3), found.at(-2)];
      return AGAIN;
    });
    return viewOf(o, index);
  }
  delete(query) { const what = need(arguments, 1, 'delete', 'IDBObjectStore'), { t, store } = alive(storeOf(this), what, true), range = limits(query, what, false); return ask(t, this, () => checked(faro.databaseDelete(t.id, store.id, ...range))); }
  deleteIndex(name) {
    const what = need(arguments, 1, 'deleteIndex', 'IDBObjectStore'), o = storeOf(this), { t, store } = o;
    if (!t.opener) fail('InvalidStateError', what + NOT_UPGRADE);
    alive(o, what);
    const index = store.indexes.get(String(name)) ?? fail('NotFoundError', what + NO_INDEX);
    store.indexes.delete(index.name);
    index.isGone = true;
    place(t, null, () => checked(faro.databaseRemove(t.id, store.id, index.id)));
  }
  get(query) { const what = need(arguments, 1, 'get', 'IDBObjectStore'); return readOne(alive(storeOf(this), what), query, what, true); }
  getAll(query = undefined, count = undefined) { const what = on('getAll', 'IDBObjectStore'); return readAll(alive(storeOf(this), what), query, count, what, true, (key, primary, list) => open(list)); }
  getAllKeys(query = undefined, count = undefined) { const what = on('getAllKeys', 'IDBObjectStore'); return readAll(alive(storeOf(this), what), query, count, what, false, (key, primary) => decode(primary)); }
  getAllRecords(options = {}) { const what = on('getAllRecords', 'IDBObjectStore'); return readAll(alive(storeOf(this), what), options ?? {}, undefined, what, true, (key, primary, list) => new IDBRecord(made, decode(key), decode(primary), open(list))); }
  getKey(query) { const what = need(arguments, 1, 'getKey', 'IDBObjectStore'); return readOne(alive(storeOf(this), what), query, what, false); }
  index(name) {
    const what = need(arguments, 1, 'index', 'IDBObjectStore'), o = storeOf(this);
    if (o.store.isGone) fail('InvalidStateError', what + GONE);
    if (o.t.status === 'finished' || o.t.status === 'committing') fail('InvalidStateError', what + FINISHED);
    return viewOf(o, o.store.indexes.get(String(name)) ?? fail('NotFoundError', what + NO_INDEX));
  }
  openCursor(query = undefined, direction = 'next') { const what = on('openCursor', 'IDBObjectStore'); return openCursor(alive(storeOf(this), what), query, direction, what, true); }
  openKeyCursor(query = undefined, direction = 'next') { const what = on('openKeyCursor', 'IDBObjectStore'); return openCursor(alive(storeOf(this), what), query, direction, what, false); }
  put(value, key = undefined) { const what = need(arguments, 1, 'put', 'IDBObjectStore'); return put(alive(storeOf(this), what, true), this, value, key, false, what, "'put' on 'IDBObjectStore'"); }
}

// ---------------------------------------------------------------------- índices

const viewOf = (o, index) => { let own = o.indexes.get(index); if (!own) o.indexes.set(index, (own = new IDBIndex(made, { t: o.t, store: o.store, index, self: null, owner: o.self }))); return own; };
const present = (from, what) => { if (from.index.isGone || from.store.isGone) fail('InvalidStateError', what + INDEX_GONE); ready(from.t, what); return from; };
class IDBIndex {
  #i;
  static { indexOf = (x) => (isObject(x) && #i in x ? x.#i : illegal()); }
  constructor(key, i) { forbid(key, 'IDBIndex'); this.#i = i; i.self = this; }
  get name() { return indexOf(this).index.name; }
  set name(name) { const i = indexOf(this); renamed(i, i.index, i.store.indexes, name, "Failed to set the 'name' property on 'IDBIndex': ", INDEX_TAKEN, INDEX_GONE, i.index.id); }
  get objectStore() { return indexOf(this).owner; }
  get keyPath() { return indexOf(this).index.keyPath; }
  get multiEntry() { return indexOf(this).index.multiEntry; }
  get unique() { return indexOf(this).index.unique; }
  count(query = undefined) { const what = on('count', 'IDBIndex'); return count(present(indexOf(this), what), query, what); }
  get(query) { const what = need(arguments, 1, 'get', 'IDBIndex'); return readOne(present(indexOf(this), what), query, what, true); }
  getAll(query = undefined, count = undefined) { const what = on('getAll', 'IDBIndex'); return readAll(present(indexOf(this), what), query, count, what, true, (key, primary, list) => open(list)); }
  getAllKeys(query = undefined, count = undefined) { const what = on('getAllKeys', 'IDBIndex'); return readAll(present(indexOf(this), what), query, count, what, false, (key, primary) => decode(primary)); }
  getAllRecords(options = {}) { const what = on('getAllRecords', 'IDBIndex'); return readAll(present(indexOf(this), what), options ?? {}, undefined, what, true, (key, primary, list) => new IDBRecord(made, decode(key), decode(primary), open(list))); }
  getKey(query) { const what = need(arguments, 1, 'getKey', 'IDBIndex'); return readOne(present(indexOf(this), what), query, what, false); }
  openCursor(query = undefined, direction = 'next') { const what = on('openCursor', 'IDBIndex'); return openCursor(present(indexOf(this), what), query, direction, what, true); }
  openKeyCursor(query = undefined, direction = 'next') { const what = on('openKeyCursor', 'IDBIndex'); return openCursor(present(indexOf(this), what), query, direction, what, false); }
}

// ---------------------------------------------------------------------- cursores

/** Lleva un cursor `skip + 1` sitios más allá o, si se dice, hasta una clave y hasta la de un registro. */
const move = (c, skip, key, primary) => {
  const { from, direction } = c, flags = flagsOf(direction), isBack = !!(flags & 1), range = [...c.range];
  let after = c.key === undefined ? null : [c.key, c.primary], found;
  if (key !== null) { range[isBack ? 1 : 0] = key; range[isBack ? 3 : 2] = false; }
  if (primary !== null) {
    // De los que tienen esa misma clave, hasta el registro que se pide.
    const isShort = (row) => row.length && row[0] === key && (isBack ? row[1] > primary : row[1] < primary);
    for (found = rows(from, range, flags, after, 0, 1); isShort(found); found = rows(from, range, flags, after, 0, 1)) after = [found[0], found[1]];
  }
  found = rows(from, range, flags | (c.wantsValue ? 4 : 0), after, skip, 1);
  c.shown = null;
  if (!found.length) { c.isHere = false; c.value = undefined; return null; }
  [c.key, c.primary] = found;
  c.value = c.wantsValue ? open(found[2]) : undefined;
  c.isHere = true;
  return (c.self ??= new (c.wantsValue ? IDBCursorWithValue : IDBCursor)(made, c));
};
/** Lo que se comprueba antes de mover un cursor. */
const movable = (c, what) => {
  ready(c.from.t, what);
  if (c.from.store.isGone || c.from.index?.isGone) fail('InvalidStateError', what + "The cursor's source or effective object store has been deleted.");
  if (!c.isHere) fail('InvalidStateError', what + MOVING);
};
const advance = (c, ...where) => { c.isHere = false; place(c.from.t, c.request, () => move(c, ...where)); };
const editable = (c, what, verb) => {
  ready(c.from.t, what, true, `The record may not be ${verb} inside a read-only transaction.`);
  if (c.from.store.isGone || c.from.index?.isGone) fail('InvalidStateError', what + "The cursor's source or effective object store has been deleted.");
  if (!c.isHere) fail('InvalidStateError', what + MOVING);
  if (!c.wantsValue) fail('InvalidStateError', what + 'The cursor is a key cursor.');
};
const passed = (isBack) => `The parameter is ${isBack ? 'greater' : 'less'} than or equal to this cursor's position.`;
class IDBCursor {
  #c;
  static { cursorOf = (x) => (isObject(x) && #c in x ? x.#c : illegal()); }
  constructor(key, c) { forbid(key, new.target.name); this.#c = c; }
  get source() { return cursorOf(this).from.self; }
  get direction() { return cursorOf(this).direction; }
  get key() { const c = cursorOf(this); return ((c.shown ??= {}).key ??= [decode(c.key)])[0]; }
  get primaryKey() { const c = cursorOf(this); return ((c.shown ??= {}).primary ??= [decode(c.primary)])[0]; }
  get request() { return cursorOf(this).request; }
  advance(count) {
    const what = need(arguments, 1, 'advance', 'IDBCursor'), c = cursorOf(this), n = whole(count, 4294967295, what, 'unsigned long');
    if (n === 0) throw new TypeError(what + 'A count argument with value 0 (zero) was supplied, must be greater than 0.');
    movable(c, what);
    advance(c, n - 1, null, null);
  }
  continue(key = undefined) {
    const what = on('continue', 'IDBCursor'), c = cursorOf(this), isBack = c.direction.startsWith('prev');
    movable(c, what);
    const own = key === undefined || key === null ? null : keyOf(key, what);
    if (own !== null && (isBack ? own >= c.key : own <= c.key)) fail('DataError', what + passed(isBack));
    advance(c, 0, own, null);
  }
  continuePrimaryKey(key, primaryKey) {
    const what = need(arguments, 2, 'continuePrimaryKey', 'IDBCursor'), c = cursorOf(this), isBack = c.direction.startsWith('prev');
    ready(c.from.t, what);
    if (!c.from.index) fail('InvalidAccessError', what + "The cursor's source is not an index.");
    if (c.direction.endsWith('unique')) fail('InvalidAccessError', what + "The cursor's direction is not 'next' or 'prev'.");
    movable(c, what);
    const own = keyOf(key, what), primary = keyOf(primaryKey, what), order = (compare(own, c.key) || compare(primary, c.primary)) * (isBack ? -1 : 1);
    if (order <= 0) fail('DataError', what + passed(isBack));
    advance(c, 0, own, primary);
  }
  update(value) {
    const what = need(arguments, 1, 'update', 'IDBCursor'), c = cursorOf(this);
    editable(c, what, 'updated');
    return put(c.from, this, value, undefined, false, what, "'update' on 'IDBCursor'", c.primary);
  }
  delete() {
    const what = on('delete', 'IDBCursor'), c = cursorOf(this), { t, store } = c.from, key = c.primary;
    editable(c, what, 'deleted');
    return ask(t, this, () => checked(faro.databaseDelete(t.id, store.id, key, key, false, false)));
  }
}
class IDBCursorWithValue extends IDBCursor { get value() { return cursorOf(this).value; } }

// ---------------------------------------------------------------------- `navigator.storage`

class StorageManager {
  constructor(key) { forbid(key, 'StorageManager'); }
  async estimate() {
    const [usage, quota, , caches] = known('estimate'), usageDetails = {};
    if (caches) usageDetails.caches = caches;
    if (usage > caches) usageDetails.indexedDB = usage - caches;
    return { quota, usage, usageDetails };
  }
  async persisted() { return known('persisted')[2]; }
  async persist() { known('persist'); return faro.storagePersist(); }
}
const known = (method) => (faro.canStore() ? faro.storageEstimate() : undefined) ?? illegalHere(method), illegalHere = (method) => { throw new TypeError(on(method, 'StorageManager') + 'The operation is not supported in this context.'); };

const CLASSES = [IDBFactory, IDBDatabase, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBTransaction, IDBRequest, IDBOpenDBRequest, IDBRecord];
if (faro.isSecure()) CLASSES.push(StorageManager);
for (const C of CLASSES) Object.defineProperty(C, 'length', { value: 0, configurable: true });
Object.defineProperty(IDBVersionChangeEvent, 'length', { value: 1, configurable: true });
publish(...CLASSES, IDBVersionChangeEvent);
const factory = new IDBFactory(made);
Object.defineProperty(G, 'indexedDB', { get: () => factory, set: undefined, enumerable: true, configurable: true });
if (faro.isSecure()) {
  if (faro.isWorker()) delete StorageManager.prototype.persist;
  const storage = new StorageManager(made);
  Object.defineProperty(G.Navigator.prototype, 'storage', { get: () => storage, set: undefined, enumerable: true, configurable: true });
}
