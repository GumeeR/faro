// Cada sitio del código tiene un solo objeto de trozos; dos sitios con el mismo texto, dos objetos.
const same = (s) => s;
prueba('el mismo sitio da siempre el mismo objeto', () => {
  const site = () => same`a${1}`;
  log(site() === site());
});
prueba('sitios distintos con idéntico contenido', () => {
  log(same`a` === same`a`, ((x) => x)`` === ((x) => x)``);
});
prueba('en un bucle es el mismo, aunque cambien los valores', () => {
  const seen = new Set();
  for (let i = 0; i < 3; i++) seen.add(same`v${i}`);
  log(seen.size);
});
prueba('cada eval crea un sitio nuevo', () => {
  log(eval('same`z`') === eval('same`z`'));
});
prueba('cada cierre de la misma función comparte el sitio', () => {
  const make = () => () => same`q`;
  log(make()() === make()());
});
prueba('sirve de clave para guardar lo ya analizado', () => {
  const cache = new WeakMap(); let parsed = 0;
  const html = (s, ...v) => { if (!cache.has(s)) { parsed++; cache.set(s, s.raw.join('?')); } return cache.get(s) + v; };
  const row = (x) => html`<li>${x}</li>`;
  log(row(1), row(2), row(3), parsed);
});
