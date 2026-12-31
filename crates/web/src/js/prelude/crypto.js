// `crypto`: números al azar y `crypto.subtle` (Web Cryptography). Aquí se mira lo que pide la página y se guardan las claves; las cuentas las hace
// `faro.compute`, con los octetos como textos de una unidad por octeto. Los mensajes son los de Chromium.
const G = globalThis, { fail, toArray, fromArray, random } = faro, { publish, making, on, isObject } = faro.streams;
const made = Symbol('hecha aquí'), isSecure = faro.isSecure(), hasOwn = Object.hasOwn;
const bytesOf = (x) => (isObject(x) ? fromArray(x) : undefined), bufferOf = (bytes) => toArray(bytes).buffer;
const BYTES = "The provided value is not of type '(ArrayBuffer or ArrayBufferView)'.";

// ---------------------------------------------------------------------- las cuentas

const pending = new Map();
let last = 0;
faro.hook('computed', (id, result) => { const end = pending.get(id); pending.delete(id); end?.(result); });
/** Hace una cuenta y da lo que salga, siempre después. Lo que tarda se hace en otro hilo. Si no se puede, falla con `OperationError` o con lo que se diga. */
const compute = (job, name = 'OperationError', text = '') => new Promise((ok, no) => {
  const end = (result) => { if (result) ok(result); else no(new DOMException(text, name)); }, id = ++last;
  if (faro.computeLater(id, ...job)) pending.set(id, end); else faro.queueTask(() => end(faro.compute(...job)));
});

// ---------------------------------------------------------------------- lo que se puede hacer con cada algoritmo

const SECRET = ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey'], DERIVE = ['deriveKey', 'deriveBits'];
/** Para qué sirven las claves de cada uno: las secretas, o las públicas y las privadas. */
const USES = {
  'AES-GCM': { secret: SECRET }, 'AES-CBC': { secret: SECRET }, 'AES-CTR': { secret: SECRET }, 'AES-KW': { secret: ['wrapKey', 'unwrapKey'] }, HMAC: { secret: ['sign', 'verify'] },
  PBKDF2: { secret: DERIVE }, HKDF: { secret: DERIVE },
  'RSASSA-PKCS1-v1_5': { public: ['verify'], private: ['sign'] }, 'RSA-PSS': { public: ['verify'], private: ['sign'] }, 'RSA-OAEP': { public: ['encrypt', 'wrapKey'], private: ['decrypt', 'unwrapKey'] },
  ECDSA: { public: ['verify'], private: ['sign'] }, ECDH: { public: [], private: DERIVE }, Ed25519: { public: ['verify'], private: ['sign'] }, X25519: { public: [], private: DERIVE },
};
const HASHES = { 'SHA-1': 1, 'SHA-256': 256, 'SHA-384': 384, 'SHA-512': 512 }, NAMES = Object.fromEntries([...Object.keys(USES), ...Object.keys(HASHES)].map((name) => [name.toUpperCase(), name]));
const ORDER = ['encrypt', 'decrypt', 'sign', 'verify', 'deriveKey', 'deriveBits', 'wrapKey', 'unwrapKey'], CURVES = { 'P-256': 256, 'P-384': 384 };
const idOf = (hash) => HASHES[hash], blockOf = (hash) => (idOf(hash) > 256 ? 1024 : 512), isRsa = (name) => name.startsWith('RSA'), isAes = (name) => name.startsWith('AES');

