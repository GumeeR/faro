// `JSON.stringify`: qué se omite, qué se convierte y cómo se sangra.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
const s = JSON.stringify;
for (const x of [
  undefined,
  null,
  true,
  0,
  -0,
  1.5,
  NaN,
  -Infinity,
  1e21,
  1e-7,
  'texto',
  '',
  () => { },
  Symbol('s'),
  {},
  [],
  [undefined, () => { }, Symbol()],
  { a: undefined, b: () => { }, c: Symbol() },
  new Number(3),
  new String('x'),
  new Boolean(false),
  Object(Symbol()),
  new Map([[1, 2]]),
  new Set([1]),
  new Error('e'),
  [, 1, ,],
  Object.create({ heredada: 1 }),
  'ab'.split(''),
])
  console.log(s(x));
t('caracteres', () => s('"\\/\b\f\n\r\t\v\0\x1f\x7f\u2028\u2029é€😀\ud800x\udc00\ud83d'));
t('claves raras', () => s({ '': 1, '"': 2, '\n': 3, '\ud800': 4, 1: 5, '-1': 6, [Symbol('no')]: 7 }));
for (const gap of [
  0, 1, 2, 10, 11, 100, -1, 1.9, NaN, '\t', '--', 'demasiado largo', '', null, true, {}, new Number(3),
  new String('ab'), [2],
]) console.log(JSON.stringify(String(gap)), JSON.stringify(s({ a: [1, { b: 2 }], c: {}, d: [] }, null, gap)));
t('lista de claves', () => s({ a: 1, b: { a: 2, c: 3 }, c: [{ a: 4, d: 5 }], 1: 'x' }, [
  'a', 'c', 1, 'a', new String('b'), new Number(7), {}, null,
]));
t('lista vacía', () => s({ a: 1 }, []) + s([1, { a: 1 }], []));
t('función', () => s({ a: 1, b: [2, 3], c: { d: 4 } }, function (k, v) { return typeof v === 'number' ? v * 2 : v; }));
t('qué recibe la función', () => {
  const log = [];
  s({ a: [1] }, function (k, v) {
    log.push(`${JSON.stringify(k)}:${typeof v}:${Array.isArray(this)}:${Object.keys(this)}`);
    return v;
  });
  return log.join(' ');
});
t('función que quita', () => s({ a: 1, b: 2, c: [1, 2] }, (k, v) => (v === 2 ? undefined : v)));
t('función que cambia la raíz', () => s({ a: 1 }, (k, v) => (k === '' ? [v, 'más'] : v)) + '');
t('función en la raíz que quita', () => s(1, () => undefined));
t('toJSON', () => s({
  a: { toJSON(k) { return `clave ${k}`; } },
  b: [{ toJSON(k) { return typeof k + k; } }],
  c: { toJSON: 5 },
}));
t('toJSON y función', () => s({ a: { toJSON() { return 1; } } }, (k, v) => (k === 'a' ? v + 1 : v)));
t('toJSON de una primitiva', () => {
  String.prototype.toJSON = function () { return 'interceptado'; };
  Number.prototype.toJSON = () => 9;
  const r = s(['x', 1]);
  delete String.prototype.toJSON;
  delete Number.prototype.toJSON;
  return r;
});
t('toJSON que lanza', () => s({ toJSON() { throw new RangeError('no'); } }));
t('BigInt', () => s(1n)); t('BigInt dentro', () => s({ a: [1n] }));
t('ciclo', () => { const a = {}; a.a = a; return s(a); });
t('ciclo largo', () => { class Nodo { } const a = { x: { y: [0, new Nodo()] } }; a.x.y[1].z = a; return s(a); });
t('ciclo muy largo', () => { const a = { b: { c: { d: { e: { f: {} } } } } }; a.b.c.d.e.f.g = a.b; return s(a); });
t('ciclo sin constructor', () => { const a = Object.create(null); a.yo = [a]; return s(a); });
t('repetido no es ciclo', () => { const o = { x: 1 }; return s([o, o, { o }]); });
t('objetos envueltos con valueOf propio', () => {
  const n = new Number(1);
  n.valueOf = () => 5;
  const x = new String('a');
  x.toString = () => 'b';
  const b = new Boolean(true);
  b.valueOf = () => false;
  return s([n, x, b]);
});
t('accesos', () => s({ get a() { return this.b; }, b: 2 }));
t('acceso que lanza', () => s({ get a() { throw new Error('leído'); } }));
t('acceso que borra', () => s({ get a() { delete this.b; return 1; }, b: 2, c: 3 }));
t('acceso que añade', () => s({ get a() { this.nueva = 1; return 1; }, b: 2 }));
t('no enumerables', () => s(Object.defineProperty({ a: 1 }, 'b', { value: 2 })));
t('array con propiedades', () => s(Object.assign([1], { x: 2 })));
t('parecido a un array', () => s({ length: 2, 0: 'a', 1: 'b' }));
t('array que crece', () => { const a = [1, { toJSON() { a.push(9); return 0; } }, 3]; return s(a) + a.length; });
t('muy hondo', () => { let o = []; for (let i = 0; i < 500; i++) o = [o]; return s(o).length; });
t('orden de claves', () => s({ b: 1, 2: 1, a: 1, 1: 1 }));
t('rawJSON', () => s({ a: JSON.rawJSON('1e1000'), b: [JSON.rawJSON('"x"')] }));
t('rawJSON mal', () => JSON.rawJSON('{}'));
t('rawJSON mal 2', () => JSON.rawJSON(' 1'));
t('isRawJSON', () => [JSON.isRawJSON(JSON.rawJSON('1')), JSON.isRawJSON({}), JSON.isRawJSON(1)].join());
t('rawJSON congelado', () => Object.isFrozen(JSON.rawJSON('1')) + ' ' + Object.getPrototypeOf(JSON.rawJSON('1')));
t('length', () => [JSON.stringify.length, JSON.parse.length, Object.prototype.toString.call(JSON)].join());
t('segundo argumento', () => s({ a: 1 }, 'a') + s({ a: 1 }, 5) + s({ a: 1 }, {}));
