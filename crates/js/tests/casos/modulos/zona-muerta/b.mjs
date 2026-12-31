import value, * as a from './a.mjs';
import { later, Late, early, hoisted, alias } from './a.mjs';
const attempt = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
export const seen = [
  attempt(() => later), attempt(() => Late), attempt(() => early()), attempt(() => hoisted), attempt(() => alias), attempt(() => value),
  attempt(() => a.later), attempt(() => a.Late), attempt(() => a.default), attempt(() => a.hoisted), attempt(() => typeof later), attempt(() => 'later' in a),
  attempt(() => Object.keys(a)), attempt(() => Reflect.has(a, 'nada')), attempt(() => Reflect.ownKeys(a).length),
];
export const now = () => [later, typeof Late, early(), hoisted, alias, value, Object.keys(a)];
