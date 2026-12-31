// Exportar e importar con nombres que son textos o palabras reservadas.
import uno, { 'un nombre con espacios' as spaced, '' as nothing, '😀' as face, if as yes, class as kind } from './fuente.mjs';
import * as bridge from './puente.mjs';
import { 'otro nombre' as renamed, 'todo junto' as together, while as loop } from './puente.mjs';
console.log(uno, spaced, nothing, face, yes, kind, renamed, together === loop, Object.keys(together));
console.log(Reflect.ownKeys(bridge), bridge.cara, bridge['otro nombre'], bridge.default);
export { uno as 'a b' };
import('./principal.mjs').then(self => console.log(self['a b'], Object.keys(self)));
