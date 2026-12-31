// ??, ||, &&, sus asignaciones y ?.: qué se evalúa, qué no y cuántas veces.
const log = [];
const say = (name, value) => { log.push(name); return value; };
const flush = (name, value) => { console.log(name + ':', value, '|', log.join(' ')); log.length = 0; };
const box = (name, start) => {
  let v = start;
  return { get p() { log.push('get ' + name); return v; }, set p(x) { log.push(`set ${name}=${String(x)}`); v = x; } };
};
for (const start of [null, undefined, 0, '', NaN, false, 'x', 1, 0n]) {
  const a = box('a', start), b = box('b', start), c = box('c', start);
  flush(typeof start + ' ' + String(start), [
    a.p ??= say('A', 'nuevo'), b.p ||= say('B', 'nuevo'), c.p &&= say('C', 'nuevo'),
  ]);
}
const target = () => say('objeto', { x: null, list: [0] });
flush('objeto una vez', target().x ??= say('valor', 5));
flush('clave una vez', target()[say('clave', 'x')] ??= say('valor', 5));
flush('constante que no se asigna', (() => { const k = 1; return [k ??= 2, k ||= 3]; })());
try { const k = 0; k ||= 3; } catch (e) { flush('constante que sí', e.message); }
try { null.x ??= say('valor', 1); } catch (e) { flush('sobre null', e.message); }
try { Object.freeze({ x: 1 }).x &&= 2; flush('congelado sin estricto', 'nada'); } catch (e) { flush('?', e.message); }
(function () {
  'use strict';
  try { Object.freeze({ x: 1 }).x &&= 2; } catch (e) { flush('congelado estricto', e.message); }
  try {
    Object.freeze({ x: 1 }).x ||= 2;
    flush('congelado que no escribe', 'nada');
  } catch (e) { flush('?', e.message); }
})();
let f = null; f ??= () => {}; let g; g ||= function () {}; let h = 1; h &&= class {};
flush('nombres', [f.name, g.name, h.name]);
flush('precedencia', [null ?? (0 || 'a'), (null ?? 0) || 'b', 1 && 2 || 3, 0 || 1 && 2, !0 && !1, 1 ?? say('no')]);
flush('valor, no booleano', [0 || '', '' && 1, NaN || null, [] && {}, null ?? undefined, 'a' && 0 || 'c']);

const o = { a: { b() { return this === o.a; }, n: null, f: { g: () => 'g' } }, z: 0 };
flush('?.', [o?.a?.b(), o.a?.n?.x.y.z, o.q?.[say('no')], o.q?.(say('no')), o.a.b?.(), o.a['n']?.[0]]);
try { (o.q?.x).y; } catch (e) { flush('los paréntesis cortan la cadena', e.message); }
flush('delete', [delete o?.z, 'z' in o, delete o.nada?.x, delete o.q?.x.y]);
flush('números y puntos', [o ?.5 : 1, o?.a ? .5 : 1]);
flush('llamadas con this', [o.a?.b(), (o.a?.b)(), (o.a.b)?.(), o?.['a'].b(), (0, o.a.b)?.call(o.a)]);
flush('en plantillas y argumentos', [`${o.q?.x}`, Math.max(o.a?.n ?? 7, o.q?.length ?? 3), [...o.q?.list ?? [1, 2]]]);
let n = 0;
const counter = { get next() { n++; return n < 3 ? counter : null; } };
flush('se para donde toca', [counter.next?.next?.next?.next?.next, n]);
try { o?.a.b.c.d.e; } catch (e) { flush('después del primero ya no protege', e.message); }
try { o.a?.f.nope(); } catch (e) { flush('ni con las llamadas', e.message); }
flush('con BigInt, símbolos y documentos falsos', [
  0n ?? 1, Symbol.iterator?.description, (() => {})?.name, ''?.length, false?.toString(),
]);
if (o.a?.n ?? !o.q) say('entra');
while (o.a?.f && log.length < 3) say('vuelta');
flush('en condiciones', log.length);
