// La primera línea de `stack` se escribe la primera vez que alguien lo lee, no al crear el error.
const head = e => { try { return e.stack.split('\n')[0]; } catch (x) { return 'lanza ' + x.message; } };
let e = new Error('a'); e.message = 'b'; console.log(head(e)); e.message = 'c'; console.log(head(e));
e = new Error('a'); e.name = 'X'; console.log(head(e));
class Getter extends Error { get name() { console.log('se lee name'); return 'G'; } }
e = new Getter('m'); console.log('creado'); console.log(head(e), head(e));
class InConstructor extends Error { constructor(m) { super(m); this.name = 'InConstructor'; } }
class InField extends Error { name = 'InField'; }
class InPrototype extends Error { } InPrototype.prototype.name = 'InPrototype';
class Plain extends Error { }
class Message extends TypeError { get message() { return 'del getter'; } }
class Throws extends Error { get name() { throw new Error('no'); } }
class ObjectName extends Error { get name() { return { toString() { return 'H!'; } }; } }
class OwnToString extends Error { toString() { return 'no se usa'; } }
class SymbolName extends Error { get name() { return Symbol('s'); } }
class NoName extends Error { get name() { return undefined; } }
class EmptyName extends Error { get name() { return ''; } }
for (const C of [
  InConstructor, InField, InPrototype, Plain, Message, Throws, ObjectName, OwnToString, SymbolName, NoName, EmptyName,
]) console.log(C.name + ':', head(new C('z')), '|', head(new C()));
const o = { message: 'mm' };
Error.captureStackTrace(o);
console.log(head(o), Object.keys(o), Object.getOwnPropertyNames(o));
const p = { name: 'N', message: 'mm' }; Error.captureStackTrace(p); p.name = 'P'; console.log(head(p));
Error.prototype.name = 'Cambiado';
console.log(head(new Error('zz')), head(new TypeError('tt')));
Error.prototype.name = 'Error';
console.log(head(new Error({
  toString() { return 'objeto'; },
})), head(new Error('línea 1\nlínea 2')), head(new Error()));
const late = new Throws('1');
console.log(head(late));
Object.defineProperty(late, 'name', { value: 'Arreglado' });
console.log(head(late));
e = new Error('x'); e.stack = 'puesta'; console.log(e.stack, String(e)); delete e.stack; console.log(e.stack);
console.log(Object.create(new Error('heredado')).stack.split('\n')[0], typeof {}.stack);