// Cómo se lee cada parámetro. `what` dice quién lo pide.
const missing = (what) => { throw new TypeError(`${what}Missing required property`); };
const number = (o, key, most, what, isOptional) => {
  if (!(key in o)) return isOptional ? undefined : missing(`${what}${key}: `);
  const n = Number(o[key]);
  if (!Number.isFinite(n)) throw new TypeError(`${what}${key}: Is not a number`);
  if (Math.trunc(n) < 0 || n > most) throw new TypeError(`${what}${key}: Outside of numeric range`);
  return Math.trunc(n);
};
const source = (o, key, what, isOptional) => {
  if (!(key in o)) return isOptional ? '' : missing(`${what}${key}: `);
  const bytes = bytesOf(o[key]);
  if (bytes === undefined) throw new TypeError(`${what}${key}: Not a BufferSource`);
  return bytes;
};
const hash = (o, what) => {
  const { hash: h } = o;
  if (h === undefined) throw new TypeError(`${what}hash: Missing or not an AlgorithmIdentifier`);
  return normal(h, 'digest', `${what}hash: `).name;
};
const curve = (o, what) => {
  const { namedCurve } = o;
  if (typeof namedCurve !== 'string') throw new TypeError(`${what}namedCurve: Missing or not a string`);
  if (!hasOwn(CURVES, namedCurve)) fail('NotSupportedError', `${what}Unrecognized namedCurve`);
  return namedCurve;
};
const U8 = 255, U16 = 65535, U32 = 2 ** 32 - 1;
const plain = ['', () => ({})], aesLength = (name) => [name, (o, w) => ({ length: number(o, 'length', U16, w) })];
const each = (names, reader) => Object.fromEntries(names.map((name) => [name, reader])), AES = Object.keys(USES).filter(isAes), RSA = Object.keys(USES).filter(isRsa);
const aead = ['AeadParams', (o, w) => ({ iv: source(o, 'iv', w), aad: source(o, 'additionalData', w, true), tag: number(o, 'tagLength', U8, w, true) ?? 128 })];
const ciphers = {
  'AES-GCM': aead, 'AES-CBC': ['AesCbcParams', (o, w) => ({ iv: source(o, 'iv', w) })], 'AES-CTR': ['AesCtrParams', (o, w) => ({ counter: source(o, 'counter', w), length: number(o, 'length', U8, w) })],
  'RSA-OAEP': ['RsaOaepParams', (o, w) => ({ label: source(o, 'label', w, true) })],
};
const signers = { HMAC: plain, 'RSASSA-PKCS1-v1_5': plain, 'RSA-PSS': ['RsaPssParams', (o, w) => ({ salt: number(o, 'saltLength', U32, w) })], ECDSA: ['EcdsaParams', (o, w) => ({ hash: hash(o, w) })], Ed25519: plain };
const wrapper = { 'AES-KW': plain }, ecKey = (name) => [name, (o, w) => ({ curve: curve(o, w) })];
const peer = ['EcdhKeyDeriveParams', (o, w) => { if (!('public' in o)) missing(`${w}public: `); const key = keyOf(o.public); if (!key) throw new TypeError(`${w}public: Must be a CryptoKey`); return { peer: key }; }];
const READERS = {
  digest: each(Object.keys(HASHES), plain), encrypt: ciphers, decrypt: ciphers, sign: signers, verify: signers, wrapKey: wrapper, unwrapKey: wrapper,
  deriveBits: {
    PBKDF2: ['Pbkdf2Params', (o, w) => ({ salt: source(o, 'salt', w), iterations: number(o, 'iterations', U32, w), hash: hash(o, w) })],
    HKDF: ['HkdfParams', (o, w) => ({ hash: hash(o, w), salt: source(o, 'salt', w), info: source(o, 'info', w) })], ECDH: peer, X25519: peer,
  },
  generateKey: {
    ...each(AES, aesLength('AesKeyGenParams')), HMAC: ['HmacKeyGenParams', (o, w) => ({ hash: hash(o, w), length: number(o, 'length', U32, w, true) })],
    ...each(RSA, ['RsaHashedKeyGenParams', (o, w) => {
      const bits = number(o, 'modulusLength', U32, w), { publicExponent } = o;
      if (!faro.isBytes(publicExponent)) throw new TypeError(`${w}publicExponent: Missing or not a Uint8Array`);
      return { bits, exponent: fromArray(publicExponent), hash: hash(o, w) };
    }]),
    ECDSA: ecKey('EcKeyGenParams'), ECDH: ecKey('EcKeyGenParams'), Ed25519: plain, X25519: plain,
  },
  importKey: {
    ...each(AES, plain), HMAC: ['HmacImportParams', (o, w) => ({ hash: hash(o, w), length: number(o, 'length', U32, w, true) })], ...each(RSA, ['RsaHashedImportParams', (o, w) => ({ hash: hash(o, w) })]),
    ECDSA: ecKey('EcKeyImportParams'), ECDH: ecKey('EcKeyImportParams'), PBKDF2: plain, HKDF: plain, Ed25519: plain, X25519: plain,
  },
  'get key length': { ...each(AES, aesLength('AesDerivedKeyParams')), HMAC: ['HmacImportParams', (o, w) => ({ hash: hash(o, w), length: number(o, 'length', U32, w, true) })], PBKDF2: plain, HKDF: plain },
};
/** Un `AlgorithmIdentifier`: el nombre como se escribe de verdad, y lo que ese algoritmo necesita para eso. */
const normal = (algorithm, op, what) => {
  let given = algorithm;
  if (isObject(algorithm)) {
    const { name } = algorithm;
    if (name === undefined) throw new TypeError(`${what}Algorithm: name: Missing or not a string`);
    given = name;
  } else algorithm = {};
  const key = String(given).toUpperCase(), name = hasOwn(NAMES, key) ? NAMES[key] : fail('NotSupportedError', `${what}Algorithm: Unrecognized name`);
  if (!hasOwn(READERS[op], name)) fail('NotSupportedError', `${what}${name}: Unsupported operation: ${op}`);
  const [kind, read] = READERS[op][name];
  return { name, ...read(algorithm, `${what}${kind}: `) };
};

// ---------------------------------------------------------------------- claves

