// Todas las propiedades de los objetos predefinidos, con sus atributos.
// Lo que hará la crate de Intl, y lo que solo tiene V8:
const skipped = ['String.prototype.localeCompare', 'String.prototype.normalize', 'Error.prepareStackTrace'];
const seen = new Set();
const lines = [];
const visit = (path, o, depth) => {
  if ((typeof o !== 'object' && typeof o !== 'function') || o === null || seen.has(o) || depth > 5) return;
  seen.add(o);
  for (const k of Reflect.ownKeys(o)) {
    const d = Object.getOwnPropertyDescriptor(o, k), name = typeof k === 'symbol' ? `[${k.description}]` : k;
    const flags = (d.writable ? 'w' : '-') + (d.enumerable ? 'e' : '-') + (d.configurable ? 'c' : '-');
    const p = path + '.' + name;
    if (skipped.includes(p)) continue;
    for (const [kind, v] of [['value', d.value], ['get', d.get], ['set', d.set]]) {
      if (!(kind in d) || (kind !== 'value' && v === undefined)) continue;
      const what = typeof v === 'function' ? `function ${JSON.stringify(v.name)} ${v.length} ${Object.hasOwn(v, 'prototype')}` : typeof v === 'object' ? (v === null ? 'null' : 'object') : typeof v + ' ' + String(v);
      lines.push(
        `${p} ${kind} ${flags} ${what} proto=${v === null || v === undefined ? '' : Object.getPrototypeOf(v)?.constructor?.name}`,
      );
      visit(p, v, depth + 1);
    }
  }
};
const roots = [
  'Object', 'Function', 'Array', 'String', 'Number', 'Boolean', 'Symbol', 'BigInt', 'Math', 'Error', 'EvalError',
  'RangeError', 'ReferenceError', 'SyntaxError', 'TypeError', 'URIError', 'AggregateError', 'Iterator', 'Promise',
  'Map', 'Set', 'WeakMap', 'WeakSet', 'WeakRef', 'FinalizationRegistry', 'JSON', 'Proxy', 'Reflect', 'parseInt',
  'parseFloat', 'isNaN', 'isFinite', 'encodeURIComponent', 'encodeURI', 'decodeURIComponent', 'decodeURI', 'escape',
  'unescape', 'eval', 'undefined', 'NaN', 'Infinity', 'globalThis',
];
for (const r of roots) {
  const d = Object.getOwnPropertyDescriptor(globalThis, r);
  lines.push(r + ' ' + (d ? [
    d.writable, d.enumerable, d.configurable, typeof d.value, d.value?.name, d.value?.length,
  ].join() : 'falta'));
  if (r !== 'globalThis' && d) visit(r, d.value, 0);
}
for (const [n, v] of Object.entries({
  gen: (function* () { }),
  agen: (async function* () { }),
  asyncf: (async () => { }),
  genobj: (function* () { })(),
  agenobj: (async function* () { })(),
  arrit: [][Symbol.iterator](),
  strit: ''[Symbol.iterator](),
  mapit: new Map().entries(),
  setit: new Set().values(),
  helper: [].values().map(x => x),
  wrap: Iterator.from({ next() { } }),
  args: (function () { return arguments; })(),
  sargs: (function () { 'use strict'; return arguments; })(),
})) visit(n, Object.getPrototypeOf(v), 0), visit(n + ' propio', v, 4);
console.log(lines.sort().join('\n'));
