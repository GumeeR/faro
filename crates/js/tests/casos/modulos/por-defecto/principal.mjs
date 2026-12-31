import fn from './funcion.mjs';
import Clase from './clase.mjs';
import expr, { default as mismo } from './expresion.mjs';
import anon from './anonima.mjs';
import flecha from './flecha.mjs';
import claseAnon, { nombre } from './clase-anonima.mjs';
import * as ns from './reasignada.mjs';
import valor, { cambia } from './reasignada.mjs';
console.log(
  fn(), fn.name, new Clase().m(), Clase.name, expr, expr === mismo, anon.name, anon(), flecha.name, flecha(),
  claseAnon.name, nombre,
);
cambia(); console.log(valor, ns.default, ns);
export default valor;
import * as yo from './principal.mjs';
console.log(yo.default, Object.keys(yo));
