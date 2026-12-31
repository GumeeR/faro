// Importar JSON: siempre con su atributo, y siempre el mismo objeto.
import data from './datos.json' with { type: 'json' };
import * as space from './datos.json' with { type: 'json' };
import text from './texto.json' with { type: 'json' };
import again from './otro.mjs';
console.log(data, space, text, data === again, space.default === data, Object.keys(space));
data.nuevo = 1;
const dynamic = await import('./datos.json', { with: { type: 'json' } });
console.log(dynamic === space, dynamic.default.nuevo);
const attempt = async (name, f) => {
  try { console.log(name, await f()); } catch (e) {
    console.log(name, '!', e.name, e.code ?? '', e.message.split('\n')[0].includes('JSON'));
  }
};
await attempt('mal escrito', () => import('./malo.json', { with: { type: 'json' } }));
await attempt('otra vez mal escrito', () => import('./malo.json', { with: { type: 'json' } }));
