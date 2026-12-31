import * as todo from './todo.mjs';
import { x, y as why, renombrada, 'nombre con espacios' as raro } from './todo.mjs';
console.log(todo, x, why, renombrada, raro, Object.keys(todo));
console.log('ambigua' in todo, todo.ambigua, todo.default, todo.anidado.x);
console.log(
  Object.prototype.toString.call(todo),
  Object.isFrozen(todo),
  Object.isSealed(todo),
  Object.isExtensible(todo),
  Object.getPrototypeOf(todo),
);
