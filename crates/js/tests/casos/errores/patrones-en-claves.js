// Desestructurar dentro de una clave entre corchetes: ahí los mensajes no citan el programa.
const check = f => {
  const text = String(f).slice(6);
  try {
    console.log(text, '→', f());
  } catch (e) {
    console.log(text, '→', e.name + ':', e.message);
  }
};
let a, b, u, o = {};
check(() => ({ [({ a } = u)]: 1 }));
check(() => ({ [({ a: b } = null)]: 1 }));
check(() => ({ [({} = null)]: 1 }));
check(() => ({ [({ ...a } = null)]: 1 }));
check(() => ({ [({ a: { b } } = {})]: 1 }));
check(() => ({ [({ a: { b } = null } = {})]: 1 }));
check(() => ({ [([a] = 5)]: 1 }));
check(() => ({ [({ a: [b] } = {})]: 1 }));
check(() => ({ [([a] = [], [{ a }] = [])]: 1 }));
check(() => class { [({ a } = u)] = 1; });
check(() => class { static [({ a } = u)]() { } });
check(() => { let { [({ a } = u)]: z } = {}; });
check(() => { ({ [({ a } = u)]: b } = {}); });
check(() => { ({ [(() => { ({ a } = u); })()]: b } = {}); });
check(() => { ({ [(({ a }) => { })()]: b } = {}); });
check(() => { ({ [(function () { let { a } = u; })()]: b } = {}); });
check(() => ({ x: ({ a } = u) }));
check(() => ({ get [({ a } = u)]() { } }));
check(() => o[({ a } = u)]);
check(() => `${({ a } = u)}`);
check(() => ({ [({ a: { b } } = u)]: 1 }));
check(() => ({ [({ a: { b } = {} } = u)]: 1 }));
check(() => ({ [({ a: o.x } = u)]: 1 }));
check(() => ({ [({ [a]: b } = u)]: 1 }));
check(() => ({ [({ 1: b } = u)]: 1 }));
check(() => ({ [({ a = 1 } = u)]: 1 }));
check(() => ({ [({ a: b = 1 } = null)]: 1 }));
