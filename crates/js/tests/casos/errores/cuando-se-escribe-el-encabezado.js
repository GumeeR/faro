// El encabezado de `stack` se escribe al crear el error, no al leerlo.
const head = e => e.stack.split('\n')[0];
let e = new Error('a');
e.message = 'b';
console.log(head(e));
e = new Error('a');
e.name = 'X';
console.log(head(e));
class A extends Error { get name() { console.log('get name', new Error().stack.split('\n').length > 1); return 'G'; } }
e = new A('m');
console.log('creado');
console.log(head(e));
class B extends Error { constructor(m) { super(m); this.name = 'B'; } }
console.log(head(new B('z')));
class C extends Error { name = 'C'; }
console.log(head(new C('z')));
class D extends Error { }
D.prototype.name = 'Dproto';
console.log(head(new D('z')));
class E extends Error { }
console.log(head(new E('z')));
class F extends TypeError { get message() { console.log('get message'); return 'GM'; } }
console.log(head(new F('z')), Object.keys(new F('q')));
class G extends Error { get name() { throw new Error('no'); } }
try { console.log(head(new G('z'))); } catch (x) { console.log('lanza', x.message); }
class H extends Error { get name() { return { toString() { return 'H!'; } }; } }
console.log(head(new H('z')));
class I extends Error { toString() { return 'mío'; } }
console.log(head(new I('z')));
const o = { message: 'mm' };
Error.captureStackTrace(o);
console.log(head(o));
const p = { name: 'N', message: 'mm' };
Error.captureStackTrace(p);
p.name = 'P';
console.log(head(p));
class J { get name() { return 'jj'; } get message() { return 'mj'; } }
const j = new J();
Error.captureStackTrace(j);
console.log(head(j));
const q = Object.create(Error.prototype);
q.message = 'q';
Error.captureStackTrace(q);
console.log(head(q));
Error.prototype.name = 'Cambiado';
console.log(head(new Error('zz')), head(new TypeError('tt')));
Error.prototype.name = 'Error';
class K extends Error { get name() { return Symbol('s'); } }
try { console.log(head(new K('z'))); } catch (x) { console.log('lanza', x.message); }
class L extends Error { get name() { return undefined; } }
console.log(head(new L('z')), String(new L('z')));
class M extends Error { get name() { return ''; } }
console.log(head(new M('z')), '|', head(new M()));
console.log(head(new Error({
  toString() { return 'objeto'; },
})), head(new Error('línea 1\nlínea 2')), head(new Error()));
