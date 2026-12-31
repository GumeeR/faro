// Cambios en `RegExp.prototype` a mitad de programa, y vuelta atrás.
const ver = (nombre, f) => { let r; try { r = f(); } catch (e) { r = String(e); } console.log(nombre, r); };
const proto = RegExp.prototype;
const usos = () => {
  const re = /a(b)?/g;
  return [re.test('ab'), re.lastIndex, 'abab'.match(re), 'abab'.replace(re, 'x'), 'abab'.search(re), 'xabx'.split(re), [...'abab'.matchAll(re)].length, String(re), 'ab'.replaceAll(re, '')];
};
const con = (nombre, objeto, clave, cambio) => {
  const antes = Object.getOwnPropertyDescriptor(objeto, clave);
  Object.defineProperty(objeto, clave, { configurable: true, ...cambio(antes) });
  try { ver(nombre, usos); } finally { antes ? Object.defineProperty(objeto, clave, antes) : delete objeto[clave]; }
  ver('  y después', usos);
};
ver('antes', usos);
let n = 0;
con('exec contado', proto, 'exec', (d) => ({ ...d, value(t) { n++; return d.value.call(this, t); } }));
console.log(n);
con('exec nulo', proto, 'exec', (d) => ({ ...d, value: () => null }));
con('exec no función', proto, 'exec', (d) => ({ ...d, value: 5 }));
con('global falso', proto, 'global', () => ({ get: () => false }));
con('flags con y', proto, 'flags', () => ({ get: () => 'gy' }));
con('unicode cierto', proto, 'unicode', () => ({ get: () => { n++; return true; } }));
con('source', proto, 'source', () => ({ get: () => 'otra' }));
con('Symbol.replace', proto, Symbol.replace, (d) => ({ ...d, value: () => 'cambiado' }));
con('Symbol.match', proto, Symbol.match, (d) => ({ ...d, value: undefined }));
con('Symbol.split', proto, Symbol.split, (d) => ({ ...d, value(t, l) { return ['mío', ...d.value.call(this, t, l)]; } }));
con('species', RegExp, Symbol.species, () => ({ get: () => class extends RegExp { constructor(p, f) { super('b', f); } } }));
con('constructor', proto, 'constructor', () => ({ value: undefined, writable: true }));
con('una propiedad nueva', proto, 'nueva', () => ({ value: 1 }));
con('lastIndex en el prototipo', proto, 'lastIndex', () => ({ value: 7 }));
con('RegExp.nueva', RegExp, 'nueva', () => ({ value: 1 }));

// Cambios durante una operación.
ver('durante replace', () => {
  const d = Object.getOwnPropertyDescriptor(proto, 'exec');
  try { return 'aaa'.replace(/a/g, () => { proto.exec = () => null; return 'b'; }) + 'aaa'.replace(/a/g, 'b'); } finally { Object.defineProperty(proto, 'exec', d); }
});
ver('durante toString', () => {
  const d = Object.getOwnPropertyDescriptor(proto, 'exec');
  try { return String.prototype.replace.call({ toString() { proto.exec = () => null; return 'aaa'; } }, /a/g, 'b'); } finally { Object.defineProperty(proto, 'exec', d); }
});
const hija = Object.setPrototypeOf(/a/g, Object.create(proto, { flags: { value: 'g' } }));
ver('otro prototipo', () => ['aa'.match(hija), 'aa'.replace(hija, 'b'), hija]);
const nula = Object.setPrototypeOf(/a/g, null);
ver('sin prototipo', () => 'x/a/g'.replace(nula, 'b'));
ver('sin prototipo exec', () => proto.exec.call(nula, 'a'));
ver('después de todo', usos);