// De cada clave se guarda su clase, su algoritmo y sus octetos: los de una secreta tal cual, un punto o un número para las de curvas, y el DER de la
// RFC 8017 para las de RSA. Las privadas de curvas llevan también su punto. La página nunca los ve si no es extraíble.
let keyOf;
class CryptoKey {
  #s;
  static { keyOf = (x) => (isObject(x) && #s in x ? x.#s : null); }
  constructor(key, s) { if (key !== made) throw new TypeError(`${making('CryptoKey')}Illegal constructor`); this.#s = s; }
  get type() { return find(this).type; }
  get extractable() { return find(this).isExtractable; }
  get algorithm() { const s = find(this); return (s.shown ??= describe(s)); }
  get usages() { const s = find(this); return (s.shownUses ??= [...s.uses]); }
}
const find = (x) => keyOf(x) ?? (() => { throw new TypeError('Illegal invocation'); })();
const describe = ({ name, hash: h, curve: namedCurve, length, exponent }) => {
  if (isRsa(name)) return { name, hash: { name: h }, modulusLength: length, publicExponent: toArray(exponent) };
  if (name === 'HMAC') return { name, hash: { name: h }, length };
  return isAes(name) ? { name, length } : namedCurve ? { name, namedCurve } : { name };
};
const newKey = (s) => new CryptoKey(made, { hash: '', curve: '', length: 0, exponent: '', point: '', ...s });
const FIELDS = ['type', 'isExtractable', 'name', 'hash', 'curve', 'length', 'exponent', 'data', 'point'];
/** Una clave en una lista de valores sencillos, para copiarla o guardarla. Y al revés. */
faro.keyParts = (x) => { const s = keyOf(x); return s && [...FIELDS.map((f) => s[f]), s.uses.join()]; };
faro.keyFrom = (list) => newKey({ ...Object.fromEntries(FIELDS.map((f, i) => [f, list[i]])), uses: list[FIELDS.length] ? list[FIELDS.length].split(',') : [] });
faro.KEY_FIELDS = FIELDS.length + 1;

const badUses = () => fail('SyntaxError', 'Cannot create a key using the specified key usages.'), noUses = () => fail('SyntaxError', 'Usages cannot be empty when creating a key.');
const checkUses = (name, type, uses) => { if (!uses.every((u) => USES[name][type].includes(u))) badUses(); };
const readUses = (list, what) => {
  const given = faro.sequence(list, what);
  for (const u of given) if (!ORDER.includes(String(u))) throw new TypeError(`${what}Invalid keyUsages argument`);
  return ORDER.filter((u) => given.some((x) => String(x) === u));
};
faro.sequence = (list, what) => { if (!isObject(list) || typeof list[Symbol.iterator] !== 'function') throw new TypeError(`${what}The provided value cannot be converted to a sequence.`); return [...list]; };

const data = (text) => fail('DataError', text), invalid = () => data(''), unsupported = (verb) => fail('NotSupportedError', `Unsupported ${verb} key format for algorithm`);
const checkAes = (length, isData) => {
  if (length === 192) fail('OperationError', '192-bit AES keys are not supported');
  if (length !== 128 && length !== 256) fail(isData ? 'DataError' : 'OperationError', isData ? 'AES key data must be 128 or 256 bits' : 'AES key length must be 128 or 256 bits');
  return length;
};
/** Borra los bits que sobran al final. */
const trimBits = (bytes, length) => { const left = length % 8; return left ? bytes.slice(0, -1) + String.fromCharCode(bytes.charCodeAt(bytes.length - 1) & (0xff00 >> left)) : bytes; };

// ---------------------------------------------------------------------- JSON Web Key

const toText = (bytes) => { let s = faro.btoa(bytes).replaceAll('+', '-').replaceAll('/', '_'); while (s.endsWith('=')) s = s.slice(0, -1); return s; };
const JWK_TEXTS = ['alg', 'crv', 'd', 'dp', 'dq', 'e', 'k', 'kty', 'n', 'p', 'q', 'qi', 'use', 'x', 'y'], WORDS = /^[\w-]*$/;
const readJwk = (from, what) => {
  const j = {};
  for (const key of JWK_TEXTS) { const v = from[key]; if (v !== undefined) j[key] = String(v); }
  if (from.ext !== undefined) j.ext = !!from.ext;
  if (from.key_ops !== undefined) j.key_ops = faro.sequence(from.key_ops, `${what}Failed to read the 'key_ops' property from 'JsonWebKey': `).map(String);
  return j;
};
const need = (j, key) => j[key] ?? data(`The required JWK member "${key}" was missing`);
const member = (j, key, size) => {
  const text = need(j, key), bytes = WORDS.test(text) && text.length % 4 !== 1 ? faro.atob(text.replaceAll('-', '+').replaceAll('_', '/')) : null;
  if (bytes === null) data(`The JWK member "${key}" could not be base64url decoded or contained padding`);
  if (size && bytes.length !== size) data(`The JWK's "${key}" member defines an octet string of length ${bytes.length} bytes but should be ${size}`);
  return bytes;
};
/** Uno de los números de RSA. */
const big = (j, key) => { const bytes = member(j, key); if (!bytes) data(`The JWK "${key}" member was empty.`); if (bytes[0] === '\0') data(`The JWK "${key}" member contained a leading zero.`); return bytes; };
const checkAlg = (j, ...names) => { if (j.alg !== undefined && !names.includes(j.alg)) data('The JWK "alg" member was inconsistent with that specified by the Web Crypto call'); };
const checkJwk = (j, kty, isExtractable, uses) => {
  if (need(j, 'kty') !== kty) data(`The JWK "kty" member was not "${kty}"`);
  if (j.ext === false && isExtractable) data('The "ext" member of the JWK dictionary is inconsistent what that specified by the Web Crypto call');
  const less = (key) => data(`The JWK "${key}" member was inconsistent with that specified by the Web Crypto call. The JWK usage must be a superset of those requested`);
  if (j.key_ops) {
    const known = j.key_ops.filter((u) => ORDER.includes(u));
    if (new Set(known).size !== known.length) data('The "key_ops" member of the JWK dictionary contains duplicate usages.');
    if (!uses.every((u) => known.includes(u))) less('key_ops');
  }
  if (j.use === 'sig' ? uses.some((u) => u !== 'sign' && u !== 'verify') : j.use === 'enc' ? uses.some((u) => u === 'sign' || u === 'verify') : j.use !== undefined) less('use');
};
const algOf = ({ name, hash: h, length }) => {
  const size = h.slice(4);
  switch (name) {
    case 'HMAC': return `HS${size}`;
    case 'RSASSA-PKCS1-v1_5': return `RS${size}`;
    case 'RSA-PSS': return `PS${size}`;
    case 'RSA-OAEP': return size === '1' ? name : `${name}-${size}`;
    case 'Ed25519': return name;
    default: return isAes(name) ? `A${length}${name.slice(4)}` : undefined;
  }
};

// ---------------------------------------------------------------------- traer claves de fuera

const importSecret = (a, format, from, isExtractable, uses) => {
  const { name } = a, isJwk = format === 'jwk', isKdf = USES[name].secret === DERIVE;
  if (!isJwk && format !== 'raw' && format !== 'raw-secret' || isJwk && isKdf) unsupported('import');
  checkUses(name, 'secret', uses);
  if (isKdf) { if (isExtractable) fail('SyntaxError', 'KDF keys must set extractable=false'); return { ...a, type: 'secret', data: from }; }
  let bytes = from;
  if (isJwk) { checkJwk(from, 'oct', isExtractable, uses); bytes = member(from, 'k'); }
  const own = bytes.length * 8;
  if (isAes(name)) {
    if (isJwk) {
      const names = [128, 192, 256].map((length) => algOf({ ...a, hash: '', length }));
      checkAlg(from, ...names);
      if (from.alg !== undefined && names.indexOf(from.alg) * 64 + 128 !== own) data('The JWK "k" member did not include the right length of key data for the given algorithm.');
    }
    return { ...a, type: 'secret', data: bytes, length: checkAes(own, true) };
  }
  if (isJwk) checkAlg(from, algOf(a));
  if (!own) data('HMAC key data must not be empty');
  const { length = own } = a;
  if (length > own || length <= own - 8) data('The optional HMAC key length must be shorter than the key data, and by no more than 7 bits.');
  return { ...a, type: 'secret', data: trimBits(bytes, length), length };
};
const importRsa = (a, format, from, isExtractable, uses) => {
  let der, isPrivate = format === 'pkcs8';
  if (format === 'jwk') {
    checkJwk(from, 'RSA', isExtractable, uses);
    checkAlg(from, algOf(a));
    isPrivate = from.d !== undefined;
    checkUses(a.name, isPrivate ? 'private' : 'public', uses);
    [der] = faro.compute('rsaFromParts', ...(isPrivate ? ['n', 'e', 'd', 'p', 'q', 'dp', 'dq', 'qi'] : ['n', 'e']).map((key) => big(from, key)));
  } else {
    if (format !== 'spki' && !isPrivate) unsupported('import');
    checkUses(a.name, isPrivate ? 'private' : 'public', uses);
    const read = faro.compute(isPrivate ? 'readPkcs8' : 'readSpki', from) ?? invalid();
    if (read[0] !== 'RSA') invalid();
    der = read[1];
  }
  const shown = faro.compute(isPrivate ? 'rsaPrivate' : 'rsaPublic', der) ?? (isPrivate ? invalid() : fail('OperationError', '')), [n, exponent] = shown.slice(-2);
  return { ...a, type: isPrivate ? 'private' : 'public', data: der, length: n.length * 8 - Math.clz32(n.charCodeAt(0)) + 24, exponent };
};
/** Las de curvas, que son un número y un punto. */
const importPoint = (a, format, from, isExtractable, uses) => {
  const { name, curve: c } = a, isEc = !!c, id = CURVES[c], size = isEc ? id / 8 : 32, kind = isEc ? c : name;
  const pointOf = (secret) => (isEc ? faro.compute('ecPublic', id, secret) : faro.compute(name === 'Ed25519' ? 'edPublic' : 'xPublic', secret))?.[0];
  let secret, point;
  if (format === 'jwk') {
    checkJwk(from, isEc ? 'EC' : 'OKP', isExtractable, uses);
    if (name === 'ECDSA') checkAlg(from, `ES${id}`); else if (name === 'Ed25519') checkAlg(from, name, 'EdDSA');
    if (need(from, 'crv') !== kind) data(`The JWK's "crv" member specifies a different curve than requested`);
    checkUses(name, from.d === undefined ? 'public' : 'private', uses);
    point = isEc ? `\x04${member(from, 'x', size)}${member(from, 'y', size)}` : member(from, 'x', size);
    if (from.d !== undefined) secret = member(from, 'd', size);
  } else if (format === 'raw' || format === 'raw-public') {
    checkUses(name, 'public', uses);
    if (!isEc && from.length !== 32) data(`${name} key data must be 256 bits`);
    point = from;
  } else if (format === 'spki' || format === 'pkcs8') {
    checkUses(name, format === 'spki' ? 'public' : 'private', uses);
    const [found, one, two] = faro.compute(format === 'spki' ? 'readSpki' : 'readPkcs8', from) ?? invalid();
    if (found !== kind) { if (isEc && hasOwn(CURVES, found)) data('The imported EC key specifies a different curve than requested'); invalid(); }
    if (format === 'spki') point = one; else [secret, point] = [one, two || undefined];
    if (secret !== undefined && secret.length !== size) invalid();
  } else unsupported('import');
  if (point !== undefined) { if (isEc) [point] = faro.compute('ecPoint', id, point) ?? invalid(); else if (point.length !== 32) invalid(); }
  if (secret !== undefined) {
    const own = pointOf(secret) ?? invalid();
    if (point !== undefined && own !== point) data(isEc ? 'The imported EC key is invalid' : '');
    return { ...a, type: 'private', data: secret, point: own };
  }
  return { ...a, type: 'public', data: point, point };
};
const importNow = (a, format, from, isExtractable, uses) => {
  const read = isRsa(a.name) ? importRsa : USES[a.name].secret ? importSecret : importPoint, parts = read(a, format, from, isExtractable, uses);
  if (!uses.length && parts.type !== 'public') noUses();
  return newKey({ ...parts, isExtractable, uses });
};

// ---------------------------------------------------------------------- llevarlas fuera

const exportNow = (k, format) => {
  const { name, type, data: bytes, point } = k, is = (t) => type === t || fail('InvalidAccessError', 'The key is not of the expected type');
  if (format === 'jwk') {
    const out = { alg: algOf(k), crv: k.curve || (isRsa(name) || type === 'secret' ? undefined : name), ext: k.isExtractable, key_ops: [...k.uses], kty: type === 'secret' ? 'oct' : isRsa(name) ? 'RSA' : k.curve ? 'EC' : 'OKP' };
    if (type === 'secret') out.k = toText(bytes);
    else if (isRsa(name)) {
      const parts = type === 'private' ? faro.compute('rsaParts', bytes) : faro.compute('rsaPublic', bytes);
      ['n', 'e', 'd', 'p', 'q', 'dp', 'dq', 'qi'].slice(0, parts.length).forEach((key, i) => { out[key] = toText(parts[i]); });
    } else {
      const half = (point.length - 1) / 2;
      out.x = toText(k.curve ? point.slice(1, 1 + half) : point);
      if (k.curve) out.y = toText(point.slice(1 + half));
      if (type === 'private') out.d = toText(bytes);
    }
    // En orden alfabético, que es como los da Chromium.
    return Object.fromEntries(Object.keys(out).filter((key) => out[key] !== undefined).sort().map((key) => [key, out[key]]));
  }
  const isSecret = !!USES[name].secret, kind = isRsa(name) ? 'RSA' : k.curve || name;
  if (format === 'raw' && (isSecret || !isRsa(name)) || format === 'raw-secret' && isSecret || format === 'raw-public' && !isSecret && !isRsa(name)) { if (!isSecret) is('public'); return bytes; }
  if (isSecret || format !== 'spki' && format !== 'pkcs8') unsupported('export');
  is(format === 'spki' ? 'public' : 'private');
  return faro.compute(format, kind, bytes, point)[0];
};

// ---------------------------------------------------------------------- las operaciones

const operation = (text) => fail('OperationError', text), wrongKey = (text) => fail('InvalidAccessError', text);
/** Comprueba que la clave es de ese algoritmo y que se hizo para esto. */
const use = (k, a, usage) => { if (k.name !== a.name) wrongKey('key.algorithm does not match that of operation'); if (!k.uses.includes(usage)) wrongKey('key.usages does not permit this operation'); };
const first = async (promise) => (await promise)[0], KW = 'The AES-KW input data length is invalid: not a multiple of 8 bytes', SMALL = 'The provided data is too small';
const cipher = (a, k, bytes, isSealing) => {
  const verb = isSealing ? 'Seal' : 'Open';
  switch (a.name) {
    case 'AES-GCM': {
      if (![32, 64, 96, 104, 112, 120, 128].includes(a.tag)) operation('The tag length is invalid: Must be 32, 64, 96, 104, 112, 120, or 128 bits');
      if (!isSealing && bytes.length < a.tag / 8) operation(SMALL);
      if (!a.iv) operation('');
      return first(compute([`aesGcm${verb}`, k.data, a.iv, a.aad, a.tag / 8, bytes]));
    }
    case 'AES-CBC': if (a.iv.length !== 16) operation('The "iv" has an unexpected length -- must be 16 bytes'); return first(compute([`aesCbc${verb}`, k.data, a.iv, bytes]));
    case 'AES-CTR':
      if (a.counter.length !== 16) operation('The "counter" has an unexpected length -- must be 16 bytes');
      if (a.length < 1 || a.length > 128) operation('The "length" member must be >= 1 and <= 128');
      return first(compute(['aesCtr', k.data, a.counter, a.length, bytes], 'DataError', 'The input is too large for the counter length.'));
    case 'AES-KW':
      if (bytes.length < (isSealing ? 16 : 24)) fail(isSealing ? 'DataError' : 'OperationError', isSealing ? 'The AES-KW input data length is too small' : SMALL);
      if (bytes.length % 8) data(KW);
      return first(compute([isSealing ? 'aesWrap' : 'aesUnwrap', k.data, bytes]));
    default: return first(compute([`rsaOaep${verb}`, idOf(k.hash), k.data, a.label, bytes]));
  }
};
const derive = (a, k, length) => {
  const { name } = a, bits = length ?? null;
  if (name === 'PBKDF2' || name === 'HKDF') {
    if (bits === null) operation(`No length was specified for the ${name} Derive Bits operation.`);
    if (bits % 8) operation(name === 'HKDF' ? 'The length provided for HKDF is not a multiple of 8 bits.' : 'Length for PBKDF2 key derivation must be a multiple of 8 bits.');
    if (name === 'HKDF') { if (bits > 255 * (idOf(a.hash) === 1 ? 160 : idOf(a.hash))) operation('The length provided for HKDF is too large.'); return first(compute(['hkdf', idOf(a.hash), k.data, a.salt, a.info, bits / 8])); }
    if (!a.iterations) operation('PBKDF2 requires iterations > 0');
    return first(compute(['pbkdf2', idOf(a.hash), k.data, a.salt, a.iterations, bits / 8]));
  }
  const other = a.peer, isEc = name === 'ECDH', most = isEc ? CURVES[k.curve] : 256;
  if (isEc) {
    if (other.type !== 'public' || other.name !== name) wrongKey('The public parameter for ECDH key derivation is not a public EC key');
    if (other.curve !== k.curve) wrongKey('The public parameter for ECDH key derivation is for a different named curve');
    if (bits > most) operation(`Length specified for ECDH key derivation is too large. Maximum allowed is ${most} bits`);
  } else {
    if (other.type !== 'public') wrongKey('The public parameter for X25519 key derivation must be of type public');
    if (other.name !== name) wrongKey('The public parameter for X25519 key derivation must be for X25519');
    if (bits > most) operation('The length provided for X25519 is too large.');
  }
  const all = bits ?? most;
  return first(compute(isEc ? ['ecShared', most, k.data, other.data] : ['xShared', k.data, other.data])).then((bytes) => trimBits(bytes.slice(0, Math.ceil(all / 8)), all));
};
const generate = async (a, isExtractable, uses) => {
  const { name } = a, own = USES[name], all = own.secret ?? [...own.public, ...own.private];
  if (!uses.every((u) => all.includes(u))) badUses();
  if (own.secret) {
    if (!uses.length) noUses();
    const length = isAes(name) ? checkAes(a.length) : a.length ?? blockOf(a.hash), size = Math.ceil(length / 8);
    if (!length) operation('HMAC key length must not be zero');
    // Ninguna clave de verdad llega a esto ni de lejos.
    if (size > 1 << 20) operation('');
    let bytes = '';
    while (bytes.length < size) bytes += random(Math.min(size - bytes.length, 65536));
    return newKey({ ...a, type: 'secret', isExtractable, uses, length, data: trimBits(bytes, length) });
  }
  let secret, open, more = {};
  if (isRsa(name)) {
    if (a.bits % 8 || a.bits < 256 || a.bits > 8192) operation('The modulus length must be a multiple of 8 bits and >= 256 and <= 8192');
    let { exponent } = a;
    while (exponent[0] === '\0') exponent = exponent.slice(1);
    if (exponent !== '\x03' && exponent !== '\x01\0\x01') operation('The "publicExponent" must be either 3 or 65537');
    if (!uses.some((u) => own.private.includes(u))) noUses();
    // Como BoringSSL: el tamaño baja hasta un múltiplo de 128.
    const length = a.bits - a.bits % 128;
    [secret, open] = await compute(['rsaGenerate', length, exponent.length === 1 ? 3 : 65537]);
    more = { hash: a.hash, length, exponent };
  } else {
    if (!uses.some((u) => own.private.includes(u))) noUses();
    if (a.curve) [secret, open] = await compute(['ecGenerate', CURVES[a.curve]]); else { secret = random(32); [open] = await compute([name === 'Ed25519' ? 'edPublic' : 'xPublic', secret]); }
    more = { curve: a.curve ?? '', point: open };
  }
  const half = (type, bytes, isOpen) => newKey({ name, ...more, type, isExtractable: isOpen, data: bytes, uses: own[type].filter((u) => uses.includes(u)) });
  return { privateKey: half('private', secret, isExtractable), publicKey: half('public', open, true) };
};
const sign = (a, k, bytes) => {
  switch (a.name) {
    case 'HMAC': return compute(['hmac', idOf(k.hash), k.data, bytes]);
    case 'ECDSA': return compute(['ecSign', CURVES[k.curve], k.data, idOf(a.hash), bytes]);
    case 'Ed25519': return compute(['edSign', k.data, bytes]);
    case 'RSA-PSS': return compute(['rsaPssSign', idOf(k.hash), k.data, bytes, a.salt]);
    default: return compute(['rsaSign', idOf(k.hash), k.data, bytes]);
  }
};
const check = (a, k, signature, bytes) => {
  switch (a.name) {
    case 'HMAC': return compute(['hmacCheck', idOf(k.hash), k.data, bytes, signature]);
    case 'ECDSA': return compute(['ecCheck', CURVES[k.curve], k.data, idOf(a.hash), bytes, signature]);
    case 'Ed25519': return compute(['edCheck', k.data, bytes, signature]);
    case 'RSA-PSS': return compute(['rsaPssCheck', idOf(k.hash), k.data, bytes, signature, a.salt]);
    default: return compute(['rsaCheck', idOf(k.hash), k.data, bytes, signature]);
  }
};

// ---------------------------------------------------------------------- `SubtleCrypto`

const FORMATS = ['raw', 'spki', 'pkcs8', 'jwk', 'raw-secret', 'raw-public'];
const argument = (x, what) => bytesOf(x) ?? (() => { throw new TypeError(what + BYTES); })();
const keyArg = (x, index, what) => keyOf(x) ?? (() => { throw new TypeError(`${what}parameter ${index} is not of type 'CryptoKey'.`); })();
const formatArg = (x, what) => { const format = String(x); if (!FORMATS.includes(format)) throw new TypeError(`${what}Invalid keyFormat argument: ${format}`); return format; };
/** Para envolver sirve lo que sabe envolver y también lo que sabe cifrar. */
const wrapping = (a, op, other, what) => { const name = String(isObject(a) ? a.name : a).toUpperCase(); return normal(a, name === 'AES-KW' ? op : other, what); };
const METHODS = {
  digest: [2, (what, a, bytes) => {
    bytes = argument(bytes, what);
    const job = ['digest', idOf(normal(a, 'digest', what).name), bytes];
    // Chromium da los resúmenes cortos en el acto.
    return bytes.length < 65536 ? bufferOf(faro.compute(...job)[0]) : first(compute(job)).then(bufferOf);
  }],
  encrypt: [3, async (what, a, key, bytes) => { key = keyArg(key, 2, what); bytes = argument(bytes, what); a = normal(a, 'encrypt', what); use(key, a, 'encrypt'); return bufferOf(await cipher(a, key, bytes, true)); }],
  decrypt: [3, async (what, a, key, bytes) => { key = keyArg(key, 2, what); bytes = argument(bytes, what); a = normal(a, 'decrypt', what); use(key, a, 'decrypt'); return bufferOf(await cipher(a, key, bytes, false)); }],
  sign: [3, async (what, a, key, bytes) => { key = keyArg(key, 2, what); bytes = argument(bytes, what); a = normal(a, 'sign', what); use(key, a, 'sign'); return bufferOf((await sign(a, key, bytes))[0]); }],
  verify: [4, async (what, a, key, signature, bytes) => { key = keyArg(key, 2, what); signature = argument(signature, what); bytes = argument(bytes, what); a = normal(a, 'verify', what); use(key, a, 'verify'); return (await check(a, key, signature, bytes))[0] === '\x01'; }],
  generateKey: [3, (what, a, isExtractable, uses) => { uses = readUses(uses, what); return generate(normal(a, 'generateKey', what), !!isExtractable, uses); }],
  importKey: [5, async (what, format, from, a, isExtractable, uses) => {
    format = formatArg(format, what);
    uses = readUses(uses, what);
    if (format === 'jwk') { if (!isObject(from) || bytesOf(from) !== undefined) throw new TypeError(`${what}Key data must be an object for JWK import`); from = readJwk(from, what); } else from = bytesOf(from) ?? (() => { throw new TypeError(`${what}Key data must be a BufferSource for non-JWK formats`); })();
    return importNow(normal(a, 'importKey', what), format, from, !!isExtractable, uses);
  }],
  exportKey: [2, async (what, format, key) => { format = formatArg(format, what); key = keyArg(key, 2, what); if (!key.isExtractable) wrongKey(`${what}key is not extractable`); const out = exportNow(key, format); return format === 'jwk' ? out : bufferOf(out); }],
  deriveBits: [2, async (what, a, key, length) => {
    key = keyArg(key, 2, what);
    a = normal(a, 'deriveBits', what);
    use(key, a, 'deriveBits');
    return bufferOf(await derive(a, key, length === undefined || length === null ? null : Number(length) >>> 0));
  }],
  deriveKey: [5, async (what, a, key, type, isExtractable, uses) => {
    key = keyArg(key, 2, what);
    uses = readUses(uses, what);
    a = normal(a, 'deriveBits', what);
    const to = normal(type, 'importKey', what), { length, hash: h } = normal(type, 'get key length', what);
    use(key, a, 'deriveKey');
    const bits = isAes(to.name) ? checkAes(length) : to.name === 'HMAC' ? length ?? blockOf(h) : null;
    return importNow(to, 'raw', await derive(a, key, bits), !!isExtractable, uses);
  }],
  wrapKey: [4, async (what, format, key, wrapper, a) => {
    format = formatArg(format, what);
    key = keyArg(key, 2, what);
    wrapper = keyArg(wrapper, 3, what);
    a = wrapping(a, 'wrapKey', 'encrypt', what);
    use(wrapper, a, 'wrapKey');
    if (!key.isExtractable) wrongKey('key is not extractable');
    const out = exportNow(key, format);
    return bufferOf(await cipher(a, wrapper, format === 'jwk' ? faro.encodeUtf8(JSON.stringify(out)) : out, true));
  }],
  unwrapKey: [7, async (what, format, bytes, wrapper, a, type, isExtractable, uses) => {
    format = formatArg(format, what);
    bytes = argument(bytes, what);
    wrapper = keyArg(wrapper, 3, what);
    uses = readUses(uses, what);
    a = wrapping(a, 'unwrapKey', 'decrypt', what);
    const to = normal(type, 'importKey', what);
    use(wrapper, a, 'unwrapKey');
    let from = await cipher(a, wrapper, bytes, false);
    if (format === 'jwk') { try { from = JSON.parse(faro.decode(from, 'utf-8')); } catch { from = null; } if (!isObject(from)) data('JWK input could not be parsed to a JSON dictionary'); from = readJwk(from, what); }
    return importNow(to, format, from, !!isExtractable, uses);
  }],
  getPublicKey: [2, async (what, key, uses) => {
    key = keyArg(key, 1, what);
    uses = readUses(uses, what);
    if (key.type === 'secret') fail('NotSupportedError', `${what}key.algorithm does not support getPublicKey`);
    if (key.type !== 'private') wrongKey(`${what}getPublicKey can only be called with a private key`);
    checkUses(key.name, 'public', uses);
    const { name, hash: h, curve: c, length, exponent, point } = key;
    return newKey({ name, hash: h, curve: c, length, exponent, type: 'public', isExtractable: true, uses, data: isRsa(name) ? faro.compute('rsaPrivate', key.data)[0] : point, point });
  }],
};
class SubtleCrypto {
  #own;
  static { faro.isSubtle = (x) => isObject(x) && #own in x; }
  constructor(key) { if (key !== made) throw new TypeError(`${making('SubtleCrypto')}Illegal constructor`); }
}
for (const name in METHODS) {
  const [count, work] = METHODS[name], what = on(name, 'SubtleCrypto');
  // Nada de esto lanza: todo lo que falla, falla con la promesa.
  const { [name]: f } = { [name](...args) {
    return new Promise((ok) => {
      if (!faro.isSubtle(this)) throw new TypeError(`${what}Illegal invocation`);
      if (args.length < count) throw new TypeError(`${what}${count} arguments required, but only ${args.length} present.`);
      ok(work(what, ...args));
    });
  } };
  Object.defineProperty(f, 'length', { value: count, configurable: true });
  Object.defineProperty(SubtleCrypto.prototype, name, { value: f, writable: true, configurable: true, enumerable: true });
}

// ---------------------------------------------------------------------- `Crypto`

const INTEGERS = ['Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array', 'Uint32Array', 'BigInt64Array', 'BigUint64Array'], HEX = '0123456789abcdef';
let isCrypto;
class Crypto {
  #subtle = isSecure ? new SubtleCrypto(made) : undefined;
  static { isCrypto = (x) => isObject(x) && #subtle in x; }
  constructor(key) { if (key !== made) throw new TypeError(`${making('Crypto')}Illegal constructor`); }
  get subtle() { return this.#subtle; }
  getRandomValues(array) {
    const what = on('getRandomValues', 'Crypto');
    if (!isCrypto(this)) throw new TypeError('Illegal invocation');
    if (!arguments.length) throw new TypeError(`${what}1 argument required, but only 0 present.`);
    if (!ArrayBuffer.isView(array)) throw new TypeError(`${what}parameter 1 is not of type 'ArrayBufferView'.`);
    const { C, buffer, offset, size } = faro.streams.readView(array);
    if (!INTEGERS.includes(C.name)) fail('TypeMismatchError', `${what}The provided ArrayBufferView is of type '${C === DataView ? 'DataView' : C.name.replace('Array', '')}', which is not an integer array type.`);
    if (size > 65536) fail('QuotaExceededError', `${what}The ArrayBufferView's byte length (${size}) exceeds the number of bytes of entropy available via this API (65536).`);
    faro.streams.setBytes(new Uint8Array(buffer, offset, size), toArray(random(size)));
    return array;
  }
  randomUUID() { return faro.uuid(); }
}
faro.uuid = () => {
  let out = '';
  const bytes = random(16);
  for (let i = 0; i < 16; i++) {
    let b = bytes.charCodeAt(i);
    if (i === 6) b = (b & 15) | 64; else if (i === 8) b = (b & 63) | 128;
    out += HEX[b >> 4] + HEX[b & 15] + (i === 3 || i === 5 || i === 7 || i === 9 ? '-' : '');
  }
  return out;
};
// Fuera de un contexto seguro solo hay números al azar.
if (!isSecure) { delete Crypto.prototype.subtle; delete Crypto.prototype.randomUUID; }
const classes = [Crypto, ...(isSecure ? [SubtleCrypto, CryptoKey] : [])];
for (const C of classes) Object.defineProperty(C, 'length', { value: 0, configurable: true });
publish(...classes);
const own = new Crypto(made);
Object.defineProperty(G, 'crypto', { get: () => own, set: undefined, enumerable: true, configurable: true });
